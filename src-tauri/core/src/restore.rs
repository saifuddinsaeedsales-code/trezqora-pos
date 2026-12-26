//! 1-Click Disaster Recovery (Blueprint 1.9 / TV01). A backup is checked completely in a scratch file first:
//! SHA-256 against the recorded value, recovery-code unwrap, SQLite integrity, every hash chain and every
//! Verifier cross-check, and the audit head named in the file name. Only when all pass is the live database
//! switched; the previous files are kept beside it as `*.pre-restore-<utc>`.
//!
//! M3: before switching, every chain head of the live database (each (counter, chained table) in `chain_heads`, plus
//! each table's own tail) must be in the backup with the same chain_seq and row_hash. If not, posted records would be
//! removed: the restore is refused unless the Owner accepts the rollback with the Owner PIN (TV01 only), and an
//! accepted rollback is recorded as one `RESTORE_ROLLBACK` row in the restored database.
use crate::app::{self, load_secret, AppPaths};
use crate::audit::{self, Env};
use crate::auth;
use crate::backup::{self, parse_container};
use crate::chain::{self, ChainKey};
use crate::db::{self, DbKey};
use crate::ids::next_id;
use crate::keyprotect::{KeyProtector, NoProtector};
use crate::keyring::Keyring;
use crate::machine::{HardwareProbe, MachineId};
use crate::util::{hex_encode, Clock};
use crate::verifier;
use crate::{CoreError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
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
    /// M3: set when this backup would remove records posted on this computer after it was taken.
    pub rollback_needed: bool,
    /// M3: records that would be removed, per table (all counters). Counts only, never amounts.
    pub dropped: Vec<Dropped>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Dropped {
    pub table: String,
    pub rows: i64,
}

/// M3: the Owner's explicit acceptance of a rollback (`accept_rollback`), proved by the Owner PIN.
pub struct RollbackApproval<'a> {
    pub owner_id: i64,
    pub owner_pin: &'a str,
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
    // EA-19: a backup written by a newer TREZQORA is refused before anything is switched.
    if let Err(e) = crate::migrations::check_not_newer(&conn) {
        check(checks, "schema", false, e.to_string());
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

/// `check_backup_with` with no Windows lock (tests and non-Windows builds).
pub fn check_backup(
    paths: &AppPaths,
    backup_path: &Path,
    recovery_code: &str,
    expected_sha: Option<&str>,
    probe: &dyn HardwareProbe,
) -> Result<RestoreReport> {
    check_backup_with(paths, backup_path, recovery_code, expected_sha, probe, &NoProtector)
}

/// Dry run: every check, nothing switched.
pub fn check_backup_with(
    paths: &AppPaths,
    backup_path: &Path,
    recovery_code: &str,
    expected_sha: Option<&str>,
    probe: &dyn HardwareProbe,
    protector: &dyn KeyProtector,
) -> Result<RestoreReport> {
    std::fs::create_dir_all(paths.tmp_dir())?;
    let scratch = paths.tmp_dir().join("restore-check.db");
    let mut checks = Vec::new();
    let v = verify_into(backup_path, recovery_code, expected_sha, &scratch, &mut checks)?;
    let mut ok = v.is_some();
    let mut loss = Loss::default();
    if let Some(v) = &v {
        let r = compare_with_live(paths, probe, protector, recovery_code, v, Mode::Tv01, &mut checks);
        match r {
            Ok((true, l)) => loss = l,
            Ok((false, l)) => {
                ok = false;
                loss = l;
            }
            Err(e) => {
                let _ = std::fs::remove_file(&scratch);
                return Err(e);
            }
        }
    }
    let _ = std::fs::remove_file(&scratch);
    Ok(RestoreReport {
        ok,
        checks,
        restored: false,
        previous_db: String::new(),
        rollback_needed: loss.needed(),
        dropped: loss.dropped(),
    })
}

/// `restore_with` with no Windows lock (tests and non-Windows builds).
pub fn restore(
    paths: &AppPaths,
    backup_path: &Path,
    recovery_code: &str,
    expected_sha: Option<&str>,
    probe: &dyn HardwareProbe,
    clock: &dyn Clock,
    rollback: Option<&RollbackApproval>,
) -> Result<RestoreReport> {
    restore_with(
        paths,
        backup_path,
        recovery_code,
        expected_sha,
        probe,
        &NoProtector,
        clock,
        rollback,
    )
}

/// Verifies, then switches the live database. The app must have closed its connection first. The restored key is
/// re-wrapped for this computer's hardware and (EA-01) locked for the current Windows user; the next boot opens the
/// restored data.
#[allow(clippy::too_many_arguments)]
pub fn restore_with(
    paths: &AppPaths,
    backup_path: &Path,
    recovery_code: &str,
    expected_sha: Option<&str>,
    probe: &dyn HardwareProbe,
    protector: &dyn KeyProtector,
    clock: &dyn Clock,
    rollback: Option<&RollbackApproval>,
) -> Result<RestoreReport> {
    run(
        paths,
        backup_path,
        recovery_code,
        expected_sha,
        probe,
        protector,
        clock,
        rollback,
        Mode::Tv01,
    )
}

#[allow(clippy::too_many_arguments)]
fn run(
    paths: &AppPaths,
    backup_path: &Path,
    recovery_code: &str,
    expected_sha: Option<&str>,
    probe: &dyn HardwareProbe,
    protector: &dyn KeyProtector,
    clock: &dyn Clock,
    rollback: Option<&RollbackApproval>,
    mode: Mode,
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
            rollback_needed: false,
            dropped: Vec::new(),
        });
    };
    // M3: nothing posted on this computer may be lost silently.
    let gate = gate(
        paths,
        probe,
        protector,
        recovery_code,
        &v,
        mode,
        rollback,
        backup_path,
        &now,
        &mut checks,
    );
    let accepted = match gate {
        Ok(Gate::Go(a)) => a,
        Ok(Gate::Refuse(loss)) => {
            let _ = std::fs::remove_file(&v.scratch);
            return Ok(RestoreReport {
                ok: false,
                checks,
                restored: false,
                previous_db: String::new(),
                rollback_needed: loss.needed(),
                dropped: loss.dropped(),
            });
        }
        Err(e) => {
            let _ = std::fs::remove_file(&v.scratch);
            return Err(e);
        }
    };
    let machine = MachineId::from_parts(&probe.probe());
    v.keyring.rewrap_hw(&machine, &v.master)?;
    // EA-01: locked for this Windows user after a round trip in memory; hardware-only if that fails (next start retries).
    v.keyring.try_seal(&machine, &v.master, protector);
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
        if let Some(a) = &accepted {
            // The Owner's id only when the same user exists in the restored data.
            let uid: Option<i64> = tx
                .query_row(
                    "SELECT id FROM users WHERE id = ?1 AND username = ?2",
                    params![a.owner_id, a.username],
                    |r| r.get(0),
                )
                .optional()?;
            let details = format!(
                "rollback accepted by Owner {}; backup {file}; removed {}",
                a.username,
                a.loss.summary()
            );
            audit::log(&tx, &env, "RESTORE_ROLLBACK", uid, &a.username, &details, &now)?;
        }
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
    let (rollback_needed, dropped) = match &accepted {
        Some(a) => (true, a.loss.dropped()),
        None => (false, Vec::new()),
    };
    Ok(RestoreReport {
        ok: true,
        checks,
        restored: true,
        previous_db: if prev.exists() { prev.display().to_string() } else { String::new() },
        rollback_needed,
        dropped,
    })
}

