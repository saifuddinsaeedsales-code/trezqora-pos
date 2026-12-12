//! EA-05 (enterprise audit): the backup file, the keyring and the external anchor are flushed to disk (fsync) before
//! they replace the old file, so a power cut right after a write cannot leave an empty or half-written file behind.
//! The keyring also keeps the previous good copy as `keyring.json.bak`, used when `keyring.json` is missing or damaged.
//! All data is synthetic.
use crate::anchor::{self, AnchorData};
use crate::app;
use crate::backup::{self, BackupDirs};
use crate::keyring::Keyring;
use crate::machine::{MachineId, MachineParts};
use crate::test_seams::take_durable_synced;
use crate::tests_stage2::fx;
use crate::util::Clock;
use std::path::Path;

fn machine() -> MachineId {
    MachineId::from_parts(&MachineParts {
        board: Some("BOARD-EA05".into()),
        cpu: Some("CPU-EA05".into()),
        disk: Some("DISK-EA05".into()),
    })
}

fn synced_names() -> Vec<String> {
    take_durable_synced()
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .collect()
}

#[test]
fn keyring_save_is_flushed_to_disk_and_keeps_the_previous_copy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keyring.json");
    let (kr, _key, _code) = Keyring::create(&machine()).unwrap();
    let _ = take_durable_synced();
    kr.save(&path).unwrap();
    let names = synced_names();
    assert!(
        names.iter().any(|n| n == "keyring.json.tmp"),
        "keyring must be fsynced before rename: {names:?}"
    );
    let bak = dir.path().join("keyring.json.bak");
    assert!(bak.exists(), "a first save also writes keyring.json.bak");
    assert!(
        names.iter().any(|n| n.starts_with("keyring.json.bak")),
        "the .bak copy is fsynced too: {names:?}"
    );

    // A second save keeps the previous good file as the .bak.
    let before = std::fs::read(&path).unwrap();
    let (kr2, _, _) = Keyring::create(&machine()).unwrap();
    kr2.save(&path).unwrap();
    assert_eq!(std::fs::read(&bak).unwrap(), before, ".bak holds the previous keyring");
}

#[test]
fn keyring_load_falls_back_to_the_bak_copy_when_the_main_file_is_lost_or_damaged() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keyring.json");
    let m = machine();
    let (kr, key, _code) = Keyring::create(&m).unwrap();
    kr.save(&path).unwrap();

    // Damaged (a power cut left an empty file): the .bak copy unlocks the same database key.
    std::fs::write(&path, b"").unwrap();
    let loaded = Keyring::load(&path).expect("damaged keyring.json falls back to .bak");
    assert_eq!(loaded.unwrap_hw(&m).unwrap().0.as_slice(), key.as_slice());

    // Missing: same, and the installation still counts as set up.
    std::fs::remove_file(&path).unwrap();
    let loaded = Keyring::load(&path).expect("missing keyring.json falls back to .bak");
    assert_eq!(loaded.unwrap_hw(&m).unwrap().0.as_slice(), key.as_slice());
    let paths = app::AppPaths {
        data_dir: dir.path().to_path_buf(),
        anchor_dir: dir.path().join("anchor"),
        fallback_backup_dir: dir.path().join("bk"),
    };
    std::fs::write(paths.db_path(), b"x").unwrap();
    assert!(app::is_initialized(&paths), "keyring.json.bak alone keeps the install recognised");

    // A damaged keyring.json never overwrites a good .bak.
    std::fs::write(&path, b"{damaged").unwrap();
    let bak_before = std::fs::read(path.with_extension("json.bak")).unwrap();
    loaded.save(&path).unwrap();
    assert_eq!(std::fs::read(path.with_extension("json.bak")).unwrap(), bak_before);
}

#[test]
fn anchor_file_is_flushed_to_disk_before_rename() {
    let dir = tempfile::tempdir().unwrap();
    let _ = take_durable_synced();
    anchor::write(
        dir.path(),
        &AnchorData {
            highest_tx_timestamp: "2026-12-12 10:00:00".into(),
            trial_started: None,
            counter: 1,
            highest_issued_at: None,
        },
    )
    .unwrap();
    let names = synced_names();
    assert!(
        names.iter().any(|n| n == "anchor.json.tmp"),
        "anchor must be fsynced before rename: {names:?}"
    );
}

#[test]
fn backup_file_is_flushed_to_disk_before_rename() {
    let f = fx();
    let now = f.clock.now_utc();
    let job = backup::prepare_job(
        "MANUAL",
        &f.ctx.conn,
        &f.ctx.env,
        &f.ctx.paths.db_path(),
        &f.ctx.db_key,
        &f.ctx.keyring,
        BackupDirs {
            local_dir: None,
            fallback_dir: f._dir.path().join("fallback"),
            usb_dir: None,
            sync_dir: None,
        },
        &f.ctx.paths.tmp_dir(),
        &now,
    )
    .unwrap();
    let _ = take_durable_synced();
    let out = job.execute();
    assert!(out[0].ok, "{out:?}");
    let names = synced_names();
    let want = format!("{}.tmp", Path::new(&out[0].path).file_name().unwrap().to_string_lossy());
    assert!(names.contains(&want), "backup must be fsynced before rename: {names:?}");
}
