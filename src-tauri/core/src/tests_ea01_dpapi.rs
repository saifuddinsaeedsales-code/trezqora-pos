//! EA-01 (Owner-approved plan `docs/EA01_DPAPI_PLAN.md`): the hardware-sealed copy of the database key is also
//! locked for the current Windows user (DPAPI on Windows). Here a test protector stands in for DPAPI: each
//! "Windows user" has its own secret, and it can be told to fail at a chosen step. Only a test signing key is used.
use crate::app::{self, AppPaths, SetupInput, SetupResult};
use crate::keyprotect::{KeyProtector, NoProtector};
use crate::keyring::{bak_path, Keyring};
use crate::license::{LicenseError, LicensePayload};
use crate::machine::{FixedProbe, HardwareProbe, MachineId, MachineParts};
use crate::util::{Clock, FixedClock};
use crate::{auth, restore, vendor, CoreError, Result};
use std::cell::Cell;

const PIN: &str = "123456";

/// Stands in for DPAPI. `user` is the Windows user's secret; `fail_protect` makes `protect` fail; `fail_unprotect_from`
/// makes every `unprotect` call from that call number on fail (1 = the first call).
struct TestProtector {
    user: [u8; 32],
    fail_protect: Cell<bool>,
    fail_unprotect_from: Cell<Option<usize>>,
    unprotects: Cell<usize>,
}

impl TestProtector {
    fn user(n: u8) -> TestProtector {
        TestProtector {
            user: [n; 32],
            fail_protect: Cell::new(false),
            fail_unprotect_from: Cell::new(None),
            unprotects: Cell::new(0),
        }
    }
}

impl KeyProtector for TestProtector {
    fn scheme(&self) -> Option<&'static str> {
        Some("TEST_USER")
    }
    fn protect(&self, data: &[u8], entropy: &[u8]) -> Result<Vec<u8>> {
        if self.fail_protect.get() {
            return Err(CoreError::Crypto("test protector: protect refused".into()));
        }
        crate::crypto::seal(&self.user, entropy, data)
    }
    fn unprotect(&self, data: &[u8], entropy: &[u8]) -> Result<Vec<u8>> {
        let n = self.unprotects.get() + 1;
        self.unprotects.set(n);
        if self.fail_unprotect_from.get().is_some_and(|from| n >= from) {
            return Err(CoreError::Crypto("test protector: unprotect refused".into()));
        }
        crate::crypto::open(&self.user, entropy, data)
    }
}

struct Shop {
    _dir: tempfile::TempDir,
    paths: AppPaths,
    pc: FixedProbe,
    sk: ed25519_dalek::SigningKey,
    clock: FixedClock,
    setup: SetupResult,
}

impl Shop {
    fn pk(&self) -> ed25519_dalek::VerifyingKey {
        self.sk.verifying_key()
    }
    fn open(&self, p: &dyn KeyProtector) -> Result<app::CoreContext> {
        app::open_app_with(&self.paths, &self.pc, p, &self.pk(), &self.clock)
    }
    fn main_bytes(&self) -> Vec<u8> {
        std::fs::read(self.paths.keyring_path()).unwrap()
    }
    fn bak_bytes(&self) -> Vec<u8> {
        std::fs::read(bak_path(&self.paths.keyring_path())).unwrap()
    }
    fn main_json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.main_bytes()).unwrap()
    }
    fn bak_json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.bak_bytes()).unwrap()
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
            license_id: "LIC-EA01".into(),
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

fn input(key: String) -> SetupInput {
    SetupInput {
        license_key: key,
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
    }
}

/// A shop set up with `p` (`NoProtector` = an installation made by the previous version: hardware-only, `v: 1`).
fn shop(tag: &str, p: &dyn KeyProtector) -> Shop {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths {
        data_dir: dir.path().join("data"),
        anchor_dir: dir.path().join("anchor"),
        fallback_backup_dir: dir.path().join("fallback"),
    };
    let pc = probe(tag);
    let sk = vendor::new_signing_key();
    let clock = FixedClock::new("2026-12-07 10:00:00");
    let (ctx, setup) =
        app::first_time_setup_with(&paths, &input(licence(&sk, &pc, "2026-12-01")), &pc, p, &sk.verifying_key(), &clock).unwrap();
    drop(ctx);
    Shop {
        _dir: dir,
        paths,
        pc,
        sk,
        clock,
        setup,
    }
}

