//! R2-A (LD-3) tests: signed per-client entitlements. Written BEFORE the implementation (see the test-first log in
//! `audit/evidence/r2a_tdd_failing_first.log`). No test here depends on timing; none uses a real vendor key. The
//! dummy key is the 32 ASCII bytes `TREZQORA-DUMMY-TEST-KEY-NOT-REAL`.
use crate::app::{self, AppPaths, CoreContext, SetupInput};
use crate::auth::{self, AuthUser};
use crate::entitlement::{self, Module};
use crate::license::{self, LicenseError, LicensePayload};
use crate::machine::{FixedProbe, HardwareProbe, MachineId, MachineParts};
use crate::tests_stage2::OWNER_PIN;
use crate::util::{Clock, FixedClock};
use crate::{vendor, CoreError};
use ed25519_dalek::{SigningKey, VerifyingKey};
use rusqlite::params;
use serde_json::{json, Value};

const T0: &str = "2026-12-07 10:00:00";
const DUMMY_SEED: &[u8; 32] = b"TREZQORA-DUMMY-TEST-KEY-NOT-REAL";

fn probe(tag: &str) -> FixedProbe {
    FixedProbe(MachineParts {
        board: Some(format!("BOARD-{tag}-0001")),
        cpu: Some(format!("CPU-{tag}-0002")),
        disk: Some(format!("DISK-{tag}-0003")),
    })
}

fn machine(p: &FixedProbe) -> MachineId {
    MachineId::from_parts(&p.probe())
}

fn payload(m: &MachineId, id: &str, issued: &str, expiry: &str) -> LicensePayload {
    LicensePayload {
        v: 1,
        license_id: id.into(),
        customer: "Demo Pharmacy (test)".into(),
        machine_id: m.to_string(),
        plan: "SINGLE".into(),
        max_counters: 1,
        issued_at: issued.into(),
        expiry_date: expiry.into(),
    }
}

fn ent(mods: &[&str]) -> Value {
    json!({
        "ev": 1, "mode": "PK", "currency": "PKR", "tax_mode": "INCLUSIVE", "timezone": "Asia/Karachi",
        "max_branches": 1, "modules": mods, "features": {}
    })
}

fn all_mods() -> Vec<&'static str> {
    vec![
        "POS",
        "INVENTORY",
        "PURCHASING",
        "FINANCE",
        "MULTI_COUNTER",
        "CONTROLLED_DRUGS",
        "FBR",
    ]
}

fn key(sk: &SigningKey, m: &MachineId, id: &str, issued: &str, e: Option<&Value>) -> String {
    let p = payload(m, id, issued, "2027-12-07");
    match e {
        Some(e) => vendor::issue_license_with_ent(sk, &p, e).unwrap(),
        None => vendor::issue_license(sk, &p).unwrap(),
    }
}

struct Inst {
    _dir: tempfile::TempDir,
    paths: AppPaths,
    sk: SigningKey,
    pk: VerifyingKey,
    probe: FixedProbe,
    machine: MachineId,
    clock: FixedClock,
    ctx: CoreContext,
    owner: AuthUser,
}

