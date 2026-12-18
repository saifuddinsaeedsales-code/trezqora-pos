//! Read-only reports (Capsule Round, 8 Dec 2026): TS04 invoice list, TF04 sales / margin / tax report and the TX01
//! Dashboard figures (Blueprint 4 TX01 Owner view: net sales by channel, profit; TS01 reprint). Nothing here writes;
//! reprints go through `pos::receipt_for(.., reprint = true)`, which logs `receipt_reprints` + `RECEIPT_REPRINT`.
//! Days are shop-local calendar days (`app_settings.timezone`, a fixed offset); timestamps stay UTC in the DB.
//! Money is integer paisa. Cost and margin are returned to the Owner only (Blueprint TX01 cashier blind view).
use crate::app::CoreContext;
use crate::auth::AuthUser;
use crate::expiry;
use crate::util::{fmt_ts, parse_ts};
use crate::{CoreError, Result};
use chrono::{Datelike, Duration, NaiveDate};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Longest range one report may cover.
pub const MAX_DAYS: i64 = 366;
/// Most rows one invoice search returns.
pub const MAX_INVOICES: i64 = 500;

fn can_view_sales(u: &AuthUser) -> bool {
    u.is_owner() || u.permissions.tx_view_sales
}

fn need_sales_view(u: &AuthUser) -> Result<()> {
    if can_view_sales(u) {
        Ok(())
    } else {
        Err(CoreError::Forbidden("needs the view-sales permission (tx_view_sales)".into()))
    }
}

pub(crate) fn tz(conn: &Connection) -> Result<(String, i64)> {
    let tz: String = conn.query_row("SELECT timezone FROM app_settings WHERE id = 1", [], |r| r.get(0))?;
    let off = expiry::tz_offset_secs(&tz)?;
    Ok((tz, off))
}

fn day(s: &str) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").map_err(|_| CoreError::Invalid(format!("date must be YYYY-MM-DD: {s}")))
}

/// UTC `[start, end)` text bounds for the local days `from..=to`.
pub(crate) fn utc_window(from: NaiveDate, to: NaiveDate, offset_secs: i64) -> Result<(String, String)> {
    let start = from.and_hms_opt(0, 0, 0).ok_or_else(|| CoreError::Invalid("bad date".into()))? - Duration::seconds(offset_secs);
    let end = (to + Duration::days(1))
        .and_hms_opt(0, 0, 0)
        .ok_or_else(|| CoreError::Invalid("bad date".into()))?
        - Duration::seconds(offset_secs);
    Ok((fmt_ts(start), fmt_ts(end)))
}

pub(crate) fn local_day(created_at: &str, offset_secs: i64) -> Result<String> {
    Ok(fmt_ts(parse_ts(created_at)? + Duration::seconds(offset_secs))[..10].to_string())
}

/// Resolves a From/To pair the UI may leave blank, in the shop timezone (the single source of truth for "today").
/// Blank To = the shop's today. Blank From = the first day of To's month when `month_start`, else To itself.
/// Explicit values are kept as given (and must be `YYYY-MM-DD`).
pub fn resolve_days(conn: &Connection, from: &str, to: &str, now: &str, month_start: bool) -> Result<(String, String)> {
    let to_d = if to.trim().is_empty() {
        day(&expiry::local_today(conn, now)?)?
    } else {
        day(to)?
    };
    let from_d = if from.trim().is_empty() {
        if month_start {
            to_d.with_day(1).unwrap_or(to_d)
        } else {
            to_d
        }
    } else {
        day(from)?
    };
    Ok((from_d.to_string(), to_d.to_string()))
}

pub(crate) fn range(from: &str, to: &str) -> Result<(NaiveDate, NaiveDate)> {
    let (f, t) = (day(from)?, day(to)?);
    if f > t {
        return Err(CoreError::Invalid("the start date is after the end date".into()));
    }
    if (t - f).num_days() + 1 > MAX_DAYS {
        return Err(CoreError::Invalid(format!("choose at most {MAX_DAYS} days")));
    }
    Ok((f, t))
}