fn audit_count(ctx: &app::CoreContext, event: &str) -> i64 {
    ctx.conn
        .query_row("SELECT count(*) FROM audit_log WHERE event_type = ?1", [event], |r| r.get(0))
        .unwrap()
}

fn is_v2(j: &serde_json::Value) -> bool {
    j["v"] == 2 && j["hw"].as_array().is_some_and(|a| a.is_empty()) && j["hw_dpapi"].as_str().is_some_and(|s| !s.is_empty())
}

fn is_v1(j: &serde_json::Value) -> bool {
    j["v"] == 1 && j["hw"].as_array().is_some_and(|a| !a.is_empty()) && j.get("hw_dpapi").is_none()
}

#[test]
fn a_new_install_locks_the_key_for_the_windows_user_and_keeps_no_hardware_only_copy() {
    let user = TestProtector::user(1);
    let s = shop("NEW", &user);
    assert!(is_v2(&s.main_json()), "{}", s.main_json());
    assert!(is_v2(&s.bak_json()), "{}", s.bak_json());
    // Hardware alone (another Windows user, or a build without the lock) no longer opens the key.
    assert!(matches!(s.open(&NoProtector), Err(CoreError::KeyLocked)));
    assert!(matches!(s.open(&TestProtector::user(2)), Err(CoreError::KeyLocked)));
    // The right Windows user on the right hardware does.
    let ctx = s.open(&user).unwrap();
    assert_eq!(ctx.status().key_protection, "WINDOWS_USER");
    drop(ctx);
    // The right Windows user on other hardware does not.
    assert!(matches!(
        app::open_app_with(&s.paths, &probe("OTHER"), &user, &s.pk(), &s.clock),
        Err(CoreError::HardwareMismatch)
    ));
}

#[test]
fn an_existing_install_is_upgraded_once_and_the_bak_is_replaced_only_after_the_read_back() {
    let s = shop("UPG", &NoProtector);
    assert!(is_v1(&s.main_json()), "{}", s.main_json());
    let ctx = s.open(&NoProtector).unwrap();
    assert_eq!(ctx.status().key_protection, "HARDWARE_ONLY");
    drop(ctx);

    let user = TestProtector::user(1);
    let ctx = s.open(&user).unwrap();
    assert_eq!(ctx.status().key_protection, "WINDOWS_USER");
    assert_eq!(audit_count(&ctx, "KEY_PROTECTION_UPGRADED"), 1);
    let details: String = ctx
        .conn
        .query_row(
            "SELECT details FROM audit_log WHERE event_type = 'KEY_PROTECTION_UPGRADED'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(details, "TEST_USER");
    // In-memory test (1), read-back of keyring.json (2): only then the .bak.
    assert_eq!(user.unprotects.get(), 2);
    drop(ctx);
    assert!(is_v2(&s.main_json()));
    assert_eq!(s.bak_bytes(), s.main_bytes(), "the .bak is the same v2 file");
    // No hardware-only wrap is left anywhere in the data folder.
    for e in std::fs::read_dir(&s.paths.data_dir).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("keyring") {
            let j: serde_json::Value = serde_json::from_slice(&std::fs::read(e.path()).unwrap()).unwrap();
            assert!(is_v2(&j), "{name}: {j}");
        }
    }
    // The next start opens it and does not upgrade again.
    let ctx = s.open(&user).unwrap();
    assert_eq!(audit_count(&ctx, "KEY_PROTECTION_UPGRADED"), 1);
}

