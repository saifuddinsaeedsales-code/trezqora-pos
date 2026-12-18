//! EA-16 (enterprise audit): the off-site copy is the synced folder (OneDrive / Google Drive desktop folder); there is
//! no cloud API and no new network code. The Owner is told when that folder has no recent good copy (stale or failing
//! while the local copy works), and an interrupted copy never leaves a partial file in the folder for the cloud app to
//! upload. All data is synthetic.
use crate::backup::{self, BackupDirs};
use crate::backup_sched;
use crate::tests_stage2::{fx, Fx};
use crate::util::{add_secs, Clock};
use std::path::{Path, PathBuf};

fn dirs(f: &Fx, sync: Option<PathBuf>) -> BackupDirs {
    BackupDirs {
        local_dir: None,
        fallback_dir: f._dir.path().join("fallback"),
        usb_dir: None,
        sync_dir: sync,
    }
}

fn backup_at(f: &Fx, d: BackupDirs, now: &str) {
    let job = backup::prepare_job(
        "MANUAL",
        &f.ctx.conn,
        &f.ctx.env,
        &f.ctx.paths.db_path(),
        &f.ctx.db_key,
        &f.ctx.keyring,
        d,
        &f.ctx.paths.tmp_dir(),
        now,
    )
    .unwrap();
    let out = job.execute();
    assert!(job.finish(&f.ctx.conn, &f.ctx.env, &out, now).unwrap().ok);
}

fn stale(f: &Fx, d: &BackupDirs, now: &str) -> Vec<String> {
    backup_sched::status(&f.ctx.conn, d, &f.ctx.paths.data_dir, now)
        .unwrap()
        .stale_folders
}

fn log(f: &Fx, layer: &str, path: &Path, ok: bool, err: &str, at: &str) {
    let id = crate::ids::next_id(&f.ctx.conn, "backup_logs", 1).unwrap();
    f.ctx
        .conn
        .execute(
            "INSERT INTO backup_logs(id, layer, destination_path, status, error_msg, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![
                id,
                layer,
                path.join("trezqora_x.trezbackup").display().to_string(),
                if ok { "SUCCESS" } else { "FAILED" },
                err,
                at
            ],
        )
        .unwrap();
}

#[test]
fn a_synced_folder_without_a_recent_good_copy_is_reported() {
    let f = fx();
    let sync = f._dir.path().join("OneDrive").join("Trezqora");
    std::fs::create_dir_all(&sync).unwrap();
    let d = dirs(&f, Some(sync.clone()));
    let t0 = f.clock.now_utc();

    // Not configured: nothing to report. Configured with a fresh copy: nothing to report.
    assert!(stale(&f, &dirs(&f, None), &t0).is_empty());
    backup_at(&f, dirs(&f, Some(sync.clone())), &t0);
    assert!(stale(&f, &d, &t0).is_empty());
    assert!(stale(&f, &d, &add_secs(&t0, 25 * 3600).unwrap()).is_empty());

    // More than 26 hours (a day plus one 2-hour slot) without a good copy there: reported, folder named.
    let s = stale(&f, &d, &add_secs(&t0, 27 * 3600).unwrap());
    assert_eq!(s.len(), 1, "{s:?}");
    assert!(s[0].starts_with(&format!("Synced folder {}", sync.display())), "{}", s[0]);
    assert!(s[0].contains("last good copy 27 h ago"), "{}", s[0]);

    // The local copy works but the synced folder fails: reported with the error, though the overall status is not
    // "failing" (another destination succeeded in the same run).
    let t1 = add_secs(&t0, 3600).unwrap();
    log(&f, "L2_LOCAL", &f._dir.path().join("fallback"), true, "", &t1);
    log(&f, "L3_SYNC_FOLDER", &sync, false, "Access is denied.", &t1);
    let st = backup_sched::status(&f.ctx.conn, &d, &f.ctx.paths.data_dir, &t1).unwrap();
    assert!(!st.failing);
    assert_eq!(st.stale_folders.len(), 1, "{:?}", st.stale_folders);
    assert!(
        st.stale_folders[0].contains("the last copy failed (Access is denied.)"),
        "{}",
        st.stale_folders[0]
    );

    // A new synced folder (setting changed) has no good copy yet; a folder whose name starts the same is not mixed up.
    let other = f._dir.path().join("OneDrive").join("Trezqora2");
    let s = stale(&f, &dirs(&f, Some(other.clone())), &t1);
    assert_eq!(s, vec![format!("Synced folder {}: no good copy yet", other.display())]);
}

#[test]
fn an_interrupted_copy_leaves_no_partial_file() {
    let f = fx();
    let sync = f._dir.path().join("sync");
    std::fs::create_dir_all(&sync).unwrap();
    let snap = f._dir.path().join("snap.bin");
    std::fs::write(&snap, vec![7u8; 4096]).unwrap();
    // The final name is taken by a folder, so the copy fails at the last step (like a sync app locking the file).
    let name = "trezqora_20261207_100000_abcd.trezbackup";
    std::fs::create_dir_all(sync.join(name)).unwrap();
    assert!(backup::write_verified(&sync, name, b"keyring", &snap).is_err());
    let left: Vec<String> = std::fs::read_dir(&sync)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".tmp"))
        .collect();
    assert!(left.is_empty(), "partial copy left for the cloud app to upload: {left:?}");
}
