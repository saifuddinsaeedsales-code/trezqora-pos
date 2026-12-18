//! Shifts (Blueprint 4 TS01/TF01). A sale, customer return or shift voucher must belong to the cashier's open
//! shift on this counter (schema guards). TF01-A01 Blind Closing: the cashier declares cash denominations and the
//! other channels without seeing expected totals; Rust computes the expected values, locks the shift as a chained
//! row, anchors the chain heads, and only the Owner sees per-channel Short / Excess / Balanced.
use crate::anchor::record_chain_anchors;
use crate::app::CoreContext;
use crate::audit;
use crate::auth::AuthUser;
use crate::chain::{next_link, row_hash, FieldVal};
use crate::ids::next_id;
use crate::money;
use crate::perms;
use crate::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Shift {
    pub id: i64,
    pub cashier_id: i64,
    pub opened_at: String,
    pub opening_float_paisa: i64,
}

/// The user's open shift on this counter, if any.
pub fn current(conn: &Connection, counter_id: i64, user_id: i64) -> Result<Option<Shift>> {
    Ok(conn
        .query_row(
            "SELECT id, cashier_id, opened_at, opening_float_paisa FROM shifts
             WHERE counter_id = ?1 AND cashier_id = ?2 AND status = 'OPEN' ORDER BY id DESC LIMIT 1",
            params![counter_id, user_id],
            |r| {
                Ok(Shift {
                    id: r.get(0)?,
                    cashier_id: r.get(1)?,
                    opened_at: r.get(2)?,
                    opening_float_paisa: r.get(3)?,
                })
            },
        )
        .optional()?)
}

pub fn require_open(conn: &Connection, counter_id: i64, user_id: i64) -> Result<Shift> {
    current(conn, counter_id, user_id)?.ok_or_else(|| CoreError::Invalid("open your shift first (opening float)".into()))
}

/// M2: nothing may be dated before the caller's own open shift. Guards against a PC clock set back into a period
/// the shift (and its drawer count) did not cover; applies to every role. Wording is shown to the cashier as is.
pub fn ensure_not_before_open(shift: &Shift, now: &str) -> Result<()> {
    if crate::util::diff_secs(&shift.opened_at, now)? > 0 {
        return Err(CoreError::Invalid(format!(
            "the PC clock shows {now} UTC, which is before your shift opened ({opened} UTC); correct the PC clock",
            opened = shift.opened_at
        )));
    }
    Ok(())
}

/// Opens a shift with the cash float in the drawer. One open shift per counter (EA-08: one drawer, one shift).
pub fn open(ctx: &CoreContext, u: &AuthUser, opening_float_paisa: i64, now: &str) -> Result<Shift> {
    if !(u.is_owner() || u.permissions.pos_sale || u.permissions.pos_return) {
        return Err(CoreError::Forbidden("needs the pos_sale permission".into()));
    }
    ctx.ensure_module(crate::entitlement::Module::Pos)?;
    ctx.ensure_posting_allowed()?;
    if !(0..=money::MAX_PAISA).contains(&opening_float_paisa) {
        return Err(CoreError::Invalid("opening float must be 0 or more".into()));
    }
    let conn = &ctx.conn;
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            if current(conn, ctx.env.counter_id, u.id)?.is_some() {
                return Err(CoreError::Invalid("your shift is already open".into()));
            }
            if let Some((id, name)) = open_on_counter(conn, ctx.env.counter_id)? {
                return Err(CoreError::Invalid(format!(
                    "{name}'s shift SHIFT-{id} is still open on this counter (one drawer, one shift); {name} closes it first \
                     (blind closing), or the Owner closes it for them in TF01 Shift reports"
                )));
            }
            let id = next_id(conn, "shifts", ctx.env.counter_id)?;
            conn.execute(
            "INSERT INTO shifts(id, counter_id, cashier_id, opened_at, status, opening_float_paisa) VALUES (?1, ?2, ?3, ?4, 'OPEN', ?5)",
            params![id, ctx.env.counter_id, u.id, now, opening_float_paisa],
        )?;
            audit::log(
                conn,
                &ctx.env,
                "SHIFT_OPENED",
                Some(u.id),
                &format!("SHIFT-{id}"),
                &format!("float {opening_float_paisa}"),
                now,
            )?;
            require_open(conn, ctx.env.counter_id, u.id)
        },
    )
}

