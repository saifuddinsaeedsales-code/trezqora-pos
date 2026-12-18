//! LAN sync (Blueprint 1.7). Capture is done by the 5.2.2 triggers into `lan_sync_outbox`; this module moves
//! outbox rows between counters and applies them. Topology is a star: secondaries push their own rows to the
//! primary and pull everything else from it; the primary relays what it applied so every counter converges.
//! Chained rows keep their original counter id, chain seq and hashes, so chains never fork.
use crate::app::{load_secret, CoreContext};
use crate::audit;
use crate::lan::{self, LanKeys, ReplayGuard};
use crate::{CoreError, Result};
use rusqlite::types::{Value, ValueRef};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Map;
use std::collections::HashMap;

pub const BATCH: i64 = 500;

/// Synced tables in a foreign-key-safe order (used for the first backfill).
pub const SYNCED: &[&str] = &[
    "users",
    "suppliers",
    "customers",
    "medicines",
    "medicine_barcodes",
    "discount_rules",
    "salt_interactions",
    "prescription_kits",
    "prescription_kit_items",
    "purchase_orders",
    "po_items",
    "grns",
    "grn_items",
    "stock_batches",
    "batch_recalls",
    "shifts",
    "supplier_returns",
    "supplier_return_items",
    "supplier_claim_settlements",
    "stock_writeoffs",
    "cycle_counts",
    "cycle_count_items",
    "sales_invoices",
    "invoice_payments",
    "sales_items",
    "stock_movements",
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
];

/// Insert-only tables: an existing row is never touched again.
const APPEND_ONLY: &[&str] = &[
    "grns",
    "grn_items",
    "stock_movements",
    "supplier_returns",
    "supplier_return_items",
    "supplier_claim_settlements",
    "stock_writeoffs",
    "invoice_payments",
    "narcotics_register",
    "customer_returns",
    "customer_return_items",
    "ledger_vouchers",
    "party_ledger_entries",
    "supplier_payment_allocations",
    "receipt_reprints",
    "chain_anchors",
    "audit_log",
];

/// Master data authored on the primary only (Blueprint 1.7). Rows for these pushed by a secondary are ignored.
const PRIMARY_ONLY: &[&str] = &[
    "users",
    "suppliers",
    "medicines",
    "medicine_barcodes",
    "discount_rules",
    "salt_interactions",
    "prescription_kits",
    "prescription_kit_items",
    "app_settings",
];

/// Editable child rows whose deletion is synced (`{"id":..,"_deleted":1}`).
const DELETABLE: &[&str] = &["medicine_barcodes", "salt_interactions", "prescription_kit_items", "po_items"];

/// Per-counter cache columns and local login state: never sent, receivers keep or recompute their own.
const LOCAL_COLS: &[(&str, &str)] = &[
    ("users", "failed_attempts"),
    ("users", "lockout_level"),
    ("users", "locked_until"),
    ("users", "last_login_at"),
    ("customers", "current_balance_paisa"),
    ("suppliers", "current_balance_paisa"),
    ("stock_batches", "remaining_ea"),
    ("sales_items", "returned_ea"),
];

