//! EA-36 (enterprise audit): a power cut in the middle of a restore can leave the data folder with the previous
//! database and keyring renamed to `*.pre-restore-<time>` and no live database. That must not look like a new
//! computer: the First-Time Wizard (a NEW empty installation) is refused and the start screen says what happened.
//! All data is synthetic.
use crate::app::{self, AppPaths, SetupInput};
use crate::machine::{FixedProbe, MachineParts};
use crate::util::FixedClock;

fn paths(root: &std::path::Path) -> AppPaths {
    AppPaths {
        data_dir: root.join("data"),
        anchor_dir: root.join("anchor"),
        fallback_backup_dir: root.join("backups"),
    }
}

fn input() -> SetupInput {
    serde_json::from_value(serde_json::json!({
        "license_key": "not-a-real-licence",
        "pharmacy_name": "Test Pharmacy",
        "owner_username": "owner",
        "owner_full_name": "Test Owner",
        "owner_pin": "123456"
    }))
    .unwrap()
}

#[test]
fn leftovers_of_an_interrupted_restore_are_detected_and_setup_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    std::fs::create_dir_all(&p.data_dir).unwrap();
    // The restore had moved the previous data aside, then the power went before the restored file was put in place.
    std::fs::write(p.data_dir.join("trezqora.pre-restore-20261212100000"), b"old db").unwrap();
    std::fs::write(p.data_dir.join("keyring.pre-restore-20261212100000"), b"{}").unwrap();
    assert!(!app::is_initialized(&p));
    let msg = app::interrupted_restore(&p).expect("the leftovers are detected");
    assert!(
        msg.contains("restore was interrupted") && msg.contains("trezqora.pre-restore-20261212100000"),
        "{msg}"
    );

    let pk = crate::vendor::new_signing_key().verifying_key();
    let probe = FixedProbe(MachineParts::default());
    let e = app::first_time_setup(&p, &input(), &probe, &pk, &FixedClock::new("2026-12-12 10:00:00"))
        .err()
        .expect("setup must be refused");
    assert!(e.to_string().contains("restore was interrupted"), "{e}");
}

#[test]
fn a_clean_new_computer_is_not_flagged() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    assert!(app::interrupted_restore(&p).is_none());
    std::fs::create_dir_all(&p.data_dir).unwrap();
    std::fs::write(p.data_dir.join("other.txt"), b"x").unwrap();
    assert!(app::interrupted_restore(&p).is_none());
}