/// `restore_from_backup_with` with no Windows lock (tests and non-Windows builds).
pub fn restore_from_backup(
    paths: &AppPaths,
    backup_path: &Path,
    recovery_code: &str,
    probe: &dyn HardwareProbe,
    clock: &dyn Clock,
) -> Result<RestoreReport> {
    restore_from_backup_with(paths, backup_path, recovery_code, probe, &NoProtector, clock)
}

/// Restore on a computer that cannot boot (or is new): the recovery code is the Owner's proof.
pub fn restore_from_backup_with(
    paths: &AppPaths,
    backup_path: &Path,
    recovery_code: &str,
    probe: &dyn HardwareProbe,
    protector: &dyn KeyProtector,
    clock: &dyn Clock,
) -> Result<RestoreReport> {
    run(paths, backup_path, recovery_code, None, probe, protector, clock, None, Mode::NewPc)
}

// ------------------------------------------------------------------ M3: compare with the live database

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// TV01 (the app was running): the live database must be compared; a rollback needs the Owner's acceptance.
    Tv01,
    /// Start screen (the app cannot boot): compared when the live database opens; a rollback is never accepted.
    NewPc,
}

/// Audit rows that a normal restore itself creates on the live database after the backup was taken: sign-in and
/// PIN-attempt events, and the Owner approval of the restore request. Also `BACKUP_FAILED`: `backup::finish` writes
/// it after the snapshot when any destination failed, so even the newest backup lacks it. Missing from the backup,
/// these are not a loss; they record no posted document.
pub const IGNORED_AUDIT_EVENTS: &[&str] = &[
    "BACKUP_FAILED",
    "LOGIN_OK",
    "LOGIN_FAILED",
    "LOGIN_USER_LOCKED",
    "PIN_CHECK_FAILED",
    "PIN_CHECK_USER_LOCKED",
];

