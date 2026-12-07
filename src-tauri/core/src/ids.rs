//! Counter-ranged ids and document numbers (Blueprint 1.2).
//! `id = ((counter_no - 1) << 40) | local_seq`; counter 1 yields plain small ids.
use crate::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};

pub const COUNTER_SHIFT: u32 = 40;
const MAX_LOCAL: i64 = (1i64 << COUNTER_SHIFT) - 1;

/// Tables that receive Rust-allocated ids (whitelist: table names are interpolated into SQL).
pub const ID_TABLES: &[&str] = &[
    "users",
    "customers",
    "suppliers",
    "medicines",
    "medicine_barcodes",
    "discount_rules",
    "prescription_kits",
    "prescription_kit_items",
    "purchase_orders",
    "po_items",
    "grns",
    "grn_items",
    "stock_batches",
    "stock_movements",
    "batch_recalls",
    "supplier_returns",
    "supplier_return_items",
    "supplier_claim_settlements",
    "stock_writeoffs",
    "cycle_counts",
    "cycle_count_items",
    "shifts",
    "held_bills",
    "sales_invoices",
    "invoice_payments",
    "sales_items",
    "patient_refill_schedules",
    "narcotics_register",
    "customer_returns",
    "customer_return_items",
    "ledger_vouchers",
    "party_ledger_entries",
    "supplier_payment_allocations",
    "receipt_reprints",
    "chain_anchors",
    "audit_log",
    "backup_logs",
    "offline_job_queue",
    "recovery_challenges",
    "salt_interactions",
];

pub fn compose_id(counter_no: i64, local_seq: i64) -> Result<i64> {
    if counter_no < 1 || !(1..=MAX_LOCAL).contains(&local_seq) {
        return Err(CoreError::Invalid("id out of range".into()));
    }
    Ok(((counter_no - 1) << COUNTER_SHIFT) | local_seq)
}

pub fn split_id(id: i64) -> (i64, i64) {
    ((id >> COUNTER_SHIFT) + 1, id & MAX_LOCAL)
}

/// Next free id in this counter's range. Call inside the posting transaction (single writer).
pub fn next_id(conn: &Connection, table: &str, counter_no: i64) -> Result<i64> {
    if !ID_TABLES.contains(&table) {
        return Err(CoreError::Invalid(format!("table not id-allocated: {table}")));
    }
    let lo = compose_id(counter_no, 1)? - 1;
    let hi = lo + MAX_LOCAL + 1;
    let max: Option<i64> = conn.query_row(
        &format!("SELECT MAX(id) FROM {table} WHERE id > ?1 AND id < ?2"),
        params![lo, hi],
        |r| r.get(0),
    )?;
    compose_id(counter_no, max.map_or(1, |m| (m - lo) + 1))
}

/// Minimum digit width per document type.
fn width(doc_type: &str) -> usize {
    match doc_type {
        "PO" => 3,
        "CUST" | "SUP" | "MED" | "KIT" => 4,
        _ => 6,
    }
}

pub const DOC_TYPES: &[&str] = &[
    "INV",
    "RET-INV",
    "GRN",
    "GRN-OPENING",
    "RET-GP",
    "WO",
    "CRV",
    "SPV",
    "EXP",
    "HOLD",
    "CNT",
    "PO",
    "CUST",
    "SUP",
    "MED",
    "KIT",
];

/// `INV-000123` on C1, `INV-C2-000123` on other counters.
pub fn format_doc(doc_type: &str, counter_code: &str, seq: i64) -> String {
    let w = width(doc_type);
    if counter_code == "C1" {
        format!("{doc_type}-{seq:0w$}")
    } else {
        format!("{doc_type}-{counter_code}-{seq:0w$}")
    }
}

/// Reserves the next document number. Call inside the posting transaction.
pub fn next_doc_number(conn: &Connection, counter_id: i64, counter_code: &str, doc_type: &str) -> Result<String> {
    if !DOC_TYPES.contains(&doc_type) {
        return Err(CoreError::Invalid(format!("unknown document type: {doc_type}")));
    }
    conn.execute(
        "INSERT OR IGNORE INTO doc_sequences(counter_id, doc_type, next_seq) VALUES (?1, ?2, 1)",
        params![counter_id, doc_type],
    )?;
    let seq: i64 = conn.query_row(
        "SELECT next_seq FROM doc_sequences WHERE counter_id = ?1 AND doc_type = ?2",
        params![counter_id, doc_type],
        |r| r.get(0),
    )?;
    conn.execute(
        "UPDATE doc_sequences SET next_seq = next_seq + 1 WHERE counter_id = ?1 AND doc_type = ?2",
        params![counter_id, doc_type],
    )?;
    Ok(format_doc(doc_type, counter_code, seq))
}

#[derive(Debug, PartialEq, Eq)]
pub struct DocRef {
    pub doc_type: String,
    pub counter_code: String,
    pub seq: i64,
}

/// Parses `PO-104`, `INV-C2-000123`, `RET-INV-000007` (Omni-Bar reference jumps).
pub fn parse_doc_ref(s: &str) -> Option<DocRef> {
    let up = s.trim().to_ascii_uppercase();
    let parts: Vec<&str> = up.split('-').collect();
    if parts.len() < 2 {
        return None;
    }
    let seq: i64 = parts[parts.len() - 1].parse().ok()?;
    let mut rest = &parts[..parts.len() - 1];
    let mut counter_code = "C1".to_string();
    if rest.len() >= 2 {
        let last = rest[rest.len() - 1];
        if last.len() >= 2 && last.starts_with('C') && last[1..].chars().all(|c| c.is_ascii_digit()) {
            counter_code = last.to_string();
            rest = &rest[..rest.len() - 1];
        }
    }
    let doc_type = rest.join("-");
    DOC_TYPES.contains(&doc_type.as_str()).then_some(DocRef {
        doc_type,
        counter_code,
        seq,
    })
}

/// Highest sequence already used for a doc type (diagnostics / tests).
pub fn peek_next_seq(conn: &Connection, counter_id: i64, doc_type: &str) -> Result<i64> {
    let v: Option<i64> = conn
        .query_row(
            "SELECT next_seq FROM doc_sequences WHERE counter_id = ?1 AND doc_type = ?2",
            params![counter_id, doc_type],
            |r| r.get(0),
        )
        .optional()?;
    Ok(v.unwrap_or(1))
}