#[test]
fn a_failed_upgrade_step_keeps_a_keyring_that_opens_the_shop_and_retries_next_start() {
    let s = shop("FAIL", &NoProtector);
    let v1 = s.main_bytes();
    let user = TestProtector::user(1);

    // Step 2: the Windows lock refuses. The shop opens on v1 as today; nothing is written.
    user.fail_protect.set(true);
    let ctx = s.open(&user).unwrap();
    assert_eq!(ctx.status().key_protection, "HARDWARE_ONLY");
    assert_eq!(audit_count(&ctx, "KEY_PROTECTION_UPGRADED"), 0);
    drop(ctx);
    assert_eq!(s.main_bytes(), v1);
    user.fail_protect.set(false);

    // Step 2: the in-memory round trip fails.
    user.unprotects.set(0);
    user.fail_unprotect_from.set(Some(1));
    s.open(&user).unwrap();
    assert_eq!(s.main_bytes(), v1);

    // Step 3: keyring.json cannot be written (its temporary file is blocked).
    user.fail_unprotect_from.set(None);
    let tmp = s.paths.keyring_path().with_extension("json.tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let ctx = s.open(&user).unwrap();
    assert_eq!(ctx.status().key_protection, "HARDWARE_ONLY");
    drop(ctx);
    assert_eq!(s.main_bytes(), v1);
    std::fs::remove_dir_all(&tmp).unwrap();

    // Step 4: the read-back of keyring.json fails. keyring.json goes back to v1, the .bak was never touched.
    user.unprotects.set(0);
    user.fail_unprotect_from.set(Some(2));
    let ctx = s.open(&user).unwrap();
    assert_eq!(ctx.status().key_protection, "HARDWARE_ONLY");
    assert_eq!(audit_count(&ctx, "KEY_PROTECTION_UPGRADED"), 0);
    drop(ctx);
    assert_eq!(s.main_bytes(), v1);
    assert!(is_v1(&s.bak_json()));
    // Hardware alone still opens the shop after every failure.
    s.open(&NoProtector).unwrap();

    // The .bak cannot be replaced after a good read-back: keyring.json is v2, and the next start repairs the .bak.
    user.fail_unprotect_from.set(None);
    let bak_tmp = s.paths.keyring_path().with_extension("json.bak.tmp");
    std::fs::create_dir_all(&bak_tmp).unwrap();
    s.open(&user).unwrap();
    assert!(is_v2(&s.main_json()));
    assert!(is_v1(&s.bak_json()), "the .bak write was blocked");
    std::fs::remove_dir_all(&bak_tmp).unwrap();
    let ctx = s.open(&user).unwrap();
    assert_eq!(audit_count(&ctx, "KEY_PROTECTION_UPGRADED"), 1);
    drop(ctx);
    assert_eq!(
        s.bak_bytes(),
        s.main_bytes(),
        "the hardware-only .bak is replaced at the next start"
    );
}

#[test]
fn a_locked_key_opens_with_the_recovery_code_and_is_locked_again_for_this_user() {
    let old_user = TestProtector::user(1);
    let s = shop("LOCK", &old_user);
    // Windows was reinstalled: a new user secret.
    let new_user = TestProtector::user(7);
    assert!(matches!(s.open(&new_user), Err(CoreError::KeyLocked)));

    // A wrong recovery code changes nothing.
    let (main, bak) = (s.main_bytes(), s.bak_bytes());
    let e = app::unlock_key(&s.paths, "AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AA", &s.pc, &new_user, &s.clock).unwrap_err();
    assert!(e.to_string().contains("recovery code"), "{e}");
    assert_eq!((s.main_bytes(), s.bak_bytes()), (main.clone(), bak.clone()));

    // Other hardware too: the rehost screen is needed (recovery code + licence); nothing changes here.
    let e = app::unlock_key(&s.paths, &s.setup.recovery_code, &probe("OTHER"), &new_user, &s.clock).unwrap_err();
    assert!(e.to_string().contains("rehost"), "{e}");
    assert_eq!((s.main_bytes(), s.bak_bytes()), (main, bak));

    // The right code on the same PC: no licence key needed; the key is locked for the new user.
    app::unlock_key(&s.paths, &s.setup.recovery_code, &s.pc, &new_user, &s.clock).unwrap();
    assert!(is_v2(&s.main_json()));
    assert_eq!(s.bak_bytes(), s.main_bytes());
    let ctx = s.open(&new_user).unwrap();
    assert_eq!(audit_count(&ctx, "KEY_UNLOCKED_WITH_RECOVERY_CODE"), 1);
    let owner = auth::login(&ctx.conn, &ctx.env, "owner", PIN, &s.clock.now_utc()).unwrap();
    assert!(owner.is_owner());
    drop(ctx);
    assert!(matches!(s.open(&old_user), Err(CoreError::KeyLocked)));
}

#[test]
fn backups_are_unchanged_and_a_new_pc_restore_locks_the_key_for_its_own_user() {
    let user = TestProtector::user(1);
    let s = shop("BKP", &user);
    let ctx = s.open(&user).unwrap();
    // The keyring inside a backup is byte-for-byte the old format: v 1, no hardware wrap, no Windows lock.
    let inside = ctx.keyring.recovery_only().to_bytes().unwrap();
    let j: serde_json::Value = serde_json::from_slice(&inside).unwrap();
    let keys: Vec<&str> = j.as_object().unwrap().keys().map(|k| k.as_str()).collect();
    assert_eq!(keys, vec!["hw", "recovery", "salt", "v"]);
    assert_eq!((j["v"].clone(), j["hw"].clone()), (serde_json::json!(1), serde_json::json!([])));
    s.clock.advance(60);
    let file = ctx
        .run_backup(&s.clock)
        .unwrap()
        .into_iter()
        .find(|o| o.ok)
        .expect("a verified backup")
        .path;
    drop(ctx);

    // A new PC with another Windows user: restore with the recovery code, then rehost with its licence.
    let new_dir = tempfile::tempdir().unwrap();
    let new_paths = AppPaths {
        data_dir: new_dir.path().join("data"),
        anchor_dir: new_dir.path().join("anchor"),
        fallback_backup_dir: new_dir.path().join("fallback"),
    };
    let new_pc = probe("BKP-NEW");
    let new_user = TestProtector::user(9);
    s.clock.advance(3_600);
    let rep = restore::restore_from_backup_with(
        &new_paths,
        std::path::Path::new(&file),
        &s.setup.recovery_code,
        &new_pc,
        &new_user,
        &s.clock,
    )
    .unwrap();
    assert!(rep.ok && rep.restored, "{:?}", rep.checks);
    let j: serde_json::Value = serde_json::from_slice(&std::fs::read(new_paths.keyring_path()).unwrap()).unwrap();
    assert!(is_v2(&j), "{j}");
    assert!(matches!(
        app::open_app_with(&new_paths, &new_pc, &new_user, &s.pk(), &s.clock),
        Err(CoreError::License(LicenseError::WrongMachine))
    ));
    app::rehost_with(
        &new_paths,
        &s.setup.recovery_code,
        &licence(&s.sk, &new_pc, "2026-12-07"),
        &new_pc,
        &new_user,
        &s.pk(),
        &s.clock,
    )
    .unwrap();
    let j: serde_json::Value = serde_json::from_slice(&std::fs::read(new_paths.keyring_path()).unwrap()).unwrap();
    assert!(is_v2(&j), "{j}");
    let bak: serde_json::Value = serde_json::from_slice(&std::fs::read(bak_path(&new_paths.keyring_path())).unwrap()).unwrap();
    assert!(is_v2(&bak), "{bak}");
    app::open_app_with(&new_paths, &new_pc, &new_user, &s.pk(), &s.clock).unwrap();
    assert!(matches!(
        app::open_app_with(&new_paths, &new_pc, &user, &s.pk(), &s.clock),
        Err(CoreError::KeyLocked)
    ));
}

#[test]
fn a_changed_hardware_part_still_opens_with_two_of_three_and_stays_locked() {
    let user = TestProtector::user(1);
    let s = shop("PART", &user);
    let new_disk = FixedProbe(MachineParts {
        board: Some("BOARD-PART-1".into()),
        cpu: Some("CPU-PART-2".into()),
        disk: Some("DISK-REPLACED-9".into()),
    });
    // The licence names the machine ID, so a changed part means a rehost for the licence; the key itself must still
    // open with 2 of 3 parts and be refreshed while staying locked for the Windows user.
    let kr = Keyring::load(&s.paths.keyring_path()).unwrap();
    let (k1, full) = kr.unwrap_hw_with(&MachineId::from_parts(&new_disk.probe()), &user).unwrap();
    assert!(!full, "one part changed");
    let (k0, _) = kr.unwrap_hw_with(&MachineId::from_parts(&s.pc.probe()), &user).unwrap();
    assert_eq!(k0[..], k1[..]);
    let mut kr2 = kr.clone();
    kr2.seal_hw(&MachineId::from_parts(&new_disk.probe()), &k1, &user).unwrap();
    assert!(kr2.is_protected());
    assert!(kr2.unwrap_hw_with(&MachineId::from_parts(&new_disk.probe()), &user).unwrap().1);
    assert!(matches!(
        kr2.unwrap_hw_with(&MachineId::from_parts(&new_disk.probe()), &NoProtector),
        Err(CoreError::KeyLocked)
    ));

    // The full start with the changed disk (the licence also matches 2 of 3). If the Windows lock fails while the
    // wraps are refreshed, the locked keyring is kept as it is: never written back hardware-only.
    let before = s.main_bytes();
    user.fail_protect.set(true);
    let ctx = app::open_app_with(&s.paths, &new_disk, &user, &s.pk(), &s.clock).unwrap();
    assert_eq!(ctx.status().key_protection, "WINDOWS_USER");
    drop(ctx);
    assert_eq!(s.main_bytes(), before, "unchanged, still locked");
    // With the lock working, the wraps are refreshed for the new disk and stay locked; no upgrade row is written.
    user.fail_protect.set(false);
    let ctx = app::open_app_with(&s.paths, &new_disk, &user, &s.pk(), &s.clock).unwrap();
    assert_eq!(audit_count(&ctx, "KEY_PROTECTION_UPGRADED"), 0);
    drop(ctx);
    assert!(is_v2(&s.main_json()) && is_v2(&s.bak_json()));
    assert_ne!(s.main_bytes(), before, "refreshed");
    let kr = Keyring::load(&s.paths.keyring_path()).unwrap();
    assert!(
        kr.unwrap_hw_with(&MachineId::from_parts(&new_disk.probe()), &user).unwrap().1,
        "fully matched now"
    );
}

#[test]
fn rollback_to_the_previous_version_works_with_the_recovery_code_and_the_existing_licence() {
    let user = TestProtector::user(1);
    let s = shop("ROLL", &user);
    // The previous version reads only `hw`, which is now empty, so it cannot open the key with hardware alone and
    // shows its rehost screen. The recovery wrap is unchanged and opens the key.
    let j = s.main_json();
    assert_eq!(j["hw"], serde_json::json!([]));
    let kr = Keyring::load(&s.paths.keyring_path()).unwrap();
    assert!(matches!(
        kr.unwrap_hw(&MachineId::from_parts(&s.pc.probe())),
        Err(CoreError::KeyLocked | CoreError::HardwareMismatch)
    ));
    kr.unwrap_recovery(&s.setup.recovery_code).unwrap();
    // Its rehost with the recovery code and this PC's existing licence writes a hardware-only keyring again.
    app::rehost(
        &s.paths,
        &s.setup.recovery_code,
        &licence(&s.sk, &s.pc, "2026-12-01"),
        &s.pc,
        &s.pk(),
        &s.clock,
    )
    .unwrap();
    assert!(is_v1(&s.main_json()), "{}", s.main_json());
    s.open(&NoProtector).unwrap();

    // The previous version keeps the `v` it read (2) when it writes its hardware wraps back. Going forward again,
    // this version treats that file as hardware-only and locks it for the Windows user at the next start.
    let mut j = s.main_json();
    j["v"] = serde_json::json!(2);
    std::fs::write(s.paths.keyring_path(), serde_json::to_vec_pretty(&j).unwrap()).unwrap();
    let ctx = s.open(&user).unwrap();
    assert_eq!(ctx.status().key_protection, "WINDOWS_USER");
    assert_eq!(audit_count(&ctx, "KEY_PROTECTION_UPGRADED"), 1);
    drop(ctx);
    assert!(is_v2(&s.main_json()) && is_v2(&s.bak_json()));
}
