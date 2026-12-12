//! Backup engine (Blueprint 1.9). Produces `.trezbackup` files: an SQLCipher-encrypted copy of the database plus the
//! recovery-wrapped keyring, so a backup restores on a new PC with the Owner recovery code alone.
//! Layers written here: L2_LOCAL (or the %LOCALAPPDATA% fallback), L2_USB, L3_SYNC_FOLDER. Every file is re-read and
//! its SHA-256 recorded in `backup_logs`. Layer 4 (cloud) is queued by Stage 6 via `offline_job_queue`.
use crate::anchor::{audit_head_short, record_chain_anchors};
use crate::audit::Env;
use crate::db;
use crate::ids::next_id;
use crate::keyring::Keyring;
use crate::util::hex_encode;
use crate::{CoreError, Result};
use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;

const MAGIC: &[u8; 6] = b"TZBK1\n";
pub const EXT: &str = "trezbackup";

pub struct BackupDirs {
    /// `backup_local_dir` setting; empty or missing drive falls back to `fallback_dir`.
    pub local_dir: Option<PathBuf>,
    pub fallback_dir: PathBuf,
    pub usb_dir: Option<PathBuf>,
    pub sync_dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct BackupOutcome {
    pub layer: &'static str,
    pub path: String,
    pub ok: bool,
    pub error: String,
    /// Size and SHA-256 of the verified file (empty/0 on failure); recorded in `backup_logs`.
    pub size: usize,
    pub sha: String,
}

fn container(keyring: &Keyring, db_bytes: &[u8]) -> Result<Vec<u8>> {
    let kr = keyring.recovery_only().to_bytes()?;
    container_bytes(&kr, db_bytes)
}

fn container_bytes(kr: &[u8], db_bytes: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(MAGIC.len() + 12 + kr.len() + db_bytes.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(kr.len() as u32).to_be_bytes());
    out.extend_from_slice(kr);
    out.extend_from_slice(&(db_bytes.len() as u64).to_be_bytes());
    out.extend_from_slice(db_bytes);
    Ok(out)
}

/// Splits a `.trezbackup` into (recovery keyring, database bytes).
pub fn parse_container(bytes: &[u8]) -> Result<(Keyring, &[u8])> {
    let bad = || CoreError::Invalid("not a valid TREZQORA backup file".into());
    if bytes.len() < MAGIC.len() + 4 || &bytes[..MAGIC.len()] != MAGIC {
        return Err(bad());
    }
    let mut p = MAGIC.len();
    let klen = u32::from_be_bytes(bytes[p..p + 4].try_into().map_err(|_| bad())?) as usize;
    p += 4;
    let kr = bytes.get(p..p + klen).ok_or_else(bad)?;
    p += klen;
    let dlen = u64::from_be_bytes(bytes.get(p..p + 8).ok_or_else(bad)?.try_into().map_err(|_| bad())?) as usize;
    p += 8;
    let dbb = bytes.get(p..p + dlen).ok_or_else(bad)?;
    Ok((Keyring::from_bytes(kr)?, dbb))
}

fn sha256_hex(b: &[u8]) -> String {
    hex_encode(&Sha256::digest(b))
}

/// Consistent copy of the database. ONE backup step copies every page inside a single read snapshot, so a commit
/// made by the POS in the meantime can neither tear the copy nor restart it (a multi-step copy restarts whenever
/// another connection commits, which could starve a backup on a busy counter). The temporary file is encrypted
/// with the same key and is removed on every path.
fn snapshot_db(conn: &Connection, db_key: &[u8; 32], tmp: &Path) -> Result<Vec<u8>> {
    struct Cleanup<'a>(&'a Path);
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(self.0);
        }
    }
    let _ = std::fs::remove_file(tmp);
    let _cleanup = Cleanup(tmp);
    {
        let mut dest = Connection::open(tmp)?;
        dest.execute_batch(&format!("PRAGMA key = \"x'{}'\";", hex_encode(db_key)))?;
        let backup = rusqlite::backup::Backup::new(conn, &mut dest)?;
        // Done is the normal end. Anything else (busy, locked, more) is retried briefly, then reported.
        let mut tries = 0;
        while !matches!(backup.step(-1)?, rusqlite::backup::StepResult::Done) {
            tries += 1;
            if tries > 200 {
                return Err(CoreError::Invalid("the database stayed busy; the backup was not taken".into()));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    Ok(std::fs::read(tmp)?)
}

fn write_verified(dir: &Path, name: &str, data: &[u8]) -> Result<(PathBuf, String)> {
    std::fs::create_dir_all(dir)?;
    let final_path = dir.join(name);
    let tmp = dir.join(format!("{name}.tmp"));
    // EA-05: flushed to disk before the rename, so a power cut never leaves a half-written backup under its real name.
    crate::util::write_durable(&final_path, &tmp, data)?;
    let back = std::fs::read(&final_path)?;
    let (want, got) = (sha256_hex(data), sha256_hex(&back));
    if want != got {
        let _ = std::fs::remove_file(&final_path);
        return Err(CoreError::Invalid("backup verification failed: file differs after writing".into()));
    }
    parse_container(&back)?;
    Ok((final_path, got))
}

struct LogEntry<'a> {
    layer: &'a str,
    path: &'a str,
    size: usize,
    sha: &'a str,
    ok: bool,
    err: &'a str,
}

fn log_row(conn: &Connection, env: &Env, e: &LogEntry<'_>, now: &str) -> Result<()> {
    let id = next_id(conn, "backup_logs", env.counter_id)?;
    conn.execute(
        "INSERT INTO backup_logs(id, layer, destination_path, file_size_bytes, sha256_hex, status, error_msg, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![id, e.layer, e.path, e.size as i64, e.sha, if e.ok { "SUCCESS" } else { "FAILED" }, e.err, now],
    )?;
    Ok(())
}

/// Destinations for one cycle: the local folder (or the fallback when it is empty or its drive is missing), plus the
/// USB and sync folders when they currently exist.
fn backup_targets(dirs: &BackupDirs) -> Vec<(&'static str, PathBuf)> {
    let mut targets: Vec<(&'static str, PathBuf)> = Vec::new();
    let local = match &dirs.local_dir {
        Some(d) if !d.as_os_str().is_empty() && (d.exists() || d.parent().is_some_and(Path::exists)) => d.clone(),
        _ => dirs.fallback_dir.clone(),
    };
    targets.push(("L2_LOCAL", local));
    if let Some(u) = dirs.usb_dir.as_ref().filter(|u| !u.as_os_str().is_empty() && u.exists()) {
        targets.push(("L2_USB", u.clone()));
    }
    if let Some(s) = dirs.sync_dir.as_ref().filter(|s| !s.as_os_str().is_empty() && s.exists()) {
        targets.push(("L3_SYNC_FOLDER", s.clone()));
    }
    targets
}

/// Shown for a configured USB or synced folder that cannot be reached when a backup or a folder test runs.
pub const FOLDER_NOT_FOUND: &str = "folder not found";

/// Configured USB / synced folders that do not exist right now (drive unplugged, sync folder removed or renamed).
/// They are skipped by a backup (never created, so an absent drive letter is not filled on the system drive) and
/// listed by Back up now, Test backup folders and the backup status instead of being dropped silently.
pub fn missing_dirs(dirs: &BackupDirs) -> Vec<(&'static str, PathBuf)> {
    [("L2_USB", &dirs.usb_dir), ("L3_SYNC_FOLDER", &dirs.sync_dir)]
        .into_iter()
        .filter_map(|(layer, d)| {
            d.as_ref()
                .filter(|p| !p.as_os_str().is_empty() && !p.exists())
                .map(|p| (layer, p.clone()))
        })
        .collect()
}

/// Runs one backup cycle to every configured destination. Individual destination failures are logged and do not
/// stop the others. Returns one outcome per attempted destination.
pub fn create_backup(
    conn: &Connection,
    env: &Env,
    db_key: &[u8; 32],
    keyring: &Keyring,
    dirs: &BackupDirs,
    tmp_dir: &Path,
    now: &str,
) -> Result<Vec<BackupOutcome>> {
    record_chain_anchors(conn, env, "BACKUP", now)?;
    let head = audit_head_short(conn, env)?;
    std::fs::create_dir_all(tmp_dir)?;
    let snap = snapshot_db(conn, db_key, &tmp_dir.join("snapshot.tmp"))?;
    let data = container(keyring, &snap)?;
    let stamp: String = now.chars().filter(|c| c.is_ascii_digit()).collect(); // YYYYMMDDHHMMSS
    let name = format!("trezqora_{}_{}_{}.{EXT}", &stamp[..8], &stamp[8..], head);

    let targets = backup_targets(dirs);

    let mut out = Vec::new();
    for (layer, dir) in targets {
        match write_verified(&dir, &name, &data) {
            Ok((p, sha)) => {
                let ps = p.display().to_string();
                log_row(
                    conn,
                    env,
                    &LogEntry {
                        layer,
                        path: &ps,
                        size: data.len(),
                        sha: &sha,
                        ok: true,
                        err: "",
                    },
                    now,
                )?;
                out.push(BackupOutcome {
                    layer,
                    path: ps,
                    ok: true,
                    error: String::new(),
                    size: data.len(),
                    sha,
                });
            }
            Err(e) => {
                let ps = dir.join(&name).display().to_string();
                log_row(
                    conn,
                    env,
                    &LogEntry {
                        layer,
                        path: &ps,
                        size: 0,
                        sha: "",
                        ok: false,
                        err: &e.to_string(),
                    },
                    now,
                )?;
                out.push(BackupOutcome {
                    layer,
                    path: ps,
                    ok: false,
                    error: e.to_string(),
                    size: 0,
                    sha: String::new(),
                });
            }
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------ R0: off-lock backup jobs, safe retention, status

/// One running backup per database file in this process (a manual backup, the scheduler and the shift-close backup
/// must never write the same temporary or target file at the same time).
fn running() -> &'static std::sync::Mutex<std::collections::HashSet<PathBuf>> {
    static RUNNING: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<PathBuf>>> = std::sync::OnceLock::new();
    RUNNING.get_or_init(Default::default)
}

pub struct RunGuard(PathBuf);

impl RunGuard {
    pub fn try_acquire(db_path: &Path) -> Option<RunGuard> {
        let mut set = running().lock().unwrap_or_else(|e| e.into_inner());
        set.insert(db_path.to_path_buf()).then(|| RunGuard(db_path.to_path_buf()))
    }
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        running().lock().unwrap_or_else(|e| e.into_inner()).remove(&self.0);
    }
}

/// Retention default (Blueprint 1.9): last 30 daily + 12 monthly snapshots.
pub const KEEP_DAILY: usize = 30;
pub const KEEP_MONTHLY: usize = 12;
/// Every backup newer than this (relative to the newest backup) is kept regardless of the daily rule.
pub const RECENT_WINDOW_SECS: i64 = 48 * 3600;

/// A prepared backup. Created under the application lock (`prepare_job`: anchors, name, keyring bytes), executed WITHOUT
/// it (`execute`: read-only snapshot connection, file writes, read-back verification), and recorded under the lock
/// again (`finish`: log rows, failure audit row, safe retention). The lock is held only for the two short steps.
pub struct BackupJob {
    pub trigger: &'static str,
    read: db::ReadHandle,
    keyring_bytes: Vec<u8>,
    dirs: BackupDirs,
    tmp_dir: PathBuf,
    name: String,
    _guard: RunGuard,
}

pub struct JobSummary {
    pub ok: bool,
    pub pruned: usize,
}

#[allow(clippy::too_many_arguments)]
pub fn prepare_job(
    trigger: &'static str,
    conn: &Connection,
    env: &Env,
    db_path: &Path,
    db_key: &[u8; 32],
    keyring: &Keyring,
    dirs: BackupDirs,
    tmp_dir: &Path,
    now: &str,
) -> Result<BackupJob> {
    let guard = RunGuard::try_acquire(db_path).ok_or_else(|| CoreError::Invalid("a backup is already running".into()))?;
    record_chain_anchors(conn, env, "BACKUP", now)?;
    let head = audit_head_short(conn, env)?;
    std::fs::create_dir_all(tmp_dir)?;
    let stamp: String = now.chars().filter(|c| c.is_ascii_digit()).collect(); // YYYYMMDDHHMMSS
    if stamp.len() < 14 {
        return Err(CoreError::Invalid("bad backup timestamp".into()));
    }
    Ok(BackupJob {
        trigger,
        read: db::ReadHandle::new(db_path, db_key),
        keyring_bytes: keyring.recovery_only().to_bytes()?,
        dirs,
        tmp_dir: tmp_dir.to_path_buf(),
        name: format!("trezqora_{}_{}_{}.{EXT}", &stamp[..8], &stamp[8..], head),
        _guard: guard,
    })
}

impl BackupJob {
    /// Runs off the application lock. Never panics and never touches the writer connection: a failure to snapshot
    /// is reported as a failed outcome for every destination, so the caller can log it.
    pub fn execute(&self) -> Vec<BackupOutcome> {
        let targets = backup_targets(&self.dirs);
        let fail_all = |msg: String| -> Vec<BackupOutcome> {
            targets
                .iter()
                .map(|(layer, dir)| BackupOutcome {
                    layer,
                    path: dir.join(&self.name).display().to_string(),
                    ok: false,
                    error: msg.clone(),
                    size: 0,
                    sha: String::new(),
                })
                .collect()
        };
        let data = (|| -> Result<Vec<u8>> {
            let conn = self.read.open()?;
            let snap = snapshot_db(&conn, self.read.key(), &self.tmp_dir.join(format!("snapshot-{}.tmp", self.name)))?;
            container_bytes(&self.keyring_bytes, &snap)
        })();
        let data = match data {
            Ok(d) => d,
            Err(e) => return fail_all(e.to_string()),
        };
        targets
            .into_iter()
            .map(|(layer, dir)| match write_verified(&dir, &self.name, &data) {
                Ok((p, sha)) => BackupOutcome {
                    layer,
                    path: p.display().to_string(),
                    ok: true,
                    error: String::new(),
                    size: data.len(),
                    sha,
                },
                Err(e) => BackupOutcome {
                    layer,
                    path: dir.join(&self.name).display().to_string(),
                    ok: false,
                    error: e.to_string(),
                    size: 0,
                    sha: String::new(),
                },
            })
            .collect()
    }

    /// The configured USB / synced folders this job skipped because they were not found, as failed outcomes for the
    /// Owner's screen. Not passed to `finish`: an unplugged drive is not a failed backup (no log row, no retry back-off).
    pub fn not_found(&self) -> Vec<BackupOutcome> {
        missing_dirs(&self.dirs)
            .into_iter()
            .map(|(layer, dir)| BackupOutcome {
                layer,
                path: dir.display().to_string(),
                ok: false,
                error: FOLDER_NOT_FOUND.to_string(),
                size: 0,
                sha: String::new(),
            })
            .collect()
    }

    /// Under the application lock: one `backup_logs` row per destination (success and failure), one chained
    /// `BACKUP_FAILED` audit row when anything failed, then retention for every destination that just verified.
    pub fn finish(&self, conn: &Connection, env: &Env, outcomes: &[BackupOutcome], now: &str) -> Result<JobSummary> {
        let mut pruned = 0;
        crate::db::atomic(
            conn,
            |_| false,
            || {
                for o in outcomes {
                    log_row(
                        conn,
                        env,
                        &LogEntry {
                            layer: o.layer,
                            path: &o.path,
                            size: o.size,
                            sha: &o.sha,
                            ok: o.ok,
                            err: &o.error,
                        },
                        now,
                    )?;
                }
                let failed: Vec<String> = outcomes
                    .iter()
                    .filter(|o| !o.ok)
                    .map(|o| format!("{}: {}", o.layer, o.error))
                    .collect();
                if !failed.is_empty() {
                    let detail: String = format!("{} {}", self.trigger, failed.join("; ")).chars().take(900).collect();
                    crate::audit::log(conn, env, "BACKUP_FAILED", None, &self.name, &detail, now)?;
                }
                Ok(())
            },
        )?;
        // Retention touches files only, after the log rows are safe. A failure here never fails the backup.
        for o in outcomes.iter().filter(|o| o.ok) {
            if let Some(dir) = Path::new(&o.path).parent() {
                pruned += prune_dir_safe(dir, &self.name, KEEP_DAILY, KEEP_MONTHLY).unwrap_or(0);
            }
        }
        Ok(JobSummary {
            ok: !outcomes.is_empty() && outcomes.iter().any(|o| o.ok),
            pruned,
        })
    }
}

/// Retention that cannot leave a folder without a good backup. Deletes nothing unless the file written this cycle
/// (`just_written`) is present and still parses as a backup; never deletes `just_written` or the newest backup in the
/// folder; removes only files named like our backups; also removes stale `.tmp` leftovers from an interrupted run.
pub fn prune_dir_safe(dir: &Path, just_written: &str, keep_daily: usize, keep_monthly: usize) -> Result<usize> {
    let bytes = std::fs::read(dir.join(just_written))?;
    parse_container(&bytes)?; // unreadable newest file: keep everything
    let names: Vec<String> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    let newest = names
        .iter()
        .filter(|n| parse_backup_name(n).is_some())
        .max_by_key(|n| parse_backup_name(n).map(|p| p.1))
        .cloned();
    // Hot window: every backup of the last 48 hours before the newest one is kept, so a mistake found a few hours
    // later (a mass delete, a bad import) can still be undone from a copy that pre-dates it. Older days thin out
    // to one per day and one per month (`plan_retention`).
    let recent_cutoff = newest
        .as_deref()
        .and_then(parse_backup_name)
        .and_then(|(day, stamp)| {
            let t = format!("{day} {}:{}:{}", &stamp[8..10], &stamp[10..12], &stamp[12..14]);
            crate::util::add_secs(&t, -RECENT_WINDOW_SECS).ok()
        })
        .map(|t| t.chars().filter(|c| c.is_ascii_digit()).collect::<String>());
    let mut removed = 0;
    for n in plan_retention(&names, keep_daily.max(1), keep_monthly) {
        if n == just_written || newest.as_deref() == Some(n.as_str()) {
            continue;
        }
        let recent = match (&recent_cutoff, parse_backup_name(&n)) {
            (Some(cut), Some((_, stamp))) => stamp.as_str() >= cut.as_str(),
            _ => false,
        };
        if recent {
            continue;
        }
        if std::fs::remove_file(dir.join(&n)).is_ok() {
            removed += 1;
        }
    }
    let stale = Duration::from_secs(3600);
    for n in names
        .iter()
        .filter(|n| n.starts_with("trezqora_") && n.ends_with(&format!(".{EXT}.tmp")))
    {
        let old = std::fs::metadata(dir.join(n))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > stale);
        if old {
            let _ = std::fs::remove_file(dir.join(n));
        }
    }
    Ok(removed)
}

#[derive(Debug, Clone)]
pub struct ProbeResult {
    pub layer: &'static str,
    pub dir: String,
    pub ok: bool,
    pub error: String,
}

/// "Test backup folders": writes, re-reads and deletes a tiny probe file in every destination a backup would use now.
/// Creates no backup and never touches existing backups.
/// A configured USB / synced folder that does not exist is listed as not found and is never created.
pub fn probe_dirs(dirs: &BackupDirs, now: &str) -> Vec<ProbeResult> {
    let stamp: String = now.chars().filter(|c| c.is_ascii_digit()).collect();
    let missing = missing_dirs(dirs).into_iter().map(|(layer, dir)| ProbeResult {
        layer,
        dir: dir.display().to_string(),
        ok: false,
        error: FOLDER_NOT_FOUND.to_string(),
    });
    backup_targets(dirs)
        .into_iter()
        .map(|(layer, dir)| {
            let file = dir.join(format!(".trezqora_probe_{stamp}.tmp"));
            let r = (|| -> Result<()> {
                std::fs::create_dir_all(&dir)?;
                std::fs::write(&file, b"TREZQORA backup folder test")?;
                let back = std::fs::read(&file)?;
                std::fs::remove_file(&file)?;
                if back != b"TREZQORA backup folder test" {
                    return Err(CoreError::Invalid("the folder returned different data than was written".into()));
                }
                Ok(())
            })();
            if r.is_err() {
                let _ = std::fs::remove_file(&file);
            }
            ProbeResult {
                layer,
                dir: dir.display().to_string(),
                ok: r.is_ok(),
                error: r.err().map(|e| e.to_string()).unwrap_or_default(),
            }
        })
        .chain(missing)
        .collect()
}

/// Extracts the database from a backup into `out_db` and returns the recovery-wrapped keyring.
pub fn extract_backup(path: &Path, out_db: &Path) -> Result<Keyring> {
    let bytes = std::fs::read(path)?;
    let (kr, dbb) = parse_container(&bytes)?;
    std::fs::write(out_db, dbb)?;
    Ok(kr)
}

/// Opens a backup with the master key and runs an integrity check (used by Disaster Recovery).
pub fn verify_backup(path: &Path, key: &[u8; 32], scratch: &Path) -> Result<()> {
    extract_backup(path, scratch)?;
    let conn = db::open_readonly_check(scratch, key)?;
    let res: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    drop(conn);
    let _ = std::fs::remove_file(scratch);
    if res == "ok" {
        Ok(())
    } else {
        Err(CoreError::Invalid(format!("backup integrity check failed: {res}")))
    }
}

/// `trezqora_YYYYMMDD_HHMMSS_<head>.trezbackup` -> ("YYYY-MM-DD", "YYYYMMDDHHMMSS")
pub fn parse_backup_name(name: &str) -> Option<(String, String)> {
    let rest = name.strip_prefix("trezqora_")?.strip_suffix(&format!(".{EXT}"))?;
    let mut it = rest.split('_');
    let (d, t) = (it.next()?, it.next()?);
    if d.len() != 8 || t.len() != 6 || !d.chars().chain(t.chars()).all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..]), format!("{d}{t}")))
}