fn ignorable_audit(event: &str, details: &str) -> bool {
    IGNORED_AUDIT_EVENTS.contains(&event) || (event == "OWNER_APPROVAL" && details == "RESTORE_REQUESTED")
}

#[derive(Default)]
struct Loss {
    /// table -> live rows that the backup does not hold (ignorable audit rows excluded).
    rows: BTreeMap<String, i64>,
}

impl Loss {
    fn needed(&self) -> bool {
        self.rows.values().any(|n| *n > 0)
    }
    fn dropped(&self) -> Vec<Dropped> {
        self.rows
            .iter()
            .filter(|(_, n)| **n > 0)
            .map(|(t, n)| Dropped {
                table: t.clone(),
                rows: *n,
            })
            .collect()
    }
    fn summary(&self) -> String {
        self.dropped()
            .iter()
            .map(|d| format!("{} {}", d.table, d.rows))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

struct Accepted {
    owner_id: i64,
    username: String,
    loss: Loss,
}

enum Gate {
    Go(Option<Accepted>),
    Refuse(Loss),
}

enum Live {
    Absent,
    Unreadable(String),
    Open(Connection, crate::db::DbKey),
}

/// Opens this computer's current database read-only in spirit (no migration, no write) for the comparison.
fn open_live(paths: &AppPaths, probe: &dyn HardwareProbe, protector: &dyn KeyProtector, recovery_code: &str) -> Live {
    let db_path = paths.db_path();
    if !db_path.exists() {
        return Live::Absent;
    }
    let attempt = || -> Result<(Connection, crate::db::DbKey)> {
        let keyring = Keyring::load(&paths.keyring_path())?;
        let machine = MachineId::from_parts(&probe.probe());
        let master = match keyring.unwrap_hw_with(&machine, protector) {
            Ok((k, _)) => k,
            Err(_) => keyring.unwrap_recovery(recovery_code)?,
        };
        let conn = db::open(&db_path, &master)?;
        Ok((conn, master))
    };
    match attempt() {
        Ok((c, k)) => Live::Open(c, k),
        Err(e) => Live::Unreadable(e.to_string()),
    }
}

/// (table, counter) -> recorded heads (chain_seq, row_hash).
type Heads = BTreeMap<(String, i64), BTreeSet<(i64, String)>>;

/// Live chain heads per (table, counter): `chain_heads` rows plus each chained table's own tail.
fn live_heads(live: &Connection) -> Result<Heads> {
    let mut out: Heads = BTreeMap::new();
    let has_heads: bool = live.query_row(
        "SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'chain_heads'",
        [],
        |r| r.get(0),
    )?;
    if has_heads {
        let mut st = live.prepare("SELECT table_name, counter_id, chain_seq, row_hash FROM chain_heads")?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        for r in rows {
            let (t, c, s, h) = r?;
            out.entry((t, c)).or_default().insert((s, h));
        }
    }
    for spec in chain::specs() {
        let t = spec.table;
        let sql = format!(
            "SELECT counter_id, chain_seq, row_hash FROM {t} x WHERE chain_seq IS NOT NULL AND chain_seq = (SELECT MAX(chain_seq) FROM {t} y WHERE y.counter_id = x.counter_id)"
        );
        let mut st = live.prepare(&sql)?;
        let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))?;
        for r in rows {
            let (c, s, h) = r?;
            out.entry((t.to_string(), c)).or_default().insert((s, h));
        }
    }
    Ok(out)
}

