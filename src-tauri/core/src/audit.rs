//! Black-box audit trail: every entry is a link in the keyed hash chain.
use crate::chain::{next_link, row_hash, ChainKey, FieldVal};
use crate::ids::next_id;
use crate::Result;
use rusqlite::{params, Connection};

/// Chain identity of the counter that is writing.
pub struct Env {
    pub chain_key: ChainKey,
    pub counter_id: i64,
    pub counter_code: String,
}

/// Appends an audit row. Call inside the caller's transaction. Returns the new row id.
pub fn log(
    conn: &Connection,
    env: &Env,
    event_type: &str,
    user_id: Option<i64>,
    reference_code: &str,
    details: &str,
    now: &str,
) -> Result<i64> {
    let link = next_link(conn, &env.chain_key, "audit_log", env.counter_id, &env.counter_code)?;
    let fields = [
        FieldVal::text(event_type),
        FieldVal::opt_int(user_id),
        FieldVal::text(reference_code),
        FieldVal::text(details),
        FieldVal::text(now),
    ];
    let hash = row_hash(
        &env.chain_key,
        &link.prev_hash,
        "audit_log",
        env.counter_id,
        link.chain_seq,
        &fields,
    )?;
    let id = next_id(conn, "audit_log", env.counter_id)?;
    conn.execute(
        "INSERT INTO audit_log(id, counter_id, chain_seq, event_type, user_id, reference_code, details, prev_hash, row_hash, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            id,
            env.counter_id,
            link.chain_seq,
            event_type,
            user_id,
            reference_code,
            details,
            link.prev_hash,
            hash,
            now
        ],
    )?;
    Ok(id)
}

/// Before/after list for master-data change logs (M4): "version N -> N+1", then `field: old -> new` for each
/// field whose value really changed, joined by "; ". Text is quoted with Rust's debug escaping, so a ";", "->"
/// or quote inside a value cannot look like another field.
pub(crate) struct Changes(Vec<String>);

impl Changes {
    pub(crate) fn new(old_version: i64) -> Self {
        Changes(vec![format!("version {} -> {}", old_version, old_version + 1)])
    }
    pub(crate) fn text(&mut self, field: &str, old: &str, new: &str) {
        if old != new {
            self.0.push(format!("{field}: {old:?} -> {new:?}"));
        }
    }
    pub(crate) fn int(&mut self, field: &str, old: i64, new: i64) {
        if old != new {
            self.0.push(format!("{field}: {old} -> {new}"));
        }
    }
    pub(crate) fn flag(&mut self, field: &str, old: bool, new: bool) {
        if old != new {
            self.0.push(format!("{field}: {old} -> {new}"));
        }
    }
    /// Optional id: empty shows as `none`.
    pub(crate) fn opt_id(&mut self, field: &str, old: Option<i64>, new: Option<i64>) {
        if old != new {
            let show = |v: Option<i64>| v.map_or_else(|| "none".to_string(), |i| i.to_string());
            self.0.push(format!("{field}: {} -> {}", show(old), show(new)));
        }
    }
    pub(crate) fn details(&self) -> String {
        self.0.join("; ")
    }
}