/// Retention: keep the newest backup of each of the last `keep_daily` days plus the newest of each of the last
/// `keep_monthly` months; returns the file names that may be deleted. Backups only; business records are never purged.
pub fn plan_retention(names: &[String], keep_daily: usize, keep_monthly: usize) -> Vec<String> {
    let mut parsed: Vec<(String, String, String)> = names
        .iter()
        .filter_map(|n| parse_backup_name(n).map(|(d, s)| (n.clone(), d, s)))
        .collect();
    parsed.sort_by(|a, b| b.2.cmp(&a.2)); // newest first
    let mut keep: std::collections::HashSet<String> = std::collections::HashSet::new();
    let (mut days, mut months): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    for (name, date, _) in &parsed {
        if !days.contains(date) && days.len() < keep_daily {
            days.push(date.clone());
            keep.insert(name.clone());
        }
        let month = date[..7].to_string();
        if !months.contains(&month) && months.len() < keep_monthly {
            months.push(month);
            keep.insert(name.clone());
        }
    }
    parsed
        .into_iter()
        .filter(|(n, _, _)| !keep.contains(n))
        .map(|(n, _, _)| n)
        .collect()
}

pub fn prune_dir(dir: &Path, keep_daily: usize, keep_monthly: usize) -> Result<usize> {
    let names: Vec<String> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    let doomed = plan_retention(&names, keep_daily, keep_monthly);
    for n in &doomed {
        std::fs::remove_file(dir.join(n))?;
    }
    Ok(doomed.len())
}
