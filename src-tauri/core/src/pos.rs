//! TS01-A01 Counter Sale (Blueprint 4, 1.1, 1.4, 1.5). One `Ctrl+S` = one atomic transaction: chained invoice
//! (items digest over `sales_items` + `invoice_payments`), one `sales_items` row per batch, payments, `SALE_OUT`
//! movements and the batch cache, customer ledger for a CREDIT leg, narcotics `SALE` rows, refill rows.
//! Batches are picked FEFO (paid before `[FOC]` on equal expiry, then lowest id) and stay hidden from the cashier;
//! recalled, quarantined, blocked or expired batches are never picked. All money is integer paisa.
use crate::app::CoreContext;
use crate::audit;
use crate::auth::AuthUser;
use crate::chain::{items_digest_for, items_digest_from_lines, next_link, row_hash, spec_for, FieldVal};
use crate::discount;
use crate::dose;
use crate::expiry::local_today;
use crate::ids::{next_doc_number, next_id};
use crate::kits::{self, SaltPair};
use crate::ledger::{self, PartyEntry};
use crate::money::{self, div_half_up, rupee_rounding_diff};
use crate::receipt;
use crate::shift;
use crate::stock::{append_movement, append_narcotics_sale, MovementInput, NarcoticsEntry, PatientRef};
use crate::suppliers::normalize_phone;
use crate::util::parse_date;
use crate::{CoreError, Result};
use chrono::Duration;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub const CHANNELS: [&str; 4] = ["CASH", "CARD", "BANK_ONLINE", "CREDIT"];
const MAX_LINES: usize = 200;
const MAX_QTY_EA: i64 = 1_000_000;

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SaleLineInput {
    pub medicine_id: i64,
    pub qty_ea: i64,
    #[serde(default)]
    pub dose_pattern: String,
    #[serde(default)]
    pub duration_code: String,
    /// Blind-verify scans for this line: DRAP 2D (GS1), 1D barcode, or manual `BATCH MM/YY`.
    #[serde(default)]
    pub verify: Vec<String>,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PaymentInput {
    pub channel: String,
    pub amount_paisa: i64,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PatientInput {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub id_phone: String,
    #[serde(default)]
    pub doctor: String,
    #[serde(default)]
    pub prescription_ref: String,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SaleInput {
    #[serde(default)]
    pub customer_id: Option<i64>,
    pub lines: Vec<SaleLineInput>,
    #[serde(default)]
    pub payments: Vec<PaymentInput>,
    /// Required when any line is a controlled drug.
    #[serde(default)]
    pub patient: PatientInput,
    /// Phone for refill reminders (courses of 15+ days); falls back to the customer's phone.
    #[serde(default)]
    pub refill_phone: String,
    /// EA-07: one id per bill, made by the screen. A second post with the same id is refused (no double sale).
    /// Empty = no check (older callers).
    #[serde(default)]
    pub request_id: String,
}

struct Med {
    brand: String,
    strength: String,
    form: String,
    ml_per_bottle: i64,
    tax_bp: i64,
    controlled: bool,
    cold: bool,
}

#[derive(Clone)]
struct Pick {
    batch_id: i64,
    batch_number: String,
    expiry: String,
    is_foc: bool,
    qty: i64,
    cost: i64,
    mrp: i64,
}

struct Row {
    line_no: usize,
    medicine_id: i64,
    pick: Pick,
    dose_pattern: String,
    duration_code: String,
    days_supply: i64,
    discount_rule_id: Option<i64>,
    discount_bp: i64,
    discount_paisa: i64,
    tax_bp: i64,
    tax_paisa: i64,
    tax_included_paisa: i64,
    line_total_paisa: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QuoteLine {
    pub line_no: usize,
    pub medicine_id: i64,
    pub label: String,
    pub qty_ea: i64,
    pub gross_paisa: i64,
    pub discount_paisa: i64,
    pub tax_paisa: i64,
    pub line_total_paisa: i64,
    /// How many different packs (batch + expiry) this line is drawn from: one blind-verify scan each.
    pub verify_needed: usize,
    pub days_supply: i64,
    pub schedule: String,
    pub controlled: bool,
    pub cold_chain: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Quote {
    pub lines: Vec<QuoteLine>,
    pub subtotal_paisa: i64,
    pub discount_total_paisa: i64,
    pub tax_total_paisa: i64,
    pub rounding_diff_paisa: i64,
    pub grand_total_paisa: i64,
    pub needs_patient: bool,
    pub verify_required: bool,
    pub cold_chain: Vec<String>,
    pub salt_advisories: Vec<SaltPair>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SaleResult {
    pub invoice_id: i64,
    pub invoice_number: String,
    pub grand_total_paisa: i64,
    pub rounding_diff_paisa: i64,
    pub qr_payload: String,
    pub created_at: String,
    pub refills_registered: i64,
    /// A course of 15+ days was sold but no phone was given, so no refill reminder was registered.
    pub refill_skipped: bool,
}

fn line_err(i: usize, msg: impl std::fmt::Display) -> CoreError {
    CoreError::Invalid(format!("Line {}: {msg}", i + 1))
}

fn load_med(conn: &Connection, id: i64) -> Result<Option<(Med, bool)>> {
    Ok(conn
        .query_row(
            "SELECT brand_name, strength, dosage_form, ml_per_bottle, tax_bp, is_controlled_drug, storage_temp, is_active FROM medicines WHERE id = ?1",
            params![id],
            |r| {
                let temp: String = r.get(6)?;
                Ok((
                    Med {
                        brand: r.get(0)?,
                        strength: r.get(1)?,
                        form: r.get(2)?,
                        ml_per_bottle: r.get(3)?,
                        tax_bp: r.get(4)?,
                        controlled: r.get::<_, i64>(5)? == 1,
                        cold: temp == "FRIDGE_2_8C" || temp == "FREEZER_MINUS_20C",
                    },
                    r.get::<_, i64>(7)? == 1,
                ))
            },
        )
        .optional()?)
}

/// FEFO pick for `qty` EA, skipping what earlier lines of the same bill already took (`taken`). Only batches whose
/// expiry is on or after `min_expiry` are picked (the local date, or later with the EA-24 near-expiry block).
fn fefo(
    conn: &Connection,
    medicine_id: i64,
    qty: i64,
    min_expiry: &str,
    taken: &mut HashMap<i64, i64>,
) -> Result<std::result::Result<Vec<Pick>, i64>> {
    let mut st = conn.prepare_cached(
        "SELECT id, batch_number, expiry_date, is_foc, remaining_ea, cost_per_ea_paisa, mrp_per_ea_paisa FROM stock_batches
         WHERE medicine_id = ?1 AND batch_status = 'ACTIVE' AND remaining_ea > 0 AND expiry_date >= ?2
         ORDER BY expiry_date, is_foc, id",
    )?;
    let rows = st.query_map(params![medicine_id, min_expiry], |r| {
        Ok((
            Pick {
                batch_id: r.get(0)?,
                batch_number: r.get(1)?,
                expiry: r.get(2)?,
                is_foc: r.get::<_, i64>(3)? == 1,
                qty: 0,
                cost: r.get(5)?,
                mrp: r.get(6)?,
            },
            r.get::<_, i64>(4)?,
        ))
    })?;
    let mut need = qty;
    let mut out = Vec::new();
    let mut available = 0i64;
    for row in rows {
        let (mut p, remaining) = row?;
        let free = remaining - taken.get(&p.batch_id).copied().unwrap_or(0);
        if free <= 0 {
            continue;
        }
        available += free;
        if need == 0 {
            continue;
        }
        let take = free.min(need);
        need -= take;
        p.qty = take;
        out.push(p);
    }
    if need > 0 {
        return Ok(Err(available));
    }
    for p in &out {
        *taken.entry(p.batch_id).or_insert(0) += p.qty;
    }
    Ok(Ok(out))
}

/// A blind-verify scan, decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scan {
    /// Batch number + expiry year-month (`YYYY-MM`) from a DRAP 2D (GS1) code or manual `BATCH MM/YY`.
    Batch { batch: String, year_month: String },
    /// Anything else is treated as a 1D product barcode.
    Product(String),
}

fn yymm_to_ym(yy: &str, mm: &str) -> Option<String> {
    let two_digits = |x: &str| x.len() == 2 && x.bytes().all(|c| c.is_ascii_digit());
    if !two_digits(yy) || !two_digits(mm) {
        return None;
    }
    let m: u32 = mm.parse().ok()?;
    if !(1..=12).contains(&m) {
        return None;
    }
    Some(format!("20{yy}-{mm}"))
}

/// Decodes GS1 element strings: raw with FNC1 (`\x1d`) separators, optional `]d2` prefix, or `(01)..(17)..(10)..`.
fn parse_gs1(raw: &str) -> Option<Scan> {
    let s = raw
        .trim()
        .trim_start_matches("]d2")
        .trim_start_matches("]Q3")
        .trim_start_matches("]C1");
    let mut batch = None;
    let mut exp = None;
    if s.starts_with('(') {
        for seg in s.split('(').skip(1) {
            let (ai, val) = seg.split_once(')')?;
            match ai {
                "10" => batch = Some(val.trim().to_string()),
                // `get` keeps this char-boundary safe: scanner/keyboard text can carry multibyte characters.
                "17" if val.len() == 6 => exp = yymm_to_ym(val.get(0..2)?, val.get(2..4)?),
                _ => {}
            }
        }
    } else {
        if !s.starts_with("01") || !s.is_ascii() {
            return None;
        }
        let b = s.as_bytes();
        let mut i = 0;
        while i + 2 <= b.len() {
            let ai = &s[i..i + 2];
            i += 2;
            let fixed = match ai {
                "01" => Some(14),
                "17" | "11" | "15" => Some(6),
                "10" | "21" => None,
                _ => return None,
            };
            let val = match fixed {
                Some(n) => {
                    if i + n > b.len() {
                        return None;
                    }
                    let v = &s[i..i + n];
                    i += n;
                    v
                }
                None => {
                    let end = s[i..].find('\u{1d}').map_or(b.len(), |p| i + p);
                    let v = &s[i..end];
                    i = end;
                    v
                }
            };
            if i < b.len() && b[i] == 0x1d {
                i += 1;
            }
            match ai {
                "10" => batch = Some(val.to_string()),
                "17" => exp = yymm_to_ym(val.get(0..2)?, val.get(2..4)?),
                _ => {}
            }
        }
    }
    Some(Scan::Batch {
        batch: batch?.to_ascii_uppercase(),
        year_month: exp?,
    })
}

/// `B1234 03/27` or `03/2027 B1234` -> batch + `2027-03`.
fn parse_manual(raw: &str) -> Option<Scan> {
    let toks: Vec<&str> = raw.split_whitespace().collect();
    if toks.len() != 2 {
        return None;
    }
    let as_exp = |t: &str| -> Option<String> {
        let (m, y) = t.split_once('/')?;
        if m.len() != 2 {
            return None;
        }
        match y.len() {
            2 => yymm_to_ym(y, m),
            4 if y.starts_with("20") => yymm_to_ym(&y[2..], m),
            _ => None,
        }
    };
    let (batch, ym) = match (as_exp(toks[0]), as_exp(toks[1])) {
        (None, Some(ym)) => (toks[0], ym),
        (Some(ym), None) => (toks[1], ym),
        _ => return None,
    };
    Some(Scan::Batch {
        batch: batch.to_ascii_uppercase(),
        year_month: ym,
    })
}

pub fn parse_scan(raw: &str) -> Scan {
    parse_gs1(raw)
        .or_else(|| parse_manual(raw))
        .unwrap_or_else(|| Scan::Product(raw.trim().to_string()))
}

/// Every pack group (batch + expiry month) of the line must be covered by a matching batch scan or a product
/// barcode of this medicine; any scan that names another batch or product is refused (Red-Light, batch not shown).
fn check_verify(conn: &Connection, line: usize, medicine_id: i64, picks: &[Pick], codes: &[String]) -> Result<()> {
    let groups: BTreeSet<(String, String)> = picks
        .iter()
        .map(|p| (p.batch_number.trim().to_ascii_uppercase(), p.expiry[..7].to_string()))
        .collect();
    if codes.len() < groups.len() {
        return Err(line_err(
            line,
            format!("scan {} pack(s) to verify ({} scanned)", groups.len(), codes.len()),
        ));
    }
    let mut covered: BTreeSet<(String, String)> = BTreeSet::new();
    let mut product_scans = 0usize;
    for c in codes {
        match parse_scan(c) {
            Scan::Batch { batch, year_month } => {
                let key = (batch, year_month);
                if !groups.contains(&key) {
                    return Err(line_err(
                        line,
                        "this pack is not the one to sell first; take the earlier-expiring pack",
                    ));
                }
                covered.insert(key);
            }
            Scan::Product(code) => {
                let ok = conn
                    .query_row(
                        "SELECT 1 FROM medicine_barcodes WHERE barcode = ?1 AND medicine_id = ?2",
                        params![code, medicine_id],
                        |r| r.get::<_, i64>(0),
                    )
                    .optional()?
                    .is_some();
                if !ok {
                    return Err(line_err(line, "scanned pack is a different product"));
                }
                product_scans += 1;
            }
        }
    }
    if groups.len() - covered.len() > product_scans {
        return Err(line_err(line, "not every pack was verified"));
    }
    Ok(())
}

struct Priced {
    rows: Vec<Row>,
    quote: Quote,
    /// (picks per input line) for blind verify.
    picks: Vec<Vec<Pick>>,
    controlled_any: bool,
}

fn settings(conn: &Connection) -> Result<(bool, bool, bool)> {
    Ok(conn.query_row(
        "SELECT tax_inclusive, drap_2d_enabled, block_near_expiry_sale FROM app_settings WHERE id = 1",
        [],
        |r| Ok((r.get::<_, i64>(0)? == 1, r.get::<_, i64>(1)? == 1, r.get::<_, i64>(2)? == 1)),
    )?)
}

/// EA-24: the first expiry date that may be sold. Always `today` (a pack can be sold on its expiry date); with the
/// Owner's near-expiry block ON, the day after the warning level (more than `NEAR_EXPIRY_WARN_DAYS` days left).
fn sell_from(today: &str, block_near_expiry: bool) -> Result<String> {
    if !block_near_expiry {
        return Ok(today.to_string());
    }
    let d = parse_date(today)? + Duration::days(crate::expiry::NEAR_EXPIRY_WARN_DAYS + 1);
    Ok(d.format("%Y-%m-%d").to_string())
}

/// Prices one batch row (Blueprint 1.1): discount = mrp*qty*bp/10000 half up; tax-inclusive keeps tax inside MRP
/// (`tax_paisa = 0`, `tax_included = net*bp/(10000+bp)`), tax-added puts `net*bp/10000` on top.
pub fn price_row(mrp: i64, qty: i64, discount_bp: i64, tax_bp: i64, tax_inclusive: bool) -> Result<(i64, i64, i64, i64, i64)> {
    let gross = money::mul(mrp, qty, "line amount")?;
    let discount = div_half_up(i128::from(gross) * i128::from(discount_bp), 10_000, "discount")?;
    let net = gross - discount;
    let (tax, included) = if tax_inclusive {
        (
            0,
            div_half_up(i128::from(net) * i128::from(tax_bp), 10_000 + i128::from(tax_bp), "tax")?,
        )
    } else {
        (div_half_up(i128::from(net) * i128::from(tax_bp), 10_000, "tax")?, 0)
    };
    let total = money::add(net, tax, "line total")?;
    Ok((gross, discount, tax, included, total))
}

fn price(conn: &Connection, input: &SaleInput, today: &str) -> Result<Priced> {
    if input.lines.is_empty() {
        return Err(CoreError::Invalid("the bill is empty".into()));
    }
    if input.lines.len() > MAX_LINES {
        return Err(CoreError::Invalid(format!("a bill can have at most {MAX_LINES} lines")));
    }
    let (tax_inclusive, verify_required, block_near_expiry) = settings(conn)?;
    let min_expiry = sell_from(today, block_near_expiry)?;
    let excluded = if block_near_expiry {
        format!(
            "expired, near-expiry ({} days or less) and recalled stock excluded",
            crate::expiry::NEAR_EXPIRY_WARN_DAYS
        )
    } else {
        "expired and recalled stock excluded".to_string()
    };
    let mut taken: HashMap<i64, i64> = HashMap::new();
    let mut rows = Vec::new();
    let mut qlines = Vec::new();
    let mut picks_all = Vec::new();
    let mut cold = Vec::new();
    let mut controlled_any = false;
    for (i, l) in input.lines.iter().enumerate() {
        let (m, active) = load_med(conn, l.medicine_id)?.ok_or_else(|| line_err(i, "medicine not found"))?;
        if !active {
            return Err(line_err(i, format!("{} is inactive", m.brand)));
        }
        if !(1..=MAX_QTY_EA).contains(&l.qty_ea) {
            return Err(line_err(i, "quantity must be at least 1 EA"));
        }
        let pattern = l.dose_pattern.trim();
        let duration = l.duration_code.trim();
        let (days, schedule) = match (pattern.is_empty(), duration.is_empty()) {
            (true, true) => (0, String::new()),
            (false, false) => {
                let d = dose::calculate(pattern, duration, &m.form, m.ml_per_bottle).map_err(|e| line_err(i, e))?;
                (d.days_supply, d.schedule_en)
            }
            _ => return Err(line_err(i, "enter both the dose pattern and the duration, or neither")),
        };
        let picks = match fefo(conn, l.medicine_id, l.qty_ea, &min_expiry, &mut taken)? {
            Ok(p) => p,
            Err(avail) => return Err(line_err(i, format!("only {avail} EA of {} can be sold ({excluded})", m.brand))),
        };
        let disc = discount::resolve(conn, l.medicine_id)?;
        let (mut gross_l, mut disc_l, mut tax_l, mut total_l) = (0i64, 0i64, 0i64, 0i64);
        for p in &picks {
            let bp = disc.as_ref().map_or(0, |d| d.discount_bp);
            let (gross, discount, tax, included, total) =
                price_row(p.mrp, p.qty, bp, m.tax_bp, tax_inclusive).map_err(|e| line_err(i, e))?;
            gross_l = money::add(gross_l, gross, "line gross")?;
            disc_l = money::add(disc_l, discount, "line discount")?;
            tax_l = money::add(tax_l, tax, "line tax")?;
            total_l = money::add(total_l, total, "line total")?;
            rows.push(Row {
                line_no: i,
                medicine_id: l.medicine_id,
                pick: p.clone(),
                dose_pattern: pattern.to_string(),
                duration_code: duration.to_ascii_uppercase(),
                days_supply: days,
                discount_rule_id: disc.as_ref().filter(|d| d.discount_bp > 0).map(|d| d.rule_id),
                discount_bp: bp,
                discount_paisa: discount,
                tax_bp: m.tax_bp,
                tax_paisa: tax,
                tax_included_paisa: included,
                line_total_paisa: total,
            });
        }
        let groups: BTreeSet<(&str, &str)> = picks.iter().map(|p| (p.batch_number.as_str(), &p.expiry[..7])).collect();
        controlled_any |= m.controlled;
        if m.cold && !cold.contains(&m.brand) {
            cold.push(m.brand.clone());
        }
        qlines.push(QuoteLine {
            line_no: i + 1,
            medicine_id: l.medicine_id,
            label: format!("{} {}", m.brand, m.strength).trim().to_string(),
            qty_ea: l.qty_ea,
            gross_paisa: gross_l,
            discount_paisa: disc_l,
            tax_paisa: tax_l,
            line_total_paisa: total_l,
            verify_needed: groups.len(),
            days_supply: days,
            schedule,
            controlled: m.controlled,
            cold_chain: m.cold,
        });
        picks_all.push(picks);
    }
    let mut subtotal = 0i64;
    let mut discount_total = 0i64;
    let mut tax_total = 0i64;
    for r in &rows {
        subtotal = money::add(subtotal, money::mul(r.pick.mrp, r.pick.qty, "subtotal")?, "subtotal")?;
        discount_total = money::add(discount_total, r.discount_paisa, "discount")?;
        tax_total = money::add(tax_total, r.tax_paisa, "tax")?;
    }
    let pre = money::add(money::add(subtotal, -discount_total, "total")?, tax_total, "total")?;
    let rounding = rupee_rounding_diff(pre);
    let ids: Vec<i64> = input.lines.iter().map(|l| l.medicine_id).collect();
    let quote = Quote {
        lines: qlines,
        subtotal_paisa: subtotal,
        discount_total_paisa: discount_total,
        tax_total_paisa: tax_total,
        rounding_diff_paisa: rounding,
        grand_total_paisa: pre + rounding,
        needs_patient: controlled_any,
        verify_required,
        cold_chain: cold,
        salt_advisories: kits::salt_advisories(conn, &ids)?,
    };
    Ok(Priced {
        rows,
        quote,
        picks: picks_all,
        controlled_any,
    })
}

fn require_pos(u: &AuthUser) -> Result<()> {
    if u.is_owner() || u.permissions.pos_sale {
        Ok(())
    } else {
        Err(CoreError::Forbidden("needs the pos_sale permission".into()))
    }
}

/// Live totals for the TS01 screen (no write). Batch numbers, expiries and costs are not returned.
pub fn quote(ctx: &CoreContext, u: &AuthUser, input: &SaleInput, now: &str) -> Result<Quote> {
    require_pos(u)?;
    ctx.ensure_tax_mode_consistent()?;
    let today = local_today(&ctx.conn, now)?;
    Ok(price(&ctx.conn, input, &today)?.quote)
}

/// Splits/checks payments: one row per channel, each > 0, sum = grand total. Returns (payment_mode, rows).
pub fn check_payments(payments: &[PaymentInput], grand_total: i64) -> Result<(String, Vec<(String, i64)>)> {
    let mut by: BTreeMap<String, i64> = BTreeMap::new();
    for p in payments {
        let ch = p.channel.trim().to_ascii_uppercase();
        if !CHANNELS.contains(&ch.as_str()) {
            return Err(CoreError::Invalid(format!("Payment: unknown channel {}", p.channel)));
        }
        if p.amount_paisa <= 0 || p.amount_paisa > money::MAX_PAISA {
            return Err(CoreError::Invalid("Payment: each amount must be above 0".into()));
        }
        let e = by.entry(ch).or_insert(0);
        *e = money::add(*e, p.amount_paisa, "payment")?;
    }
    let sum = by.values().try_fold(0i64, |a, v| money::add(a, *v, "payment"))?;
    if sum != grand_total {
        return Err(CoreError::Invalid(format!(
            "Payment: payments add up to {} but the bill is {}",
            money::format_paisa(sum),
            money::format_paisa(grand_total)
        )));
    }
    let mode = match by.len() {
        0 => "CASH".to_string(),
        1 => by.keys().next().cloned().unwrap_or_else(|| "CASH".into()),
        _ => "SPLIT".to_string(),
    };
    // Channel order in CHANNELS (stable digest order).
    let rows = CHANNELS.iter().filter_map(|c| by.get(*c).map(|a| (c.to_string(), *a))).collect();
    Ok((mode, rows))
}

/// `Ctrl+S`: validates everything, then posts the sale atomically. Any failure rolls back every row.
pub fn post_sale(ctx: &CoreContext, u: &AuthUser, input: &SaleInput, now: &str) -> Result<SaleResult> {
    require_pos(u)?;
    ctx.ensure_module(crate::entitlement::Module::Pos)?;
    ctx.ensure_posting_allowed()?;
    ctx.ensure_tax_mode_consistent()?;
    crate::db::posting(&ctx.conn, &ctx.env, now, |_| false, || post_inner(ctx, u, input, now))
}

fn post_inner(ctx: &CoreContext, u: &AuthUser, input: &SaleInput, now: &str) -> Result<SaleResult> {
    let conn = &ctx.conn;
    let env = &ctx.env;
    let request_id = input.request_id.trim();
    if !request_id.is_empty() {
        if !(8..=64).contains(&request_id.len()) {
            return Err(CoreError::Invalid("the bill request id is not valid; reopen the bill".into()));
        }
        let done: Option<String> = conn
            .query_row(
                "SELECT i.invoice_number FROM sale_post_requests r JOIN sales_invoices i ON i.id = r.invoice_id WHERE r.request_id = ?1",
                [request_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(n) = done {
            return Err(CoreError::Invalid(format!(
                "this bill was already posted as {n}; it was not posted again"
            )));
        }
    }
    let shift = shift::require_open(conn, env.counter_id, u.id)?;
    shift::ensure_not_before_open(&shift, now)?;
    let today = local_today(conn, now)?;
    let priced = price(conn, input, &today)?;
    let q = &priced.quote;
    for (i, (l, picks)) in input.lines.iter().zip(&priced.picks).enumerate() {
        if q.verify_required || !l.verify.is_empty() {
            check_verify(conn, i, l.medicine_id, picks, &l.verify)?;
        }
    }
    let pat = &input.patient;
    if priced.controlled_any
        && [&pat.name, &pat.id_phone, &pat.doctor, &pat.prescription_ref]
            .iter()
            .any(|v| v.trim().is_empty())
    {
        return Err(CoreError::Invalid(
            "Patient: controlled drug - enter patient name, phone/CNIC, doctor and prescription ref".into(),
        ));
    }
    let (mode, pays) = check_payments(&input.payments, q.grand_total_paisa)?;
    let customer = match input.customer_id {
        Some(id) => Some(crate::customers::get(conn, id)?),
        None => None,
    };
    if let Some(c) = &customer {
        if !c.is_active {
            return Err(CoreError::Invalid("Customer: this customer is inactive".into()));
        }
    }
    let credit = pays.iter().find(|(c, _)| c == "CREDIT").map(|(_, a)| *a).unwrap_or(0);
    if credit > 0 {
        let c = customer
            .as_ref()
            .ok_or_else(|| CoreError::Invalid("Customer: a CREDIT payment needs a registered Customer Credit customer".into()))?;
        let after = money::add(c.current_balance_paisa, credit, "balance")?;
        if after > c.credit_limit_paisa {
            return Err(CoreError::Invalid(format!(
                "Payment: credit limit exceeded (limit {}, owed after this bill {})",
                money::format_paisa(c.credit_limit_paisa),
                money::format_paisa(after)
            )));
        }
    }

    let invoice_number = next_doc_number(conn, env.counter_id, &env.counter_code, "INV")?;
    let invoice_id = next_id(conn, "sales_invoices", env.counter_id)?;
    let qr = receipt::qr_payload(&env.chain_key, &invoice_number, now, q.grand_total_paisa)?;
    let first_item = next_id(conn, "sales_items", env.counter_id)?;
    let item_ids: Vec<i64> = (0..priced.rows.len() as i64).map(|k| first_item + k).collect();
    let first_pay = next_id(conn, "invoice_payments", env.counter_id)?;
    let pay_ids: Vec<i64> = (0..pays.len() as i64).map(|k| first_pay + k).collect();
    let mut digest: Vec<Vec<FieldVal>> = Vec::new();
    for (r, id) in priced.rows.iter().zip(&item_ids) {
        // sales_items in table column order, without returned_ea (Blueprint 1.4).
        digest.push(vec![
            FieldVal::Int(*id),
            FieldVal::Int(invoice_id),
            FieldVal::Int(r.medicine_id),
            FieldVal::Int(r.pick.batch_id),
            FieldVal::Int(i64::from(r.pick.is_foc)),
            FieldVal::Int(r.pick.qty),
            FieldVal::text(&r.dose_pattern),
            FieldVal::text(&r.duration_code),
            FieldVal::Int(r.days_supply),
            FieldVal::Int(r.pick.cost),
            FieldVal::Int(r.pick.mrp),
            FieldVal::opt_int(r.discount_rule_id),
            FieldVal::Int(r.discount_bp),
            FieldVal::Int(r.discount_paisa),
            FieldVal::Int(r.tax_bp),
            FieldVal::Int(r.tax_paisa),
            FieldVal::Int(r.tax_included_paisa),
            FieldVal::Int(r.line_total_paisa),
        ]);
    }
    for ((ch, amt), id) in pays.iter().zip(&pay_ids) {
        digest.push(vec![
            FieldVal::Int(*id),
            FieldVal::Int(invoice_id),
            FieldVal::text(ch),
            FieldVal::Int(*amt),
        ]);
    }
    let items_digest = items_digest_from_lines(&digest);
    let link = next_link(conn, &env.chain_key, "sales_invoices", env.counter_id, &env.counter_code)?;
    let customer_id = customer.as_ref().map(|c| c.id);
    let fields = [
        FieldVal::text(&invoice_number),
        FieldVal::Int(shift.id),
        FieldVal::Int(u.id),
        FieldVal::opt_int(customer_id),
        FieldVal::text(&mode),
        FieldVal::Int(q.subtotal_paisa),
        FieldVal::Int(q.discount_total_paisa),
        FieldVal::Int(q.tax_total_paisa),
        FieldVal::Int(q.rounding_diff_paisa),
        FieldVal::Int(q.grand_total_paisa),
        FieldVal::text(&qr),
        FieldVal::text(&items_digest),
        FieldVal::text(now),
    ];
    let hash = row_hash(
        &env.chain_key,
        &link.prev_hash,
        "sales_invoices",
        env.counter_id,
        link.chain_seq,
        &fields,
    )?;
    conn.execute(
        "INSERT INTO sales_invoices(id, invoice_number, counter_id, shift_id, cashier_id, customer_id, payment_mode, subtotal_paisa,
            discount_total_paisa, tax_total_paisa, rounding_diff_paisa, grand_total_paisa, offline_qr_payload, items_digest, chain_seq,
            prev_hash, row_hash, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
        params![
            invoice_id,
            invoice_number,
            env.counter_id,
            shift.id,
            u.id,
            customer_id,
            mode,
            q.subtotal_paisa,
            q.discount_total_paisa,
            q.tax_total_paisa,
            q.rounding_diff_paisa,
            q.grand_total_paisa,
            qr,
            items_digest,
            link.chain_seq,
            link.prev_hash,
            hash,
            now
        ],
    )?;
    if !request_id.is_empty() {
        // EA-07: same transaction as the invoice, so a refused or failed post never uses up the id.
        conn.execute(
            "INSERT INTO sale_post_requests(request_id, invoice_id, created_at) VALUES (?1, ?2, ?3)",
            params![request_id, invoice_id, now],
        )?;
    }
    crate::tv::fbr_on_sale(conn, invoice_id, &invoice_number, now)?;
    let patient = PatientRef {
        name: pat.name.trim(),
        id_phone: pat.id_phone.trim(),
        doctor: pat.doctor.trim(),
        prescription_ref: pat.prescription_ref.trim(),
    };
    for (r, id) in priced.rows.iter().zip(&item_ids) {
        conn.execute(
            "INSERT INTO sales_items(id, invoice_id, medicine_id, batch_id, is_foc, sold_ea, dose_pattern, duration_code, days_supply,
                cost_per_ea_paisa, mrp_per_ea_paisa, discount_rule_id, discount_bp, discount_paisa, tax_bp, tax_paisa, tax_included_paisa,
                line_total_paisa)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
            params![
                id,
                invoice_id,
                r.medicine_id,
                r.pick.batch_id,
                i64::from(r.pick.is_foc),
                r.pick.qty,
                r.dose_pattern,
                r.duration_code,
                r.days_supply,
                r.pick.cost,
                r.pick.mrp,
                r.discount_rule_id,
                r.discount_bp,
                r.discount_paisa,
                r.tax_bp,
                r.tax_paisa,
                r.tax_included_paisa,
                r.line_total_paisa
            ],
        )?;
        append_movement(
            conn,
            env,
            &MovementInput {
                batch_id: r.pick.batch_id,
                medicine_id: r.medicine_id,
                movement_type: "SALE_OUT",
                qty_ea: -r.pick.qty,
                ref_type: "INV",
                ref_number: &invoice_number,
                user_id: u.id,
            },
            now,
        )?;
        if q.lines[r.line_no].controlled {
            append_narcotics_sale(
                conn,
                env,
                &NarcoticsEntry {
                    entry_type: "SALE",
                    medicine_id: r.medicine_id,
                    batch_id: r.pick.batch_id,
                    qty_in_ea: 0,
                    qty_out_ea: r.pick.qty,
                    ref_number: &invoice_number,
                    user_id: u.id,
                },
                &patient,
                now,
            )?;
        }
    }
    for ((ch, amt), id) in pays.iter().zip(&pay_ids) {
        conn.execute(
            "INSERT INTO invoice_payments(id, invoice_id, channel, amount_paisa) VALUES (?1, ?2, ?3, ?4)",
            params![id, invoice_id, ch, amt],
        )?;
    }
    if credit > 0 {
        if let Some(c) = &customer {
            ledger::append(
                conn,
                env,
                &PartyEntry {
                    party_type: "CUSTOMER",
                    party_id: c.id,
                    ref_type: "INVOICE",
                    ref_number: &invoice_number,
                    debit_paisa: credit,
                    credit_paisa: 0,
                },
                now,
            )?;
        }
    }
    // Refill radar: one row per input line with a course of 15+ days.
    let phone = match normalize_phone(&input.refill_phone)? {
        p if !p.is_empty() => p,
        _ => customer.as_ref().map(|c| c.phone.clone()).unwrap_or_default(),
    };
    let patient_name = [pat.name.trim(), customer.as_ref().map_or("", |c| c.name.as_str())]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or("Walk-in Patient")
        .to_string();
    let mut refills = 0;
    let mut refill_skipped = false;
    for ql in &q.lines {
        if ql.days_supply < 15 {
            continue;
        }
        if phone.is_empty() {
            refill_skipped = true;
            continue;
        }
        let next = (parse_date(&today)? + Duration::days(ql.days_supply))
            .format("%Y-%m-%d")
            .to_string();
        let id = next_id(conn, "patient_refill_schedules", env.counter_id)?;
        conn.execute(
            "INSERT INTO patient_refill_schedules(id, invoice_id, patient_name, patient_phone, medicine_id, days_supply, next_refill_date)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, invoice_id, patient_name, phone, ql.medicine_id, ql.days_supply, next],
        )?;
        refills += 1;
    }
    if let Some(items) = &spec_for("sales_invoices")?.items {
        if items_digest_for(conn, items, invoice_id)? != items_digest {
            return Err(CoreError::Invalid("invoice line digest mismatch; sale rolled back".into()));
        }
    }
    if !q.salt_advisories.is_empty() {
        audit::log(
            conn,
            env,
            "SALT_ADVISORY_SHOWN",
            Some(u.id),
            &invoice_number,
            &format!("{} pair(s)", q.salt_advisories.len()),
            now,
        )?;
    }
    // CP-30: the open-bill draft goes in the same transaction, so a posted bill can never be resumed.
    crate::drafts::clear_in_tx(conn, env.counter_id, u.id)?;
    Ok(SaleResult {
        invoice_id,
        invoice_number,
        grand_total_paisa: q.grand_total_paisa,
        rounding_diff_paisa: q.rounding_diff_paisa,
        qr_payload: qr,
        created_at: now.to_string(),
        refills_registered: refills,
        refill_skipped,
    })
}

// ---------------------------------------------------------------- scan / held bills / F8

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScanHit {
    pub medicine_id: i64,
    pub qty_ea: i64,
}

/// Barcode auto-trigger: in-memory index lookup (box/strip barcodes carry their EA multiplier); `KIT-xxxx`
/// expands into its lines. Returns nothing when the code is unknown.
pub fn scan(ctx: &CoreContext, u: &AuthUser, code: &str) -> Result<Vec<ScanHit>> {
    require_pos(u)?;
    let c = code.trim();
    if c.to_ascii_uppercase().starts_with("KIT-") {
        return Ok(kits::expand_kit(&ctx.conn, &c.to_ascii_uppercase())?
            .into_iter()
            .map(|k| ScanHit {
                medicine_id: k.medicine_id,
                qty_ea: k.qty_ea,
            })
            .collect());
    }
    Ok(ctx
        .index
        .lookup_barcode(c)
        .map(|(medicine_id, mult)| vec![ScanHit { medicine_id, qty_ea: mult }])
        .unwrap_or_default())
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HeldBill {
    pub id: i64,
    pub hold_code: String,
    pub customer_id: Option<i64>,
    pub cart_json: String,
    pub created_at: String,
}

/// F2: parks the current bill (stays on this counter) and returns its hold code.
pub fn hold(ctx: &CoreContext, u: &AuthUser, customer_id: Option<i64>, cart_json: &str, now: &str) -> Result<HeldBill> {
    require_pos(u)?;
    if cart_json.len() > 200_000 || serde_json::from_str::<serde_json::Value>(cart_json).is_err() {
        return Err(CoreError::Invalid("held bill data is not valid".into()));
    }
    let conn = &ctx.conn;
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            let id = next_id(conn, "held_bills", ctx.env.counter_id)?;
            let code = next_doc_number(conn, ctx.env.counter_id, &ctx.env.counter_code, "HOLD")?;
            conn.execute(
            "INSERT INTO held_bills(id, hold_code, counter_id, cashier_id, customer_id, cart_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, code, ctx.env.counter_id, u.id, customer_id, cart_json, now],
        )?;
            crate::drafts::clear_in_tx(conn, ctx.env.counter_id, u.id)?;
            Ok(HeldBill {
                id,
                hold_code: code,
                customer_id,
                cart_json: cart_json.to_string(),
                created_at: now.to_string(),
            })
        },
    )
}

pub fn list_held(ctx: &CoreContext, u: &AuthUser) -> Result<Vec<HeldBill>> {
    require_pos(u)?;
    let mut st = ctx
        .conn
        .prepare("SELECT id, hold_code, customer_id, cart_json, created_at FROM held_bills WHERE counter_id = ?1 ORDER BY id")?;
    let rows = st.query_map(params![ctx.env.counter_id], |r| {
        Ok(HeldBill {
            id: r.get(0)?,
            hold_code: r.get(1)?,
            customer_id: r.get(2)?,
            cart_json: r.get(3)?,
            created_at: r.get(4)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

/// F3: takes a held bill back (removed from `held_bills`, audit-logged).
pub fn recall_held(ctx: &CoreContext, u: &AuthUser, id: i64, now: &str) -> Result<HeldBill> {
    require_pos(u)?;
    let conn = &ctx.conn;
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            let h = list_held(ctx, u)?
                .into_iter()
                .find(|h| h.id == id)
                .ok_or_else(|| CoreError::Invalid("held bill not found on this counter".into()))?;
            conn.execute("DELETE FROM held_bills WHERE id = ?1", params![id])?;
            audit::log(conn, &ctx.env, "HELD_BILL_RECALLED", Some(u.id), &h.hold_code, "recalled", now)?;
            Ok(h)
        },
    )
}

/// F8: a removed line is written to the audit log (Black-Box Watchdog).
pub fn log_line_cancel(ctx: &CoreContext, u: &AuthUser, medicine_id: i64, qty_ea: i64, now: &str) -> Result<()> {
    require_pos(u)?;
    let conn = &ctx.conn;
    crate::db::atomic(
        conn,
        |_| false,
        || {
            let label = load_med(conn, medicine_id)?
                .map(|(m, _)| m.brand)
                .unwrap_or_else(|| format!("#{medicine_id}"));
            audit::log(
                conn,
                &ctx.env,
                "LINE_CANCELLED_F8",
                Some(u.id),
                "",
                &format!("{label} x {qty_ea} EA"),
                now,
            )?;
            Ok(())
        },
    )
}

/// Dose calculator for a medicine (form and ml per bottle come from the Drug Master).
pub fn dose_for(ctx: &CoreContext, u: &AuthUser, medicine_id: i64, pattern: &str, duration: &str) -> Result<dose::DoseResult> {
    require_pos(u)?;
    let (m, _) = load_med(&ctx.conn, medicine_id)?.ok_or_else(|| CoreError::Invalid("medicine not found".into()))?;
    dose::calculate(pattern, duration, &m.form, m.ml_per_bottle)
}

/// Receipt for printing. `reprint = true` records a `receipt_reprints` row and an audit row, and marks the slip.
/// F3 (P7): a reprint by a user without `tx_view_sales` (not the Owner) is limited to invoices they billed in their
/// own still-open shift, the same bills TS04 lists for them.
pub fn receipt_for(ctx: &CoreContext, u: &AuthUser, invoice_number: &str, reprint: bool, now: &str) -> Result<receipt::Receipt> {
    require_pos(u)?;
    let conn = &ctx.conn;
    let (id, cashier_id, shift_open): (i64, i64, bool) = conn
        .query_row(
            "SELECT i.id, i.cashier_id, sh.status = 'OPEN' FROM sales_invoices i JOIN shifts sh ON sh.id = i.shift_id
             WHERE i.invoice_number = ?1",
            params![invoice_number.trim().to_ascii_uppercase()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .ok_or_else(|| CoreError::Invalid("invoice not found".into()))?;
    if reprint && !(u.is_owner() || u.permissions.tx_view_sales) && !(cashier_id == u.id && shift_open) {
        return Err(CoreError::Forbidden(
            "you can reprint only the bills of your own open shift; ask the Owner".into(),
        ));
    }
    if reprint {
        crate::db::atomic(
            conn,
            |_| false,
            || {
                let rid = next_id(conn, "receipt_reprints", ctx.env.counter_id)?;
                conn.execute(
                    "INSERT INTO receipt_reprints(id, invoice_id, counter_id, printed_by, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![rid, id, ctx.env.counter_id, u.id, now],
                )?;
                audit::log(conn, &ctx.env, "RECEIPT_REPRINT", Some(u.id), invoice_number, "reprint", now)?;
                Ok(())
            },
        )?;
    }
    receipt::build(conn, id, reprint)
}
