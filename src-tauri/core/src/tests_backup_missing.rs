//! A configured USB or synced backup folder that cannot be reached (drive unplugged, sync folder gone) is reported as
//! "not found" by Back up now, Test backup folders and the backup status. The local backup still runs.
use crate::backup::{self, BackupDirs};
use crate::backup_sched;
use crate::tests_stage2::fx;
use crate::util::Clock;
use std::path::PathBuf;

fn dirs(f: &crate::tests_stage2::Fx, usb: Option<PathBuf>, sync: Option<PathBuf>) -> BackupDirs {
    BackupDirs {
        local_dir: None,
        fallback_dir: f._dir.path().join("fallback"),
        usb_dir: usb,
        sync_dir: sync,
    }
}

#[test]
fn missing_usb_and_sync_folders_are_listed_and_the_local_backup_still_runs() {
    let f = fx();
    let usb = f._dir.path().join("no-usb-drive").join("TrezqoraBackups");
    let sync = f._dir.path().join("no-onedrive");
    let mk = || dirs(&f, Some(usb.clone()), Some(sync.clone()));
    let d = mk();
    let now = f.clock.now_utc();

    // Back up now: the local copy is written and verified; each unreachable folder comes back as "not found".
    let job = backup::prepare_job(
        "MANUAL",
        &f.ctx.conn,
        &f.ctx.env,
        &f.ctx.paths.db_path(),
        &f.ctx.db_key,
        &f.ctx.keyring,
        mk(),
        &f.ctx.paths.tmp_dir(),
        &now,
    )
    .unwrap();
    let out = job.execute();
    let sum = job.finish(&f.ctx.conn, &f.ctx.env, &out, &now).unwrap();
    assert!(sum.ok, "the local backup still succeeds");
    assert_eq!(out.len(), 1, "only reachable folders are written: {out:?}");
    assert!(out[0].ok && out[0].layer == "L2_LOCAL");
    let nf = job.not_found();
    assert_eq!(nf.len(), 2, "{nf:?}");
    assert_eq!((nf[0].layer, nf[1].layer), ("L2_USB", "L3_SYNC_FOLDER"));
    assert!(nf.iter().all(|o| !o.ok && o.error == backup::FOLDER_NOT_FOUND));
    assert_eq!(nf[0].path, usb.display().to_string());
    assert!(!usb.exists() && !sync.exists(), "a missing folder is never created");

    // Test backup folders: the same two folders are listed as not found, after the local one.
    let p = backup::probe_dirs(&d, &now);
    assert_eq!(p.len(), 3, "{p:?}");
    assert!(p[0].ok && p[0].layer == "L2_LOCAL");
    assert_eq!(
        (p[1].layer, p[1].ok, p[1].error.as_str()),
        ("L2_USB", false, backup::FOLDER_NOT_FOUND)
    );
    assert_eq!(
        (p[2].layer, p[2].ok, p[2].error.as_str()),
        ("L3_SYNC_FOLDER", false, backup::FOLDER_NOT_FOUND)
    );
    assert!(!usb.exists() && !sync.exists(), "the probe never creates a missing folder");

    // Status: the Owner is told which folders are unreachable.
    let s = backup_sched::status(&f.ctx.conn, &d, &f.ctx.paths.data_dir, &now).unwrap();
    assert!(
        s.missing_folders.is_empty(),
        "status makes no file-system call; the caller fills it off the lock"
    );
    assert_eq!(
        backup_sched::missing_folders(&d),
        vec![format!("USB folder {}", usb.display()), format!("Synced folder {}", sync.display())]
    );
    assert!(!s.failing, "an unplugged USB is not a failed backup");
}

#[test]
fn reachable_or_unset_folders_are_never_reported_missing() {
    let f = fx();
    let usb = f._dir.path().join("usb");
    std::fs::create_dir_all(&usb).unwrap();
    let now = f.clock.now_utc();
    for d in [
        dirs(&f, Some(usb.clone()), None),
        dirs(&f, None, None),
        dirs(&f, Some(PathBuf::new()), None),
    ] {
        assert!(backup::missing_dirs(&d).is_empty());
        assert!(backup::probe_dirs(&d, &now).iter().all(|p| p.ok));
        assert!(backup_sched::missing_folders(&d).is_empty());
    }
}
