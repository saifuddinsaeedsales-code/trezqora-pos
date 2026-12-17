//! Numbered migrations. Applied migrations are never edited; later stages append new ones.
use crate::Result;
use rusqlite::Connection;

pub struct Migration {
    pub version: &'static str,
    pub description: &'static str,
    pub sql: String,
}

/// The baseline is the repository's `schema.sql` (v5.2.0). Its PRAGMA lines are applied by `db::open`
/// instead, because journal_mode cannot change inside a transaction.
const BASELINE: &str = include_str!("../../../schema.sql");
const M0002: &str = include_str!("../migrations/0002_secrets.sql");
const M0003: &str = include_str!("../migrations/0003_lan_sync.sql");
const M0004: &str = include_str!("../migrations/0004_sync_quarantine.sql");
const M0005: &str = include_str!("../migrations/0005_pos_drafts.sql");
const M0006: &str = include_str!("../migrations/0006_perf_indexes.sql");
const M0007: &str = include_str!("../migrations/0007_entitlements.sql");
const M0008: &str = include_str!("../migrations/0008_immutability_guards.sql");
const M0009: &str = include_str!("../migrations/0009_supplier_return_pin_limit.sql");
const M0010: &str = include_str!("../migrations/0010_sale_post_requests.sql");
const M0011: &str = include_str!("../migrations/0011_near_expiry_block.sql");

/// EA-20: scripted rollbacks, one per additive migration (`migrations/down/`). Migrations 5.2.0 to 5.2.3 have none on
/// purpose: rolling them back would destroy the chain secret, LAN sync capture, held sync rows or chain heads.
fn down_sql(version: &str) -> Option<&'static str> {
    Some(match version {
        "5.2.4" => include_str!("../migrations/down/0005_pos_drafts.down.sql"),
        "5.2.5" => include_str!("../migrations/down/0006_perf_indexes.down.sql"),
        "5.2.6" => include_str!("../migrations/down/0007_entitlements.down.sql"),
        "5.2.7" => include_str!("../migrations/down/0008_immutability_guards.down.sql"),
        "5.2.8" => include_str!("../migrations/down/0009_supplier_return_pin_limit.down.sql"),
        "5.2.9" => include_str!("../migrations/down/0010_sale_post_requests.down.sql"),
        "5.2.10" => include_str!("../migrations/down/0011_near_expiry_block.down.sql"),
        _ => return None,
    })
}

pub fn all() -> Vec<Migration> {
    let baseline: String = BASELINE
        .lines()
        .filter(|l| !l.trim_start().to_ascii_uppercase().starts_with("PRAGMA "))
        .collect::<Vec<_>>()
        .join("\n");
    vec![
        Migration {
            version: "5.2.0",
            description: "Baseline schema v5.2",
            sql: baseline,
        },
        Migration {
            version: "5.2.1",
            description: "Stage 1: secrets table",
            sql: M0002.to_string(),
        },
        Migration {
            version: "5.2.2",
            description: "Stage 6: LAN sync capture",
            sql: M0003.to_string(),
        },
        Migration {
            version: "5.2.3",
            description: "Audit fix: LAN sync quarantine + chain heads",
            sql: M0004.to_string(),
        },
        Migration {
            version: "5.2.4",
            description: "CP-30: crash-safe open bill drafts",
            sql: M0005.to_string(),
        },
        Migration {
            version: "5.2.5",
            description: "R0: additive performance indexes (dead stock, velocity Auto-PO)",
            sql: M0006.to_string(),
        },
        Migration {
            version: "5.2.6",
            description: "R2-A: signed entitlements state (replay protection, locked profile)",
            sql: M0007.to_string(),
        },
        Migration {
            version: "5.2.7",
            description: "F8: database guards for approved POs, completed cycle counts and recalls",
            sql: M0008.to_string(),
        },
        Migration {
            version: "5.2.8",
            description: "F4: Owner PIN limit for supplier returns (app_settings column)",
            sql: M0009.to_string(),
        },
        Migration {
            version: "5.2.9",
            description: "EA-07: one post per bill request id (sale idempotency)",
            sql: M0010.to_string(),
        },
        Migration {
            version: "5.2.10",
            description: "EA-24: optional block of near-expiry sales (app_settings column)",
            sql: M0011.to_string(),
        },
    ]
}

