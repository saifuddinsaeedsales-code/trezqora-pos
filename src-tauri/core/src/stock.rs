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
    append_narcotics(
        conn,
        env,
        &NarcoticsEntry {
            entry_type: "RECEIPT",
            medicine_id: n.medicine_id,
            batch_id: n.batch_id,
            qty_in_ea: n.qty_in_ea,
            qty_out_ea: 0,
            ref_number: n.ref_number,
            user_id: n.user_id,
        },
        now,
    )
}

/// Non-sale narcotics row (RECEIPT, SUPPLIER_RETURN, WRITEOFF, ADJUSTMENT); patient fields stay empty.
pub struct NarcoticsEntry<'a> {
    pub entry_type: &'a str,
    pub medicine_id: i64,
    pub batch_id: i64,
    pub qty_in_ea: i64,
    pub qty_out_ea: i64,
    pub ref_number: &'a str,
    pub user_id: i64,
}

pub fn append_narcotics(conn: &Connection, env: &Env, n: &NarcoticsEntry<'_>, now: &str) -> Result<i64> {
    if n.entry_type == "SALE" {
        return Err(CoreError::Invalid("sale rows need patient details".into()));
    }
    write_narcotics(conn, env, n, &PatientRef::default(), now)
}

/// Patient / prescription details required on a narcotics `SALE` row (Blueprint 4 Controlled Drug Guard).
#[derive(Default)]
pub struct PatientRef<'a> {
    pub name: &'a str,
    pub id_phone: &'a str,
    pub doctor: &'a str,
    pub prescription_ref: &'a str,
}

/// Chained narcotics `SALE` row for one batch of a controlled drug sold at the counter.
pub fn append_narcotics_sale(conn: &Connection, env: &Env, n: &NarcoticsEntry<'_>, p: &PatientRef<'_>, now: &str) -> Result<i64> {
    if n.entry_type != "SALE" {
        return Err(CoreError::Invalid("not a sale row".into()));
    }
    if [p.name, p.id_phone, p.doctor, p.prescription_ref]
        .iter()
        .any(|v| v.trim().is_empty())
    {
        return Err(CoreError::Invalid(
            "controlled drug: enter patient name, phone/CNIC, doctor and prescription ref".into(),
        ));
    }
    write_narcotics(conn, env, n, p, now)
}

fn write_narcotics(conn: &Connection, env: &Env, n: &NarcoticsEntry<'_>, p: &PatientRef<'_>, now: &str) -> Result<i64> {
    let table = "narcotics_register";
    let link = next_link(conn, &env.chain_key, table, env.counter_id, &env.counter_code)?;
    let fields = [
        FieldVal::text(n.entry_type),
        FieldVal::Int(n.medicine_id),
        FieldVal::Int(n.batch_id),
        FieldVal::Int(n.qty_in_ea),
        FieldVal::Int(n.qty_out_ea),
        FieldVal::text(n.ref_number),
        FieldVal::text(p.name),
        FieldVal::text(p.id_phone),
        FieldVal::text(p.doctor),
        FieldVal::text(p.prescription_ref),
        FieldVal::Int(n.user_id),
        FieldVal::text(now),
    ];
    let hash = row_hash(&env.chain_key, &link.prev_hash, table, env.counter_id, link.chain_seq, &fields)?;
    let id = next_id(conn, table, env.counter_id)?;
    conn.execute(
        "INSERT INTO narcotics_register(id, counter_id, chain_seq, entry_type, medicine_id, batch_id, qty_in_ea, qty_out_ea, ref_number,
            patient_name, patient_id_phone, doctor_name, prescription_ref, created_by, prev_hash, row_hash, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        params![
            id,
            env.counter_id,
            link.chain_seq,
            n.entry_type,
            n.medicine_id,
            n.batch_id,
            n.qty_in_ea,
            n.qty_out_ea,
            n.ref_number,
            p.name,
            p.id_phone,
            p.doctor,
            p.prescription_ref,
            n.user_id,
            link.prev_hash,
            hash,
            now
        ],
    )?;
    Ok(id)
}

/// Whether a medicine is a controlled drug (narcotics register rows are required).
pub fn is_controlled(conn: &Connection, medicine_id: i64) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT is_controlled_drug FROM medicines WHERE id = ?1",
        params![medicine_id],
        |r| r.get::<_, i64>(0),
    )? == 1)
}
