//! Scheduled backups (R0, F-04). The scheduler itself is a worker in the app shell; everything it DECIDES lives here so it
//! can be tested without a window. State is read from the database (`backup_logs`, `license_state`), never from a
//! timer in memory, so an application restart, a PC that was off, or a missed slot all lead to the same, correct answer:
//! "is a backup due now?". At most one backup is due at a time; missed slots are never replayed one by one.
use crate::backup::BackupDirs;
use crate::util::{add_secs, diff_secs};
use crate::Result;
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;
use std::path::Path;

/// Blueprint 1.9: "every 2 hours". A backup is taken when something was posted since the last good one.
pub const INTERVAL_SECS: i64 = 2 * 3600;
/// Even with no posting at all, an open app takes one backup a day (covers changes that are not postings).
pub const DAILY_FLOOR_SECS: i64 = 24 * 3600;
/// EA-16: the synced folder is "stale" when its last good copy is older than a day plus one 2-hour slot.
pub const SYNC_STALE_SECS: i64 = DAILY_FLOOR_SECS + INTERVAL_SECS;
/// After a failed attempt, retry no sooner than this (a missing USB drive must not be hammered every minute).
pub const RETRY_AFTER_FAILURE_SECS: i64 = 15 * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Due {
    Run(&'static str),
    Wait(&'static str),
}

const LAYERS: &str = "layer IN ('L2_LOCAL', 'L2_USB', 'L3_SYNC_FOLDER')";

fn max_ts(conn: &Connection, status: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            &format!("SELECT MAX(created_at) FROM backup_logs WHERE status = ?1 AND {LAYERS}"),
            [status],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

/// Is a backup due at `now`? Pure decision from stored state.
pub fn decide(conn: &Connection, now: &str) -> Result<Due> {
    let last_ok = max_ts(conn, "SUCCESS")?;
    let last_bad = max_ts(conn, "FAILED")?;
    // A failed attempt newer than the last success: back off, then try again.
    if let Some(bad) = &last_bad {
        if last_ok.as_deref().is_none_or(|ok| bad.as_str() > ok) && diff_secs(now, bad)? < RETRY_AFTER_FAILURE_SECS {
            return Ok(Due::Wait("retry back-off after a failed backup"));
        }
    }
    let Some(ok) = last_ok else {
        return Ok(Due::Run("no successful backup yet"));
    };
    let since_ok = diff_secs(now, &ok)?;
    if since_ok < 0 {
        return Ok(Due::Wait("the clock is behind the last backup"));
    }
    if since_ok >= DAILY_FLOOR_SECS {
        return Ok(Due::Run("last good backup is more than a day old"));
    }
    if since_ok >= INTERVAL_SECS {
        let highest: String = conn.query_row("SELECT highest_tx_timestamp FROM license_state WHERE id = 1", [], |r| r.get(0))?;
        if highest.as_str() > ok.as_str() {
            return Ok(Due::Run("postings since the last good backup"));
        }
        return Ok(Due::Wait("nothing posted since the last good backup"));
    }
    Ok(Due::Wait("last good backup is recent"))
}

/// When the next scheduled slot opens, for display (UTC). `None` while a first backup is still due.
pub fn next_slot(last_success: Option<&str>) -> Option<String> {
    last_success.and_then(|t| add_secs(t, INTERVAL_SECS).ok())
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BackupStatus {
    pub last_success_at: Option<String>,
    /// Whole minutes since the last good backup at `now` (None if there never was one).
    pub age_minutes: Option<i64>,
    pub last_failure_at: Option<String>,
    pub last_failure_error: String,
    /// True when the latest attempt failed (no success since).
    pub failing: bool,
    /// True when no configured destination is on another drive/device than the data folder.
    pub only_on_data_disk: bool,
    /// Configured USB / synced folders that cannot be reached now, e.g. `USB folder E:\TrezqoraBackups`. Empty from
    /// `status` (no file-system call there); filled by the caller from `missing_folders` without the application lock,
    /// because checking an offline network share can take seconds.
    pub missing_folders: Vec<String>,
    pub next_slot_at: Option<String>,
    /// EA-16: the configured synced folder (the off-site copy) when it has no good copy, its last copy failed, or its
    /// last good copy is older than `SYNC_STALE_SECS`, e.g. `Synced folder D:\OneDrive\Trezqora: last good copy 30 h
    /// ago`. From the database only (no file-system call).
    pub stale_folders: Vec<String>,
}

/// First path component (drive prefix on Windows, root on Unix), lower-cased: two paths with the same key are on the
/// same volume for this purpose.
fn volume_key(p: &Path) -> String {
    p.components()
        .next()
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// A copy exists off the data disk when a USB or sync folder is configured, or the local folder is on another drive.
pub fn has_off_disk_copy(dirs: &BackupDirs, data_dir: &Path) -> bool {
    let set = |d: &Option<std::path::PathBuf>| d.as_ref().is_some_and(|p| !p.as_os_str().is_empty());
    set(&dirs.usb_dir)
        || set(&dirs.sync_dir)
        || dirs
            .local_dir
            .as_ref()
            .is_some_and(|p| !p.as_os_str().is_empty() && volume_key(p) != volume_key(data_dir))
}

/// Configured USB / synced folders that cannot be reached now, as the Owner reads them. Touches the file system:
/// call it without the application lock.
pub fn missing_folders(dirs: &BackupDirs) -> Vec<String> {
    crate::backup::missing_dirs(dirs)
        .into_iter()
        .map(|(layer, p)| format!("{} {}", if layer == "L2_USB" { "USB folder" } else { "Synced folder" }, p.display()))
        .collect()
}

/// EA-16: what the Owner must know about the configured synced folder, from `backup_logs` rows written to it.
fn sync_folder_problem(conn: &Connection, dir: &Path, now: &str) -> Result<Option<String>> {
    let shown = dir.display().to_string();
    // Rows for files inside this folder only ("...\Trezqora2\..." is not "...\Trezqora\...").
    let prefix = format!("{}{}", shown.trim_end_matches(['/', '\\']), std::path::MAIN_SEPARATOR);
    let last = |status: &str| -> Result<Option<(String, String)>> {
        Ok(conn
            .query_row(
                "SELECT created_at, error_msg FROM backup_logs WHERE layer = 'L3_SYNC_FOLDER' AND status = ?1
                   AND substr(destination_path, 1, length(?2)) = ?2 ORDER BY created_at DESC, id DESC LIMIT 1",
                rusqlite::params![status, prefix],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    };
    let ok = last("SUCCESS")?;
    let bad = last("FAILED")?;
    let msg = match (&ok, &bad) {
        (_, Some((b, err))) if ok.as_ref().is_none_or(|(o, _)| b.as_str() > o.as_str()) => Some(format!("the last copy failed ({err})")),
        (None, _) => Some("no good copy yet".to_string()),
        (Some((o, _)), _) => {
            let secs = diff_secs(now, o)?;
            (secs > SYNC_STALE_SECS).then(|| {
                let h = secs / 3600;
                format!(
                    "last good copy {}",
                    if h < 48 {
                        format!("{h} h ago")
                    } else {
                        format!("{} days ago", h / 24)
                    }
                )
            })
        }
    };
    Ok(msg.map(|m| format!("Synced folder {shown}: {m}")))
}

pub fn status(conn: &Connection, dirs: &BackupDirs, data_dir: &Path, now: &str) -> Result<BackupStatus> {
    let last_ok = max_ts(conn, "SUCCESS")?;
    let last_bad = max_ts(conn, "FAILED")?;
    let err = match &last_bad {
        Some(t) => conn
            .query_row(
                &format!(
                    "SELECT error_msg FROM backup_logs WHERE status = 'FAILED' AND created_at = ?1 AND {LAYERS} ORDER BY id DESC LIMIT 1"
                ),
                [t],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .unwrap_or_default(),
        None => String::new(),
    };
    let age = match &last_ok {
        Some(t) => diff_secs(now, t).ok().map(|s| (s / 60).max(0)),
        None => None,
    };
    let failing = match (&last_ok, &last_bad) {
        (_, None) => false,
        (None, Some(_)) => true,
        (Some(ok), Some(bad)) => bad.as_str() > ok.as_str(),
    };
    Ok(BackupStatus {
        next_slot_at: next_slot(last_ok.as_deref()),
        last_success_at: last_ok,
        age_minutes: age,
        last_failure_at: last_bad,
        last_failure_error: err,
        failing,
        only_on_data_disk: !has_off_disk_copy(dirs, data_dir),
        missing_folders: Vec::new(),
        stale_folders: match dirs.sync_dir.as_ref().filter(|p| !p.as_os_str().is_empty()) {
            Some(d) => sync_folder_problem(conn, d, now)?.into_iter().collect(),
            None => Vec::new(),
        },
    })
}