/// EA-08: the oldest OPEN shift on this counter (any cashier), with the cashier's name.
fn open_on_counter(conn: &Connection, counter_id: i64) -> Result<Option<(i64, String)>> {
    Ok(conn
        .query_row(
            "SELECT s.id, u.full_name FROM shifts s JOIN users u ON u.id = s.cashier_id
             WHERE s.counter_id = ?1 AND s.status = 'OPEN' ORDER BY s.id LIMIT 1",
            params![counter_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

// ------------------------------------------------------------------ TF01-A01 blind closing

/// Pakistani notes and coins (rupees) accepted in the cash count.
pub const DENOMINATIONS: [i64; 10] = [5000, 1000, 500, 100, 50, 20, 10, 5, 2, 1];
const MAX_PIECES: i64 = 1_000_000;

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CloseInput {
    /// Rupee denomination (as text, e.g. "500") -> number of notes/coins.
    #[serde(default)]
    pub denominations: BTreeMap<String, i64>,
    #[serde(default)]
    pub declared_credit_paisa: i64,
    #[serde(default)]
    pub declared_expenses_paisa: i64,
    #[serde(default)]
    pub declared_card_paisa: i64,
    #[serde(default)]
    pub declared_bank_online_paisa: i64,
}

/// What the cashier sees after closing: their own declarations and the chain head, never expected totals.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CloseResult {
    pub shift_id: i64,
    pub closed_at: String,
    pub declared_cash_paisa: i64,
    pub declared_credit_paisa: i64,
    pub declared_expenses_paisa: i64,
    pub declared_card_paisa: i64,
    pub declared_bank_online_paisa: i64,
    /// Row hash of the locked shift (printed on the closing slip as the off-system anchor).
    pub head_hash: String,
    pub anchors_recorded: usize,
}

/// Expected totals per channel for one shift, computed from posted (immutable) records only.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Expected {
    pub cash_paisa: i64,
    pub credit_paisa: i64,
    pub expenses_paisa: i64,
    pub card_paisa: i64,
    pub bank_online_paisa: i64,
}

fn sum_map(conn: &Connection, sql: &str, shift_id: i64) -> Result<BTreeMap<String, i64>> {
    let mut st = conn.prepare(sql)?;
    let rows = st.query_map(params![shift_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (k, v) = row?;
        out.insert(k, v);
    }
    Ok(out)
}

/// Expected cash = opening float + cash legs (cash invoices and the cash part of splits) + CRV cash, minus cash
/// refunds, cash expenses and cash SPV. Bank/online nets the same way; credit = credit legs minus CREDIT_ADJUST
/// refunds; card = card legs; expenses = every EXPENSE voucher of the shift. Cheques are outside the drawer channels.
pub fn expected_for(conn: &Connection, shift_id: i64) -> Result<Expected> {
    let float: i64 = conn
        .query_row("SELECT opening_float_paisa FROM shifts WHERE id = ?1", params![shift_id], |r| {
            r.get(0)
        })
        .optional()?
        .ok_or_else(|| CoreError::Invalid("shift not found".into()))?;
    let legs = sum_map(
        conn,
        "SELECT p.channel, SUM(p.amount_paisa) FROM invoice_payments p JOIN sales_invoices i ON i.id = p.invoice_id
         WHERE i.shift_id = ?1 GROUP BY p.channel",
        shift_id,
    )?;
    let refunds = sum_map(
        conn,
        "SELECT refund_mode, SUM(refund_amount_paisa) FROM customer_returns WHERE shift_id = ?1 GROUP BY refund_mode",
        shift_id,
    )?;
    let vouchers = sum_map(
        conn,
        "SELECT voucher_type || ':' || payment_channel, SUM(amount_paisa) FROM ledger_vouchers WHERE shift_id = ?1
         GROUP BY voucher_type, payment_channel",
        shift_id,
    )?;
    let g = |m: &BTreeMap<String, i64>, k: &str| m.get(k).copied().unwrap_or(0);
    let sum = |parts: &[i64]| -> Result<i64> {
        parts
            .iter()
            .try_fold(0i64, |a, b| a.checked_add(*b))
            .ok_or_else(|| CoreError::Invalid("shift totals are too large".into()))
    };
    let net = |ch: &str| -> [i64; 4] {
        [
            g(&vouchers, &format!("CRV_CUSTOMER_RECEIPT:{ch}")),
            -g(&refunds, ch),
            -g(&vouchers, &format!("EXPENSE:{ch}")),
            -g(&vouchers, &format!("SPV_SUPPLIER_PAYMENT:{ch}")),
        ]
    };
    let c = net("CASH");
    let b = net("BANK_ONLINE");
    Ok(Expected {
        cash_paisa: sum(&[float, g(&legs, "CASH"), c[0], c[1], c[2], c[3]])?,
        credit_paisa: sum(&[g(&legs, "CREDIT"), -g(&refunds, "CREDIT_ADJUST")])?,
        expenses_paisa: sum(&[
            g(&vouchers, "EXPENSE:CASH"),
            g(&vouchers, "EXPENSE:BANK_ONLINE"),
            g(&vouchers, "EXPENSE:CHEQUE"),
        ])?,
        card_paisa: g(&legs, "CARD"),
        bank_online_paisa: sum(&[g(&legs, "BANK_ONLINE"), b[0], b[1], b[2], b[3]])?,
    })
}

/// Validated cash count: rupee denomination -> pieces. Only known notes/coins, each once; counts 0..=1,000,000.
fn parse_denominations(d: &BTreeMap<String, i64>) -> Result<BTreeMap<i64, i64>> {
    let mut out = BTreeMap::new();
    for (k, n) in d {
        let rupees: i64 = k
            .trim()
            .parse()
            .map_err(|_| CoreError::Invalid(format!("unknown note or coin: {k}")))?;
        if !DENOMINATIONS.contains(&rupees) {
            return Err(CoreError::Invalid(format!("unknown note or coin: {k}")));
        }
        if !(0..=MAX_PIECES).contains(n) {
            return Err(CoreError::Invalid(format!("count for Rs {rupees} must be 0 or more")));
        }
        if out.insert(rupees, *n).is_some() {
            return Err(CoreError::Invalid(format!("Rs {rupees} is entered twice")));
        }
    }
    Ok(out)
}

/// Total of a cash count in paisa.
pub fn denominations_total(d: &BTreeMap<String, i64>) -> Result<i64> {
    let mut total = 0i64;
    for (rupees, n) in parse_denominations(d)? {
        let part = money::mul(money::mul(rupees, 100, "cash count")?, n, "cash count")?;
        total = money::add(total, part, "cash count")?;
    }
    Ok(total)
}

/// Canonical JSON for the hashed `cash_denominations_json` (zero counts dropped, highest note first).
fn denominations_json(d: &BTreeMap<String, i64>) -> Result<String> {
    let body: Vec<String> = parse_denominations(d)?
        .into_iter()
        .rev()
        .filter(|(_, n)| *n > 0)
        .map(|(r, n)| format!("\"{r}\":{n}"))
        .collect();
    Ok(format!("{{{}}}", body.join(",")))
}

/// `Ctrl+S` on the blind closing: locks the caller's own open shift as a chained row, records chain anchors
/// (`SHIFT_CLOSE`) and audit-logs it. The result carries no expected totals (blind).
pub fn close(ctx: &CoreContext, u: &AuthUser, input: &CloseInput, now: &str) -> Result<CloseResult> {
    ctx.ensure_posting_allowed()?;
    check_declarations(input)?;
    lock_shift(ctx, u, input, None, now, |conn| require_open(conn, ctx.env.counter_id, u.id))
}

/// The cashier's declarations are in range (the cash count is validated by `denominations_total`).
fn check_declarations(input: &CloseInput) -> Result<()> {
    denominations_total(&input.denominations)?;
    let others = [
        ("credit", input.declared_credit_paisa),
        ("expenses", input.declared_expenses_paisa),
        ("card", input.declared_card_paisa),
        ("bank/online", input.declared_bank_online_paisa),
    ];
    for (name, v) in others {
        if !(0..=money::MAX_PAISA).contains(&v) {
            return Err(CoreError::Invalid(format!("declared {name} must be 0 or more")));
        }
    }
    Ok(())
}

/// Locks one open shift as a chained row with the given declarations (blind: the result has no expected totals),
/// anchors the chains and audit-logs it. `on_behalf` = (cashier name, reason) when the Owner closes for a cashier.
fn lock_shift(
    ctx: &CoreContext,
    u: &AuthUser,
    input: &CloseInput,
    on_behalf: Option<(&str, &str)>,
    now: &str,
    pick: impl Fn(&Connection) -> Result<Shift>,
) -> Result<CloseResult> {
    let declared_cash = denominations_total(&input.denominations)?;
    let json = denominations_json(&input.denominations)?;
    let conn = &ctx.conn;
    let env = &ctx.env;
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            let s = pick(conn)?;
            let exp = expected_for(conn, s.id)?;
            let table = "shifts";
            let link = next_link(conn, &env.chain_key, table, env.counter_id, &env.counter_code)?;
            let fields = [
                FieldVal::Int(s.id),
                FieldVal::Int(s.cashier_id),
                FieldVal::text(&s.opened_at),
                FieldVal::text(now),
                FieldVal::Int(s.opening_float_paisa),
                FieldVal::text(&json),
                FieldVal::Int(declared_cash),
                FieldVal::Int(input.declared_credit_paisa),
                FieldVal::Int(input.declared_expenses_paisa),
                FieldVal::Int(input.declared_card_paisa),
                FieldVal::Int(input.declared_bank_online_paisa),
                FieldVal::Int(exp.cash_paisa),
                FieldVal::Int(exp.credit_paisa),
                FieldVal::Int(exp.card_paisa),
                FieldVal::Int(exp.bank_online_paisa),
            ];
            let hash = row_hash(&env.chain_key, &link.prev_hash, table, env.counter_id, link.chain_seq, &fields)?;
            let n = conn.execute(
                "UPDATE shifts SET status = 'CLOSED_LOCKED', closed_at = ?1, cash_denominations_json = ?2, declared_cash_paisa = ?3,
                    declared_credit_paisa = ?4, declared_expenses_paisa = ?5, declared_card_paisa = ?6, declared_bank_online_paisa = ?7,
                    expected_cash_paisa = ?8, expected_credit_paisa = ?9, expected_card_paisa = ?10, expected_bank_online_paisa = ?11,
                    chain_seq = ?12, prev_hash = ?13, row_hash = ?14
                 WHERE id = ?15 AND status = 'OPEN'",
                params![
                    now,
                    json,
                    declared_cash,
                    input.declared_credit_paisa,
                    input.declared_expenses_paisa,
                    input.declared_card_paisa,
                    input.declared_bank_online_paisa,
                    exp.cash_paisa,
                    exp.credit_paisa,
                    exp.card_paisa,
                    exp.bank_online_paisa,
                    link.chain_seq,
                    link.prev_hash,
                    hash,
                    s.id
                ],
            )?;
            if n != 1 {
                return Err(CoreError::Invalid("this shift is already closed".into()));
            }
            audit::log(
                conn,
                env,
                "SHIFT_CLOSED",
                Some(u.id),
                &format!("SHIFT-{}", s.id),
                &format!("declared cash {declared_cash}"),
                now,
            )?;
            if let Some((cashier, reason)) = on_behalf {
                audit::log(
                    conn,
                    env,
                    "SHIFT_FORCE_CLOSED",
                    Some(u.id),
                    &format!("SHIFT-{}", s.id),
                    &format!("closed by the Owner for {cashier} (user {}); reason: {reason}", s.cashier_id),
                    now,
                )?;
            }
            let anchors = record_chain_anchors(conn, env, "SHIFT_CLOSE", now)?;
            Ok(CloseResult {
                shift_id: s.id,
                closed_at: now.to_string(),
                declared_cash_paisa: declared_cash,
                declared_credit_paisa: input.declared_credit_paisa,
                declared_expenses_paisa: input.declared_expenses_paisa,
                declared_card_paisa: input.declared_card_paisa,
                declared_bank_online_paisa: input.declared_bank_online_paisa,
                head_hash: hash,
                anchors_recorded: anchors,
            })
        },
    )
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChannelVariance {
    pub channel: String,
    pub declared_paisa: i64,
    pub expected_paisa: i64,
    /// declared - expected (negative = short).
    pub variance_paisa: i64,
    /// `SHORT`, `EXCESS` or `BALANCED`.
    pub status: String,
}

pub fn variance(channel: &str, declared: i64, expected: i64) -> Result<ChannelVariance> {
    let v = declared
        .checked_sub(expected)
        .ok_or_else(|| CoreError::Invalid("variance is too large".into()))?;
    Ok(ChannelVariance {
        channel: channel.to_string(),
        declared_paisa: declared,
        expected_paisa: expected,
        variance_paisa: v,
        status: match v.signum() {
            -1 => "SHORT",
            1 => "EXCESS",
            _ => "BALANCED",
        }
        .to_string(),
    })
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShiftReport {
    pub shift_id: i64,
    pub cashier_id: i64,
    pub cashier_name: String,
    pub opened_at: String,
    pub closed_at: String,
    pub opening_float_paisa: i64,
    pub cash_denominations_json: String,
    pub channels: Vec<ChannelVariance>,
    pub row_hash: String,
}

/// Owner-only: per-channel Short / Excess / Balanced for a closed (locked) shift. Expected values come from the
/// chained row; expected expenses are recomputed from the shift's immutable EXPENSE vouchers.
pub fn report(ctx: &CoreContext, u: &AuthUser, shift_id: i64) -> Result<ShiftReport> {
    perms::owner(u, "the closing variance")?;
    let conn = &ctx.conn;
    type Row = (i64, String, String, Option<String>, i64, String, [i64; 9], Option<String>, String);
    let r: Row = conn
        .query_row(
            "SELECT s.cashier_id, u.full_name, s.opened_at, s.closed_at, s.opening_float_paisa, s.cash_denominations_json,
                    s.declared_cash_paisa, s.declared_credit_paisa, s.declared_expenses_paisa, s.declared_card_paisa,
                    s.declared_bank_online_paisa, s.expected_cash_paisa, s.expected_credit_paisa, s.expected_card_paisa,
                    s.expected_bank_online_paisa, s.row_hash, s.status
             FROM shifts s JOIN users u ON u.id = s.cashier_id WHERE s.id = ?1",
            params![shift_id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    [
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                        r.get(9)?,
                        r.get(10)?,
                        r.get(11)?,
                        r.get(12)?,
                        r.get(13)?,
                        r.get(14)?,
                    ],
                    r.get(15)?,
                    r.get(16)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| CoreError::Invalid("shift not found".into()))?;
    let (cashier_id, cashier_name, opened_at, closed_at, float, json, v, hash, status) = r;
    if status != "CLOSED_LOCKED" {
        return Err(CoreError::Invalid("this shift is still open".into()));
    }
    let [d_cash, d_credit, d_exp, d_card, d_bank, e_cash, e_credit, e_card, e_bank] = v;
    let e_exp = expected_for(conn, shift_id)?.expenses_paisa;
    Ok(ShiftReport {
        shift_id,
        cashier_id,
        cashier_name,
        opened_at,
        closed_at: closed_at.unwrap_or_default(),
        opening_float_paisa: float,
        cash_denominations_json: json,
        channels: vec![
            variance("CASH", d_cash, e_cash)?,
            variance("CREDIT", d_credit, e_credit)?,
            variance("EXPENSES", d_exp, e_exp)?,
            variance("CARD", d_card, e_card)?,
            variance("BANK_ONLINE", d_bank, e_bank)?,
        ],
        row_hash: hash.unwrap_or_default(),
    })
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShiftSummary {
    pub id: i64,
    pub counter_id: i64,
    pub cashier_name: String,
    pub opened_at: String,
    pub closed_at: Option<String>,
    pub status: String,
}

/// Owner-only list of recent shifts (open and closed), newest first.
pub fn list(ctx: &CoreContext, u: &AuthUser, limit: i64) -> Result<Vec<ShiftSummary>> {
    perms::owner(u, "the shift list")?;
    let mut st = ctx.conn.prepare(
        "SELECT s.id, s.counter_id, u.full_name, s.opened_at, s.closed_at, s.status FROM shifts s JOIN users u ON u.id = s.cashier_id
         ORDER BY s.opened_at DESC, s.id DESC LIMIT ?1",
    )?;
    let rows = st.query_map(params![limit.clamp(1, 500)], |r| {
        Ok(ShiftSummary {
            id: r.get(0)?,
            counter_id: r.get(1)?,
            cashier_name: r.get(2)?,
            opened_at: r.get(3)?,
            closed_at: r.get(4)?,
            status: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

/// Closing slip (ESC/POS text): declarations and the shift-close head hash, never expected totals.
pub fn closing_slip(conn: &Connection, r: &CloseResult) -> Result<crate::receipt::Receipt> {
    use crate::money::format_paisa;
    use crate::receipt::{Line, Receipt};
    let width: i64 = conn
        .query_row("SELECT paper_width_mm FROM app_settings WHERE id = 1", [], |x| x.get(0))
        .optional()?
        .unwrap_or(80);
    let w: usize = if width == 58 { 32 } else { 48 };
    let row = |l: &str, v: i64| {
        let right = format_paisa(v);
        let pad = w.saturating_sub(l.len() + right.len()).max(1);
        Line {
            text: format!("{l}{}{right}", " ".repeat(pad)),
            bold: false,
            center: false,
        }
    };
    let head: String = r.head_hash.chars().take(16).collect();
    // Shop-local time (Settings timezone), never UTC; the stored closed_at stays UTC.
    let tz: String = conn
        .query_row("SELECT timezone FROM app_settings WHERE id = 1", [], |x| x.get(0))
        .optional()?
        .unwrap_or_else(|| "Asia/Karachi".to_string());
    let closed_local = crate::expiry::local_datetime(&r.closed_at, &tz)?;
    let mut lines = vec![
        Line {
            text: "SHIFT CLOSING (BLIND)".into(),
            bold: true,
            center: true,
        },
        Line {
            text: format!("SHIFT-{}  {}", r.shift_id, &closed_local[..16]),
            bold: false,
            center: true,
        },
    ];
    lines.push(row("Cash counted", r.declared_cash_paisa));
    lines.push(row("Credit sales", r.declared_credit_paisa));
    lines.push(row("Expenses", r.declared_expenses_paisa));
    lines.push(row("Card", r.declared_card_paisa));
    lines.push(row("Bank/Online", r.declared_bank_online_paisa));
    lines.push(Line {
        text: format!("Chain head: {head}"),
        bold: true,
        center: false,
    });
    Ok(Receipt {
        invoice_number: format!("SHIFT-{}", r.shift_id),
        width_chars: w,
        lines,
        qr: format!("TZQS|SHIFT-{}|{head}", r.shift_id),
    })
}

/// EA-09: the Owner closes a cashier's abandoned shift on this counter, with the Owner PIN and a reason. The Owner
/// counts the drawer and declares it like the cashier would (blind: the result has no expected totals; the variance
/// is in the shift report). The chained row keeps the cashier; the PIN approval (`OWNER_APPROVAL`
/// `SHIFT_FORCE_CLOSE`) is checked in its own step first, so a failed attempt survives a refused close, and the close
/// is logged as `SHIFT_CLOSED` plus `SHIFT_FORCE_CLOSED` (Owner, cashier, reason).
pub fn force_close(
    ctx: &CoreContext,
    u: &AuthUser,
    shift_id: i64,
    input: &CloseInput,
    reason: &str,
    owner_pin: &str,
    now: &str,
) -> Result<CloseResult> {
    perms::owner(u, "closing a shift for a cashier")?;
    ctx.ensure_posting_allowed()?;
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(CoreError::Invalid("enter the reason for closing this shift for the cashier".into()));
    }
    if reason.chars().count() > 200 {
        return Err(CoreError::Invalid("the reason is longer than 200 characters".into()));
    }
    check_declarations(input)?;
    let conn = &ctx.conn;
    let (cashier_id, cashier) = open_shift_on_counter(conn, ctx.env.counter_id, shift_id)?;
    if cashier_id == u.id {
        return Err(CoreError::Invalid("this is your own shift; close it in TF01 Blind closing".into()));
    }
    crate::auth::approve_with_owner_pin(
        conn,
        &ctx.env,
        u.id,
        owner_pin,
        "SHIFT_FORCE_CLOSE",
        &format!("SHIFT-{shift_id}"),
        now,
    )?;
    lock_shift(ctx, u, input, Some((&cashier, reason)), now, |conn| {
        open_shift_on_counter(conn, ctx.env.counter_id, shift_id)?;
        current_by_id(conn, shift_id)
    })
}

/// EA-09: the cashier (id, name) of an OPEN shift on this counter; refused for a closed shift or another counter's.
fn open_shift_on_counter(conn: &Connection, counter_id: i64, shift_id: i64) -> Result<(i64, String)> {
    let row: Option<(i64, String, i64, String)> = conn
        .query_row(
            "SELECT s.cashier_id, u.full_name, s.counter_id, s.status FROM shifts s JOIN users u ON u.id = s.cashier_id
             WHERE s.id = ?1",
            params![shift_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    match row {
        None => Err(CoreError::Invalid("shift not found".into())),
        Some((_, _, _, st)) if st != "OPEN" => Err(CoreError::Invalid("this shift is already closed".into())),
        Some((_, _, c, _)) if c != counter_id => Err(CoreError::Invalid("this shift is on another counter; close it on that PC".into())),
        Some((id, name, _, _)) => Ok((id, name)),
    }
}

fn current_by_id(conn: &Connection, shift_id: i64) -> Result<Shift> {
    Ok(conn.query_row(
        "SELECT id, cashier_id, opened_at, opening_float_paisa FROM shifts WHERE id = ?1",
        params![shift_id],
        |r| {
            Ok(Shift {
                id: r.get(0)?,
                cashier_id: r.get(1)?,
                opened_at: r.get(2)?,
                opening_float_paisa: r.get(3)?,
            })
        },
    )?)
}
