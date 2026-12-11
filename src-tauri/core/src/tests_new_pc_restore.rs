//! Item 7 (Owner approved): disaster recovery on a NEW PC (Blueprint 1.9). The shop's PC dies; on a fresh PC (a
//! different machine ID, nothing installed) the Owner restores the latest backup with the recovery code, the old
//! licence is refused for this PC, the vendor's replacement licence for the new machine ID is applied (rehost), the
//! Owner signs in, the data is all there and the verifier passes. Only a test signing key is used (never a real one).
use crate::app::{self, AppPaths, SetupInput};
use crate::auth;
use crate::license::{LicenseError, LicensePayload};
use crate::machine::{FixedProbe, HardwareProbe, MachineId, MachineParts};
use crate::restore;
use crate::util::{Clock, FixedClock};
use crate::{vendor, verifier, CoreError};

const PIN: &str = "123456";

fn paths(root: &std::path::Path) -> AppPaths {
    AppPaths {
        data_dir: root.join("data"),
        anchor_dir: root.join("anchor"),
        fallback_backup_dir: root.join("fallback"),
    }
}

fn probe(tag: &str) -> FixedProbe {
    FixedProbe(MachineParts {
        board: Some(format!("BOARD-{tag}-1")),
        cpu: Some(format!("CPU-{tag}-2")),
        disk: Some(format!("DISK-{tag}-3")),
    })
}

fn licence(sk: &ed25519_dalek::SigningKey, p: &FixedProbe, issued: &str) -> String {
    vendor::issue_license(
        sk,
        &LicensePayload {
            v: 1,
            license_id: "LIC-NEWPC".into(),
            customer: "Synthetic Pharmacy".into(),
            machine_id: MachineId::from_parts(&p.probe()).to_string(),
            plan: "SINGLE".into(),
            max_counters: 1,
            issued_at: issued.into(),
            expiry_date: "2027-12-07".into(),
        },
    )
    .unwrap()
}

#[test]
fn new_pc_restore_rehost_sign_in_and_verify() {
    let sk = vendor::new_signing_key();
    let pk = sk.verifying_key();
    let clock = FixedClock::new("2026-12-07 10:00:00");

    // ---- the old PC: set up, sell, back up
    let old_dir = tempfile::tempdir().unwrap();
    let old_paths = paths(old_dir.path());
    let old_pc = probe("OLD");
    let (ctx, setup) = app::first_time_setup(
        &old_paths,
        &SetupInput {
            license_key: licence(&sk, &old_pc, "2026-12-01"),
            pharmacy_name: "Synthetic Pharmacy".into(),
            pharmacy_address: String::new(),
            pharmacy_phone: String::new(),
            owner_username: "owner".into(),
            owner_full_name: "Synthetic Owner".into(),
            owner_pin: PIN.into(),
            printer_name: String::new(),
            printer_connection: "USB".into(),
            printer_address: String::new(),
            paper_width_mm: 80,
            receipt_header: String::new(),
            receipt_footer: String::new(),
            receipt_language: "EN".into(),
            backup_local_dir: String::new(),
            backup_usb_drive: String::new(),
            backup_sync_folder: String::new(),
        },
        &old_pc,
        &pk,
        &clock,
    )
    .unwrap();
    let owner = auth::login(&ctx.conn, &ctx.env, "owner", PIN, &clock.now_utc()).unwrap();
    let m = crate::td::create(
        &ctx,
        &owner,
        &crate::tests_stage2::med("Newpcmol", "newpc salt", "TABLET"),
        &[],
        &clock.now_utc(),
    )
    .unwrap()
    .id;
    let before: i64 = ctx.conn.query_row("SELECT count(*) FROM audit_log", [], |r| r.get(0)).unwrap();
    clock.advance(60);
    let outcomes = ctx.run_backup(&clock).unwrap();
    let file = outcomes.iter().find(|o| o.ok).expect("a verified backup").path.clone();
    drop(ctx);
    // The backup goes to a USB stick; the old PC is gone.
    let usb = tempfile::tempdir().unwrap();
    let on_usb = usb.path().join(std::path::Path::new(&file).file_name().unwrap());
    std::fs::copy(&file, &on_usb).unwrap();
    drop(old_dir);

    // ---- the new PC: nothing installed, a different machine ID
    let new_dir = tempfile::tempdir().unwrap();
    let new_paths = paths(new_dir.path());
    let new_pc = probe("NEW");
    assert_ne!(MachineId::from_parts(&new_pc.probe()), MachineId::from_parts(&old_pc.probe()));
    assert!(!app::is_initialized(&new_paths), "a fresh PC starts in first-run setup");
    clock.advance(3_600);

    // Wrong recovery code: nothing is installed.
    let bad = restore::restore_from_backup(&new_paths, &on_usb, "AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AA", &new_pc, &clock);
    assert!(bad.is_err() || !bad.unwrap().restored);
    assert!(!app::is_initialized(&new_paths));

    let rep = restore::restore_from_backup(&new_paths, &on_usb, &setup.recovery_code, &new_pc, &clock).unwrap();
    assert!(rep.ok && rep.restored, "{:?}", rep.checks);
    assert!(app::is_initialized(&new_paths));

    // The database opens with this PC's hardware now, but the licence still belongs to the old PC: the shell must
    // send the Owner to the rehost screen (`state::boot_result` maps this to HARDWARE_MISMATCH).
    assert!(matches!(
        app::open_app(&new_paths, &new_pc, &pk, &clock),
        Err(CoreError::License(LicenseError::WrongMachine))
    ));

    // The old licence cannot be "rehosted" onto this PC; the replacement for this machine ID can.
    assert!(app::rehost(
        &new_paths,
        &setup.recovery_code,
        &licence(&sk, &old_pc, "2026-12-07"),
        &new_pc,
        &pk,
        &clock
    )
    .is_err());
    app::rehost(
        &new_paths,
        &setup.recovery_code,
        &licence(&sk, &new_pc, "2026-12-07"),
        &new_pc,
        &pk,
        &clock,
    )
    .unwrap();

    // Sign in on the new PC: everything posted on the old PC is there, the verifier is clean.
    let ctx = app::open_app(&new_paths, &new_pc, &pk, &clock).unwrap();
    assert_eq!(ctx.status().machine_id, MachineId::from_parts(&new_pc.probe()).to_string());
    let owner = auth::login(&ctx.conn, &ctx.env, "owner", PIN, &clock.now_utc()).unwrap();
    assert_eq!(crate::td::get(&ctx, &owner, m).unwrap().input.brand_name, "Newpcmol");
    let after: i64 = ctx.conn.query_row("SELECT count(*) FROM audit_log", [], |r| r.get(0)).unwrap();
    assert!(after > before, "the old rows plus RESTORE / REHOST");
    for ev in ["RESTORE", "REHOST"] {
        let n: i64 = ctx
            .conn
            .query_row("SELECT count(*) FROM audit_log WHERE event_type = ?1", [ev], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1, "{ev}");
    }
    let report = verifier::run(&ctx, &owner, &clock.now_utc()).unwrap();
    assert!(report.ok, "{:?}", report.issues);
}
