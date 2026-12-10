//! TI01 Inventory & Batch Radar (Blueprint 4): live stock in EA + Box/Strip (Regular vs `[FOC]`, cost hidden from
//! cashiers), Cold-Chain filter, 30/60/90-day Expiry Radar, Dead-Stock report, recalled/quarantined/expired list,
//! discrepancy list (`v_stock_discrepancies`), and the Blind Cycle Count (`cycle_counts`): system quantities are
//! hidden while counting; Owner-PIN approval locks the count and posts `COUNT_ADJUST` movements for variances.
use crate::app::CoreContext;
use crate::audit;
use crate::auth::{approve_with_owner_pin, AuthUser};
use crate::expiry::local_today;
use crate::ids::{next_doc_number, next_id};
use crate::perms;
use crate::stock::{append_movement, append_narcotics, is_controlled, MovementInput, NarcoticsEntry};
use crate::units::Pack;
use crate::util::add_secs;
use crate::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

const MAX_ROWS: i64 = 5_000;
const MAX_COUNT_LINES: usize = 1_000;

fn view(u: &AuthUser) -> Result<()> {
    perms::has(u, perms::ti_view_stock, "ti_view_stock")
}

fn like(text: &str) -> String {
    let t = text
        .trim()
        .to_lowercase()
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{t}%")
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StockRow {
    pub medicine_id: i64,
    pub product_code: String,
    pub label: String,
    pub pack_label: String,
    pub storage_temp: String,
    pub cold_chain: bool,
    pub rack_location: String,
    /// Sellable stock (ACTIVE, not expired) in EA.
    pub regular_ea: i64,
    pub foc_ea: i64,
    pub total_ea: i64,
    pub boxes: i64,
    pub strips: i64,
    pub loose_ea: i64,
    /// Stock that FEFO will never sell (recalled, quarantined, blocked or past expiry).
    pub blocked_ea: i64,
    pub min_stock_ea: i64,
    pub low_stock: bool,
    /// Owner only: cost value of the sellable stock.
    pub cost_value_paisa: Option<i64>,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StockFilter {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub cold_only: bool,
    #[serde(default)]
    pub low_only: bool,
}

/// Live stock per medicine (active medicines, plus inactive ones that still hold stock).
pub fn stock_radar(ctx: &CoreContext, u: &AuthUser, f: &StockFilter, now: &str) -> Result<Vec<StockRow>> {
    view(u)?;
    let conn = &ctx.conn;
    let today = local_today(conn, now)?;
    let mut st = conn.prepare(
        "SELECT m.id, m.product_code, m.brand_name || CASE WHEN m.strength = '' THEN '' ELSE ' ' || m.strength END, m.pack_label,
                m.storage_temp, m.rack_location, m.strips_per_box, m.ea_per_strip, m.min_stock_ea,
                COALESCE(SUM(CASE WHEN b.batch_status = 'ACTIVE' AND b.expiry_date >= ?1 AND b.is_foc = 0 THEN b.remaining_ea END), 0),
                COALESCE(SUM(CASE WHEN b.batch_status = 'ACTIVE' AND b.expiry_date >= ?1 AND b.is_foc = 1 THEN b.remaining_ea END), 0),
                COALESCE(SUM(CASE WHEN b.batch_status <> 'ACTIVE' OR b.expiry_date < ?1 THEN b.remaining_ea END), 0),
                COALESCE(SUM(CASE WHEN b.batch_status = 'ACTIVE' AND b.expiry_date >= ?1 THEN b.remaining_ea * b.cost_per_ea_paisa END), 0)
         FROM medicines m LEFT JOIN stock_batches b ON b.medicine_id = m.id AND b.remaining_ea > 0
         WHERE (lower(m.brand_name || ' ' || m.generic_formula || ' ' || m.product_code) LIKE ?2 ESCAPE '\\')
           AND (?3 = 0 OR m.storage_temp IN ('FRIDGE_2_8C', 'FREEZER_MINUS_20C'))
         GROUP BY m.id
         HAVING m.is_active = 1 OR SUM(b.remaining_ea) > 0
         ORDER BY m.brand_name, m.id LIMIT ?4",
    )?;
    let owner = u.is_owner();
    let rows = st.query_map(params![today, like(&f.text), i64::from(f.cold_only), MAX_ROWS], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            [
                r.get::<_, i64>(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
                r.get(10)?,
                r.get(11)?,
                r.get(12)?,
            ],
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, code, label, pack_label, temp, rack, [spb, eps, min, reg, foc, blocked, cost]) = row?;
        let total = reg + foc;
        let split = Pack::new(spb, eps)?.split_ea(total.max(0))?;
        let low = total < min;
        if f.low_only && !low {
            continue;
        }
        out.push(StockRow {
            medicine_id: id,
            product_code: code,
            label,
            pack_label,
            cold_chain: temp == "FRIDGE_2_8C" || temp == "FREEZER_MINUS_20C",
            storage_temp: temp,
            rack_location: rack,
            regular_ea: reg,
            foc_ea: foc,
            total_ea: total,
            boxes: split.boxes,
            strips: split.strips,
            loose_ea: split.ea,
            blocked_ea: blocked,
            min_stock_ea: min,
            low_stock: low,
            cost_value_paisa: owner.then_some(cost),
        });
    }
    Ok(out)
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BatchRow {
    pub batch_id: i64,
    pub medicine_id: i64,
    pub label: String,
    pub batch_number: String,
    pub expiry_date: String,
    /// Days from the local date to expiry (negative = already expired).
    pub days_left: i64,
    pub is_foc: bool,
    pub batch_status: String,
    pub remaining_ea: i64,
    pub cold_chain: bool,
    /// Owner only.
    pub cost_value_paisa: Option<i64>,
}

fn batch_rows(conn: &Connection, u: &AuthUser, where_sql: &str, today: &str, window: Option<&str>) -> Result<Vec<BatchRow>> {
    let sql = format!(
        "SELECT b.id, b.medicine_id, m.brand_name || CASE WHEN m.strength = '' THEN '' ELSE ' ' || m.strength END, b.batch_number,
                b.expiry_date, CAST(julianday(b.expiry_date) - julianday(?1) AS INTEGER), b.is_foc, b.batch_status, b.remaining_ea,
                m.storage_temp, b.remaining_ea * b.cost_per_ea_paisa
         FROM stock_batches b JOIN medicines m ON m.id = b.medicine_id
         WHERE b.remaining_ea > 0 AND ({where_sql})
         ORDER BY b.expiry_date, b.is_foc, b.id LIMIT {MAX_ROWS}"
    );
    let owner = u.is_owner();
    let mut st = conn.prepare(&sql)?;
    let map = |r: &rusqlite::Row<'_>| {
        let temp: String = r.get(9)?;
        Ok(BatchRow {
            batch_id: r.get(0)?,
            medicine_id: r.get(1)?,
            label: r.get(2)?,
            batch_number: r.get(3)?,
            expiry_date: r.get(4)?,
            days_left: r.get(5)?,
            is_foc: r.get::<_, i64>(6)? == 1,
            batch_status: r.get(7)?,
            remaining_ea: r.get(8)?,
            cold_chain: temp == "FRIDGE_2_8C" || temp == "FREEZER_MINUS_20C",
            cost_value_paisa: if owner { Some(r.get(10)?) } else { None },
        })
    };
    let rows = match window {
        Some(w) => st.query_map(params![today, w], map)?.collect::<std::result::Result<Vec<_>, _>>()?,
        None => st.query_map(params![today], map)?.collect::<std::result::Result<Vec<_>, _>>()?,
    };
    Ok(rows)
}

/// Expiry Radar: stock expiring within 30, 60 or 90 days of the local date, plus stock already past expiry.
pub fn expiry_radar(ctx: &CoreContext, u: &AuthUser, within_days: i64, now: &str) -> Result<Vec<BatchRow>> {
    view(u)?;
    if ![30, 60, 90].contains(&within_days) {
        return Err(CoreError::Invalid("expiry window must be 30, 60 or 90 days".into()));
    }
    let today = local_today(&ctx.conn, now)?;
    batch_rows(
        &ctx.conn,
        u,
        "b.expiry_date <= date(?1, ?2)",
        &today,
        Some(&format!("+{within_days} days")),
    )
}

/// Recalled / quarantined / blocked batches and active batches already past expiry (stock to pull back).
pub fn blocked_batches(ctx: &CoreContext, u: &AuthUser, now: &str) -> Result<Vec<BatchRow>> {
    view(u)?;
    let today = local_today(&ctx.conn, now)?;
    batch_rows(&ctx.conn, u, "b.batch_status <> 'ACTIVE' OR b.expiry_date < ?1", &today, None)
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DeadStockRow {
    pub medicine_id: i64,
    pub label: String,
    pub total_ea: i64,
    /// UTC time of the last sale, if any.
    pub last_sale_at: Option<String>,
    /// Owner only.
    pub cost_value_paisa: Option<i64>,
}

/// Dead-stock query. The "last sale" lookups are answered from `idx_movements_med_type_time` (migration 5.2.5, R0).
pub(crate) const DEAD_STOCK_SQL: &str = "SELECT m.id, m.brand_name || CASE WHEN m.strength = '' THEN '' ELSE ' ' || m.strength END,
                SUM(b.remaining_ea), SUM(b.remaining_ea * b.cost_per_ea_paisa),
                (SELECT MAX(s.created_at) FROM stock_movements s WHERE s.medicine_id = m.id AND s.movement_type = 'SALE_OUT')
         FROM medicines m JOIN stock_batches b ON b.medicine_id = m.id AND b.remaining_ea > 0
         GROUP BY m.id
         HAVING NOT EXISTS (SELECT 1 FROM stock_movements s WHERE s.medicine_id = m.id AND s.movement_type = 'SALE_OUT' AND s.created_at >= ?1)
         ORDER BY SUM(b.remaining_ea * b.cost_per_ea_paisa) DESC, m.id LIMIT ?2";

/// Dead stock: medicines holding stock with no sale in the last `days` days (30..=365).
pub fn dead_stock(ctx: &CoreContext, u: &AuthUser, days: i64, now: &str) -> Result<Vec<DeadStockRow>> {
    view(u)?;
    if !(30..=365).contains(&days) {
        return Err(CoreError::Invalid("dead-stock window must be 30 to 365 days".into()));
    }
    let since = add_secs(now, -days * 86_400)?;
    let owner = u.is_owner();
    let mut st = ctx.conn.prepare(DEAD_STOCK_SQL)?;
    let rows = st.query_map(params![since, MAX_ROWS], |r| {
        Ok(DeadStockRow {
            medicine_id: r.get(0)?,
            label: r.get(1)?,
            total_ea: r.get(2)?,
            cost_value_paisa: if owner { Some(r.get(3)?) } else { None },
            last_sale_at: r.get(4)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Discrepancy {
    pub batch_id: i64,
    pub medicine_id: i64,
    pub label: String,
    pub batch_number: String,
    pub cached_ea: i64,
    pub movement_sum_ea: i64,
}

/// `v_stock_discrepancies`: batches whose cache differs from the movement sum or is negative (Owner resolves
/// with a write-off or a count adjustment).
pub fn discrepancies(ctx: &CoreContext, u: &AuthUser) -> Result<Vec<Discrepancy>> {
    view(u)?;
    let mut st = ctx.conn.prepare(
        "SELECT d.batch_id, d.medicine_id, m.brand_name || CASE WHEN m.strength = '' THEN '' ELSE ' ' || m.strength END,
                b.batch_number, d.cached_ea, d.movement_sum_ea
         FROM v_stock_discrepancies d JOIN stock_batches b ON b.id = d.batch_id JOIN medicines m ON m.id = d.medicine_id
         ORDER BY d.batch_id",
    )?;
    let rows = st.query_map([], |r| {
        Ok(Discrepancy {
            batch_id: r.get(0)?,
            medicine_id: r.get(1)?,
            label: r.get(2)?,
            batch_number: r.get(3)?,
            cached_ea: r.get(4)?,
            movement_sum_ea: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

// ------------------------------------------------------------------ blind cycle count

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CountLine {
    pub item_id: i64,
    pub batch_id: i64,
    pub medicine_id: i64,
    pub label: String,
    pub batch_number: String,
    pub expiry_date: String,
    pub is_foc: bool,
    pub physical_counted_ea: Option<i64>,
    /// Owner only: the snapshot taken when the count started, and physical - system.
    pub system_ea: Option<i64>,
    pub variance_ea: Option<i64>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CycleCount {
    pub id: i64,
    pub count_number: String,
    pub status: String,
    pub counted_by: i64,
    pub approved_by_owner_id: Option<i64>,
    pub created_at: String,
    pub completed_at: Option<String>,
    pub lines: Vec<CountLine>,
}

/// Starts a blind count for the given medicines: one line per batch that holds stock, with the system quantity
/// snapshotted (never shown to the counter).
pub fn start_count(ctx: &CoreContext, u: &AuthUser, medicine_ids: &[i64], now: &str) -> Result<CycleCount> {
    perms::write_in(ctx, u, crate::entitlement::Module::Inventory, perms::ti_view_stock, "ti_view_stock")?;
    if medicine_ids.is_empty() {
        return Err(CoreError::Invalid("choose at least one medicine to count".into()));
    }
    let conn = &ctx.conn;
    let env = &ctx.env;
    let id = crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            let mut batches: Vec<(i64, i64, i64)> = Vec::new();
            {
                let mut st = conn.prepare(
                    "SELECT id, medicine_id, remaining_ea FROM stock_batches WHERE medicine_id = ?1 AND remaining_ea > 0 ORDER BY expiry_date, is_foc, id",
                )?;
                let mut seen = std::collections::BTreeSet::new();
                for mid in medicine_ids {
                    if !seen.insert(*mid) {
                        continue;
                    }
                    let rows = st.query_map(params![mid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                    for row in rows {
                        batches.push(row?);
                    }
                }
            }
            if batches.is_empty() {
                return Err(CoreError::Invalid("these medicines hold no stock to count".into()));
            }
            if batches.len() > MAX_COUNT_LINES {
                return Err(CoreError::Invalid(format!("a count can hold at most {MAX_COUNT_LINES} batches")));
            }
            let number = next_doc_number(conn, env.counter_id, &env.counter_code, "CNT")?;
            let id = next_id(conn, "cycle_counts", env.counter_id)?;
            conn.execute(
                "INSERT INTO cycle_counts(id, count_number, counter_id, status, counted_by, created_at) VALUES (?1, ?2, ?3, 'IN_PROGRESS', ?4, ?5)",
                params![id, number, env.counter_id, u.id, now],
            )?;
            for (bid, mid, sys) in &batches {
                let iid = next_id(conn, "cycle_count_items", env.counter_id)?;
                conn.execute(
                    "INSERT INTO cycle_count_items(id, cycle_count_id, batch_id, medicine_id, system_ea) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![iid, id, bid, mid, sys],
                )?;
            }
            audit::log(
                conn,
                env,
                "CYCLE_COUNT_STARTED",
                Some(u.id),
                &number,
                &format!("{} batches", batches.len()),
                now,
            )?;
            Ok(id)
        },
    )?;
    get_count(ctx, u, id)
}

/// The count sheet. System quantities and variances are visible only to the Owner.
pub fn get_count(ctx: &CoreContext, u: &AuthUser, id: i64) -> Result<CycleCount> {
    view(u)?;
    let conn = &ctx.conn;
    let head: (String, String, i64, Option<i64>, String, Option<String>) = conn
        .query_row(
            "SELECT count_number, status, counted_by, approved_by_owner_id, created_at, completed_at FROM cycle_counts WHERE id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .optional()?
        .ok_or_else(|| CoreError::Invalid("count not found".into()))?;
    let owner = u.is_owner();
    let mut st = conn.prepare(
        "SELECT i.id, i.batch_id, i.medicine_id, m.brand_name || CASE WHEN m.strength = '' THEN '' ELSE ' ' || m.strength END,
                b.batch_number, b.expiry_date, b.is_foc, i.physical_counted_ea, i.system_ea, i.variance_ea
         FROM cycle_count_items i JOIN stock_batches b ON b.id = i.batch_id JOIN medicines m ON m.id = i.medicine_id
         WHERE i.cycle_count_id = ?1 ORDER BY m.brand_name, b.expiry_date, b.is_foc, i.id",
    )?;
    let rows = st.query_map(params![id], |r| {
        let physical: Option<i64> = r.get(7)?;
        Ok(CountLine {
            item_id: r.get(0)?,
            batch_id: r.get(1)?,
            medicine_id: r.get(2)?,
            label: r.get(3)?,
            batch_number: r.get(4)?,
            expiry_date: r.get(5)?,
            is_foc: r.get::<_, i64>(6)? == 1,
            physical_counted_ea: physical,
            system_ea: if owner { Some(r.get(8)?) } else { None },
            variance_ea: if owner && physical.is_some() { Some(r.get(9)?) } else { None },
        })
    })?;
    let lines = rows.collect::<std::result::Result<Vec<_>, _>>()?;
    let (count_number, status, counted_by, approved_by_owner_id, created_at, completed_at) = head;
    Ok(CycleCount {
        id,
        count_number,
        status,
        counted_by,
        approved_by_owner_id,
        created_at,
        completed_at,
        lines,
    })
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CountSummary {
    pub id: i64,
    pub count_number: String,
    pub status: String,
    pub lines: i64,
    pub counted: i64,
    pub created_at: String,
}

pub fn list_counts(ctx: &CoreContext, u: &AuthUser) -> Result<Vec<CountSummary>> {
    view(u)?;
    let mut st = ctx.conn.prepare(
        "SELECT c.id, c.count_number, c.status, COUNT(i.id), COUNT(i.physical_counted_ea), c.created_at
         FROM cycle_counts c LEFT JOIN cycle_count_items i ON i.cycle_count_id = c.id
         GROUP BY c.id ORDER BY c.created_at DESC, c.id DESC LIMIT 200",
    )?;
    let rows = st.query_map([], |r| {
        Ok(CountSummary {
            id: r.get(0)?,
            count_number: r.get(1)?,
            status: r.get(2)?,
            lines: r.get(3)?,
            counted: r.get(4)?,
            created_at: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CountEntry {
    pub item_id: i64,
    pub physical_ea: i64,
}

fn require_in_progress(conn: &Connection, id: i64) -> Result<String> {
    let (number, status): (String, String) = conn
        .query_row("SELECT count_number, status FROM cycle_counts WHERE id = ?1", params![id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?
        .ok_or_else(|| CoreError::Invalid("count not found".into()))?;
    if status != "IN_PROGRESS" {
        return Err(CoreError::Invalid(format!("{number} is approved and locked")));
    }
    Ok(number)
}

/// Records physical quantities (blind). Refused once the count is locked.
pub fn record_counts(ctx: &CoreContext, u: &AuthUser, id: i64, entries: &[CountEntry], now: &str) -> Result<CycleCount> {
    perms::write_in(ctx, u, crate::entitlement::Module::Inventory, perms::ti_view_stock, "ti_view_stock")?;
    let conn = &ctx.conn;
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            let number = require_in_progress(conn, id)?;
            for e in entries {
                if !(0..=crate::units::MAX_EA_PER_BOX * 1_000).contains(&e.physical_ea) {
                    return Err(CoreError::Invalid("a counted quantity must be 0 or more".into()));
                }
                let n = conn.execute(
                    "UPDATE cycle_count_items SET physical_counted_ea = ?1 WHERE id = ?2 AND cycle_count_id = ?3",
                    params![e.physical_ea, e.item_id, id],
                )?;
                if n != 1 {
                    return Err(CoreError::Invalid("that line is not part of this count".into()));
                }
            }
            audit::log(
                conn,
                &ctx.env,
                "CYCLE_COUNT_RECORDED",
                Some(u.id),
                &number,
                &format!("{} lines", entries.len()),
                now,
            )?;
            Ok(())
        },
    )?;
    get_count(ctx, u, id)
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApproveResult {
    pub count_number: String,
    pub adjustments: usize,
    /// Sum of all variances in EA (negative = stock was missing).
    pub net_variance_ea: i64,
}

/// Owner-PIN approval: every line must be counted; each non-zero variance (physical - snapshot) posts one chained
/// `COUNT_ADJUST` movement (controlled drugs also get a narcotics `ADJUSTMENT` row); the count is then locked.
/// Refused when a counted batch moved after the snapshot (the count is stale; refresh those lines and recount).
pub fn approve_count(ctx: &CoreContext, u: &AuthUser, owner_pin: &str, id: i64, now: &str) -> Result<ApproveResult> {
    perms::owner_write_in(ctx, u, crate::entitlement::Module::Inventory, "approving a cycle count")?;
    let conn = &ctx.conn;
    let env = &ctx.env;
    let number = require_in_progress(conn, id)?;
    // Fail fast before the PIN step; db::posting re-checks inside the transaction.
    crate::guard::check(conn, now)?;
    approve_with_owner_pin(conn, env, u.id, owner_pin, "CYCLE_COUNT_APPROVAL", &number, now)?;
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            require_in_progress(conn, id)?;
            let lines: Vec<(i64, i64, i64, Option<i64>, i64, String)> = {
                let mut st = conn.prepare(
                    "SELECT i.batch_id, i.medicine_id, i.system_ea, i.physical_counted_ea, b.remaining_ea, b.batch_number
                     FROM cycle_count_items i JOIN stock_batches b ON b.id = i.batch_id WHERE i.cycle_count_id = ?1 ORDER BY i.id",
                )?;
                let rows = st.query_map(params![id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
                })?;
                rows.collect::<std::result::Result<Vec<_>, _>>()?
            };
            if lines.iter().any(|l| l.3.is_none()) {
                return Err(CoreError::Invalid("count every line before approving".into()));
            }
            let moved: Vec<&str> = lines.iter().filter(|l| l.2 != l.4).map(|l| l.5.as_str()).collect();
            if !moved.is_empty() {
                return Err(CoreError::Invalid(format!(
                    "stock moved during the count for batch {}; refresh those lines and count them again",
                    moved.join(", ")
                )));
            }
            let mut adjustments = 0usize;
            let mut net = 0i64;
            for (batch_id, medicine_id, system, physical, _, _) in &lines {
                let v = physical.unwrap_or(0) - system;
                if v == 0 {
                    continue;
                }
                append_movement(
                    conn,
                    env,
                    &MovementInput {
                        batch_id: *batch_id,
                        medicine_id: *medicine_id,
                        movement_type: "COUNT_ADJUST",
                        qty_ea: v,
                        ref_type: "CNT",
                        ref_number: &number,
                        user_id: u.id,
                    },
                    now,
                )?;
                if is_controlled(conn, *medicine_id)? {
                    append_narcotics(
                        conn,
                        env,
                        &NarcoticsEntry {
                            entry_type: "ADJUSTMENT",
                            medicine_id: *medicine_id,
                            batch_id: *batch_id,
                            qty_in_ea: v.max(0),
                            qty_out_ea: (-v).max(0),
                            ref_number: &number,
                            user_id: u.id,
                        },
                        now,
                    )?;
                }
                adjustments += 1;
                net += v;
            }
            conn.execute(
                "UPDATE cycle_counts SET status = 'COMPLETED_LOCKED', approved_by_owner_id = ?1, completed_at = ?2 WHERE id = ?3",
                params![u.id, now, id],
            )?;
            audit::log(
                conn,
                env,
                "CYCLE_COUNT_APPROVED",
                Some(u.id),
                &number,
                &format!("{adjustments} adjustments, net {net} EA"),
                now,
            )?;
            Ok(ApproveResult {
                count_number: number.clone(),
                adjustments,
                net_variance_ea: net,
            })
        },
    )
}

/// Owner: re-snapshots lines whose batch moved since the count started and clears their counted quantity.
pub fn refresh_count(ctx: &CoreContext, u: &AuthUser, id: i64, now: &str) -> Result<CycleCount> {
    perms::owner_write_in(ctx, u, crate::entitlement::Module::Inventory, "refreshing a cycle count")?;
    let conn = &ctx.conn;
    crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            let number = require_in_progress(conn, id)?;
            let n = conn.execute(
                "UPDATE cycle_count_items SET system_ea = (SELECT remaining_ea FROM stock_batches b WHERE b.id = cycle_count_items.batch_id),
                    physical_counted_ea = NULL
                 WHERE cycle_count_id = ?1 AND system_ea <> (SELECT remaining_ea FROM stock_batches b WHERE b.id = cycle_count_items.batch_id)",
                params![id],
            )?;
            audit::log(
                conn,
                &ctx.env,
                "CYCLE_COUNT_REFRESHED",
                Some(u.id),
                &number,
                &format!("{n} lines"),
                now,
            )?;
            Ok(())
        },
    )?;
    get_count(ctx, u, id)
}
