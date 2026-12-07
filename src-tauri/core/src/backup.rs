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
}

fn container(keyring: &Keyring, db_bytes: &[u8]) -> Result<Vec<u8>> {
    let kr = keyring.recovery_only().to_bytes()?;
    let mut out = Vec::with_capacity(MAGIC.len() + 12 + kr.len() + db_bytes.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(kr.len() as u32).to_be_bytes());
    out.extend_from_slice(&kr);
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

fn snapshot_db(conn: &Connection, db_key: &[u8; 32], tmp: &Path) -> Result<Vec<u8>> {
    let _ = std::fs::remove_file(tmp);
    {
        let mut dest = Connection::open(tmp)?;
        dest.execute_batch(&format!("PRAGMA key = \"x'{}'\";", hex_encode(db_key)))?;
        let backup = rusqlite::backup::Backup::new(conn, &mut dest)?;
        backup.run_to_completion(64, Duration::from_millis(0), None)?;
    }
    let bytes = std::fs::read(tmp)?;
    let _ = std::fs::remove_file(tmp);
    Ok(bytes)
}

fn write_verified(dir: &Path, name: &str, data: &[u8]) -> Result<(PathBuf, String)> {
    std::fs::create_dir_all(dir)?;
    let final_path = dir.join(name);
    let tmp = dir.join(format!("{name}.tmp"));
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, &final_path)?;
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
                });
            }
        }
    }
    Ok(out)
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
