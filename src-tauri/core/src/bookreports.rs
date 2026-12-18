//! EA-11 reports (read-only): stock value (Owner), purchases (Owner) and refills due (`pos_sale`).
//! Each total reconciles to its ledger: stock to `stock_movements`, purchases to the supplier `party_ledger_entries`.
use crate::app::CoreContext;
use crate::auth::AuthUser;
use crate::expiry::local_today;
use crate::money;
use crate::perms;
use crate::reports::{local_day, range, resolve_days, tz, utc_window};
use crate::{CoreError, Result};
use chrono::{Duration, NaiveDate};
use rusqlite::params;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Serialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StockValueRow {
    pub medicine_id: i64,
    pub product_code: String,
    pub label: String,
    pub sellable_ea: i64,
    pub sellable_cost_paisa: i64,
    pub sellable_mrp_paisa: i64,
    pub blocked_ea: i64,
    pub blocked_cost_paisa: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StockValue {
    pub as_of: String,
    pub rows: Vec<StockValueRow>,
    pub total: StockValueRow,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PurchaseRow {
    pub grn_number: String,
    pub local_date: String,
    pub supplier_name: String,
    pub supplier_invoice_no: String,
    pub paid_ea: i64,
    pub foc_ea: i64,
    pub cost_paisa: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PurchaseSupplier {
    pub supplier_id: i64,
    pub supplier_name: String,
    pub grns: i64,
    pub cost_paisa: i64,
    pub credit_notes_paisa: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PurchaseReport {
    pub from: String,
    pub to: String,
    pub grns: Vec<PurchaseRow>,
    pub suppliers: Vec<PurchaseSupplier>,
    pub cost_paisa: i64,
    pub credit_notes_paisa: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RefillRow {
    pub next_refill_date: String,
    pub days_left: i64,
    pub patient_name: String,
    pub patient_phone: String,
    pub medicine_label: String,
    pub invoice_number: String,
    pub days_supply: i64,
}

/// Longest look-ahead of the refills-due list, and how long an overdue course stays listed.
pub const MAX_REFILL_DAYS: i64 = 60;
pub const REFILL_OVERDUE_DAYS: i64 = 30;
/// Most rows the refills-due list returns.
pub const MAX_REFILLS: i64 = 500;

fn add(a: i64, b: i64) -> Result<i64> {
    money::add(a, b, "report total")
}

/// Stock value per medicine (Owner only: cost data). Sellable = ACTIVE, not past the shop's today, and above 0 EA;
/// everything else that is not 0 EA (held, recalled, blocked, expired, or a negative LAN-merge cache) is "blocked".
/// FOC batches cost 0. The totals equal the stock movement ledger (`remaining_ea` is its cache).
pub fn stock_value(ctx: &CoreContext, u: &AuthUser, now: &str) -> Result<StockValue> {
    perms::owner(u, "the stock value report")?;
    let conn = &ctx.conn;
    let today = local_today(conn, now)?;
    let mut st = conn.prepare(
        "SELECT m.id, m.product_code, m.brand_name || CASE WHEN m.strength = '' THEN '' ELSE ' ' || m.strength END,
                COALESCE(SUM(CASE WHEN s.ok THEN b.remaining_ea END), 0),
                COALESCE(SUM(CASE WHEN s.ok THEN b.remaining_ea * b.cost_per_ea_paisa END), 0),
                COALESCE(SUM(CASE WHEN s.ok THEN b.remaining_ea * b.mrp_per_ea_paisa END), 0),
                COALESCE(SUM(CASE WHEN NOT s.ok THEN b.remaining_ea END), 0),
                COALESCE(SUM(CASE WHEN NOT s.ok THEN b.remaining_ea * b.cost_per_ea_paisa END), 0)
         FROM stock_batches b
         JOIN medicines m ON m.id = b.medicine_id
         JOIN (SELECT id, (batch_status = 'ACTIVE' AND expiry_date >= ?1 AND remaining_ea > 0) AS ok FROM stock_batches) s ON s.id = b.id
         WHERE b.remaining_ea <> 0
         GROUP BY m.id ORDER BY m.brand_name, m.id",
    )?;
    let rows = st.query_map(params![today], |r| {
        Ok(StockValueRow {
            medicine_id: r.get(0)?,
            product_code: r.get(1)?,
            label: r.get(2)?,
            sellable_ea: r.get(3)?,
            sellable_cost_paisa: r.get(4)?,
            sellable_mrp_paisa: r.get(5)?,
            blocked_ea: r.get(6)?,
            blocked_cost_paisa: r.get(7)?,
        })
    })?;
    let rows = rows.collect::<std::result::Result<Vec<_>, _>>()?;
    let mut total = StockValueRow {
        label: "TOTAL".into(),
        ..Default::default()
    };
    for r in &rows {
        total.sellable_ea = add(total.sellable_ea, r.sellable_ea)?;
        total.sellable_cost_paisa = add(total.sellable_cost_paisa, r.sellable_cost_paisa)?;
        total.sellable_mrp_paisa = add(total.sellable_mrp_paisa, r.sellable_mrp_paisa)?;
        total.blocked_ea = add(total.blocked_ea, r.blocked_ea)?;
        total.blocked_cost_paisa = add(total.blocked_cost_paisa, r.blocked_cost_paisa)?;
    }
    Ok(StockValue { as_of: today, rows, total })
}

/// Purchases in shop-local days (Owner only: cost data): every GRN except the opening-stock import, and the supplier
/// credit notes of the same days. Blank From = the first day of To's month; blank To = the shop's today. The GRN
/// total equals the supplier ledger's GRN credits and the credit notes its `RET_GP_CREDIT` debits for those days.
pub fn purchase_report(ctx: &CoreContext, u: &AuthUser, from: &str, to: &str, now: &str) -> Result<PurchaseReport> {
    perms::owner(u, "the purchase report")?;
    let conn = &ctx.conn;
    let (from, to) = resolve_days(conn, from, to, now, true)?;
    let (f, t) = range(&from, &to)?;
    let (_, off) = tz(conn)?;
    let (start, end) = utc_window(f, t, off)?;
    let mut st = conn.prepare(
        "SELECT g.grn_number, g.created_at, s.id, s.name, g.supplier_invoice_no,
                COALESCE((SELECT SUM(i.received_ea) FROM grn_items i WHERE i.grn_id = g.id), 0),
                COALESCE((SELECT SUM(i.received_foc_ea) FROM grn_items i WHERE i.grn_id = g.id), 0),
                g.total_cost_paisa
         FROM grns g JOIN suppliers s ON s.id = g.supplier_id JOIN purchase_orders p ON p.id = g.po_id
         WHERE g.created_at >= ?1 AND g.created_at < ?2 AND p.po_type <> 'OPENING_IMPORT'
         ORDER BY g.created_at, g.counter_id, g.id",
    )?;
    let raw = st.query_map(params![start, end], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            [r.get::<_, i64>(5)?, r.get(6)?, r.get(7)?],
        ))
    })?;
    let mut grns = Vec::new();
    let mut by: BTreeMap<i64, PurchaseSupplier> = BTreeMap::new();
    let (mut cost, mut notes) = (0i64, 0i64);
    for row in raw {
        let (number, created, sid, name, invoice, [paid, foc, c]) = row?;
        let s = by.entry(sid).or_insert_with(|| PurchaseSupplier {
            supplier_id: sid,
            supplier_name: name.clone(),
            grns: 0,
            cost_paisa: 0,
            credit_notes_paisa: 0,
        });
        s.grns += 1;
        s.cost_paisa = add(s.cost_paisa, c)?;
        cost = add(cost, c)?;
        grns.push(PurchaseRow {
            grn_number: number,
            local_date: local_day(&created, off)?,
            supplier_name: name,
            supplier_invoice_no: invoice,
            paid_ea: paid,
            foc_ea: foc,
            cost_paisa: c,
        });
    }
    let mut st = conn.prepare(
        "SELECT e.party_id, s.name, SUM(e.debit_paisa) FROM party_ledger_entries e JOIN suppliers s ON s.id = e.party_id
         WHERE e.party_type = 'SUPPLIER' AND e.ref_type = 'RET_GP_CREDIT' AND e.created_at >= ?1 AND e.created_at < ?2
         GROUP BY e.party_id",
    )?;
    let raw = st.query_map(params![start, end], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
    })?;
    for row in raw {
        let (sid, name, amount) = row?;
        let s = by.entry(sid).or_insert_with(|| PurchaseSupplier {
            supplier_id: sid,
            supplier_name: name,
            grns: 0,
            cost_paisa: 0,
            credit_notes_paisa: 0,
        });
        s.credit_notes_paisa = add(s.credit_notes_paisa, amount)?;
        notes = add(notes, amount)?;
    }
    let mut suppliers: Vec<PurchaseSupplier> = by.into_values().collect();
    suppliers.sort_by(|a, b| {
        a.supplier_name
            .to_lowercase()
            .cmp(&b.supplier_name.to_lowercase())
            .then(a.supplier_id.cmp(&b.supplier_id))
    });
    Ok(PurchaseReport {
        from: f.to_string(),
        to: t.to_string(),
        grns,
        suppliers,
        cost_paisa: cost,
        credit_notes_paisa: notes,
    })
}

/// Refill reminders that are due: the next refill date is within `within_days` (0-60) of the shop's today or up to
/// 30 days past it, and the patient has not bought the same medicine again since (on a later bill with the same
/// phone). Needs `pos_sale` (or Owner): the counter calls the patient. Read-only; nothing is marked as reminded.
pub fn refills_due(ctx: &CoreContext, u: &AuthUser, within_days: i64, now: &str) -> Result<Vec<RefillRow>> {
    perms::has(u, |p| p.pos_sale, "pos_sale")?;
    if !(0..=MAX_REFILL_DAYS).contains(&within_days) {
        return Err(CoreError::Invalid(format!("look ahead 0 to {MAX_REFILL_DAYS} days")));
    }
    let conn = &ctx.conn;
    let today_s = local_today(conn, now)?;
    let today = NaiveDate::parse_from_str(&today_s, "%Y-%m-%d").map_err(|_| CoreError::Invalid("bad date".into()))?;
    let lo = (today - Duration::days(REFILL_OVERDUE_DAYS)).format("%Y-%m-%d").to_string();
    let hi = (today + Duration::days(within_days)).format("%Y-%m-%d").to_string();
    let mut st = conn.prepare(
        "SELECT r.next_refill_date, r.patient_name, r.patient_phone,
                m.brand_name || CASE WHEN m.strength = '' THEN '' ELSE ' ' || m.strength END, i.invoice_number, r.days_supply
         FROM patient_refill_schedules r
         JOIN sales_invoices i ON i.id = r.invoice_id
         JOIN medicines m ON m.id = r.medicine_id
         WHERE r.next_refill_date >= ?1 AND r.next_refill_date <= ?2
           AND NOT EXISTS (SELECT 1 FROM patient_refill_schedules r2 JOIN sales_invoices i2 ON i2.id = r2.invoice_id
                           WHERE r2.patient_phone = r.patient_phone AND r2.medicine_id = r.medicine_id
                             AND (i2.created_at > i.created_at OR (i2.created_at = i.created_at AND r2.id > r.id)))
         ORDER BY r.next_refill_date, r.id LIMIT ?3",
    )?;
    let rows = st.query_map(params![lo, hi, MAX_REFILLS], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, i64>(5)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (date, name, phone, label, invoice, days) = row?;
        let d = NaiveDate::parse_from_str(&date, "%Y-%m-%d").map_err(|_| CoreError::Invalid(format!("bad refill date: {date}")))?;
        out.push(RefillRow {
            next_refill_date: date,
            days_left: (d - today).num_days(),
            patient_name: name,
            patient_phone: phone,
            medicine_label: label,
            invoice_number: invoice,
            days_supply: days,
        });
    }
    Ok(out)
}
