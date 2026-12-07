//! 1-Click Disaster Recovery (Blueprint 1.9 / TV01). A backup is checked completely in a scratch file first:
//! SHA-256 against the recorded value, recovery-code unwrap, SQLite integrity, every hash chain and every
//! Verifier cross-check, and the audit head named in the file name. Only when all pass is the live database
//! switched; the previous files are kept beside it as `*.pre-restore-<utc>`.
use crate::app::{self, load_secret, AppPaths};
use crate::audit::{self, Env};
use crate::backup::{self, parse_container};
use crate::chain::ChainKey;
use crate::db::{self, DbKey};
use crate::ids::next_id;
use crate::keyring::Keyring;
use crate::machine::{HardwareProbe, MachineId};
use crate::util::{hex_encode, Clock};
use crate::verifier;
use crate::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RestoreReport {
    pub ok: bool,
    pub checks: Vec<Check>,
    /// Set when the live database was replaced.
    pub restored: bool,
    pub previous_db: String,
}

fn check(checks: &mut Vec<Check>, name: &str, ok: bool, detail: impl Into<String>) -> bool {
    checks.push(Check {
        name: name.into(),
        ok,
        detail: detail.into(),
    });
    ok
}

/// SHA-256 recorded for this file name in a database's `backup_logs`, when that database can be read.
pub fn recorded_sha(conn: &Connection, file_name: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT sha256_hex FROM backup_logs WHERE status = 'SUCCESS' AND sha256_hex <> '' AND destination_path LIKE '%' || ?1 ORDER BY id DESC LIMIT 1",
            params![file_name],
            |r| r.get(0),
        )
        .optional()?)
}

struct Verified {
    master: DbKey,
    keyring: Keyring,
    scratch: PathBuf,
}

/// Runs every check on `backup_path` into `scratch`. Returns the opened material only when all checks pass.
fn verify_into(
    backup_path: &Path,
    recovery_code: &str,
    expected_sha: Option<&str>,
    scratch: &Path,
    checks: &mut Vec<Check>,
) -> Result<Option<Verified>> {
    let bytes = match std::fs::read(backup_path) {
        Ok(b) => b,
        Err(e) => {
            check(checks, "read", false, e.to_string());
            return Ok(None);
        }
    };
    let sha = hex_encode(&Sha256::digest(&bytes));
    match expected_sha {
        Some(want) => {
            if !check(
                checks,
                "sha256",
                want.eq_ignore_ascii_case(&sha),
                format!("file {sha}, recorded {want}"),
            ) {
                return Ok(None);
            }
        }
        None => {
            check(
                checks,
                "sha256",
                true,
                format!("file {sha}; no recorded value on this computer to compare"),
            );
        }
    }
    let (keyring, dbb) = match parse_container(&bytes) {
        Ok(x) => x,
        Err(e) => {
            check(checks, "format", false, e.to_string());
            return Ok(None);
        }
    };
    check(checks, "format", true, "TREZQORA backup");
    let master = match keyring.unwrap_recovery(recovery_code) {
        Ok(k) => k,
        Err(_) => {
            check(checks, "recovery_code", false, "the recovery code does not open this backup");
            return Ok(None);
        }
    };
    check(checks, "recovery_code", true, "backup key unwrapped");
    let _ = std::fs::remove_file(scratch);
    std::fs::write(scratch, dbb)?;
    let conn = match db::open(scratch, &master) {
        Ok(c) => c,
        Err(e) => {
            check(checks, "open", false, e.to_string());
            return Ok(None);
        }
    };
    let integrity: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if !check(checks, "integrity", integrity == "ok", integrity.clone()) {
        return Ok(None);
    }
    let secret = match load_secret(&conn, &master, "chain_master_secret") {
        Ok(s) => s,
        Err(e) => {
            check(checks, "chain_secret", false, e.to_string());
            return Ok(None);
        }
    };
    let key = ChainKey::derive(&secret);
    let report = verifier::verify(&conn, &key)?;
    let detail = if report.ok {
        format!(
            "{} chains, {} rows, all cross-checks pass",
            report.chains_checked, report.rows_checked
        )
    } else {
        report
            .issues
            .iter()
            .take(5)
            .map(|i| format!("{} {}", i.kind, i.detail))
            .collect::<Vec<_>>()
            .join("; ")
    };
    if !check(checks, "verifier", report.ok, detail) {
        return Ok(None);
    }
    // The file name carries the first 12 hex chars of the writing counter's audit head at backup time.
    let name = backup_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let head_in_name = name
        .strip_suffix(&format!(".{}", backup::EXT))
        .and_then(|s| s.rsplit('_').next())
        .map(str::to_string);
    if let Some(h) = head_in_name.filter(|h| h.len() == 12 && h.chars().all(|c| c.is_ascii_hexdigit())) {
        let (cid, _) = app::self_counter(&conn).unwrap_or((1, String::new()));
        let found: Option<String> = conn
            .query_row(
                "SELECT row_hash FROM audit_log WHERE counter_id = ?1 AND substr(row_hash, 1, 12) = ?2",
                params![cid, h],
                |r| r.get(0),
            )
            .optional()?;
        if !check(checks, "anchor", found.is_some(), format!("audit head {h} from the file name")) {
            return Ok(None);
        }
    } else {
        check(checks, "anchor", true, "file name carries no head (renamed file)");
    }
    drop(conn);
    for ext in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", scratch.display()));
    }
    Ok(Some(Verified {
        master,
        keyring,
        scratch: scratch.to_path_buf(),
    }))
}

