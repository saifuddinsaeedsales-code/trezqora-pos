//! Chained party ledger (Blueprint 1.4, 4 TM01/TF01). Sign convention (schema 15): SUPPLIER balance =
//! SUM(credit - debit) (payable +), CUSTOMER balance = SUM(debit - credit) (receivable +). The balance columns on
//! `suppliers` / `customers` are caches updated in the same transaction.
use crate::audit::Env;
use crate::chain::{next_link, row_hash, FieldVal};
use crate::ids::next_id;
use crate::{CoreError, Result};
use rusqlite::{params, Connection};

pub struct PartyEntry<'a> {
    pub party_type: &'a str,
    pub party_id: i64,
    pub ref_type: &'a str,
    pub ref_number: &'a str,
    pub debit_paisa: i64,
    pub credit_paisa: i64,
}

/// Appends one chained ledger row and updates the party's balance cache. Call inside the posting transaction.
pub fn append(conn: &Connection, env: &Env, e: &PartyEntry<'_>, now: &str) -> Result<i64> {
    if e.debit_paisa < 0 || e.credit_paisa < 0 || (e.debit_paisa == 0) == (e.credit_paisa == 0) {
        return Err(CoreError::Invalid("a ledger entry needs exactly one positive side".into()));
    }
    let (table_cache, delta) = match e.party_type {
        "SUPPLIER" => ("suppliers", e.credit_paisa - e.debit_paisa),
        "CUSTOMER" => ("customers", e.debit_paisa - e.credit_paisa),
        _ => return Err(CoreError::Invalid("party type must be SUPPLIER or CUSTOMER".into())),
    };
    let table = "party_ledger_entries";
    let link = next_link(conn, &env.chain_key, table, env.counter_id, &env.counter_code)?;
    let fields = [
        FieldVal::text(e.party_type),
        FieldVal::Int(e.party_id),
        FieldVal::text(e.ref_type),
        FieldVal::text(e.ref_number),
        FieldVal::Int(e.debit_paisa),
        FieldVal::Int(e.credit_paisa),
        FieldVal::text(now),
    ];
    let hash = row_hash(&env.chain_key, &link.prev_hash, table, env.counter_id, link.chain_seq, &fields)?;
    let id = next_id(conn, table, env.counter_id)?;
    conn.execute(
        "INSERT INTO party_ledger_entries(id, counter_id, chain_seq, party_type, party_id, ref_type, ref_number, debit_paisa,
            credit_paisa, prev_hash, row_hash, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            id,
            env.counter_id,
            link.chain_seq,
            e.party_type,
            e.party_id,
            e.ref_type,
            e.ref_number,
            e.debit_paisa,
            e.credit_paisa,
            link.prev_hash,
            hash,
            now
        ],
    )?;
    let cur: i64 = conn.query_row(
        &format!("SELECT current_balance_paisa FROM {table_cache} WHERE id = ?1"),
        params![e.party_id],
        |r| r.get(0),
    )?;
    let next = cur
        .checked_add(delta)
        .ok_or_else(|| CoreError::Invalid("balance is too large".into()))?;
    conn.execute(
        &format!("UPDATE {table_cache} SET current_balance_paisa = ?1 WHERE id = ?2"),
        params![next, e.party_id],
    )?;
    Ok(id)
}

/// Balance recomputed from the ledger (the Verifier compares it with the cache).
pub fn supplier_balance_from_ledger(conn: &Connection, supplier_id: i64) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(credit_paisa - debit_paisa), 0) FROM party_ledger_entries WHERE party_type = 'SUPPLIER' AND party_id = ?1",
        params![supplier_id],
        |r| r.get(0),
    )?)
}