fn has_migration_table(conn: &Connection) -> Result<bool> {
    let n: i64 = conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='schema_migrations'",
        [],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

/// EA-19: refuses a database that holds a migration this app does not know (written by a newer TREZQORA): an older
/// app must not open data whose rules it does not know. `Ok` for an empty or older database.
pub fn check_not_newer(conn: &Connection) -> Result<()> {
    if !has_migration_table(conn)? {
        return Ok(());
    }
    let known = all();
    let mut st = conn.prepare("SELECT version FROM schema_migrations ORDER BY version")?;
    let rows = st.query_map([], |r| r.get::<_, String>(0))?;
    let unknown: Vec<String> = rows
        .collect::<std::result::Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|v| !known.iter().any(|m| m.version == v))
        .collect();
    if unknown.is_empty() {
        return Ok(());
    }
    Err(crate::CoreError::Invalid(format!(
        "this database was written by a newer version of TREZQORA (schema {}); install that version or newer, this one cannot open it",
        unknown.join(", ")
    )))
}

/// Applies every pending migration, each in its own transaction. If the database already holds data
/// (some migration applied) and something is pending, `pre_migrate` must succeed first (verified backup);
/// if it fails nothing is changed. Returns the versions applied.
pub fn run(conn: &mut Connection, pre_migrate: &dyn Fn() -> Result<()>) -> Result<Vec<String>> {
    check_not_newer(conn)?;
    let initialized = has_migration_table(conn)?;
    let applied: Vec<String> = if initialized {
        let mut st = conn.prepare("SELECT version FROM schema_migrations")?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()?
    } else {
        Vec::new()
    };
    let pending: Vec<Migration> = all().into_iter().filter(|m| !applied.iter().any(|a| a == m.version)).collect();
    if pending.is_empty() {
        return Ok(Vec::new());
    }
    if initialized && !applied.is_empty() {
        // Fold the WAL into the main file first so the safety copy holds every committed row.
        conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        pre_migrate()?;
    }
    let mut done = Vec::new();
    for m in pending {
        let tx = conn.transaction()?;
        tx.execute_batch(&m.sql)?;
        tx.execute(
            "INSERT OR IGNORE INTO schema_migrations(version, description) VALUES (?1, ?2)",
            rusqlite::params![m.version, m.description],
        )?;
        tx.commit()?;
        done.push(m.version.to_string());
    }
    Ok(done)
}

/// EA-20: rolls back ONE migration, which must be the newest applied one (newest first, never out of order). A
/// verified safety copy (`pre_rollback`) is taken first; if it fails nothing changes. The down script and the removal
/// of its `schema_migrations` row run in one transaction. Refused for migrations without a safe rollback, and for
/// 5.2.4 while an open bill draft exists. The next normal start applies the migration again.
pub fn rollback_last(conn: &mut Connection, version: &str, pre_rollback: &dyn Fn() -> Result<()>) -> Result<()> {
    let refuse = |m: String| Err(crate::CoreError::Invalid(m));
    check_not_newer(conn)?;
    let applied: Vec<String> = {
        let mut st = conn.prepare("SELECT version FROM schema_migrations")?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()?
    };
    let newest = all().into_iter().rev().find(|m| applied.iter().any(|a| a == m.version));
    match newest {
        Some(m) if m.version == version => {}
        Some(m) => {
            return refuse(format!(
                "only the newest migration ({}) can be rolled back, not {version}",
                m.version
            ))
        }
        None => return refuse("no migration is applied".into()),
    }
    let Some(sql) = down_sql(version) else {
        return refuse(format!("migration {version} cannot be rolled back: it would destroy data"));
    };
    if version == "5.2.4" {
        let drafts: i64 = conn.query_row("SELECT count(*) FROM pos_drafts", [], |r| r.get(0))?;
        if drafts > 0 {
            return refuse("an open bill draft exists; post, hold or clear it before rolling back 5.2.4".into());
        }
    }
    conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    pre_rollback()?;
    let tx = conn.transaction()?;
    tx.execute_batch(sql)?;
    tx.execute("DELETE FROM schema_migrations WHERE version = ?1", [version])?;
    tx.commit()?;
    Ok(())
}