/// Dry run: every check, nothing switched.
pub fn check_backup(paths: &AppPaths, backup_path: &Path, recovery_code: &str, expected_sha: Option<&str>) -> Result<RestoreReport> {
    std::fs::create_dir_all(paths.tmp_dir())?;
    let scratch = paths.tmp_dir().join("restore-check.db");
    let mut checks = Vec::new();
    let v = verify_into(backup_path, recovery_code, expected_sha, &scratch, &mut checks)?;
    let _ = std::fs::remove_file(&scratch);
    Ok(RestoreReport {
        ok: v.is_some(),
        checks,
        restored: false,
        previous_db: String::new(),
    })
}

/// Verifies, then switches the live database. The app must have closed its connection first. The restored key is
/// re-wrapped for this computer's hardware; the next boot opens the restored data.
pub fn restore(
    paths: &AppPaths,
    backup_path: &Path,
    recovery_code: &str,
    expected_sha: Option<&str>,
    probe: &dyn HardwareProbe,
    clock: &dyn Clock,
) -> Result<RestoreReport> {
    let now = clock.now_utc();
    std::fs::create_dir_all(&paths.data_dir)?;
    std::fs::create_dir_all(paths.tmp_dir())?;
    let scratch = paths.tmp_dir().join("restore.db");
    let mut checks = Vec::new();
    let Some(mut v) = verify_into(backup_path, recovery_code, expected_sha, &scratch, &mut checks)? else {
        let _ = std::fs::remove_file(&scratch);
        return Ok(RestoreReport {
            ok: false,
            checks,
            restored: false,
            previous_db: String::new(),
        });
    };
    let machine = MachineId::from_parts(&probe.probe());
    v.keyring.rewrap_hw(&machine, &v.master)?;
    // Record the restore inside the restored database before it goes live.
    {
        let mut conn = db::open(&v.scratch, &v.master)?;
        let secret = load_secret(&conn, &v.master, "chain_master_secret")?;
        let (counter_id, counter_code) = app::self_counter(&conn)?;
        let env = Env {
            chain_key: ChainKey::derive(&secret),
            counter_id,
            counter_code,
        };
        let tx = conn.transaction()?;
        let file = backup_path.display().to_string();
        let id = next_id(&tx, "backup_logs", counter_id)?;
        let size = std::fs::metadata(backup_path).map(|m| m.len() as i64).unwrap_or(0);
        let sha = hex_encode(&Sha256::digest(std::fs::read(backup_path)?));
        tx.execute(
            "INSERT INTO backup_logs(id, layer, destination_path, file_size_bytes, sha256_hex, status, error_msg, created_at) VALUES (?1, 'RESTORE', ?2, ?3, ?4, 'SUCCESS', '', ?5)",
            params![id, file, size, sha, now],
        )?;
        audit::log(&tx, &env, "RESTORE", None, "", &format!("restored from {file}"), &now)?;
        tx.commit()?;
        conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    }
    for ext in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", v.scratch.display()));
    }
    let stamp: String = now.chars().filter(|c| c.is_ascii_digit()).collect();
    let db_path = paths.db_path();
    let prev = db_path.with_extension(format!("pre-restore-{stamp}"));
    if db_path.exists() {
        std::fs::rename(&db_path, &prev)?;
        for ext in ["-wal", "-shm"] {
            let from = format!("{}{ext}", db_path.display());
            if Path::new(&from).exists() {
                std::fs::rename(&from, format!("{}{ext}", prev.display()))?;
            }
        }
    }
    let kr_path = paths.keyring_path();
    if kr_path.exists() {
        std::fs::rename(&kr_path, kr_path.with_extension(format!("pre-restore-{stamp}")))?;
    }
    let switched = (|| -> Result<()> {
        std::fs::rename(&v.scratch, &db_path)?;
        v.keyring.save(&kr_path)?;
        Ok(())
    })();
    if let Err(e) = switched {
        // Put the previous installation back.
        let _ = std::fs::remove_file(&db_path);
        if prev.exists() {
            let _ = std::fs::rename(&prev, &db_path);
        }
        let old_kr = kr_path.with_extension(format!("pre-restore-{stamp}"));
        if old_kr.exists() {
            let _ = std::fs::rename(&old_kr, &kr_path);
        }
        return Err(CoreError::Invalid(format!("restore could not switch files: {e}")));
    }
    check(&mut checks, "switch", true, "restored database is live; restart opens it");
    Ok(RestoreReport {
        ok: true,
        checks,
        restored: true,
        previous_db: if prev.exists() { prev.display().to_string() } else { String::new() },
    })
}