/// Every live record the backup does not hold. Chains are hash-linked, so the walk down a live chain stops at the
/// first row the backup holds with the same chain_seq and row_hash: everything below it is identical.
fn find_loss(live: &Connection, backup: &Connection) -> Result<Loss> {
    let mut loss = Loss::default();
    let known: BTreeSet<&str> = chain::specs().iter().map(|s| s.table).collect();
    for ((table, counter), heads) in live_heads(live)? {
        if !known.contains(table.as_str()) {
            // An unknown name in chain_heads cannot be compared: count it as a loss rather than guess.
            *loss.rows.entry(table.clone()).or_default() += 1;
            continue;
        }
        let mut in_backup = backup
            .prepare(&format!("SELECT row_hash FROM {table} WHERE counter_id = ?1 AND chain_seq = ?2"))
            .ok();
        let mut backup_hash = |seq: i64| -> Option<String> {
            in_backup.as_mut().and_then(|st| {
                st.query_row(params![counter, seq], |r| r.get::<_, String>(0))
                    .optional()
                    .ok()
                    .flatten()
            })
        };
        if heads.iter().all(|(s, h)| backup_hash(*s).as_deref() == Some(h.as_str())) {
            continue;
        }
        let audit = table == "audit_log";
        let extra = if audit { ", event_type, details" } else { ", '', ''" };
        let mut st = live.prepare(&format!(
            "SELECT chain_seq, row_hash{extra} FROM {table} WHERE counter_id = ?1 AND chain_seq IS NOT NULL ORDER BY chain_seq DESC"
        ))?;
        let mut rows = st.query(params![counter])?;
        let mut seen: BTreeSet<(i64, String)> = BTreeSet::new();
        let mut lost = 0i64;
        while let Some(r) = rows.next()? {
            let seq: i64 = r.get(0)?;
            let hash: String = r.get(1)?;
            if backup_hash(seq).as_deref() == Some(hash.as_str()) {
                break;
            }
            let event: String = r.get(2)?;
            let details: String = r.get(3)?;
            if !(audit && ignorable_audit(&event, &details)) {
                lost += 1;
            }
            seen.insert((seq, hash));
        }
        // A recorded head that is neither in the backup nor in the live table walk is still a lost record.
        for (s, h) in &heads {
            if backup_hash(*s).as_deref() != Some(h.as_str()) && !seen.contains(&(*s, h.clone())) {
                lost += 1;
            }
        }
        if lost > 0 {
            *loss.rows.entry(table).or_default() += lost;
        }
    }
    Ok(loss)
}