/// Shop-wide settings that sync. Printer, backup paths, cloud credentials and the FBR POS id stay per counter.
pub const SETTINGS: &[&str] = &[
    "pharmacy_name",
    "pharmacy_address",
    "pharmacy_phone",
    "drap_license_no",
    "ntn_strn",
    "drap_2d_enabled",
    "fbr_pos_enabled",
    "srb_tax_enabled",
    "default_tax_bp",
    "tax_inclusive",
    "timezone",
    "receipt_header",
    "receipt_footer",
    "receipt_language",
];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct OutRow {
    pub id: i64,
    pub origin: i64,
    pub table: String,
    pub entity_id: i64,
    pub op: String,
    pub version: i64,
    pub payload: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct CounterInfo {
    pub id: i64,
    pub counter_code: String,
    pub machine_id: String,
    pub counter_name: String,
    pub is_primary: bool,
    pub is_active: bool,
    pub paired_at: Option<String>,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct PushRequest {
    pub rows: Vec<OutRow>,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct PushReply {
    pub acked_up_to: i64,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct PullRequest {
    pub after_id: i64,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct PullReply {
    pub rows: Vec<OutRow>,
    pub counters: Vec<CounterInfo>,
    pub more: bool,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApplyStats {
    pub applied: usize,
    pub skipped: usize,
    pub ignored_primary_only: usize,
    /// Rows put in `lan_sync_quarantine` (conflict, invalid, or depending on a held row).
    pub held: usize,
    /// Medicines/barcodes changed: the in-memory search index must be reloaded.
    pub master_changed: bool,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    pub pushed: usize,
    pub pulled: usize,
    pub applied: ApplyStats,
}

// ---------------------------------------------------------------------------------------------------------------
// Local switches

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LanLocal {
    pub self_counter_id: i64,
    pub lan_enabled: bool,
    pub listen_lan: bool,
    pub lan_port: i64,
    pub is_primary: bool,
}

pub fn lan_local(conn: &Connection) -> Result<LanLocal> {
    Ok(conn.query_row(
        "SELECT l.self_counter_id, l.lan_enabled, l.listen_lan, l.lan_port, c.is_primary
         FROM lan_local l JOIN counters c ON c.id = l.self_counter_id WHERE l.id = 1",
        [],
        |r| {
            Ok(LanLocal {
                self_counter_id: r.get(0)?,
                lan_enabled: r.get::<_, i64>(1)? == 1,
                listen_lan: r.get::<_, i64>(2)? == 1,
                lan_port: r.get(3)?,
                is_primary: r.get::<_, i64>(4)? == 1,
            })
        },
    )?)
}

/// Owner switch (Owner PIN, audit-logged): let paired counters reach this primary's sync server over the network.
/// Off (default) keeps the server on 127.0.0.1. The app restarts the listener after this call.
pub fn set_listen_lan(ctx: &CoreContext, u: &crate::auth::AuthUser, owner_pin: &str, on: bool, port: i64, now: &str) -> Result<()> {
    crate::perms::owner_write_in(ctx, u, crate::entitlement::Module::MultiCounter, "LAN settings")?;
    if !(1024..=65535).contains(&port) {
        return Err(CoreError::Invalid("port must be 1024 to 65535".into()));
    }
    crate::db::posting(
        &ctx.conn,
        &ctx.env,
        now,
        |e| matches!(e, CoreError::Auth(_)),
        || {
            crate::auth::approve_with_owner_pin(
                &ctx.conn,
                &ctx.env,
                u.id,
                owner_pin,
                "LAN_LISTEN",
                if on { "ON" } else { "OFF" },
                now,
            )?;
            ctx.conn.execute(
                "UPDATE lan_local SET listen_lan = ?1, lan_port = ?2 WHERE id = 1",
                params![on as i64, port],
            )?;
            audit::log(
                &ctx.conn,
                &ctx.env,
                "LAN_LISTEN_SET",
                Some(u.id),
                "",
                &format!("listen_lan={} port={port}", on as i64),
                now,
            )?;
            Ok(())
        },
    )
}

// ---------------------------------------------------------------------------------------------------------------
// Column metadata

struct Meta {
    cache: HashMap<String, Vec<String>>,
}

impl Meta {
    fn new() -> Self {
        Meta { cache: HashMap::new() }
    }
    /// Synced columns of a whitelisted table: ordinary (not generated), not BLOB, not per-counter local.
    fn cols(&mut self, conn: &Connection, table: &str) -> Result<&Vec<String>> {
        if !self.cache.contains_key(table) {
            if !SYNCED.contains(&table) {
                return Err(CoreError::Invalid(format!("not a synced table: {table}")));
            }
            let mut st = conn.prepare(&format!("PRAGMA table_xinfo({table})"))?;
            let rows = st.query_map([], |r| Ok((r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(6)?)))?;
            let mut out = Vec::new();
            for row in rows {
                let (name, ty, hidden) = row?;
                if hidden != 0 || ty.eq_ignore_ascii_case("BLOB") || LOCAL_COLS.contains(&(table, name.as_str())) {
                    continue;
                }
                out.push(name);
            }
            self.cache.insert(table.to_string(), out);
        }
        self.cache.get(table).ok_or_else(|| CoreError::Invalid("column cache".into()))
    }
}

fn json_from_ref(v: ValueRef<'_>) -> Result<serde_json::Value> {
    Ok(match v {
        ValueRef::Null => serde_json::Value::Null,
        ValueRef::Integer(i) => serde_json::Value::from(i),
        ValueRef::Text(t) => serde_json::Value::from(String::from_utf8_lossy(t).into_owned()),
        _ => return Err(CoreError::Invalid("unsupported value in a synced column".into())),
    })
}

fn sql_from_json(v: &serde_json::Value) -> Result<Value> {
    Ok(match v {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(b) => Value::Integer(*b as i64),
        serde_json::Value::Number(n) => Value::Integer(
            n.as_i64()
                .ok_or_else(|| CoreError::Invalid("sync payload holds a non-integer number".into()))?,
        ),
        serde_json::Value::String(s) => Value::Text(s.clone()),
        _ => return Err(CoreError::Invalid("sync payload holds a nested value".into())),
    })
}

fn int_of(obj: &Map<String, serde_json::Value>, k: &str) -> Option<i64> {
    obj.get(k).and_then(|v| v.as_i64())
}

// ---------------------------------------------------------------------------------------------------------------
// Backfill (first enable on the primary)

/// Turns capture on. The first time, every existing synced row is queued in FK-safe order so a new counter
/// receives the whole shop. Closed shifts go out first as OPEN (the sale guard needs an open shift on the
/// receiver), then as their final closed state after the rows that belong to them.
pub fn ensure_enabled(conn: &Connection) -> Result<()> {
    let enabled: i64 = conn.query_row("SELECT lan_enabled FROM lan_local WHERE id = 1", [], |r| r.get(0))?;
    if enabled == 1 {
        return Ok(());
    }
    let self_id: i64 = conn.query_row("SELECT self_counter_id FROM lan_local WHERE id = 1", [], |r| r.get(0))?;
    let mut meta = Meta::new();
    let mut ins = conn.prepare(
        "INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    let mut closed_shifts: Vec<(i64, i64, String)> = Vec::new();
    for table in SYNCED {
        let cols = meta.cols(conn, table)?.clone();
        let has_counter = cols.iter().any(|c| c == "counter_id");
        let mut st = conn.prepare(&format!("SELECT {} FROM {table} ORDER BY id", cols.join(", ")))?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let mut obj = Map::new();
            for (i, c) in cols.iter().enumerate() {
                obj.insert(c.clone(), json_from_ref(r.get_ref(i)?)?);
            }
            let id = int_of(&obj, "id").ok_or_else(|| CoreError::Invalid("row without id".into()))?;
            let origin = if has_counter {
                int_of(&obj, "counter_id").unwrap_or(self_id)
            } else {
                self_id
            };
            let version = int_of(&obj, "entity_version").unwrap_or(1);
            if *table == "shifts" && obj.get("status").and_then(|v| v.as_str()) != Some("OPEN") {
                closed_shifts.push((id, origin, serde_json::to_string(&obj)?));
                for k in ["closed_at", "chain_seq", "prev_hash", "row_hash"] {
                    obj.insert(k.into(), serde_json::Value::Null);
                }
                obj.insert("status".into(), serde_json::Value::from("OPEN"));
            }
            ins.execute(params![origin, table, id, "INSERT", version, serde_json::to_string(&obj)?])?;
        }
    }
    for (id, origin, payload) in closed_shifts {
        ins.execute(params![origin, "shifts", id, "UPDATE", 1, payload])?;
    }
    let mut obj = Map::new();
    {
        let mut st = conn.prepare(&format!("SELECT {} FROM app_settings WHERE id = 1", SETTINGS.join(", ")))?;
        let mut rows = st.query([])?;
        if let Some(r) = rows.next()? {
            for (i, c) in SETTINGS.iter().enumerate() {
                obj.insert((*c).to_string(), json_from_ref(r.get_ref(i)?)?);
            }
        }
    }
    if !obj.is_empty() {
        ins.execute(params![self_id, "app_settings", 1, "UPDATE", 1, serde_json::to_string(&obj)?])?;
    }
    conn.execute("UPDATE lan_local SET lan_enabled = 1 WHERE id = 1", [])?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------
// Apply

fn is_primary_counter(conn: &Connection, id: i64) -> Result<bool> {
    Ok(conn
        .query_row("SELECT is_primary FROM counters WHERE id = ?1", params![id], |r| r.get::<_, i64>(0))
        .optional()?
        == Some(1))
}

fn bump(conn: &Connection, sql: &str, delta: i64, id: i64) -> Result<()> {
    conn.execute(sql, params![delta, id])?;
    Ok(())
}

/// Applies one row. Returns true when something changed locally.
fn apply_one(conn: &Connection, meta: &mut Meta, row: &OutRow, from_secondary: bool, stats: &mut ApplyStats) -> Result<bool> {
    let table = row.table.as_str();
    if from_secondary && PRIMARY_ONLY.contains(&table) {
        stats.ignored_primary_only += 1;
        return Ok(false);
    }
    let obj: Map<String, serde_json::Value> = serde_json::from_str(&row.payload)?;
    if table == "app_settings" {
        let keys: Vec<&str> = SETTINGS.iter().copied().filter(|k| obj.contains_key(*k)).collect();
        if keys.is_empty() {
            return Ok(false);
        }
        let set = keys
            .iter()
            .enumerate()
            .map(|(i, k)| format!("{k} = ?{}", i + 1))
            .collect::<Vec<_>>()
            .join(", ");
        let vals = keys
            .iter()
            .map(|k| obj.get(*k).map(sql_from_json).unwrap_or(Ok(Value::Null)))
            .collect::<Result<Vec<_>>>()?;
        conn.execute(&format!("UPDATE app_settings SET {set} WHERE id = 1"), params_from_iter(vals))?;
        return Ok(true);
    }
    let cols = meta.cols(conn, table)?.clone();
    let id = int_of(&obj, "id").ok_or_else(|| CoreError::Invalid(format!("{table} row without id")))?;
    if id != row.entity_id {
        return Err(CoreError::Invalid(format!("{table} row id mismatch")));
    }
    if obj.get("_deleted").and_then(|v| v.as_i64()) == Some(1) {
        if !DELETABLE.contains(&table) {
            return Err(CoreError::Invalid(format!("{table} rows cannot be deleted by sync")));
        }
        return Ok(conn.execute(&format!("DELETE FROM {table} WHERE id = ?1"), params![id])? > 0);
    }
    for k in obj.keys() {
        if !cols.iter().any(|c| c == k) {
            return Err(CoreError::Invalid(format!("unknown column {k} for {table}")));
        }
    }
    // A counter may only author rows of its own chain.
    if let Some(cid) = int_of(&obj, "counter_id") {
        if cid != row.origin {
            return Err(CoreError::Invalid(format!(
                "{table} {id} claims counter {cid} but came from {}",
                row.origin
            )));
        }
    }
    let present: Vec<&String> = cols.iter().filter(|c| obj.contains_key(c.as_str())).collect();
    let vals = |names: &[&String]| -> Result<Vec<Value>> {
        names
            .iter()
            .map(|c| obj.get(c.as_str()).map(sql_from_json).unwrap_or(Ok(Value::Null)))
            .collect()
    };
    let exists: bool = conn
        .query_row(&format!("SELECT 1 FROM {table} WHERE id = ?1"), params![id], |_| Ok(()))
        .optional()?
        .is_some();
    if table == "medicines" || table == "medicine_barcodes" {
        stats.master_changed = true;
    }
    if !exists {
        let mut names: Vec<String> = present.iter().map(|s| s.to_string()).collect();
        let mut v = vals(&present)?;
        if table == "stock_batches" {
            names.push("remaining_ea".into());
            v.push(Value::Integer(0));
        }
        let ph = (1..=names.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(", ");
        conn.execute(
            &format!("INSERT INTO {table} ({}) VALUES ({ph})", names.join(", ")),
            params_from_iter(v),
        )?;
        // Caches move by the same deltas a local posting would apply, so a tampered cache stays visible.
        match table {
            "stock_movements" => bump(
                conn,
                "UPDATE stock_batches SET remaining_ea = remaining_ea + ?1 WHERE id = ?2",
                int_of(&obj, "qty_ea").unwrap_or(0),
                int_of(&obj, "batch_id").unwrap_or(0),
            )?,
            "customer_return_items" => bump(
                conn,
                "UPDATE sales_items SET returned_ea = returned_ea + ?1 WHERE id = ?2",
                int_of(&obj, "returned_ea").unwrap_or(0),
                int_of(&obj, "sales_item_id").unwrap_or(0),
            )?,
            "party_ledger_entries" => {
                let (d, c) = (int_of(&obj, "debit_paisa").unwrap_or(0), int_of(&obj, "credit_paisa").unwrap_or(0));
                let pid = int_of(&obj, "party_id").unwrap_or(0);
                match obj.get("party_type").and_then(|v| v.as_str()) {
                    Some("CUSTOMER") => bump(
                        conn,
                        "UPDATE customers SET current_balance_paisa = current_balance_paisa + ?1 WHERE id = ?2",
                        d - c,
                        pid,
                    )?,
                    Some("SUPPLIER") => bump(
                        conn,
                        "UPDATE suppliers SET current_balance_paisa = current_balance_paisa + ?1 WHERE id = ?2",
                        c - d,
                        pid,
                    )?,
                    _ => return Err(CoreError::Invalid("bad party type in sync".into())),
                }
            }
            _ => {}
        }
        return Ok(true);
    }
    if APPEND_ONLY.contains(&table) || table == "sales_items" {
        return Ok(false);
    }
    let update_cols: Vec<&String> = match table {
        "sales_invoices" => present.iter().copied().filter(|c| c.starts_with("fbr_")).collect(),
        "stock_batches" => {
            let (local, med, batch_no): (String, i64, String) = conn.query_row(
                "SELECT batch_status, medicine_id, batch_number FROM stock_batches WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            // A recall here is never undone by another counter, unless that recall was released (EA-12: the
            // release reaches this counter in the synced audit log before the batch update).
            if local == "RECALLED" && crate::returns::recall_stands(conn, med, &batch_no)? {
                return Ok(false);
            }
            present.iter().copied().filter(|c| *c == "batch_status").collect()
        }
        "shifts" => {
            let local: String = conn.query_row("SELECT status FROM shifts WHERE id = ?1", params![id], |r| r.get(0))?;
            if local != "OPEN" {
                return Ok(false);
            }
            present.iter().copied().filter(|c| *c != "id").collect()
        }
        _ => {
            if cols.iter().any(|c| c == "entity_version") {
                let local: i64 = conn.query_row(&format!("SELECT entity_version FROM {table} WHERE id = ?1"), params![id], |r| {
                    r.get(0)
                })?;
                let incoming = int_of(&obj, "entity_version").unwrap_or(1);
                if incoming < local || (incoming == local && !is_primary_counter(conn, row.origin)?) {
                    return Ok(false);
                }
            }
            present.iter().copied().filter(|c| *c != "id").collect()
        }
    };
    if update_cols.is_empty() {
        return Ok(false);
    }
    let set = update_cols
        .iter()
        .enumerate()
        .map(|(i, c)| format!("{c} = ?{}", i + 1))
        .collect::<Vec<_>>()
        .join(", ");
    let mut v = vals(&update_cols)?;
    v.push(Value::Integer(id));
    let n = update_cols.len() + 1;
    conn.execute(&format!("UPDATE {table} SET {set} WHERE id = ?{n}"), params_from_iter(v))?;
    Ok(true)
}

/// Payload key the primary adds when it relays a row it holds in quarantine, so every counter holds it too.
const HELD_KEY: &str = "_held";

/// Foreign keys of a synced table: (column, parent table).
fn foreign_keys(conn: &Connection, table: &str) -> Result<Vec<(String, String)>> {
    let mut st = conn.prepare(&format!("PRAGMA foreign_key_list({table})"))?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(3)?, r.get::<_, String>(2)?)))?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

/// Why a row must wait in quarantine without being tried: it refers to (or is) a held row, or a parent row that is
/// neither here nor later in this batch. Returns (reason, depends_on table, depends_on id).
fn blocked_by(
    conn: &Connection,
    fks: &mut HashMap<String, Vec<(String, String)>>,
    held: &std::collections::HashSet<(String, i64)>,
    later: &HashMap<(String, i64), usize>,
    row: &OutRow,
    obj: &Map<String, serde_json::Value>,
) -> Result<Option<(String, String, i64)>> {
    let table = row.table.as_str();
    if held.contains(&(table.to_string(), row.entity_id)) {
        return Ok(Some((
            format!("an earlier change of {table} {} is held", row.entity_id),
            table.to_string(),
            row.entity_id,
        )));
    }
    if !fks.contains_key(table) {
        fks.insert(table.to_string(), foreign_keys(conn, table)?);
    }
    let mut refs: Vec<(String, i64)> = Vec::new();
    for (col, parent) in fks.get(table).map(|v| v.as_slice()).unwrap_or(&[]) {
        if let Some(v) = int_of(obj, col) {
            refs.push((parent.clone(), v));
        }
    }
    if table == "party_ledger_entries" {
        let parent = match obj.get("party_type").and_then(|v| v.as_str()) {
            Some("CUSTOMER") => Some("customers"),
            Some("SUPPLIER") => Some("suppliers"),
            _ => None,
        };
        if let (Some(p), Some(id)) = (parent, int_of(obj, "party_id")) {
            refs.push((p.to_string(), id));
        }
    }
    for (parent, id) in refs {
        if held.contains(&(parent.clone(), id)) {
            return Ok(Some((format!("refers to held {parent} {id}"), parent, id)));
        }
        if !SYNCED.contains(&parent.as_str()) || later.contains_key(&(parent.clone(), id)) {
            continue;
        }
        let present = conn
            .query_row(&format!("SELECT 1 FROM {parent} WHERE id = ?1"), params![id], |_| Ok(()))
            .optional()?
            .is_some();
        if !present {
            return Ok(Some((
                format!("refers to {parent} {id}, which this counter does not have"),
                parent,
                id,
            )));
        }
    }
    Ok(None)
}

/// A conflict with local data or an invalid row: quarantine it instead of stopping sync. Anything else (disk, lock,
/// corruption) still stops the batch so nothing is lost.
fn is_conflict(e: &CoreError) -> bool {
    match e {
        CoreError::Db(rusqlite::Error::SqliteFailure(f, _)) => f.code == rusqlite::ErrorCode::ConstraintViolation,
        CoreError::Invalid(_) | CoreError::Json(_) => true,
        _ => false,
    }
}

fn hold(conn: &Connection, row: &OutRow, reason: &str, dep: Option<(&str, i64)>) -> Result<()> {
    let reason: String = reason.chars().take(500).collect();
    conn.execute(
        "INSERT OR IGNORE INTO lan_sync_quarantine(outbox_id, origin_counter_id, entity_table, entity_id, operation, entity_version,
            payload_json, reason, depends_on_table, depends_on_id, held_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, datetime('now'))",
        params![
            row.id,
            row.origin,
            row.table,
            row.entity_id,
            if row.op == "UPDATE" { "UPDATE" } else { "INSERT" },
            row.version,
            row.payload,
            reason,
            dep.map(|d| d.0),
            dep.map(|d| d.1)
        ],
    )?;
    Ok(())
}

/// Applies a batch atomically with capture switched off. The primary (`relay`) re-queues what it applied, keeping
/// the original origin, so other secondaries receive it and the author does not get it back.
///
/// Audit fix (HIGH): a row that conflicts with local data (duplicate customer phone, double return, ...) or is
/// invalid no longer stops sync. It goes to `lan_sync_quarantine` exactly as received, together with every later
/// row that depends on it (same entity, a foreign key or a party reference to a held row). Nothing is discarded or
/// merged; independent rows keep applying and the cursor moves on. Chained rows keep their hashes, so the verifier
/// can still walk each chain through the held rows. The primary relays held rows marked `_held` so secondaries
/// hold them too.
pub fn apply_rows(conn: &Connection, rows: &[OutRow], from_secondary: bool, relay: bool) -> Result<ApplyStats> {
    let self_id: i64 = conn.query_row("SELECT self_counter_id FROM lan_local WHERE id = 1", [], |r| r.get(0))?;
    crate::db::atomic(
        conn,
        |_| false,
        || {
            conn.execute_batch("PRAGMA defer_foreign_keys = ON; UPDATE lan_local SET applying = 1 WHERE id = 1;")?;
            let mut meta = Meta::new();
            let mut stats = ApplyStats::default();
            let mut fks: HashMap<String, Vec<(String, String)>> = HashMap::new();
            let mut held: std::collections::HashSet<(String, i64)> = {
                let mut st = conn.prepare("SELECT entity_table, entity_id FROM lan_sync_quarantine")?;
                let r = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
                r.collect::<std::result::Result<_, _>>()?
            };
            // Rows still to come in this batch (a parent may arrive after its child inside one batch).
            let mut later: HashMap<(String, i64), usize> = HashMap::new();
            for r in rows {
                *later.entry((r.table.clone(), r.entity_id)).or_default() += 1;
            }
            for row in rows {
                if let Some(n) = later.get_mut(&(row.table.clone(), row.entity_id)) {
                    *n -= 1;
                    if *n == 0 {
                        later.remove(&(row.table.clone(), row.entity_id));
                    }
                }
                if row.origin == self_id {
                    stats.skipped += 1;
                    continue;
                }
                let mut obj: Map<String, serde_json::Value> = match serde_json::from_str(&row.payload) {
                    Ok(o) => o,
                    Err(e) => {
                        hold(conn, row, &format!("unreadable row: {e}"), None)?;
                        held.insert((row.table.clone(), row.entity_id));
                        stats.held += 1;
                        continue;
                    }
                };
                let relayed_hold = obj.remove(HELD_KEY);
                let verdict = if let Some(why) = relayed_hold {
                    Some((format!("held on the primary: {}", why.as_str().unwrap_or("conflict")), None))
                } else if !["INSERT", "UPDATE"].contains(&row.op.as_str()) {
                    Some(("bad sync operation".to_string(), None))
                } else if row.table != "app_settings" && !SYNCED.contains(&row.table.as_str()) {
                    Some((format!("not a synced table: {}", row.table), None))
                } else if row.table == "app_settings" {
                    None
                } else {
                    blocked_by(conn, &mut fks, &held, &later, row, &obj)?.map(|(r, t, i)| (r, Some((t, i))))
                };
                // The row as it would be applied (without the relay marker).
                let clean = OutRow {
                    payload: serde_json::to_string(&obj)?,
                    ..row.clone()
                };
                let verdict = match verdict {
                    Some(v) => Some(v),
                    None => match crate::db::atomic(conn, |_| false, || apply_one(conn, &mut meta, &clean, from_secondary, &mut stats)) {
                        Ok(changed) => {
                            if changed {
                                stats.applied += 1;
                                if relay {
                                    conn.execute(
                                        "INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json)
                                         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                                        params![row.origin, row.table, row.entity_id, row.op, row.version, clean.payload],
                                    )?;
                                }
                            } else {
                                stats.skipped += 1;
                            }
                            None
                        }
                        Err(e) if is_conflict(&e) => Some((format!("conflict: {e}"), None)),
                        Err(e) => {
                            return Err(CoreError::Invalid(format!("sync stopped at {} {}: {e}", row.table, row.entity_id)));
                        }
                    },
                };
                if let Some((reason, dep)) = verdict {
                    hold(conn, &clean, &reason, dep.as_ref().map(|(t, i)| (t.as_str(), *i)))?;
                    held.insert((row.table.clone(), row.entity_id));
                    stats.held += 1;
                    if relay {
                        let mut marked = obj.clone();
                        marked.insert(
                            HELD_KEY.into(),
                            serde_json::Value::from(reason.chars().take(200).collect::<String>()),
                        );
                        conn.execute(
                            "INSERT INTO lan_sync_outbox(origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                            params![row.origin, row.table, row.entity_id, row.op, row.version, serde_json::to_string(&marked)?],
                        )?;
                    }
                }
            }
            conn.execute("UPDATE lan_local SET applying = 0 WHERE id = 1", [])?;
            Ok(stats)
        },
    )
}

/// One held row, for the Owner's view-only quarantine list in TV01.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QuarantineRow {
    pub id: i64,
    pub origin_counter: String,
    pub entity_table: String,
    pub entity_id: i64,
    pub operation: String,
    pub reason: String,
    pub depends_on: String,
    pub held_at: String,
    pub payload_json: String,
}

/// TV01 quarantine list (Owner only, view only). Resolution actions are not part of this release.
pub fn quarantine_list(ctx: &CoreContext, u: &crate::auth::AuthUser) -> Result<Vec<QuarantineRow>> {
    crate::perms::owner(u, "the sync quarantine list")?;
    let mut st = ctx.conn.prepare(
        "SELECT q.id, COALESCE(c.counter_code, 'C' || q.origin_counter_id), q.entity_table, q.entity_id, q.operation, q.reason,
            CASE WHEN q.depends_on_table IS NULL THEN '' ELSE q.depends_on_table || ' ' || q.depends_on_id END, q.held_at, q.payload_json
         FROM lan_sync_quarantine q LEFT JOIN counters c ON c.id = q.origin_counter_id ORDER BY q.id",
    )?;
    let rows = st.query_map([], |r| {
        Ok(QuarantineRow {
            id: r.get(0)?,
            origin_counter: r.get(1)?,
            entity_table: r.get(2)?,
            entity_id: r.get(3)?,
            operation: r.get(4)?,
            reason: r.get(5)?,
            depends_on: r.get(6)?,
            held_at: r.get(7)?,
            payload_json: r.get(8)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

fn read_rows(conn: &Connection, sql: &str, p: impl rusqlite::Params) -> Result<Vec<OutRow>> {
    let mut st = conn.prepare(sql)?;
    let rows = st.query_map(p, |r| {
        Ok(OutRow {
            id: r.get(0)?,
            origin: r.get(1)?,
            table: r.get(2)?,
            entity_id: r.get(3)?,
            op: r.get(4)?,
            version: r.get(5)?,
            payload: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

const ROW_COLS: &str = "id, origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json";

fn counters_info(conn: &Connection) -> Result<Vec<CounterInfo>> {
    let mut st =
        conn.prepare("SELECT id, counter_code, machine_id, counter_name, is_primary, is_active, paired_at FROM counters ORDER BY id")?;
    let rows = st.query_map([], |r| {
        Ok(CounterInfo {
            id: r.get(0)?,
            counter_code: r.get(1)?,
            machine_id: r.get(2)?,
            counter_name: r.get(3)?,
            is_primary: r.get::<_, i64>(4)? == 1,
            is_active: r.get::<_, i64>(5)? == 1,
            paired_at: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

fn cursor(conn: &Connection, remote: i64) -> Result<i64> {
    Ok(conn
        .query_row(
            "SELECT last_outbox_id FROM lan_sync_cursor WHERE remote_counter_id = ?1",
            params![remote],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(0))
}

fn set_cursor(conn: &Connection, remote: i64, last: i64, now: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO lan_sync_cursor(remote_counter_id, last_outbox_id, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(remote_counter_id) DO UPDATE SET last_outbox_id = MAX(last_outbox_id, excluded.last_outbox_id), updated_at = excluded.updated_at",
        params![remote, last, now],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------
// Primary: request handler

pub const PATH_PUSH: &str = "/lan/push";
pub const PATH_PULL: &str = "/lan/pull";

/// Handles one request on the primary that `lan::pre_authenticate` already accepted (no lock, no DB). Here, under
/// the app lock, the database is re-checked: this install is the primary with LAN on, and the counter is still an
/// active paired secondary. Every refusal is the same `unauthenticated` error.
pub fn serve_authed(ctx: &CoreContext, path: &str, req: lan::Authed, now: &str) -> Result<Vec<u8>> {
    let local = lan_local(&ctx.conn)?;
    if !local.is_primary || !local.lan_enabled {
        return Err(lan::unauthenticated());
    }
    let active = ctx
        .conn
        .query_row(
            "SELECT 1 FROM counters WHERE id = ?1 AND is_active = 1 AND is_primary = 0 AND shared_secret_enc IS NOT NULL",
            params![req.counter_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if !active {
        return Err(lan::unauthenticated());
    }
    let conn = &ctx.conn;
    let body: Vec<u8> = match path {
        PATH_PUSH => {
            let push: PushRequest = serde_json::from_slice(&req.body)?;
            if push.rows.len() as i64 > BATCH || push.rows.iter().any(|r| r.origin != req.counter_id) {
                return Err(CoreError::Invalid("bad push batch".into()));
            }
            let done = cursor(conn, req.counter_id)?;
            let fresh: Vec<OutRow> = push.rows.into_iter().filter(|r| r.id > done).collect();
            let last = fresh.iter().map(|r| r.id).max().unwrap_or(done);
            crate::db::atomic(
                conn,
                |_| false,
                || {
                    let stats = apply_rows(conn, &fresh, true, true)?;
                    if stats.ignored_primary_only > 0 {
                        audit::log(
                            conn,
                            &ctx.env,
                            "LAN_SYNC_IGNORED",
                            None,
                            &format!("C{}", req.counter_id),
                            &format!("{} master-data row(s) from a secondary ignored", stats.ignored_primary_only),
                            now,
                        )?;
                    }
                    set_cursor(conn, req.counter_id, last, now)?;
                    conn.execute("UPDATE counters SET last_seen_at = ?1 WHERE id = ?2", params![now, req.counter_id])?;
                    Ok(())
                },
            )?;
            serde_json::to_vec(&PushReply { acked_up_to: last })?
        }
        PATH_PULL => {
            let pull: PullRequest = serde_json::from_slice(&req.body)?;
            let rows = read_rows(
                conn,
                &format!("SELECT {ROW_COLS} FROM lan_sync_outbox WHERE id > ?1 AND origin_counter_id <> ?2 ORDER BY id LIMIT ?3"),
                params![pull.after_id, req.counter_id, BATCH],
            )?;
            conn.execute("UPDATE counters SET last_seen_at = ?1 WHERE id = ?2", params![now, req.counter_id])?;
            serde_json::to_vec(&PullReply {
                more: rows.len() as i64 == BATCH,
                rows,
                counters: counters_info(conn)?,
            })?
        }
        _ => return Err(lan::unauthenticated()),
    };
    let env = lan::seal_envelope(&req.keys, "POST", path, req.counter_id, now, &req.nonce, &body)?;
    Ok(serde_json::to_vec(&env)?)
}

/// Authenticates (no lock, no DB) and then serves. The app splits these two steps around its state lock.
pub fn serve_wire(
    ctx: &CoreContext,
    cache: &lan::KeyCache,
    guard: &std::sync::Mutex<ReplayGuard>,
    path: &str,
    req: &lan::WireRequest,
    now: &str,
) -> Result<Vec<u8>> {
    let authed = lan::pre_authenticate(cache, guard, "POST", path, req, now)?;
    serve_authed(ctx, path, authed, now)
}

// ---------------------------------------------------------------------------------------------------------------
// Secondary: one sync round

/// Raw byte transport to the primary (HTTP in the app, a direct call in tests).
pub trait LanTransport {
    fn post(&self, path: &str, req: &lan::WireRequest) -> Result<Vec<u8>>;
}

/// A secondary's sync identity. The steps below never do I/O, so the app can release its state lock while the
/// network call runs and take it again to apply the answer.
pub struct Client {
    keys: LanKeys,
    pub me: i64,
    pub primary: i64,
}

pub fn client(ctx: &CoreContext) -> Result<Client> {
    let local = lan_local(&ctx.conn)?;
    if local.is_primary || !local.lan_enabled {
        return Err(CoreError::Invalid("this counter does not sync as a secondary".into()));
    }
    let primary: i64 = ctx
        .conn
        .query_row("SELECT id FROM counters WHERE is_primary = 1", [], |r| r.get(0))?;
    let secret = load_secret(&ctx.conn, &ctx.db_key, "lan_shared_secret")?;
    Ok(Client {
        keys: LanKeys::derive(&secret),
        me: local.self_counter_id,
        primary,
    })
}

/// A sealed request ready to send, and the nonce its answer must echo.
pub struct Sealed {
    pub path: &'static str,
    pub req: lan::WireRequest,
    nonce: String,
}

fn seal_req<T: Serialize>(c: &Client, path: &'static str, req: &T, now: &str) -> Result<Sealed> {
    let wire = lan::seal_request(&c.keys, "POST", path, c.me, now, &serde_json::to_vec(req)?)?;
    Ok(Sealed {
        path,
        nonce: wire.nonce.clone(),
        req: wire,
    })
}

fn open_reply<R: for<'de> Deserialize<'de>>(c: &Client, sent: &Sealed, raw: &[u8], now: &str) -> Result<R> {
    let body = lan::open_response(&c.keys, "POST", sent.path, c.me, &sent.nonce, raw, now)?;
    Ok(serde_json::from_slice(&body)?)
}

fn acked(conn: &Connection, c: &Client) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(MAX(outbox_id), 0) FROM lan_sync_ack WHERE counter_id = ?1",
        params![c.primary],
        |r| r.get(0),
    )?)
}

/// Next batch of our own unacknowledged rows, sealed; `None` when everything was accepted.
pub fn next_push(conn: &Connection, c: &Client, now: &str) -> Result<Option<(Sealed, usize, i64)>> {
    let done = acked(conn, c)?;
    let rows = read_rows(
        conn,
        &format!("SELECT {ROW_COLS} FROM lan_sync_outbox WHERE id > ?1 AND origin_counter_id = ?2 ORDER BY id LIMIT ?3"),
        params![done, c.me, BATCH],
    )?;
    if rows.is_empty() {
        return Ok(None);
    }
    let n = rows.len();
    Ok(Some((seal_req(c, PATH_PUSH, &PushRequest { rows }, now)?, n, done)))
}

/// Records the primary's acknowledgement of a push.
pub fn finish_push(conn: &Connection, c: &Client, sent: &Sealed, acked_before: i64, raw: &[u8], now: &str) -> Result<()> {
    let reply: PushReply = open_reply(c, sent, raw, now)?;
    if reply.acked_up_to <= acked_before {
        return Err(CoreError::Invalid("the primary did not accept our changes".into()));
    }
    conn.execute(
        "INSERT OR IGNORE INTO lan_sync_ack(outbox_id, counter_id, acked_at) VALUES (?1, ?2, ?3)",
        params![reply.acked_up_to, c.primary, now],
    )?;
    Ok(())
}

pub fn next_pull(conn: &Connection, c: &Client, now: &str) -> Result<(Sealed, i64)> {
    let after = cursor(conn, c.primary)?;
    Ok((seal_req(c, PATH_PULL, &PullRequest { after_id: after }, now)?, after))
}

/// Applies a pull answer atomically. Returns (rows received, apply stats, more waiting).
pub fn finish_pull(conn: &Connection, c: &Client, sent: &Sealed, after: i64, raw: &[u8], now: &str) -> Result<(usize, ApplyStats, bool)> {
    let reply: PullReply = open_reply(c, sent, raw, now)?;
    let last = reply.rows.iter().map(|r| r.id).max().unwrap_or(after);
    let stats = crate::db::atomic(
        conn,
        |_| false,
        || {
            upsert_counters(conn, &reply.counters)?;
            let s = apply_rows(conn, &reply.rows, false, false)?;
            set_cursor(conn, c.primary, last, now)?;
            conn.execute("UPDATE counters SET last_seen_at = ?1 WHERE id = ?2", params![now, c.primary])?;
            Ok(s)
        },
    )?;
    Ok((reply.rows.len(), stats, reply.more))
}

fn upsert_counters(conn: &Connection, list: &[CounterInfo]) -> Result<()> {
    for c in list {
        conn.execute(
            "INSERT INTO counters(id, counter_code, machine_id, counter_name, is_primary, paired_at, is_active) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET counter_code = excluded.counter_code, machine_id = excluded.machine_id,
                counter_name = excluded.counter_name, is_primary = excluded.is_primary, paired_at = excluded.paired_at, is_active = excluded.is_active",
            params![c.id, c.counter_code, c.machine_id, c.counter_name, c.is_primary as i64, c.paired_at, c.is_active as i64],
        )?;
    }
    Ok(())
}

/// Secondary: push our own outbox until the primary has acknowledged it, then pull everything new.
pub fn sync_round(ctx: &CoreContext, t: &dyn LanTransport, now: &str) -> Result<SyncReport> {
    let conn = &ctx.conn;
    let c = client(ctx)?;
    let mut report = SyncReport::default();
    while let Some((sent, n, before)) = next_push(conn, &c, now)? {
        let raw = t.post(sent.path, &sent.req)?;
        finish_push(conn, &c, &sent, before, &raw, now)?;
        report.pushed += n;
    }
    loop {
        let (sent, after) = next_pull(conn, &c, now)?;
        let raw = t.post(sent.path, &sent.req)?;
        let (n, s, more) = finish_pull(conn, &c, &sent, after, &raw, now)?;
        report.pulled += n;
        report.applied.applied += s.applied;
        report.applied.skipped += s.skipped;
        report.applied.held += s.held;
        report.applied.master_changed |= s.master_changed;
        if !more {
            break;
        }
    }
    // F5 (C2): `tax_inclusive` is a synced setting, so a pulled change is checked against the licence at once.
    ctx.check_tax_mode(now)?;
    Ok(report)
}