// ------------------------------------------------------------------ TS04 invoice list

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InvoiceFilter {
    /// Invoice number, customer name or phone (part of it). Empty = all.
    #[serde(default)]
    pub text: String,
    /// Local dates `YYYY-MM-DD`; empty = open-ended.
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub to: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InvoiceRow {
    pub invoice_number: String,
    pub created_at: String,
    pub local_date: String,
    pub cashier_name: String,
    pub customer_name: String,
    pub payment_mode: String,
    pub grand_total_paisa: i64,
    pub items_ea: i64,
    pub returned_ea: i64,
    pub reprints: i64,
}

/// TS04: newest first, at most `MAX_INVOICES`. Needs `pos_sale` (or Owner). A cashier without the view-sales right
/// sees only the bills of their own open shift (enough to reprint for a customer at the counter), never the day's list.
pub fn invoice_list(ctx: &CoreContext, u: &AuthUser, filter: &InvoiceFilter, now: &str) -> Result<Vec<InvoiceRow>> {
    if !(u.is_owner() || u.permissions.pos_sale) {
        return Err(CoreError::Forbidden("needs the pos_sale permission".into()));
    }
    let conn = &ctx.conn;
    let (_, off) = tz(conn)?;
    let today = day(&expiry::local_today(conn, now)?)?;
    // Nothing typed (no dates, no search): the shop's today. A search text still looks through every date, and a cashier
    // without the view-sales right keeps the whole open shift (a shift can span midnight).
    let nothing_typed = filter.from.trim().is_empty() && filter.to.trim().is_empty() && filter.text.trim().is_empty();
    let from = if filter.from.trim().is_empty() && nothing_typed && can_view_sales(u) {
        today
    } else if filter.from.trim().is_empty() {
        NaiveDate::from_ymd_opt(2000, 1, 1).unwrap_or(today)
    } else {
        day(&filter.from)?
    };
    let to = if filter.to.trim().is_empty() { today } else { day(&filter.to)? };
    if from > to {
        return Err(CoreError::Invalid("the start date is after the end date".into()));
    }
    let (start, end) = utc_window(from, to, off)?;
    let text = filter.text.trim().to_lowercase();
    let like = format!("%{}%", text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    let own_shift_only = !can_view_sales(u);
    let mut st = conn.prepare(
        "SELECT i.invoice_number, i.created_at, us.full_name, COALESCE(c.name, ''), i.payment_mode, i.grand_total_paisa,
                (SELECT COALESCE(SUM(sold_ea), 0) FROM sales_items WHERE invoice_id = i.id),
                (SELECT COALESCE(SUM(returned_ea), 0) FROM sales_items WHERE invoice_id = i.id),
                (SELECT count(*) FROM receipt_reprints WHERE invoice_id = i.id)
         FROM sales_invoices i
         JOIN users us ON us.id = i.cashier_id
         LEFT JOIN customers c ON c.id = i.customer_id
         JOIN shifts sh ON sh.id = i.shift_id
         WHERE i.created_at >= ?1 AND i.created_at < ?2
           AND (?3 = '' OR lower(i.invoice_number) LIKE ?4 ESCAPE '\\' OR lower(COALESCE(c.name, '')) LIKE ?4 ESCAPE '\\'
                OR COALESCE(c.phone, '') LIKE ?4 ESCAPE '\\')
           AND (?5 = 0 OR (i.cashier_id = ?6 AND sh.status = 'OPEN'))
         ORDER BY i.created_at DESC, i.id DESC
         LIMIT ?7",
    )?;
    let rows = st.query_map(params![start, end, text, like, own_shift_only as i64, u.id, MAX_INVOICES], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, i64>(6)?,
            r.get::<_, i64>(7)?,
            r.get::<_, i64>(8)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (invoice_number, created_at, cashier_name, customer_name, payment_mode, grand_total_paisa, items_ea, returned_ea, reprints) =
            row?;
        out.push(InvoiceRow {
            local_date: local_day(&created_at, off)?,
            invoice_number,
            created_at,
            cashier_name,
            customer_name,
            payment_mode,
            grand_total_paisa,
            items_ea,
            returned_ea,
            reprints,
        });
    }
    Ok(out)
}

// ------------------------------------------------------------------ TF04 sales / margin / tax report

#[derive(Serialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DayRow {
    pub date: String,
    pub bills: i64,
    /// MRP x qty before discounts (`subtotal_paisa`).
    pub gross_paisa: i64,
    pub discount_paisa: i64,
    /// Tax added on top plus tax contained in tax-inclusive MRPs.
    pub tax_paisa: i64,
    pub rounding_paisa: i64,
    /// Grand totals of the bills (what the customers owe).
    pub sales_paisa: i64,
    pub cash_paisa: i64,
    pub card_paisa: i64,
    pub bank_online_paisa: i64,
    pub credit_paisa: i64,
    pub returns: i64,
    pub returns_paisa: i64,
    /// Sales minus refunds of returns posted that day.
    pub net_paisa: i64,
    /// Owner only: cost of the EA sold minus cost of the EA returned that day (FOC stock costs 0).
    pub cost_paisa: Option<i64>,
    /// Owner only: line totals of FOC stock sold that day ("[FOC] profit" in Blueprint TX01).
    pub foc_sales_paisa: Option<i64>,
    /// Owner only: net - cost.
    pub margin_paisa: Option<i64>,
}

impl DayRow {
    fn add(&mut self, o: &DayRow) {
        self.bills += o.bills;
        self.gross_paisa += o.gross_paisa;
        self.discount_paisa += o.discount_paisa;
        self.tax_paisa += o.tax_paisa;
        self.rounding_paisa += o.rounding_paisa;
        self.sales_paisa += o.sales_paisa;
        self.cash_paisa += o.cash_paisa;
        self.card_paisa += o.card_paisa;
        self.bank_online_paisa += o.bank_online_paisa;
        self.credit_paisa += o.credit_paisa;
        self.returns += o.returns;
        self.returns_paisa += o.returns_paisa;
        self.net_paisa += o.net_paisa;
        let sum = |a: Option<i64>, b: Option<i64>| match (a, b) {
            (Some(x), Some(y)) => Some(x + y),
            _ => None,
        };
        self.cost_paisa = sum(self.cost_paisa, o.cost_paisa);
        self.foc_sales_paisa = sum(self.foc_sales_paisa, o.foc_sales_paisa);
        self.margin_paisa = sum(self.margin_paisa, o.margin_paisa);
    }
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SalesReport {
    pub from: String,
    pub to: String,
    pub days: Vec<DayRow>,
    pub total: DayRow,
    /// Cost/margin columns are filled (Owner).
    pub margin_visible: bool,
}

/// TF04 for local days `from..=to` (at most a year). Needs the Owner or `tx_view_sales`; cost and margin Owner only.
pub fn sales_report(ctx: &CoreContext, u: &AuthUser, from: &str, to: &str, now: &str) -> Result<SalesReport> {
    need_sales_view(u)?;
    // Blank dates mean the shop's today (shop timezone), decided here and not by the PC's clock.
    let (from, to) = resolve_days(&ctx.conn, from, to, now, false)?;
    let (f, t) = range(&from, &to)?;
    let owner = u.is_owner();
    let days = day_rows(&ctx.conn, f, t, owner)?;
    let mut total = DayRow {
        date: format!("{f}..{t}"),
        cost_paisa: owner.then_some(0),
        foc_sales_paisa: owner.then_some(0),
        margin_paisa: owner.then_some(0),
        ..Default::default()
    };
    for d in &days {
        total.add(d);
    }
    Ok(SalesReport {
        from: f.to_string(),
        to: t.to_string(),
        days,
        total,
        margin_visible: owner,
    })
}

/// One row per local day in `f..=t` that has a bill or a return.
fn day_rows(conn: &Connection, f: NaiveDate, t: NaiveDate, owner: bool) -> Result<Vec<DayRow>> {
    let (_, off) = tz(conn)?;
    let (start, end) = utc_window(f, t, off)?;
    let mut by: BTreeMap<String, DayRow> = BTreeMap::new();
    let entry = |by: &mut BTreeMap<String, DayRow>, d: String| -> DayRow {
        by.remove(&d).unwrap_or(DayRow {
            date: d,
            cost_paisa: owner.then_some(0),
            foc_sales_paisa: owner.then_some(0),
            margin_paisa: owner.then_some(0),
            ..Default::default()
        })
    };

    let mut st = conn.prepare(
        "SELECT i.created_at, i.subtotal_paisa, i.discount_total_paisa, i.rounding_diff_paisa, i.grand_total_paisa,
                i.tax_total_paisa + (SELECT COALESCE(SUM(tax_included_paisa), 0) FROM sales_items WHERE invoice_id = i.id),
                (SELECT COALESCE(SUM(amount_paisa), 0) FROM invoice_payments WHERE invoice_id = i.id AND channel = 'CASH'),
                (SELECT COALESCE(SUM(amount_paisa), 0) FROM invoice_payments WHERE invoice_id = i.id AND channel = 'CARD'),
                (SELECT COALESCE(SUM(amount_paisa), 0) FROM invoice_payments WHERE invoice_id = i.id AND channel = 'BANK_ONLINE'),
                (SELECT COALESCE(SUM(amount_paisa), 0) FROM invoice_payments WHERE invoice_id = i.id AND channel = 'CREDIT'),
                (SELECT COALESCE(SUM(sold_ea * cost_per_ea_paisa), 0) FROM sales_items WHERE invoice_id = i.id),
                (SELECT COALESCE(SUM(line_total_paisa), 0) FROM sales_items WHERE invoice_id = i.id AND is_foc = 1)
         FROM sales_invoices i WHERE i.created_at >= ?1 AND i.created_at < ?2",
    )?;
    let rows = st.query_map(params![start, end], |r| {
        Ok((
            r.get::<_, String>(0)?,
            [
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, i64>(6)?,
                r.get::<_, i64>(7)?,
                r.get::<_, i64>(8)?,
                r.get::<_, i64>(9)?,
                r.get::<_, i64>(10)?,
                r.get::<_, i64>(11)?,
            ],
        ))
    })?;
    for row in rows {
        let (at, v) = row?;
        let mut d = entry(&mut by, local_day(&at, off)?);
        d.bills += 1;
        d.gross_paisa += v[0];
        d.discount_paisa += v[1];
        d.rounding_paisa += v[2];
        d.sales_paisa += v[3];
        d.tax_paisa += v[4];
        d.cash_paisa += v[5];
        d.card_paisa += v[6];
        d.bank_online_paisa += v[7];
        d.credit_paisa += v[8];
        if owner {
            d.cost_paisa = d.cost_paisa.map(|c| c + v[9]);
            d.foc_sales_paisa = d.foc_sales_paisa.map(|c| c + v[10]);
        }
        by.insert(d.date.clone(), d);
    }

    let mut st = conn.prepare(
        "SELECT r.created_at, r.refund_amount_paisa,
                (SELECT COALESCE(SUM(ri.returned_ea * s.cost_per_ea_paisa), 0)
                   FROM customer_return_items ri JOIN sales_items s ON s.id = ri.sales_item_id WHERE ri.return_id = r.id)
         FROM customer_returns r WHERE r.created_at >= ?1 AND r.created_at < ?2",
    )?;
    let rows = st.query_map(params![start, end], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
    })?;
    for row in rows {
        let (at, refund, cost_back) = row?;
        let mut d = entry(&mut by, local_day(&at, off)?);
        d.returns += 1;
        d.returns_paisa += refund;
        if owner {
            d.cost_paisa = d.cost_paisa.map(|c| c - cost_back);
        }
        by.insert(d.date.clone(), d);
    }
    let mut out: Vec<DayRow> = by.into_values().collect();
    for d in &mut out {
        d.net_paisa = d.sales_paisa - d.returns_paisa;
        if owner {
            d.margin_paisa = d.cost_paisa.map(|c| d.net_paisa - c);
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------ A5: vouchers outside every closing

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OutsideVoucher {
    pub voucher_number: String,
    pub created_at: String,
    pub local_date: String,
    /// CRV_CUSTOMER_RECEIPT | SPV_SUPPLIER_PAYMENT | EXPENSE
    pub voucher_type: String,
    pub payment_channel: String,
    pub amount_paisa: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OutsideDay {
    pub date: String,
    pub count: i64,
    pub total_paisa: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OutsideClosing {
    pub from: String,
    pub to: String,
    /// Only days that have such a voucher.
    pub days: Vec<OutsideDay>,
    pub vouchers: Vec<OutsideVoucher>,
    pub total_paisa: i64,
}

/// A5 (P11): vouchers posted with no open shift (`shift_id IS NULL`: non-cash CRV / SPV, `finance::post_voucher`) sit
/// in no blind closing, so they are listed with a "not in any closing" total per shop day. Owner only (it shows
/// supplier payments). Read only.
pub fn vouchers_outside_closing(ctx: &CoreContext, u: &AuthUser, from: &str, to: &str, now: &str) -> Result<OutsideClosing> {
    crate::perms::owner(u, "vouchers outside the closings")?;
    let (from, to) = resolve_days(&ctx.conn, from, to, now, false)?;
    let (f, t) = range(&from, &to)?;
    let (_, off) = tz(&ctx.conn)?;
    let (start, end) = utc_window(f, t, off)?;
    let mut st = ctx.conn.prepare(
        "SELECT voucher_number, created_at, voucher_type, payment_channel, amount_paisa FROM ledger_vouchers
         WHERE shift_id IS NULL AND created_at >= ?1 AND created_at < ?2 ORDER BY created_at, id",
    )?;
    let rows = st.query_map(params![start, end], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?,
        ))
    })?;
    let mut vouchers = Vec::new();
    let mut by: BTreeMap<String, OutsideDay> = BTreeMap::new();
    let mut total_paisa = 0i64;
    for row in rows {
        let (voucher_number, created_at, voucher_type, payment_channel, amount_paisa) = row?;
        let local_date = local_day(&created_at, off)?;
        let d = by.entry(local_date.clone()).or_insert_with(|| OutsideDay {
            date: local_date.clone(),
            count: 0,
            total_paisa: 0,
        });
        d.count += 1;
        d.total_paisa = crate::money::add(d.total_paisa, amount_paisa, "day total")?;
        total_paisa = crate::money::add(total_paisa, amount_paisa, "total")?;
        vouchers.push(OutsideVoucher {
            voucher_number,
            created_at,
            local_date,
            voucher_type,
            payment_channel,
            amount_paisa,
        });
    }
    Ok(OutsideClosing {
        from: f.to_string(),
        to: t.to_string(),
        days: by.into_values().collect(),
        vouchers,
        total_paisa,
    })
}

// ------------------------------------------------------------------ TX01 Dashboard

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WeekDay {
    pub date: String,
    pub sales_paisa: i64,
    pub expenses_paisa: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Dashboard {
    pub today: String,
    pub bills_today: i64,
    pub sales_today_paisa: i64,
    /// Cash + card + bank legs of today's bills.
    pub paid_today_paisa: i64,
    pub credit_today_paisa: i64,
    pub returns_today_paisa: i64,
    /// Last 7 local days, oldest first: bill totals and EXPENSE vouchers.
    pub week: Vec<WeekDay>,
}

/// Dashboard figures for today (shop-local). Needs the Owner or `tx_view_sales` (Blueprint TX01 cashier blind view).
pub fn dashboard(ctx: &CoreContext, u: &AuthUser, now: &str) -> Result<Dashboard> {
    need_sales_view(u)?;
    let conn = &ctx.conn;
    let today = day(&expiry::local_today(conn, now)?)?;
    let first = today - Duration::days(6);
    let rows = day_rows(conn, first, today, false)?;
    let (_, off) = tz(conn)?;
    let (start, end) = utc_window(first, today, off)?;
    let mut exp: BTreeMap<String, i64> = BTreeMap::new();
    let mut st = conn.prepare(
        "SELECT created_at, amount_paisa FROM ledger_vouchers WHERE voucher_type = 'EXPENSE' AND created_at >= ?1 AND created_at < ?2",
    )?;
    for r in st.query_map(params![start, end], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (at, amt) = r?;
        *exp.entry(local_day(&at, off)?).or_default() += amt;
    }
    let week = (0..7)
        .map(|i| {
            let d = (first + Duration::days(i)).to_string();
            WeekDay {
                sales_paisa: rows.iter().find(|r| r.date == d).map_or(0, |r| r.sales_paisa),
                expenses_paisa: exp.get(&d).copied().unwrap_or(0),
                date: d,
            }
        })
        .collect();
    let t = today.to_string();
    let r = rows.iter().find(|r| r.date == t).cloned().unwrap_or_default();
    Ok(Dashboard {
        today: t,
        bills_today: r.bills,
        sales_today_paisa: r.sales_paisa,
        paid_today_paisa: r.cash_paisa + r.card_paisa + r.bank_online_paisa,
        credit_today_paisa: r.credit_paisa,
        returns_today_paisa: r.returns_paisa,
        week,
    })
}
