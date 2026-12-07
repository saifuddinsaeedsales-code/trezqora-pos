//! Chained stock and narcotics appends (Blueprint 1.4, 1.5). `stock_movements` is the append-only truth;
//! `stock_batches.remaining_ea` is a cache updated in the same transaction and never allowed below zero locally.
use crate::audit::Env;
use crate::chain::{next_link, row_hash, FieldVal};
use crate::ids::next_id;
use crate::{CoreError, Result};
use rusqlite::{params, Connection};

pub struct MovementInput<'a> {
    pub batch_id: i64,
    pub medicine_id: i64,
    pub movement_type: &'a str,
    pub qty_ea: i64,
    pub ref_type: &'a str,
    pub ref_number: &'a str,
    pub user_id: i64,
}

/// Appends one chained movement and updates the batch cache. Call inside the posting transaction.
pub fn append_movement(conn: &Connection, env: &Env, m: &MovementInput<'_>, now: &str) -> Result<i64> {
    if m.qty_ea == 0 {
        return Err(CoreError::Invalid("a stock movement cannot be zero".into()));
    }
    let current: i64 = conn.query_row("SELECT remaining_ea FROM stock_batches WHERE id = ?1", params![m.batch_id], |r| {
        r.get(0)
    })?;
    let next = current
        .checked_add(m.qty_ea)
        .ok_or_else(|| CoreError::Invalid("stock quantity is too large".into()))?;
    if next < 0 {
        return Err(CoreError::Invalid("not enough stock in this batch".into()));
    }
    let table = "stock_movements";
    let link = next_link(conn, &env.chain_key, table, env.counter_id, &env.counter_code)?;
    let fields = [
        FieldVal::Int(m.batch_id),
        FieldVal::Int(m.medicine_id),
        FieldVal::text(m.movement_type),
        FieldVal::Int(m.qty_ea),
        FieldVal::text(m.ref_type),
        FieldVal::text(m.ref_number),
        FieldVal::Int(m.user_id),
        FieldVal::text(now),
    ];
    let hash = row_hash(&env.chain_key, &link.prev_hash, table, env.counter_id, link.chain_seq, &fields)?;
    let id = next_id(conn, table, env.counter_id)?;
    conn.execute(
        "INSERT INTO stock_movements(id, counter_id, chain_seq, batch_id, medicine_id, movement_type, qty_ea, ref_type, ref_number,
            user_id, prev_hash, row_hash, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            id,
            env.counter_id,
            link.chain_seq,
            m.batch_id,
            m.medicine_id,
            m.movement_type,
            m.qty_ea,
            m.ref_type,
            m.ref_number,
            m.user_id,
            link.prev_hash,
            hash,
            now
        ],
    )?;
    conn.execute(
        "UPDATE stock_batches SET remaining_ea = ?1 WHERE id = ?2",
        params![next, m.batch_id],
    )?;
    Ok(id)
}

pub struct NarcoticsReceipt<'a> {
    pub medicine_id: i64,
    pub batch_id: i64,
    pub qty_in_ea: i64,
    pub ref_number: &'a str,
    pub user_id: i64,
}

/// Appends a chained narcotics `RECEIPT` row (controlled drug received into stock).
pub fn append_narcotics_receipt(conn: &Connection, env: &Env, n: &NarcoticsReceipt<'_>, now: &str) -> Result<i64> {
    let NarcoticsReceipt {
        medicine_id,
        batch_id,
        qty_in_ea,
        ref_number,
        user_id,
    } = *n;
    let table = "narcotics_register";
    let link = next_link(conn, &env.chain_key, table, env.counter_id, &env.counter_code)?;
    let fields = [
        FieldVal::text("RECEIPT"),
        FieldVal::Int(medicine_id),
        FieldVal::Int(batch_id),
        FieldVal::Int(qty_in_ea),
        FieldVal::Int(0),
        FieldVal::text(ref_number),
        FieldVal::text(""),
        FieldVal::text(""),
        FieldVal::text(""),
        FieldVal::text(""),
        FieldVal::Int(user_id),
        FieldVal::text(now),
    ];
    let hash = row_hash(&env.chain_key, &link.prev_hash, table, env.counter_id, link.chain_seq, &fields)?;
    let id = next_id(conn, table, env.counter_id)?;
    conn.execute(
        "INSERT INTO narcotics_register(id, counter_id, chain_seq, entry_type, medicine_id, batch_id, qty_in_ea, qty_out_ea, ref_number,
            created_by, prev_hash, row_hash, created_at)
         VALUES (?1, ?2, ?3, 'RECEIPT', ?4, ?5, ?6, 0, ?7, ?8, ?9, ?10, ?11)",
        params![
            id,
            env.counter_id,
            link.chain_seq,
            medicine_id,
            batch_id,
            qty_in_ea,
            ref_number,
            user_id,
            link.prev_hash,
            hash,
            now
        ],
    )?;
    Ok(id)
}