fn setup_input(key: String) -> SetupInput {
    SetupInput {
        license_key: key,
        pharmacy_name: "Test Pharmacy".into(),
        pharmacy_address: String::new(),
        pharmacy_phone: String::new(),
        owner_username: "owner".into(),
        owner_full_name: "Test Owner".into(),
        owner_pin: OWNER_PIN.into(),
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

fn paths_in(root: &std::path::Path, name: &str) -> AppPaths {
    AppPaths {
        data_dir: root.join(name).join("data"),
        anchor_dir: root.join("anchor"),
        fallback_backup_dir: root.join(name).join("fallback"),
    }
}

/// A fresh installation on a dummy vendor key; `e = None` is a legacy key (no `ent` block).
fn install(e: Option<Value>, issued: &str) -> Inst {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_in(dir.path(), "shop");
    let sk = SigningKey::from_bytes(&crate::crypto::random_bytes::<32>());
    let pk = sk.verifying_key();
    let pr = probe("R2A");
    let m = machine(&pr);
    let clock = FixedClock::new(T0);
    let k = key(&sk, &m, "LIC-R2A-1", issued, e.as_ref());
    let (ctx, _) = app::first_time_setup(&paths, &setup_input(k), &pr, &pk, &clock).unwrap();
    let owner = auth::login(&ctx.conn, &ctx.env, "owner", OWNER_PIN, T0).unwrap();
    Inst {
        _dir: dir,
        paths,
        sk,
        pk,
        probe: pr,
        machine: m,
        clock,
        ctx,
        owner,
    }
}

fn refused(r: Result<(), CoreError>, what: &str) {
    match r {
        Err(CoreError::PostingBlocked(m)) => assert!(m.contains("not included in this licence"), "{what}: {m}"),
        other => panic!("{what}: expected a module refusal, got {other:?}"),
    }
}

// ------------------------------------------------------------------ legacy keys keep working

#[test]
fn r2a_legacy_key_without_ent_gets_the_legacy_profile_and_every_current_module() {
    let i = install(None, "2026-12-01");
    let v = i.ctx.status().entitlements;
    assert!(!v.explicit);
    assert_eq!(
        (v.mode.as_str(), v.currency.as_str(), v.tax_mode.as_str()),
        ("PK", "PKR", "INCLUSIVE")
    );
    assert_eq!(
        v.modules,
        [
            "POS",
            "INVENTORY",
            "PURCHASING",
            "FINANCE",
            "MULTI_COUNTER",
            "CONTROLLED_DRUGS",
            "FBR"
        ]
    );
    for m in entitlement::LEGACY_MODULES {
        i.ctx.ensure_module(m).unwrap();
    }
    assert_eq!(i.ctx.license.ent.profile(), entitlement::LEGACY_PROFILE);
}

// ------------------------------------------------------------------ the signed block is read and enforced in Rust

#[test]
fn r2a_explicit_entitlement_comes_from_the_signed_key_and_is_enforced_by_ensure_module() {
    let i = install(Some(ent(&["POS", "INVENTORY"])), "2026-12-01");
    let v = i.ctx.status().entitlements;
    assert!(v.explicit);
    assert_eq!(v.modules, ["POS", "INVENTORY"]);
    i.ctx.ensure_module(Module::Pos).unwrap();
    i.ctx.ensure_module(Module::Inventory).unwrap();
    refused(i.ctx.ensure_module(Module::Purchasing), "PURCHASING");
    refused(i.ctx.ensure_module(Module::Finance), "FINANCE");
}

#[test]
fn r2a_missing_module_refuses_the_posting_entry_points_before_any_other_check_and_reads_still_work() {
    use crate::tests_stage2::med;
    // Only POS is licensed: every other module's posting entry point must refuse.
    let i = install(Some(ent(&["POS"])), "2026-12-01");
    let (c, o, now) = (&i.ctx, &i.owner, T0);
    refused(
        crate::po::create_draft(
            c,
            o,
            &crate::po::PoInput {
                supplier_id: 1,
                items: vec![],
            },
            now,
        )
        .map(|_| ()),
        "po::create_draft",
    );
    refused(
        crate::suppliers::create(
            c,
            o,
            &crate::suppliers::SupplierInput {
                name: "X".into(),
                whatsapp_phone: String::new(),
                address: String::new(),
                is_active: true,
            },
            now,
        )
        .map(|_| ()),
        "suppliers::create",
    );
    refused(
        crate::td::create(c, o, &med("Brand", "formula", "TABLET"), &[], now).map(|_| ()),
        "td::create",
    );
    refused(crate::inventory::start_count(c, o, &[], now).map(|_| ()), "inventory::start_count");
    refused(
        crate::customers::create(
            c,
            o,
            &crate::customers::CustomerInput {
                name: "Cust".into(),
                phone: "03001234567".into(),
                cnic: String::new(),
                credit_limit_paisa: 0,
            },
            now,
        )
        .map(|_| ()),
        "customers::create",
    );
    refused(
        crate::finance::post_voucher(
            c,
            o,
            &crate::finance::VoucherInput {
                kind: "SPV".into(),
                party_id: Some(1),
                expense_category: String::new(),
                payment_channel: "CASH".into(),
                amount_paisa: 100,
                notes: String::new(),
                owner_pin: String::new(),
            },
            now,
        )
        .map(|_| ()),
        "finance::post_voucher SPV",
    );
    refused(crate::lan::start_pairing(c, o, OWNER_PIN, now).map(|_| ()), "lan::start_pairing");
    // Reads are never gated.
    assert!(crate::td::search(c, o, "a", 5, false).is_ok());
    assert!(c.status().posting_allowed, "the licence itself is valid; only the modules differ");
    // The POS module is licensed, so the shift can be opened and a sale posted.
    crate::shift::open(c, o, 0, now).unwrap();

    // The other way round: no POS, everything else licensed.
    let j = install(Some(ent(&["INVENTORY", "PURCHASING", "FINANCE", "MULTI_COUNTER"])), "2026-12-01");
    let (c, o) = (&j.ctx, &j.owner);
    refused(crate::shift::open(c, o, 0, now).map(|_| ()), "shift::open");
    refused(
        crate::pos::post_sale(
            c,
            o,
            &crate::pos::SaleInput {
                lines: vec![],
                ..Default::default()
            },
            now,
        )
        .map(|_| ()),
        "pos::post_sale",
    );
    refused(
        crate::custret::post(
            c,
            o,
            &crate::custret::CustomerReturnInput {
                invoice_ref: "INV-000001".into(),
                lines: vec![],
                refund_mode: "CASH".into(),
                owner_pin: String::new(),
            },
            now,
        )
        .map(|_| ()),
        "custret::post",
    );
}

#[test]
fn r2a_downgrade_blocks_new_postings_but_keeps_data_readable_and_backup_working() {
    use crate::tests_stage4::{line, medicine, sale, sell, stock};
    let mut i = install(None, "2026-12-01");
    // Reuse the shared fixture helpers through an Fx wrapper around this installation.
    let f = crate::tests_stage2::Fx {
        _dir: tempfile::tempdir().unwrap(),
        ctx: i.ctx,
        clock: FixedClock::new(T0),
        owner: i.owner.clone(),
        cashier: i.owner.clone(),
    };
    let m = medicine(&f, "Panadol", "TABLET", 0, false);
    stock(&f, m, &[("B1", "12/30", 100, 0, 100, 150)]);
    crate::tests_stage4::open(&f, &f.owner);
    sell(&f, &f.owner, sale(vec![line(m, 2)])).unwrap();
    let invoices_before: i64 = f
        .ctx
        .conn
        .query_row("SELECT count(*) FROM sales_invoices", [], |r| r.get(0))
        .unwrap();
    assert_eq!(invoices_before, 1);
    i.ctx = f.ctx;
    // Renewal that removes every module (view-only safe state).
    let k = key(&i.sk, &i.machine, "LIC-R2A-2", "2026-12-05", Some(&ent(&[])));
    i.ctx.apply_renewal(&k, &i.pk, &i.clock).unwrap();
    assert!(i.ctx.status().entitlements.modules.is_empty());
    let f = crate::tests_stage2::Fx {
        _dir: i._dir,
        ctx: i.ctx,
        clock: i.clock,
        owner: i.owner.clone(),
        cashier: i.owner,
    };
    // New posting refused with a clear reason...
    let r = sell(&f, &f.owner, sale(vec![line(m, 1)]));
    match r {
        Err(CoreError::PostingBlocked(msg)) => assert!(msg.contains("not included in this licence"), "{msg}"),
        other => panic!("expected the module refusal, got {other:?}"),
    }
    // ...existing data stays readable...
    let invoices_after: i64 = f
        .ctx
        .conn
        .query_row("SELECT count(*) FROM sales_invoices", [], |r| r.get(0))
        .unwrap();
    assert_eq!(invoices_after, 1);
    assert!(crate::td::search(&f.ctx, &f.owner, "Pana", 5, false).unwrap().len() == 1);
    // ...and a backup still works (no data hostage).
    let now = f.clock.now_utc();
    let job = crate::backup::prepare_job(
        "MANUAL",
        &f.ctx.conn,
        &f.ctx.env,
        &f.ctx.paths.db_path(),
        &f.ctx.db_key,
        &f.ctx.keyring,
        f.ctx.backup_dirs().unwrap(),
        &f.ctx.paths.tmp_dir(),
        &now,
    )
    .unwrap();
    let out = job.execute();
    assert!(out.iter().all(|o| o.ok), "{out:?}");
    // The posting guard is still intact for the modules that remain.
    assert!(f.ctx.ensure_posting_allowed().is_ok());
}

// ------------------------------------------------------------------ forward compatibility and contract violations

#[test]
fn r2a_unknown_modules_and_unknown_fields_are_ignored_and_reported_not_fatal() {
    let mut e = ent(&["POS", "TELEPORT", "FINANCE"]);
    e["future_flag"] = json!(true);
    let i = install(Some(e), "2026-12-01");
    let v = i.ctx.status().entitlements;
    assert_eq!(v.modules, ["POS", "FINANCE"]);
    assert_eq!(v.unknown_modules, ["TELEPORT"]);
    let n: i64 = i
        .ctx
        .conn
        .query_row(
            "SELECT count(*) FROM audit_log WHERE event_type = 'LICENSE_ENTITLEMENT_APPLIED' AND details LIKE '%TELEPORT%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1, "the ignored module is logged once when the key is applied");
}

fn kind(e: &LicenseError) -> &'static str {
    match e {
        LicenseError::Format => "Format",
        LicenseError::BadSignature => "BadSignature",
        LicenseError::WrongMachine => "WrongMachine",
        LicenseError::BadPlan => "BadPlan",
        LicenseError::VendorKeyNotConfigured => "VendorKeyNotConfigured",
        LicenseError::TrialAlreadyUsed => "TrialAlreadyUsed",
        LicenseError::EntitlementInvalid(_) => "EntitlementInvalid",
        LicenseError::EntitlementUnsupported(_) => "EntitlementUnsupported",
        LicenseError::EntitlementMismatch(_) => "EntitlementMismatch",
        LicenseError::Replayed => "Replayed",
    }
}

#[test]
fn r2a_contract_violations_are_refused_with_the_right_kind_and_a_reason() {
    let sk = SigningKey::from_bytes(DUMMY_SEED);
    let pk = sk.verifying_key();
    let pr = probe("CASES");
    let m = machine(&pr);
    let with = |f: &dyn Fn(&mut Value)| -> Value {
        let mut e = ent(&["POS"]);
        f(&mut e);
        e
    };
    let cases: Vec<(&str, Value, &str)> = vec![
        ("valid", ent(&["POS", "FINANCE"]), "OK"),
        ("view-only", ent(&[]), "OK"),
        ("ev 2", with(&|e| e["ev"] = json!(2)), "EntitlementUnsupported"),
        ("ev 0", with(&|e| e["ev"] = json!(0)), "EntitlementUnsupported"),
        ("mode INTL", with(&|e| e["mode"] = json!("INTL")), "EntitlementUnsupported"),
        ("mode unknown", with(&|e| e["mode"] = json!("MARS")), "EntitlementInvalid"),
        ("currency AED", with(&|e| e["currency"] = json!("AED")), "EntitlementUnsupported"),
        ("currency USD", with(&|e| e["currency"] = json!("USD")), "EntitlementUnsupported"),
        ("currency unknown", with(&|e| e["currency"] = json!("XXX")), "EntitlementInvalid"),
        ("currency lower case", with(&|e| e["currency"] = json!("pkr")), "EntitlementInvalid"),
        (
            "tax EXCLUSIVE",
            with(&|e| e["tax_mode"] = json!("EXCLUSIVE")),
            "EntitlementUnsupported",
        ),
        ("tax unknown", with(&|e| e["tax_mode"] = json!("MAYBE")), "EntitlementInvalid"),
        (
            "tz Europe/London",
            with(&|e| e["timezone"] = json!("Europe/London")),
            "EntitlementInvalid",
        ),
        ("tz Asia/Dubai", with(&|e| e["timezone"] = json!("Asia/Dubai")), "OK"),
        ("tz Asia/Riyadh", with(&|e| e["timezone"] = json!("Asia/Riyadh")), "OK"),
        (
            "tz not in contract list",
            with(&|e| e["timezone"] = json!("Asia/Tokyo")),
            "EntitlementInvalid",
        ),
        ("max_branches 0", with(&|e| e["max_branches"] = json!(0)), "EntitlementInvalid"),
        ("max_branches text", with(&|e| e["max_branches"] = json!("1")), "EntitlementInvalid"),
        ("modules not an array", with(&|e| e["modules"] = json!("POS")), "EntitlementInvalid"),
        ("module not a string", with(&|e| e["modules"] = json!([1])), "EntitlementInvalid"),
        (
            "missing field",
            with(&|e| drop(e.as_object_mut().unwrap().remove("currency"))),
            "EntitlementInvalid",
        ),
        ("ent not an object", json!("POS"), "EntitlementInvalid"),
        (
            "feature not a bool",
            with(&|e| e["features"] = json!({"x": 1})),
            "EntitlementInvalid",
        ),
    ];
    for (name, e, expect) in cases {
        let k = key(&sk, &m, "LIC-CASE", "2026-12-01", Some(&e));
        let got = match license::verify_license(&pk, &k, &m, "2026-12-07") {
            Ok(_) => "OK",
            Err(err) => kind(&err),
        };
        assert_eq!(got, expect, "case `{name}`");
    }
    // A refusal always carries a human reason.
    let k = key(&sk, &m, "LIC-CASE", "2026-12-01", Some(&json!({"ev": 2})));
    let msg = license::verify_license(&pk, &k, &m, "2026-12-07").unwrap_err().to_string();
    assert!(msg.contains("version"), "{msg}");
    // Payload size cap (4096 bytes) applies to every key, legacy or not.
    let mut big = ent(&["POS"]);
    big["features"] = json!((0..400)
        .map(|n| (format!("feature_number_{n:04}"), json!(true)))
        .collect::<serde_json::Map<_, _>>());
    let k = key(&sk, &m, "LIC-BIG", "2026-12-01", Some(&big));
    assert_eq!(kind(&license::verify_license(&pk, &k, &m, "2026-12-07").unwrap_err()), "Format");
}

// ------------------------------------------------------------------ replay protection

#[test]
fn r2a_an_older_key_cannot_be_applied_after_a_newer_one_and_the_refusal_is_audited() {
    let mut i = install(Some(ent(&all_mods())), "2026-12-05");
    let older = key(&i.sk, &i.machine, "LIC-OLD", "2026-12-01", Some(&ent(&all_mods())));
    let before: String = i
        .ctx
        .conn
        .query_row("SELECT license_key_b64 FROM license_state", [], |r| r.get(0))
        .unwrap();
    let err = i.ctx.apply_renewal(&older, &i.pk, &i.clock).unwrap_err();
    assert!(matches!(err, CoreError::License(LicenseError::Replayed)), "{err:?}");
    let after: String = i
        .ctx
        .conn
        .query_row("SELECT license_key_b64 FROM license_state", [], |r| r.get(0))
        .unwrap();
    assert_eq!(before, after, "the stored key is unchanged");
    let n: i64 = i
        .ctx
        .conn
        .query_row(
            "SELECT count(*) FROM audit_log WHERE event_type = 'LICENSE_REPLAY_REFUSED'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1);
    // The same issue date (re-entering the current key) and a newer one are accepted.
    let same = key(&i.sk, &i.machine, "LIC-SAME", "2026-12-05", Some(&ent(&all_mods())));
    i.ctx.apply_renewal(&same, &i.pk, &i.clock).unwrap();
    let newer = key(&i.sk, &i.machine, "LIC-NEW", "2026-12-06", Some(&ent(&["POS"])));
    i.ctx.apply_renewal(&newer, &i.pk, &i.clock).unwrap();
    let st = entitlement::load_state(&i.ctx.conn).unwrap().unwrap();
    assert_eq!(
        (st.highest_issued_at.as_str(), st.highest_license_id.as_str()),
        ("2026-12-06", "LIC-NEW")
    );
    // A downgrade followed by the old generous key is refused: the old key cannot undo the downgrade.
    let err = i.ctx.apply_renewal(&same, &i.pk, &i.clock).unwrap_err();
    assert!(matches!(err, CoreError::License(LicenseError::Replayed)), "{err:?}");
    assert_eq!(i.ctx.status().entitlements.modules, ["POS"]);
}

#[test]
fn r2a_the_anchor_remembers_the_newest_key_so_a_reinstall_cannot_use_an_older_one() {
    let i = install(Some(ent(&all_mods())), "2026-12-05");
    let stores = crate::anchor::stores(&i.paths.anchor_dir);
    let a = crate::anchor::read_all(&stores).unwrap().data.unwrap();
    assert_eq!(a.highest_issued_at.as_deref(), Some("2026-12-05"));
    // The database is deleted (reinstall). The old key (issued earlier) is refused; a newer one is accepted.
    let root = i._dir.path().to_path_buf();
    drop(i.ctx);
    let fresh = paths_in(&root, "reinstall");
    let old = key(&i.sk, &i.machine, "LIC-OLD", "2026-12-01", Some(&ent(&all_mods())));
    let err = app::first_time_setup(&fresh, &setup_input(old), &i.probe, &i.pk, &i.clock)
        .err()
        .unwrap();
    assert!(matches!(err, CoreError::License(LicenseError::Replayed)), "{err:?}");
    let newer = key(&i.sk, &i.machine, "LIC-NEWER", "2026-12-09", Some(&ent(&all_mods())));
    app::first_time_setup(&fresh, &setup_input(newer), &i.probe, &i.pk, &i.clock).unwrap();
    let a = crate::anchor::read_all(&stores).unwrap().data.unwrap();
    assert_eq!(a.highest_issued_at.as_deref(), Some("2026-12-09"));
}

#[test]
fn r2a_older_anchor_files_stay_valid_and_serialise_exactly_as_before() {
    let d = crate::anchor::AnchorData {
        highest_tx_timestamp: "2026-12-07 10:00:00".into(),
        trial_started: None,
        counter: 3,
        highest_issued_at: None,
    };
    // Byte-for-byte what the previous build wrote, so the integrity marker of an existing file still matches.
    assert_eq!(
        serde_json::to_string(&d).unwrap(),
        r#"{"highest_tx_timestamp":"2026-12-07 10:00:00","trial_started":null,"counter":3}"#
    );
    let back: crate::anchor::AnchorData =
        serde_json::from_str(r#"{"highest_tx_timestamp":"2026-12-07 10:00:00","trial_started":null,"counter":3}"#).unwrap();
    assert_eq!(back, d);
    let dir = tempfile::tempdir().unwrap();
    crate::anchor::write(dir.path(), &d).unwrap();
    assert_eq!(crate::anchor::read(dir.path()).unwrap(), Some(d));
}

// ------------------------------------------------------------------ the database and the frontend cannot grant anything

#[test]
fn r2a_editing_the_database_or_forging_a_key_cannot_grant_a_module() {
    let i = install(Some(ent(&["POS"])), "2026-12-01");
    // Columns next to the key are informational; modules come only from the signed payload.
    i.ctx
        .conn
        .execute("UPDATE license_state SET plan_tier = 'PRO', max_counters = 9", [])
        .unwrap();
    i.ctx
        .conn
        .execute(
            "UPDATE entitlement_state SET profile = 'X|Y|Z', ent_json = '{\"modules\":[\"FINANCE\"]}'",
            [],
        )
        .unwrap();
    let root = i._dir.path().to_path_buf();
    let (paths, pk, pr, clock, sk, m) = (i.paths.clone(), i.pk, i.probe, i.clock, i.sk, i.machine);
    drop(i.ctx);
    let ctx = app::open_app(&paths, &pr, &pk, &clock).unwrap();
    assert_eq!(ctx.status().entitlements.modules, ["POS"], "database edits grant nothing");
    refused(ctx.ensure_module(Module::Finance), "FINANCE after a database edit");
    drop(ctx);
    // A key signed by someone else (an attacker's own key) is refused at boot.
    let attacker = SigningKey::from_bytes(&[9u8; 32]);
    let forged = key(&attacker, &m, "LIC-FORGED", "2026-12-01", Some(&ent(&all_mods())));
    {
        let mut conn = crate::db::open(&paths.db_path(), &{
            let keyring = crate::keyring::Keyring::load(&paths.keyring_path()).unwrap();
            *keyring.unwrap_hw(&m).unwrap().0
        })
        .unwrap();
        conn.execute("UPDATE license_state SET license_key_b64 = ?1", params![forged])
            .unwrap();
        let _ = &mut conn;
    }
    let err = app::open_app(&paths, &pr, &pk, &clock).err().unwrap();
    assert!(matches!(err, CoreError::License(LicenseError::BadSignature)), "{err:?}");
    let _ = (root, sk);
}

// ------------------------------------------------------------------ first run: timezone from the licence, state recorded

#[test]
fn r2a_first_run_applies_the_licence_timezone_and_records_the_state() {
    let mut e = ent(&all_mods());
    e["timezone"] = json!("Asia/Dubai");
    let i = install(Some(e), "2026-12-01");
    let tz: String = i
        .ctx
        .conn
        .query_row("SELECT timezone FROM app_settings WHERE id = 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(tz, "Asia/Dubai");
    let st = entitlement::load_state(&i.ctx.conn).unwrap().unwrap();
    assert_eq!(
        (st.highest_issued_at.as_str(), st.highest_license_id.as_str(), st.profile.as_str()),
        ("2026-12-01", "LIC-R2A-1", "PK|PKR|INCLUSIVE")
    );
    let n: i64 = i
        .ctx
        .conn
        .query_row(
            "SELECT count(*) FROM audit_log WHERE event_type = 'LICENSE_ENTITLEMENT_APPLIED'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1);
    // A legacy key keeps the default shop timezone.
    let l = install(None, "2026-12-01");
    let tz: String = l
        .ctx
        .conn
        .query_row("SELECT timezone FROM app_settings WHERE id = 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(tz, "Asia/Karachi");
}

#[test]
fn r2a_boot_creates_the_state_row_for_an_installation_that_predates_the_table_content() {
    let i = install(None, "2026-12-03");
    i.ctx.conn.execute("DELETE FROM entitlement_state", []).unwrap();
    assert!(entitlement::load_state(&i.ctx.conn).unwrap().is_none());
    let (paths, pk, pr, clock) = (i.paths.clone(), i.pk, i.probe, i.clock);
    drop(i.ctx);
    let ctx = app::open_app(&paths, &pr, &pk, &clock).unwrap();
    let st = entitlement::load_state(&ctx.conn).unwrap().expect("created at boot");
    assert_eq!(
        (st.highest_issued_at.as_str(), st.profile.as_str()),
        ("2026-12-03", "PK|PKR|INCLUSIVE")
    );
}

// ------------------------------------------------------------------ profile lock and shop consistency

#[test]
fn r2a_the_profile_is_fixed_for_the_installation_and_checked_when_a_key_is_applied() {
    let i = install(Some(ent(&all_mods())), "2026-12-01");
    let mut info = i.ctx.license.clone();
    info.payload.issued_at = "2026-12-09".into();
    entitlement::check_apply(&i.ctx.conn, None, &info).unwrap();
    info.ent.mode = "INTL".into();
    info.ent.currency = "AED".into();
    let err = entitlement::check_apply(&i.ctx.conn, None, &info).unwrap_err();
    assert!(matches!(err, CoreError::License(LicenseError::EntitlementMismatch(_))), "{err:?}");
}

#[test]
fn r2a_pairing_carries_the_primary_profile_and_a_secondary_with_a_different_profile_is_refused() {
    use crate::tests_stage6::{shop, Shop};
    let s: Shop = shop(2);
    let now = s.f.now();
    let p2 = probe("SEC2");
    let (mut session, code) = crate::lan::start_pairing(&s.f.ctx, &s.f.owner, OWNER_PIN, &now).unwrap();
    let (mut client, hello) = crate::lan::PairClient::hello(&code.code, &machine(&p2).to_string(), "Counter Two").unwrap();
    let reply = crate::lan::pair_hello(&s.f.ctx, &mut session, &hello, &now).unwrap();
    let confirm = client.confirm(&reply).unwrap();
    let done = crate::lan::pair_confirm(&s.f.ctx, &mut session, &confirm, &now).unwrap();
    let mut grant = client.open_grant(&done).unwrap();
    assert_eq!(
        grant.entitlement_profile,
        entitlement::LEGACY_PROFILE,
        "the grant carries the primary's profile"
    );
    let dir = tempfile::tempdir().unwrap();
    let sec_key = key(&s.sk, &machine(&p2), "LIC-SEC", "2026-12-01", Some(&ent(&all_mods())));
    let clock = FixedClock::new(&now);
    let join = |grant: &crate::lan::JoinGrant, name: &str| {
        app::join_setup(
            &paths_in(dir.path(), name),
            &app::JoinInput {
                license_key: sec_key.clone(),
                counter_name: "Counter Two".into(),
            },
            grant,
            &p2,
            &s.pk,
            &clock,
        )
    };
    grant.entitlement_profile = "INTL|AED|INCLUSIVE".into();
    let err = join(&grant, "mismatch").err().expect("a different profile must be refused");
    assert!(matches!(err, CoreError::License(LicenseError::EntitlementMismatch(_))), "{err:?}");
    assert!(!app::is_initialized(&paths_in(dir.path(), "mismatch")), "nothing was created");
    // A grant from an older build has no profile field: it means the legacy profile, which matches.
    grant.entitlement_profile = String::new();
    join(&grant, "legacy_grant").unwrap();
}

// ------------------------------------------------------------------ keygen contract: test vectors (dummy key only)

fn vector_cases() -> Vec<(&'static str, &'static str, Value, &'static str)> {
    // (name, description, ent or Null for "no ent block", expected outcome)
    let with = |f: &dyn Fn(&mut Value)| -> Value {
        let mut e = ent(&["POS", "INVENTORY"]);
        f(&mut e);
        e
    };
    vec![
        (
            "legacy-no-ent",
            "Key without an ent block (every key issued before R2-A).",
            Value::Null,
            "OK",
        ),
        (
            "full",
            "All seven current modules, PK / PKR / INCLUSIVE, Asia/Karachi.",
            ent(&all_mods()),
            "OK",
        ),
        (
            "view-only",
            "Empty module list: data stays readable, no module can post.",
            ent(&[]),
            "OK",
        ),
        (
            "uae-timezone",
            "Asia/Dubai (UTC+4, no daylight saving).",
            with(&|e| e["timezone"] = json!("Asia/Dubai")),
            "OK",
        ),
        (
            "ksa-timezone",
            "Asia/Riyadh (UTC+3, no daylight saving).",
            with(&|e| e["timezone"] = json!("Asia/Riyadh")),
            "OK",
        ),
        (
            "unknown-module-ignored",
            "A module name this build does not know is ignored (and logged), not fatal.",
            with(&|e| e["modules"] = json!(["POS", "TELEPORT"])),
            "OK",
        ),
        (
            "unknown-field-ignored",
            "An extra field inside ent is ignored.",
            with(&|e| e["future_flag"] = json!(true)),
            "OK",
        ),
        (
            "ev-2",
            "Unknown entitlement version: refused (fail closed).",
            with(&|e| e["ev"] = json!(2)),
            "EntitlementUnsupported",
        ),
        (
            "mode-intl",
            "INTL is defined by the contract but not supported by this build.",
            with(&|e| e["mode"] = json!("INTL")),
            "EntitlementUnsupported",
        ),
        (
            "currency-aed",
            "AED is defined but not supported by this build.",
            with(&|e| e["currency"] = json!("AED")),
            "EntitlementUnsupported",
        ),
        (
            "tax-exclusive",
            "EXCLUSIVE is defined but not supported by this build.",
            with(&|e| e["tax_mode"] = json!("EXCLUSIVE")),
            "EntitlementUnsupported",
        ),
        (
            "currency-unknown",
            "Not an ISO code the contract knows.",
            with(&|e| e["currency"] = json!("XXX")),
            "EntitlementInvalid",
        ),
        (
            "timezone-london",
            "Daylight-saving zone: not in the contract list.",
            with(&|e| e["timezone"] = json!("Europe/London")),
            "EntitlementInvalid",
        ),
        (
            "missing-field",
            "currency is required.",
            with(&|e| drop(e.as_object_mut().unwrap().remove("currency"))),
            "EntitlementInvalid",
        ),
    ]
}

fn vectors_json() -> String {
    let sk = SigningKey::from_bytes(DUMMY_SEED);
    let pr = probe("VEC");
    let m = machine(&pr);
    let mut out = Vec::new();
    for (name, desc, e, expect) in vector_cases() {
        let p = payload(&m, &format!("LIC-VEC-{name}"), "2026-12-01", "2027-12-07");
        let k = if e.is_null() {
            vendor::issue_license(&sk, &p).unwrap()
        } else {
            vendor::issue_license_with_ent(&sk, &p, &e).unwrap()
        };
        let payload_text = {
            let b = k.split_once('.').unwrap().0;
            use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
            String::from_utf8(URL_SAFE_NO_PAD.decode(b).unwrap()).unwrap()
        };
        out.push(json!({"name": name, "description": desc, "key": k, "payload": payload_text, "expect": expect}));
    }
    // Tampered signature, wrong machine and a different vendor key.
    let p = payload(&m, "LIC-VEC-tamper", "2026-12-01", "2027-12-07");
    let good = vendor::issue_license_with_ent(&sk, &p, &ent(&["POS"])).unwrap();
    let (a, b) = good.split_once('.').unwrap();
    let mut chars: Vec<char> = a.chars().collect();
    let n = chars.len() - 2;
    chars[n] = if chars[n] == 'A' { 'B' } else { 'A' };
    out.push(
        json!({"name": "tampered-payload", "description": "One character of the payload changed after signing.",
        "key": format!("{}.{}", chars.into_iter().collect::<String>(), b), "payload": "", "expect": "BadSignature"}),
    );
    let other = machine(&probe("OTHER"));
    let wm = vendor::issue_license_with_ent(&sk, &payload(&other, "LIC-VEC-machine", "2026-12-01", "2027-12-07"), &ent(&["POS"])).unwrap();
    out.push(json!({"name": "wrong-machine", "description": "Bound to a different computer.", "key": wm, "payload": "", "expect": "WrongMachine"}));
    let doc = json!({
        "_note": "DUMMY KEY ONLY. Seed = the 32 ASCII bytes TREZQORA-DUMMY-TEST-KEY-NOT-REAL. Never a real vendor key. Regenerate with R2A_WRITE_VECTORS=1.",
        "dummy_public_key_hex": crate::util::hex_encode(sk.verifying_key().as_bytes()),
        "machine_probe": {"board": "BOARD-VEC-0001", "cpu": "CPU-VEC-0002", "disk": "DISK-VEC-0003"},
        "machine_id": m.to_string(),
        "today": "2026-12-07",
        "vectors": out
    });
    serde_json::to_string_pretty(&doc).unwrap() + "\n"
}

/// A Windows checkout with `core.autocrlf=true` turns the file's LF into CRLF. Line endings are not part of the contract
/// (JSON whitespace; every key and payload string is on one line), so only CRLF -> LF is folded; any other byte still counts.
fn lf(text: &str) -> String {
    text.replace("\r\n", "\n")
}

#[test]
fn r2a_vector_file_check_ignores_a_crlf_checkout_but_still_catches_real_drift() {
    let now = vectors_json();
    assert!(!now.contains('\r'), "generated vectors must be LF-only");
    let crlf = now.replace('\n', "\r\n");
    assert_ne!(crlf, now);
    assert_eq!(lf(&crlf), now, "a CRLF checkout of an up-to-date file must pass");
    assert_eq!(lf(&now), now, "an LF checkout must pass");
    let drift = crlf.replacen("PURCHASING", "PURCHASINX", 1);
    assert_ne!(lf(&drift), now, "a real content change must still be caught");
    let lone_cr = now.replacen('\n', "\r", 1);
    assert_ne!(
        lf(&lone_cr),
        now,
        "a stray carriage return is not a line ending and must still be caught"
    );
}

#[test]
fn r2a_test_vectors_for_the_keygen_contract_are_current_and_verify_with_the_dummy_key() {
    assert_eq!(DUMMY_SEED.len(), 32);
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/entitlement_vectors.json");
    let now = vectors_json();
    if std::env::var("R2A_WRITE_VECTORS").is_ok() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &now).unwrap();
    }
    let on_disk = std::fs::read_to_string(&path).expect("testdata/entitlement_vectors.json is missing; run once with R2A_WRITE_VECTORS=1");
    assert_eq!(
        lf(&on_disk),
        now,
        "the vector file is out of date; regenerate with R2A_WRITE_VECTORS=1"
    );
    // The file alone is enough to check a keygen: verify every vector with the published dummy public key.
    let doc: Value = serde_json::from_str(&on_disk).unwrap();
    let pk = license::parse_public_key(doc["dummy_public_key_hex"].as_str().unwrap()).unwrap();
    let m = MachineId::parse(doc["machine_id"].as_str().unwrap()).unwrap();
    assert!(doc["vectors"].as_array().unwrap().len() >= 16);
    for v in doc["vectors"].as_array().unwrap() {
        let got = match license::verify_license(&pk, v["key"].as_str().unwrap(), &m, doc["today"].as_str().unwrap()) {
            Ok(_) => "OK",
            Err(e) => kind(&e),
        };
        assert_eq!(got, v["expect"].as_str().unwrap(), "vector {}", v["name"]);
    }
}

#[test]
fn r2a_contract_timezones_are_all_supported_fixed_offset_zones_without_daylight_saving() {
    for tz in entitlement::CONTRACT_TIMEZONES {
        assert!(crate::expiry::tz_offset_secs(tz).is_ok(), "{tz}");
    }
    assert_eq!(entitlement::CONTRACT_TIMEZONES, ["Asia/Karachi", "Asia/Dubai", "Asia/Riyadh"]);
}

// ------------------------------------------------------------------ migration 5.2.6 on a database with data

const NEW_TABLE: &str = "entitlement_state";

fn db_525(path: &std::path::Path, key: &[u8; 32]) -> rusqlite::Connection {
    let conn = crate::db::open(path, key).unwrap();
    for m in crate::migrations::all().into_iter().take(6) {
        conn.execute_batch(&m.sql).unwrap();
        conn.execute(
            "INSERT OR IGNORE INTO schema_migrations(version, description) VALUES (?1, ?2)",
            params![m.version, m.description],
        )
        .unwrap();
    }
    conn.execute_batch(
        "INSERT INTO counters(id, counter_code, machine_id, counter_name, is_primary) VALUES (1, 'C1', 'demo-1', 'Main', 1);
         INSERT INTO medicines(id, product_code, brand_name, generic_formula, dedup_signature) VALUES (1, 'MED-1', 'Brufen', 'ibuprofen', 's1');
         INSERT INTO audit_log(id, counter_id, chain_seq, event_type, details, prev_hash, row_hash, created_at) VALUES
            (1, 1, 1, 'DEMO', 'a', 'g', 'h1', '2026-12-07 10:00:00');",
    )
    .unwrap();
    conn
}

fn has_table(c: &rusqlite::Connection, name: &str) -> bool {
    c.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        params![name],
        |r| r.get::<_, i64>(0),
    )
    .unwrap()
        > 0
}

#[test]
fn r2a_migration_526_is_additive_verified_backed_up_rolls_back_and_reapplies_on_a_database_with_data() {
    let key = [22u8; 32];
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("trezqora.db");
    let mut old = db_525(&p, &key);
    assert!(!has_table(&old, NEW_TABLE));
    let called = std::cell::Cell::new(false);
    let applied = crate::migrations::run(&mut old, &|| {
        called.set(true);
        app::conn_checkpoint_copy(&p, &key, "2026-12-07 10:00:00")
    })
    .unwrap();
    assert!(called.get(), "a verified safety copy is taken before the upgrade");
    assert_eq!(applied, vec!["5.2.6", "5.2.7", "5.2.8", "5.2.9", "5.2.10"]);
    assert!(has_table(&old, NEW_TABLE));
    // Data untouched; the new table starts empty.
    let counts = |c: &rusqlite::Connection| -> (i64, i64, i64) {
        (
            c.query_row("SELECT count(*) FROM medicines", [], |r| r.get(0)).unwrap(),
            c.query_row("SELECT count(*) FROM audit_log WHERE row_hash = 'h1'", [], |r| r.get(0))
                .unwrap(),
            c.query_row("SELECT count(*) FROM counters", [], |r| r.get(0)).unwrap(),
        )
    };
    assert_eq!(counts(&old), (1, 1, 1));
    assert_eq!(
        old.query_row(&format!("SELECT count(*) FROM {NEW_TABLE}"), [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    // The safety copy is the pre-upgrade database and opens with the same key.
    let copy = crate::db::open(&p.with_extension("premigrate-20261207100000"), &key).unwrap();
    assert!(!has_table(&copy, NEW_TABLE));
    assert_eq!(counts(&copy), (1, 1, 1));
    // Idempotent.
    assert!(crate::migrations::run(&mut old, &|| panic!("nothing pending")).unwrap().is_empty());
    // If the verified safety copy cannot be made, nothing is changed (the upgrade is refused).
    let p2 = dir.path().join("broken.db");
    let mut broken = db_525(&p2, &key);
    let refused = crate::migrations::run(&mut broken, &|| {
        Err(CoreError::Invalid("pre-migration backup verification failed".into()))
    });
    assert!(refused.is_err());
    assert!(!has_table(&broken, NEW_TABLE), "no partial upgrade after a refused backup");
    let v: i64 = broken
        .query_row("SELECT count(*) FROM schema_migrations WHERE version = '5.2.6'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v, 0, "the refused migration is not recorded");
    assert_eq!(counts(&broken), (1, 1, 1));
    // Documented rollback (header of 0007_entitlements.sql): drop the table and the version row; data is unchanged.
    old.execute_batch(&format!("DROP TABLE {NEW_TABLE};")).unwrap();
    old.execute("DELETE FROM schema_migrations WHERE version = '5.2.6'", []).unwrap();
    assert_eq!(counts(&old), (1, 1, 1));
    assert!(!has_table(&old, NEW_TABLE));
    assert_eq!(
        crate::migrations::run(&mut old, &|| Ok(())).unwrap(),
        vec!["5.2.6"],
        "and it can be re-applied"
    );
}

// ------------------------------------------------------------------ structural: every wired entry point has its module check

/// Source-level proof that no listed posting entry point lost its module check (a refactor that drops one fails
/// here). Each entry: file, the `pub fn` header, the module it must require.
#[test]
fn r2a_every_listed_posting_entry_point_requires_its_module() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let table: &[(&str, &str, &str)] = &[
        ("pos.rs", "pub fn post_sale(", "Module::Pos"),
        ("custret.rs", "pub fn post(", "Module::Pos"),
        ("shift.rs", "pub fn open(", "Module::Pos"),
        ("customers.rs", "pub fn create(", "Module::Finance"),
        ("customers.rs", "pub fn set_credit_limit(", "Module::Finance"),
        ("finance.rs", "pub fn post_voucher(", "Module::Finance"),
        ("po.rs", "pub fn create_draft(", "Module::Purchasing"),
        ("po.rs", "pub fn finish_auto_pos(", "Module::Purchasing"),
        ("grn.rs", "pub fn post(", "Module::Purchasing"),
        ("grn.rs", "pub fn post_urgent(", "Module::Purchasing"),
        ("suppliers.rs", "pub fn create(", "Module::Purchasing"),
        ("returns.rs", "pub fn post_supplier_return(", "Module::Purchasing"),
        ("returns.rs", "pub fn settle_claim(", "Module::Purchasing"),
        ("returns.rs", "pub fn record_recall(", "Module::Inventory"),
        ("inventory.rs", "pub fn start_count(", "Module::Inventory"),
        ("inventory.rs", "pub fn record_counts(", "Module::Inventory"),
        ("returns.rs", "pub fn write_off(", "Module::Inventory"),
        ("td.rs", "fn owner_write(", "Module::Inventory"),
        ("td.rs", "pub fn create(", "owner_write(ctx"),
        ("lan.rs", "pub fn start_pairing(", "Module::MultiCounter"),
    ];
    for (file, header, module) in table {
        let text = std::fs::read_to_string(src.join(file)).unwrap();
        let at = text
            .find(header)
            .unwrap_or_else(|| panic!("{file}: `{header}` not found (renamed? update this table)"));
        let rest = &text[at..];
        let end = rest[header.len()..].find("\npub fn ").map_or(rest.len(), |n| n + header.len());
        let body = &rest[..end];
        assert!(body.contains(module), "{file}: {header} does not check {module}");
    }
}
