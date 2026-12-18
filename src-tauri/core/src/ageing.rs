//! EA-11 (enterprise audit): supplier payments are matched to GRNs (`supplier_payment_allocations`, oldest open GRN
//! first) and the Owner sees supplier ageing; Customer Credit ageing applies receipts and returns to the oldest credit
//! bills first. Read-only except `allocate_spv`, which runs inside the SPV posting transaction.
use crate::app::CoreContext;
use crate::audit::Env;
use crate::auth::AuthUser;
use crate::expiry;
use crate::finance::tf_khata_recovery;
use crate::ids::next_id;
use crate::perms;
use crate::{CoreError, Result};
use chrono::NaiveDate;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

/// Age buckets in days since the bill's shop-local date: 0-30, 31-60, 61-90, over 90.
pub const BUCKETS: [&str; 4] = ["0-30", "31-60", "61-90", "over 90"];

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OpenBill {
    pub ref_type: String,
    pub ref_number: String,
    pub local_date: String,
    pub age_days: i64,
    pub amount_paisa: i64,
    pub open_paisa: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgeingRow {
    pub party_id: i64,
    pub party_name: String,
    pub buckets_paisa: [i64; 4],
    pub unmatched_paisa: i64,
    pub total_paisa: i64,
    pub balance_paisa: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Ageing {
    pub party_type: String,
    pub as_of: String,
    pub rows: Vec<AgeingRow>,
    pub buckets_paisa: [i64; 4],
    pub unmatched_paisa: i64,
    pub total_paisa: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PartyBills {
    pub party_type: String,
    pub party_id: i64,
    pub party_name: String,
    pub as_of: String,
    pub bills: Vec<OpenBill>,
    pub unmatched_paisa: i64,
    pub total_paisa: i64,
    pub balance_paisa: i64,
}

/// FIFO matching: each bill is (amount, explicitly allocated); `pool` is what was paid or credited and not allocated.
/// A bill allocated beyond its amount (two counters paying it before a sync) adds the excess to the pool. The pool
/// then settles the oldest open bills first. Returns each bill's open amount and what is left unmatched: negative =
/// paid or credited beyond the bills, positive = allocations seen before their payment (a sync in progress).
/// Always: sum(open) + unmatched = sum(amounts) - sum(allocated) - pool.
pub fn fifo(bills: &[(i64, i64)], pool: i64) -> (Vec<i64>, i64) {
    let mut pool = pool;
    let mut open: Vec<i64> = bills
        .iter()
        .map(|&(amount, allocated)| {
            let o = amount.saturating_sub(allocated);
            if o < 0 {
                pool = pool.saturating_sub(o);
                0
            } else {
                o
            }
        })
        .collect();
    for o in &mut open {
        if pool <= 0 {
            break;
        }
        let take = (*o).min(pool);
        *o -= take;
        pool -= take;
    }
    (open, pool.saturating_neg())
}

struct Entry {
    party_id: i64,
    ref_type: String,
    ref_number: String,
    created_at: String,
    /// Raises the balance (supplier credit, customer debit).
    raise: i64,
    /// Lowers the balance (supplier debit, customer credit).
    lower: i64,
}

struct Matched {
    bills: Vec<OpenBill>,
    unmatched: i64,
}

fn age_bucket(age_days: i64) -> usize {
    match age_days {
        ..=30 => 0,
        31..=60 => 1,
        61..=90 => 2,
        _ => 3,
    }
}

/// Ledger rows of one party type (or one party), in the ledger's own order (created_at, counter_id, id).
fn entries(conn: &Connection, party_type: &str, party_id: Option<i64>) -> Result<Vec<Entry>> {
    let mut st = conn.prepare(
        "SELECT party_id, ref_type, ref_number, created_at, debit_paisa, credit_paisa FROM party_ledger_entries
         WHERE party_type = ?1 AND (?2 IS NULL OR party_id = ?2) ORDER BY party_id, created_at, counter_id, id",
    )?;
    let supplier = party_type == "SUPPLIER";
    let rows = st.query_map(params![party_type, party_id], |r| {
        let (debit, credit): (i64, i64) = (r.get(4)?, r.get(5)?);
        let (raise, lower) = if supplier { (credit, debit) } else { (debit, credit) };
        Ok(Entry {
            party_id: r.get(0)?,
            ref_type: r.get(1)?,
            ref_number: r.get(2)?,
            created_at: r.get(3)?,
            raise,
            lower,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

/// Allocated amount per GRN number (supplier payments matched to GRNs).
fn grn_allocations(conn: &Connection, supplier_id: Option<i64>) -> Result<HashMap<String, i64>> {
    let mut st = conn.prepare(
        "SELECT g.grn_number, SUM(a.amount_paisa) FROM supplier_payment_allocations a JOIN grns g ON g.id = a.grn_id
         WHERE ?1 IS NULL OR g.supplier_id = ?1 GROUP BY a.grn_id",
    )?;
    let rows = st.query_map(params![supplier_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    Ok(rows.collect::<std::result::Result<HashMap<_, _>, _>>()?)
}

/// Matches one party's ledger rows: bills are the rows that raise the balance; GRN bills first take their explicit
/// allocations; every other lowering row (and any payment part not allocated) settles the oldest bills first.
fn match_party(rows: &[&Entry], allocated: &HashMap<String, i64>, today: NaiveDate, tz: &str) -> Result<Matched> {
    let mut bills = Vec::new();
    let mut pool = 0i64;
    let mut spent = 0i64;
    for e in rows {
        if e.raise > 0 {
            let alloc = if e.ref_type == "GRN" {
                allocated.get(&e.ref_number).copied().unwrap_or(0)
            } else {
                0
            };
            spent = spent.saturating_add(alloc);
            bills.push((e, alloc));
        }
        pool = pool.saturating_add(e.lower);
    }
    let (open, unmatched) = fifo(
        &bills.iter().map(|(e, a)| (e.raise, *a)).collect::<Vec<_>>(),
        pool.saturating_sub(spent),
    );
    let mut out = Vec::with_capacity(bills.len());
    for ((e, _), o) in bills.iter().zip(open) {
        let local_date = expiry::local_date(&e.created_at, tz)?;
        let d = NaiveDate::parse_from_str(&local_date, "%Y-%m-%d")
            .map_err(|_| CoreError::Invalid(format!("bad ledger date: {}", e.created_at)))?;
        out.push(OpenBill {
            ref_type: e.ref_type.clone(),
            ref_number: e.ref_number.clone(),
            local_date,
            age_days: (today - d).num_days().max(0),
            amount_paisa: e.raise,
            open_paisa: o,
        });
    }
    Ok(Matched { bills: out, unmatched })
}

fn shop_today(conn: &Connection, now: &str) -> Result<(String, NaiveDate, String)> {
    let tz: String = conn.query_row("SELECT timezone FROM app_settings WHERE id = 1", [], |r| r.get(0))?;
    let today = expiry::local_date(now, &tz)?;
    let d = NaiveDate::parse_from_str(&today, "%Y-%m-%d").map_err(|_| CoreError::Invalid("bad date".into()))?;
    Ok((tz, d, today))
}

fn table_of(party_type: &str) -> Result<&'static str> {
    match party_type {
        "SUPPLIER" => Ok("suppliers"),
        "CUSTOMER" => Ok("customers"),
        _ => Err(CoreError::Invalid("party type must be CUSTOMER or SUPPLIER".into())),
    }
}

/// Supplier ageing (Owner only: payables are cost data) and Customer Credit ageing (`tf_khata_recovery` or Owner).
fn need(u: &AuthUser, party_type: &str) -> Result<()> {
    match party_type {
        "SUPPLIER" => perms::owner(u, "supplier ageing"),
        _ => perms::has(u, tf_khata_recovery, "tf_khata_recovery"),
    }
}

fn ageing(ctx: &CoreContext, u: &AuthUser, party_type: &str, now: &str) -> Result<Ageing> {
    let table = table_of(party_type)?;
    need(u, party_type)?;
    let conn = &ctx.conn;
    let (tz, today, as_of) = shop_today(conn, now)?;
    let all = entries(conn, party_type, None)?;
    let allocated = if party_type == "SUPPLIER" {
        grn_allocations(conn, None)?
    } else {
        HashMap::new()
    };
    let mut by_party: BTreeMap<i64, Vec<&Entry>> = BTreeMap::new();
    for e in &all {
        by_party.entry(e.party_id).or_default().push(e);
    }
    let mut rows = Vec::new();
    for (pid, list) in by_party {
        let m = match_party(&list, &allocated, today, &tz)?;
        let mut buckets = [0i64; 4];
        for b in &m.bills {
            let slot = &mut buckets[age_bucket(b.age_days)];
            *slot = slot.saturating_add(b.open_paisa);
        }
        let total = buckets.iter().fold(m.unmatched, |a, b| a.saturating_add(*b));
        if total == 0 && m.unmatched == 0 && buckets.iter().all(|b| *b == 0) {
            continue;
        }
        let (name, balance): (String, i64) = conn.query_row(
            &format!("SELECT name, current_balance_paisa FROM {table} WHERE id = ?1"),
            params![pid],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        rows.push(AgeingRow {
            party_id: pid,
            party_name: name,
            buckets_paisa: buckets,
            unmatched_paisa: m.unmatched,
            total_paisa: total,
            balance_paisa: balance,
        });
    }
    rows.sort_by(|a, b| {
        a.party_name
            .to_lowercase()
            .cmp(&b.party_name.to_lowercase())
            .then(a.party_id.cmp(&b.party_id))
    });
    let mut sums = [0i64; 4];
    let (mut unmatched, mut total) = (0i64, 0i64);
    for r in &rows {
        for (s, b) in sums.iter_mut().zip(r.buckets_paisa) {
            *s = s.saturating_add(b);
        }
        unmatched = unmatched.saturating_add(r.unmatched_paisa);
        total = total.saturating_add(r.total_paisa);
    }
    Ok(Ageing {
        party_type: party_type.to_string(),
        as_of,
        rows,
        buckets_paisa: sums,
        unmatched_paisa: unmatched,
        total_paisa: total,
    })
}

/// Supplier ageing: open GRNs by age, per supplier. Owner only.
pub fn supplier_ageing(ctx: &CoreContext, u: &AuthUser, now: &str) -> Result<Ageing> {
    ageing(ctx, u, "SUPPLIER", now)
}

/// Customer Credit ageing: open credit bills by age, per customer. Needs `tf_khata_recovery` (or Owner).
pub fn customer_ageing(ctx: &CoreContext, u: &AuthUser, now: &str) -> Result<Ageing> {
    ageing(ctx, u, "CUSTOMER", now)
}

/// The open bills of one party, oldest first, with what is unmatched; same rights as the ageing report.
pub fn open_bills(ctx: &CoreContext, u: &AuthUser, party_type: &str, party_id: i64, now: &str) -> Result<PartyBills> {
    let table = table_of(party_type)?;
    need(u, party_type)?;
    let conn = &ctx.conn;
    let (name, balance): (String, i64) = conn
        .query_row(
            &format!("SELECT name, current_balance_paisa FROM {table} WHERE id = ?1"),
            params![party_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| CoreError::Invalid("party not found".into()))?;
    let (tz, today, as_of) = shop_today(conn, now)?;
    let list = entries(conn, party_type, Some(party_id))?;
    let allocated = if party_type == "SUPPLIER" {
        grn_allocations(conn, Some(party_id))?
    } else {
        HashMap::new()
    };
    let m = match_party(&list.iter().collect::<Vec<_>>(), &allocated, today, &tz)?;
    let total = m.bills.iter().fold(m.unmatched, |a, b| a.saturating_add(b.open_paisa));
    Ok(PartyBills {
        party_type: party_type.to_string(),
        party_id,
        party_name: name,
        as_of,
        bills: m.bills.into_iter().filter(|b| b.open_paisa > 0).collect(),
        unmatched_paisa: m.unmatched,
        total_paisa: total,
        balance_paisa: balance,
    })
}

/// Matches a new SPV to the supplier's open GRNs, oldest first (FIFO default; EA-11). Call inside the posting
/// transaction BEFORE the voucher's own ledger row is appended, so the open amounts are those before this payment.
/// What is left after every open GRN (none, while an SPV may not exceed the payable balance) stays unallocated.
pub(crate) fn allocate_spv(conn: &Connection, env: &Env, voucher_id: i64, supplier_id: i64, amount: i64) -> Result<()> {
    let list = entries(conn, "SUPPLIER", Some(supplier_id))?;
    let allocated = grn_allocations(conn, Some(supplier_id))?;
    // Ages are not needed here; any valid day works.
    let day = NaiveDate::from_ymd_opt(2000, 1, 1).ok_or_else(|| CoreError::Invalid("bad date".into()))?;
    let tz: String = conn.query_row("SELECT timezone FROM app_settings WHERE id = 1", [], |r| r.get(0))?;
    let m = match_party(&list.iter().collect::<Vec<_>>(), &allocated, day, &tz)?;
    let mut left = amount;
    for b in m.bills.iter().filter(|b| b.ref_type == "GRN" && b.open_paisa > 0) {
        if left <= 0 {
            break;
        }
        let take = b.open_paisa.min(left);
        let grn_id: i64 = conn.query_row(
            "SELECT id FROM grns WHERE grn_number = ?1 AND supplier_id = ?2",
            params![b.ref_number, supplier_id],
            |r| r.get(0),
        )?;
        let id = next_id(conn, "supplier_payment_allocations", env.counter_id)?;
        conn.execute(
            "INSERT INTO supplier_payment_allocations(id, voucher_id, grn_id, amount_paisa) VALUES (?1, ?2, ?3, ?4)",
            params![id, voucher_id, grn_id, take],
        )?;
        left -= take;
    }
    Ok(())
}