/// Compares the verified backup with this computer's database. Returns (may switch, loss).
fn compare_with_live(
    paths: &AppPaths,
    probe: &dyn HardwareProbe,
    protector: &dyn KeyProtector,
    recovery_code: &str,
    v: &Verified,
    mode: Mode,
    checks: &mut Vec<Check>,
) -> Result<(bool, Loss)> {
    let unreadable = |checks: &mut Vec<Check>, e: String| match mode {
        Mode::Tv01 => {
            check(
                checks,
                "rollback",
                false,
                format!("this computer's database could not be read to compare with the backup ({e}); restore refused"),
            );
            (false, Loss::default())
        }
        Mode::NewPc => {
            check(
                checks,
                "rollback",
                true,
                // EA-30: allowed (disaster path), but said plainly: nothing on this computer could be compared.
                format!(
                    "WARNING: this computer's database cannot be opened ({e}), so it could not be compared with the backup. Bills and other records posted on this computer after the backup may be lost. Its files are kept beside the restored one (*.pre-restore-*)"
                ),
            );
            (true, Loss::default())
        }
    };
    let live = match open_live(paths, probe, protector, recovery_code) {
        Live::Absent => {
            check(checks, "rollback", true, "no database on this computer yet; nothing can be lost");
            return Ok((true, Loss::default()));
        }
        Live::Unreadable(e) => return Ok(unreadable(checks, e)),
        Live::Open(c, _) => c,
    };
    let backup = db::open(&v.scratch, &v.master)?;
    let found = find_loss(&live, &backup);
    drop(backup);
    drop(live);
    for ext in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", v.scratch.display()));
    }
    let loss = match found {
        Ok(l) => l,
        Err(e) => return Ok(unreadable(checks, e.to_string())),
    };
    if !loss.needed() {
        check(checks, "rollback", true, "every record on this computer is in the backup");
        return Ok((true, loss));
    }
    let what = loss.summary();
    let detail = match mode {
        Mode::Tv01 => format!(
            "this backup is older than the data on this computer. Restoring it would remove records posted after it: {what}. Restore refused. Only the Owner can accept this, with the Owner PIN"
        ),
        Mode::NewPc => format!(
            "this backup is older than the data on this computer. Restoring it would remove records posted after it: {what}. Restore refused. This computer's data still opens: choose a newer backup, or start TREZQORA and use TV01"
        ),
    };
    check(checks, "rollback", false, detail);
    Ok((false, loss))
}

#[allow(clippy::too_many_arguments)]
fn gate(
    paths: &AppPaths,
    probe: &dyn HardwareProbe,
    protector: &dyn KeyProtector,
    recovery_code: &str,
    v: &Verified,
    mode: Mode,
    rollback: Option<&RollbackApproval>,
    backup_path: &Path,
    now: &str,
    checks: &mut Vec<Check>,
) -> Result<Gate> {
    let (go, loss) = compare_with_live(paths, probe, protector, recovery_code, v, mode, checks)?;
    if go {
        return Ok(Gate::Go(None));
    }
    let (Mode::Tv01, Some(a), true) = (mode, rollback, loss.needed()) else {
        return Ok(Gate::Refuse(loss));
    };
    // The Owner accepts the rollback: Owner role and Owner PIN, checked on the live database (audit-logged there).
    let Live::Open(live, master) = open_live(paths, probe, protector, recovery_code) else {
        return Ok(Gate::Refuse(loss));
    };
    let secret = load_secret(&live, &master, "chain_master_secret")?;
    let (counter_id, counter_code) = app::self_counter(&live)?;
    let env = Env {
        chain_key: ChainKey::derive(&secret),
        counter_id,
        counter_code,
    };
    let file = backup_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    auth::approve_with_owner_pin(&live, &env, a.owner_id, a.owner_pin, "RESTORE_ROLLBACK", &file, now)?;
    let username: String = live.query_row("SELECT username FROM users WHERE id = ?1", params![a.owner_id], |r| r.get(0))?;
    drop(live);
    if let Some(c) = checks.iter_mut().rev().find(|c| c.name == "rollback") {
        c.ok = true;
        c.detail = format!("rollback accepted by Owner {username}: removes {}", loss.summary());
    }
    Ok(Gate::Go(Some(Accepted {
        owner_id: a.owner_id,
        username,
        loss,
    })))
}
