//! Stage 1 mandatory tests (Blueprint section 6): license, clock bands, hash chain, wrong DB key, PIN lockout,
//! id allocator, plus key custody, anchors, backup/restore, rehost and recovery tokens.
use crate::anchor;
use crate::app::{self, AppPaths, CoreContext, SetupInput, SetupResult};
use crate::audit::{self, Env};
use crate::auth::{self, AuthError, Role};
use crate::backup;
use crate::chain::{self, ChainIssue, ChainKey, FieldVal};
use crate::clock::{self, ClockState};
use crate::db;
use crate::ids;
use crate::keyring::{self, Keyring};
use crate::license::{self, LicensePayload, LicenseState};
use crate::machine::{FixedProbe, MachineId, MachineParts};
use crate::migrations;
use crate::recovery::{Purpose, TokenPayload};
use crate::session::Session;
use crate::util::FixedClock;
use crate::vendor;
use crate::CoreError;
use ed25519_dalek::{SigningKey, VerifyingKey};
use rusqlite::params;

const T0: &str = "2026-12-07 10:00:00";

pub(crate) struct Fx {
    _dir: tempfile::TempDir,
    pub(crate) paths: AppPaths,
    sk: SigningKey,
    pub(crate) pk: VerifyingKey,
    pub(crate) clock: FixedClock,
}

pub(crate) fn fx() -> Fx {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let paths = AppPaths {
        data_dir: root.join("data"),
        anchor_dir: root.join("anchor"),
        fallback_backup_dir: root.join("fallback"),
    };
    let sk = vendor::new_signing_key();
    let pk = sk.verifying_key();
    Fx {
        _dir: dir,
        paths,
        sk,
        pk,
        clock: FixedClock::new(T0),
    }
}

fn parts(b: &str, c: &str, d: &str) -> MachineParts {
    MachineParts {
        board: Some(b.into()),
        cpu: Some(c.into()),
        disk: Some(d.into()),
    }
}
pub(crate) fn probe_a() -> FixedProbe {
    FixedProbe(parts("BOARD-AAAA-1111", "CPU-AAAA-2222", "DISK-AAAA-3333"))
}
fn probe_b() -> FixedProbe {
    FixedProbe(parts("BOARD-BBBB-1111", "CPU-BBBB-2222", "DISK-BBBB-3333"))
}
fn mid(p: &FixedProbe) -> MachineId {
    use crate::machine::HardwareProbe;
    MachineId::from_parts(&p.probe())
}

fn license_for(sk: &SigningKey, machine: &MachineId, plan: &str, issued: &str, expiry: &str) -> String {
    vendor::issue_license(
        sk,
        &LicensePayload {
            v: 1,
            license_id: "LIC-TEST-1".into(),
            customer: "Test Pharmacy".into(),
            machine_id: machine.to_string(),
            plan: plan.into(),
            max_counters: 1,
            issued_at: issued.into(),
            expiry_date: expiry.into(),
        },
    )
    .unwrap()
}

fn input(license_key: String) -> SetupInput {
    SetupInput {
        license_key,
        pharmacy_name: "Test Pharmacy".into(),
        pharmacy_address: "Karachi".into(),
        pharmacy_phone: "0300-0000000".into(),
        owner_username: "owner".into(),
        owner_full_name: "Test Owner".into(),
        owner_pin: "123456".into(),
        printer_name: String::new(),
        printer_connection: "USB".into(),
        printer_address: String::new(),
        paper_width_mm: 80,
        receipt_header: String::new(),
        receipt_footer: String::new(),
        receipt_language: "EN_ROMAN_UR".into(),
        backup_local_dir: String::new(),
        backup_usb_drive: String::new(),
        backup_sync_folder: String::new(),
    }
}

fn setup_plan(f: &Fx, probe: &FixedProbe, plan: &str, expiry: &str) -> crate::Result<(CoreContext, SetupResult)> {
    let key = license_for(&f.sk, &mid(probe), plan, "2026-12-01", expiry);
    app::first_time_setup(&f.paths, &input(key), probe, &f.pk, &f.clock)
}

pub(crate) fn setup(f: &Fx) -> (CoreContext, SetupResult) {
    setup_plan(f, &probe_a(), "SINGLE", "2027-12-07").unwrap()
}

// ---------------------------------------------------------------- licensing

#[test]
fn license_valid_expired_tampered_wrong_machine() {
    let f = fx();
    let m = mid(&probe_a());
    let key = license_for(&f.sk, &m, "SINGLE", "2026-12-01", "2027-12-07");
    let info = license::verify_license(&f.pk, &key, &m, "2026-12-07").unwrap();
    assert_eq!(info.state, LicenseState::Valid);
    assert!(info.allows_posting());

    // expiry bands: warn 15 days before, 7-day grace, then blocked
    let band = |today: &str| license::verify_license(&f.pk, &key, &m, today).unwrap().state;
    assert_eq!(band("2027-11-22"), LicenseState::ExpiringSoon); // 15 days left
    assert_eq!(band("2027-12-07"), LicenseState::ExpiringSoon); // expiry day
    assert_eq!(band("2027-12-08"), LicenseState::Grace);
    assert_eq!(band("2027-12-14"), LicenseState::Grace); // 7th grace day
    assert_eq!(band("2027-12-15"), LicenseState::Blocked);

    // tampered payload: swap in a different payload but keep the old signature
    let (p, s) = key.split_once('.').unwrap();
    let mut payload: LicensePayload = serde_json::from_slice(&base64_url_decode(p)).unwrap();
    payload.expiry_date = "2099-01-01".into();
    let forged = format!("{}.{}", base64_url_encode(&serde_json::to_vec(&payload).unwrap()), s);
    assert_eq!(
        license::verify_license(&f.pk, &forged, &m, "2026-12-07").unwrap_err(),
        license::LicenseError::BadSignature
    );

    // signed by a different vendor key
    let other = vendor::new_signing_key();
    let bad = license_for(&other, &m, "SINGLE", "2026-12-01", "2027-12-07");
    assert_eq!(
        license::verify_license(&f.pk, &bad, &m, "2026-12-07").unwrap_err(),
        license::LicenseError::BadSignature
    );

    // wrong machine
    assert_eq!(
        license::verify_license(&f.pk, &key, &mid(&probe_b()), "2026-12-07").unwrap_err(),
        license::LicenseError::WrongMachine
    );
    // garbage
    assert_eq!(
        license::verify_license(&f.pk, "not-a-license", &m, "2026-12-07").unwrap_err(),
        license::LicenseError::Format
    );
}

fn base64_url_decode(s: &str) -> Vec<u8> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    URL_SAFE_NO_PAD.decode(s).unwrap()
}
fn base64_url_encode(b: &[u8]) -> String {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    URL_SAFE_NO_PAD.encode(b)
}

#[test]
fn license_plan_limits_and_unconfigured_vendor_key() {
    let f = fx();
    let m = mid(&probe_a());
    // trial longer than 7 days is rejected
    let long_trial = license_for(&f.sk, &m, "TRIAL_7D", "2026-12-01", "2026-12-20");
    assert_eq!(
        license::verify_license(&f.pk, &long_trial, &m, "2026-12-02").unwrap_err(),
        license::LicenseError::BadPlan
    );
    let ok_trial = license_for(&f.sk, &m, "TRIAL_7D", "2026-12-01", "2026-12-08");
    assert!(license::verify_license(&f.pk, &ok_trial, &m, "2026-12-02").is_ok());
    // an all-zero (unconfigured) key must refuse everything
    assert_eq!(
        license::parse_public_key("0000000000000000000000000000000000000000000000000000000000000000").unwrap_err(),
        license::LicenseError::VendorKeyNotConfigured
    );
    // the embedded vendor public key is the Owner's key, parses, is not the test key,
    // and refuses a licence signed with the test key
    assert_eq!(
        license::VENDOR_PUBLIC_KEY_HEX,
        "fb39343fb602e9bae6be14e7181877ef88fd4f9144edff5ef833b35f5e5894f5"
    );
    let vendor_pk = license::parse_public_key(license::VENDOR_PUBLIC_KEY_HEX).expect("vendor public key must parse");
    assert_ne!(vendor_pk.to_bytes(), f.pk.to_bytes());
    assert_eq!(
        license::verify_license(&vendor_pk, &ok_trial, &m, "2026-12-02").unwrap_err(),
        license::LicenseError::BadSignature
    );
}

// ------------------------------------------------------------ machine id

#[test]
fn machine_two_of_three_and_placeholders() {
    let base = mid(&probe_a());
    let disk_changed = MachineId::from_parts(&parts("BOARD-AAAA-1111", "CPU-AAAA-2222", "DISK-NEW"));
    let two_changed = MachineId::from_parts(&parts("BOARD-AAAA-1111", "CPU-NEW", "DISK-NEW"));
    assert!(base.matches(&disk_changed));
    assert!(!base.matches(&two_changed));

    // placeholder / blank values are unusable
    for bad in [
        "",
        "To be filled by O.E.M.",
        "00000000-0000-0000-0000-000000000000",
        "Default string",
        "FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF",
    ] {
        assert!(crate::machine::is_placeholder(bad), "{bad}");
    }
    let one_usable = MachineId::from_parts(&MachineParts {
        board: Some("To be filled by O.E.M.".into()),
        cpu: Some("CPU-1".into()),
        disk: None,
    });
    assert_eq!(one_usable.usable_count(), 1);
    assert!(!one_usable.matches(&one_usable)); // strict 2-of-3: one usable part is never enough (audit fix 3c)
    let none = MachineId::from_parts(&MachineParts::default());
    assert!(!none.matches(&none)); // nothing usable: never matches

    // display round trip
    assert_eq!(MachineId::parse(&base.to_string()).unwrap(), base);
    assert!(MachineId::parse("garbage").is_none());
}

// ------------------------------------------------------------- clock guard

#[test]
fn clock_tolerance_bands() {
    let hi = "2026-12-07 12:00:00";
    let at = |now: &str, prev| clock::evaluate(now, hi, prev).unwrap();
    assert_eq!(at("2026-12-07 12:05:00", ClockState::Ok).state, ClockState::Ok); // forward
    assert_eq!(at("2026-12-07 12:05:00", ClockState::Ok).highest_tx, "2026-12-07 12:05:00");
    assert_eq!(at("2026-12-07 11:55:00", ClockState::Ok).state, ClockState::Ok); // back 5 min: ignored
    assert_eq!(at("2026-12-07 11:50:00", ClockState::Ok).state, ClockState::Ok); // exactly 10 min: ignored
    assert_eq!(at("2026-12-07 11:49:00", ClockState::Ok).state, ClockState::Warning); // 11 min back
    assert_eq!(at("2026-12-06 13:00:00", ClockState::Ok).state, ClockState::Warning); // 23 h back
    assert_eq!(at("2026-12-06 12:00:00", ClockState::Ok).state, ClockState::Warning); // exactly 24 h
    assert_eq!(at("2026-12-06 11:59:59", ClockState::Ok).state, ClockState::Locked); // just over 24 h
                                                                                     // highest is never lowered
    assert_eq!(at("2026-12-06 11:59:59", ClockState::Ok).highest_tx, hi);
    // LOCKED never clears by itself, WARNING clears once the clock catches up
    assert_eq!(at("2026-12-08 12:00:00", ClockState::Locked).state, ClockState::Locked);
    assert_eq!(at("2026-12-07 12:00:01", ClockState::Warning).state, ClockState::Ok);
    assert_eq!(at("2026-12-07 11:55:00", ClockState::Warning).state, ClockState::Warning);
    assert!(clock::ensure_posting_allowed(ClockState::Locked).is_err());
    assert!(clock::ensure_posting_allowed(ClockState::Warning).is_ok());
}

#[test]
fn clock_apply_persists_and_never_lowers_highest() {
    let f = fx();
    let (ctx, _) = setup(&f);
    clock::record_tx(&ctx.conn, "2026-12-07 15:00:00").unwrap();
    clock::record_tx(&ctx.conn, "2026-12-07 11:00:00").unwrap(); // lower: ignored
    let c = clock::apply(&ctx.conn, "2026-12-07 12:00:00", None).unwrap(); // 3 h behind
    assert_eq!(c.state, ClockState::Warning);
    let hi: String = ctx
        .conn
        .query_row("SELECT highest_tx_timestamp FROM license_state", [], |r| r.get(0))
        .unwrap();
    assert_eq!(hi, "2026-12-07 15:00:00");
    let c = clock::apply(&ctx.conn, "2026-12-05 12:00:00", None).unwrap(); // > 24 h behind
    assert_eq!(c.state, ClockState::Locked);
    let lock: String = ctx
        .conn
        .query_row("SELECT lock_state FROM license_state", [], |r| r.get(0))
        .unwrap();
    assert_eq!(lock, "CLOCK_TAMPER");
}

// ---------------------------------------------------------------- database

#[test]
fn wrong_db_key_fails_to_open() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.db");
    let good = [7u8; 32];
    {
        let mut c = db::open(&path, &good).unwrap();
        migrations::run(&mut c, &|| Ok(())).unwrap();
    }
    assert!(db::open(&path, &good).is_ok());
    assert!(matches!(db::open(&path, &[8u8; 32]), Err(CoreError::WrongKey)));
    // the file is really encrypted: SQLite's plain header must not appear
    let bytes = std::fs::read(&path).unwrap();
    assert!(!bytes.starts_with(b"SQLite format 3"));
}

#[test]
fn schema_loads_with_guards_fts_and_immutability() {
    let mut c = db::open_in_memory(&[1u8; 32]).unwrap();
    let applied = migrations::run(&mut c, &|| Ok(())).unwrap();
    assert_eq!(
        applied,
        vec!["5.2.0", "5.2.1", "5.2.2", "5.2.3", "5.2.4", "5.2.5", "5.2.6", "5.2.7", "5.2.8", "5.2.9", "5.2.10"]
    );
    assert!(migrations::run(&mut c, &|| Ok(())).unwrap().is_empty()); // idempotent
    c.execute(
        "INSERT INTO counters(id, counter_code, machine_id, counter_name, is_primary) VALUES (1,'C1','m','Main',1)",
        [],
    )
    .unwrap();
    c.execute("INSERT INTO medicines(id, product_code, brand_name, generic_formula, dedup_signature) VALUES (1,'MED-0001','Brufen','ibuprofen','sig1')", []).unwrap();
    let hit: i64 = c
        .query_row("SELECT count(*) FROM medicines_fts WHERE medicines_fts MATCH 'bru*'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(hit, 1);
    c.execute(
        "INSERT INTO audit_log(id, counter_id, chain_seq, event_type, details, prev_hash, row_hash) VALUES (1,1,1,'X','d','p','h')",
        [],
    )
    .unwrap();
    assert!(c.execute("UPDATE audit_log SET details = 'edited'", []).is_err());
    assert!(c.execute("DELETE FROM audit_log", []).is_err());
    // syrup without ml_per_bottle is rejected
    assert!(c.execute("INSERT INTO medicines(id, product_code, brand_name, generic_formula, dedup_signature, dosage_form) VALUES (2,'MED-0002','S','x','sig2','SYRUP')", []).is_err());
}

#[test]
fn migration_runner_takes_safety_backup_first() {
    let mut c = db::open_in_memory(&[2u8; 32]).unwrap();
    let calls = std::cell::Cell::new(0);
    // fresh database: no safety backup needed
    let first = migrations::all();
    c.execute_batch(&first[0].sql).unwrap(); // simulate an installation that only has the baseline
    assert_eq!(calls.get(), 0);
    let failing = migrations::run(&mut c, &|| {
        calls.set(calls.get() + 1);
        Err(CoreError::Invalid("backup failed".into()))
    });
    assert!(failing.is_err());
    assert_eq!(calls.get(), 1);
    let secrets: i64 = c
        .query_row("SELECT count(*) FROM sqlite_master WHERE name = 'secrets'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(secrets, 0, "a failed safety backup must leave the database untouched");
    let done = migrations::run(&mut c, &|| Ok(())).unwrap();
    assert_eq!(
        done,
        vec!["5.2.1", "5.2.2", "5.2.3", "5.2.4", "5.2.5", "5.2.6", "5.2.7", "5.2.8", "5.2.9", "5.2.10"]
    );
}

// ---------------------------------------------------------------------- ids

#[test]
fn id_allocator_is_unique_and_counter_ranged() {
    assert_eq!(ids::compose_id(1, 1).unwrap(), 1);
    assert_eq!(ids::compose_id(2, 1).unwrap(), (1i64 << 40) | 1);
    assert_eq!(ids::split_id(ids::compose_id(3, 77).unwrap()), (3, 77));
    assert!(ids::compose_id(0, 1).is_err());
    assert!(ids::compose_id(1, 0).is_err());
    assert!(ids::compose_id(1, 1i64 << 40).is_err());

    let f = fx();
    let (ctx, _) = setup(&f);
    let c = &ctx.conn;
    let mut seen = std::collections::HashSet::new();
    for counter in [1i64, 2, 3] {
        for n in 0..50 {
            let id = ids::next_id(c, "users", counter).unwrap();
            assert!(seen.insert(id), "duplicate id {id}");
            // insert so the next allocation advances (cashier users, 4-digit PIN)
            if counter == 1 && n < 3 {
                auth::create_user(c, counter, &format!("c{counter}_{n}"), "Cashier", Role::Cashier, "1234", T0).unwrap();
            } else {
                c.execute(
                    "INSERT INTO users(id, username, full_name, role, pin_hash) VALUES (?1, ?2, 'x', 'CASHIER', 'h')",
                    params![id, format!("u{id}")],
                )
                .unwrap();
            }
        }
    }
    assert!(ids::next_id(c, "sqlite_master", 1).is_err()); // whitelist
                                                           // counter 1 ids stay small and plain
    assert!(ids::next_id(c, "customers", 1).unwrap() < 10);
}

#[test]
fn document_numbers_and_omnibar_references() {
    let f = fx();
    let (ctx, _) = setup(&f);
    let c = &ctx.conn;
    assert_eq!(ids::next_doc_number(c, 1, "C1", "INV").unwrap(), "INV-000001");
    assert_eq!(ids::next_doc_number(c, 1, "C1", "INV").unwrap(), "INV-000002");
    assert_eq!(ids::next_doc_number(c, 1, "C1", "PO").unwrap(), "PO-001");
    assert_eq!(ids::format_doc("INV", "C2", 123), "INV-C2-000123");
    assert!(ids::next_doc_number(c, 1, "C1", "BOGUS").is_err());
    let r = ids::parse_doc_ref("po-104").unwrap();
    assert_eq!((r.doc_type.as_str(), r.counter_code.as_str(), r.seq), ("PO", "C1", 104));
    let r = ids::parse_doc_ref("INV-C2-000123").unwrap();
    assert_eq!((r.doc_type.as_str(), r.counter_code.as_str(), r.seq), ("INV", "C2", 123));
    let r = ids::parse_doc_ref("RET-INV-000007").unwrap();
    assert_eq!((r.doc_type.as_str(), r.seq), ("RET-INV", 7));
    assert!(ids::parse_doc_ref("TS01").is_none());
}

// ---------------------------------------------------------------- hash chain

fn chain_fixture() -> (tempfile::TempDir, CoreContext, Fx) {
    let f = fx();
    let (ctx, _) = setup(&f);
    for i in 0..4 {
        f.clock.advance(60);
        audit::log(
            &ctx.conn,
            &ctx.env,
            "TEST_EVENT",
            Some(1),
            &format!("REF-{i}"),
            "detail",
            &crate::util::Clock::now_utc(&f.clock),
        )
        .unwrap();
    }
    (tempfile::tempdir().unwrap(), ctx, f)
}

fn audit_report(ctx: &CoreContext, key: &ChainKey) -> chain::ChainReport {
    chain::verify_chain(&ctx.conn, key, 1, "C1", "audit_log").unwrap()
}

#[test]
fn chain_append_and_verify() {
    let (_d, ctx, _f) = chain_fixture();
    let r = audit_report(&ctx, &ctx.env.chain_key);
    assert!(r.ok(), "{:?}", r.issues);
    assert_eq!(r.rows, 6); // SETUP_COMPLETE + LICENSE_ENTITLEMENT_APPLIED (R2-A) + 4
    assert!(chain::is_healthy(&chain::verify_all(&ctx.conn, &ctx.env.chain_key).unwrap()));
}

#[test]
fn chain_detects_edit_delete_reorder_and_wrong_key() {
    // edit
    let (_d, ctx, _f) = chain_fixture();
    ctx.conn.execute_batch("DROP TRIGGER imm_audit_upd").unwrap(); // simulates an attacker with raw DB access
    ctx.conn
        .execute("UPDATE audit_log SET details = 'edited' WHERE chain_seq = 3", [])
        .unwrap();
    let r = audit_report(&ctx, &ctx.env.chain_key);
    assert!(r.issues.contains(&ChainIssue::RowHashMismatch { seq: 3 }), "{:?}", r.issues);

    // delete a middle row
    let (_d, ctx, _f) = chain_fixture();
    ctx.conn.execute_batch("DROP TRIGGER imm_audit_del").unwrap();
    ctx.conn.execute("DELETE FROM audit_log WHERE chain_seq = 3", []).unwrap();
    let r = audit_report(&ctx, &ctx.env.chain_key);
    assert!(
        r.issues.iter().any(|i| matches!(i, ChainIssue::SeqGap { expected: 3, found: 4 })),
        "{:?}",
        r.issues
    );
    assert!(r.issues.contains(&ChainIssue::PrevHashMismatch { seq: 4 }));

    // reorder two rows
    let (_d, ctx, _f) = chain_fixture();
    ctx.conn.execute_batch("DROP TRIGGER imm_audit_upd").unwrap();
    ctx.conn.execute_batch("UPDATE audit_log SET chain_seq = 100 WHERE chain_seq = 2; UPDATE audit_log SET chain_seq = 2 WHERE chain_seq = 3; UPDATE audit_log SET chain_seq = 3 WHERE chain_seq = 100;").unwrap();
    let r = audit_report(&ctx, &ctx.env.chain_key);
    assert!(!r.ok(), "reordered rows must be detected");

    // wrong key: a different master secret cannot validate (or forge) the chain
    let (_d, ctx, _f) = chain_fixture();
    let other = ChainKey::derive(&[9u8; 32]);
    let r = audit_report(&ctx, &other);
    assert!(!r.ok());
    assert!(r.issues.contains(&ChainIssue::PrevHashMismatch { seq: 1 }));
}

#[test]
fn chain_spec_fields_and_nulls_hash_distinctly() {
    let key = ChainKey::derive(&[3u8; 32]);
    let g = chain::genesis_hash(&key, "C1", "audit_log").unwrap();
    assert_ne!(g, chain::genesis_hash(&key, "C2", "audit_log").unwrap());
    assert_ne!(g, chain::genesis_hash(&key, "C1", "grns").unwrap());
    let a = chain::row_hash(&key, &g, "audit_log", 1, 1, &[FieldVal::Null]).unwrap();
    let b = chain::row_hash(&key, &g, "audit_log", 1, 1, &[FieldVal::text("")]).unwrap();
    let c = chain::row_hash(&key, &g, "audit_log", 1, 1, &[FieldVal::Int(0)]).unwrap();
    assert!(a != b && a != c && b != c);
    assert_eq!(chain::specs().len(), 12);
    assert!(chain::spec_for("users").is_err());
}

#[test]
fn items_digest_detects_line_tampering_from_the_header() {
    let f = fx();
    let (ctx, _) = setup(&f);
    let c = &ctx.conn;
    c.execute("INSERT INTO suppliers(id, supplier_code, name) VALUES (50,'SUP-0001','Acme')", [])
        .unwrap();
    c.execute(
        "INSERT INTO medicines(id, product_code, brand_name, generic_formula, dedup_signature) VALUES (1,'MED-0001','B','g','s')",
        [],
    )
    .unwrap();
    c.execute("INSERT INTO purchase_orders(id, po_number, supplier_id, po_type, status, created_by, approved_by) VALUES (1,'PO-001',50,'MANUAL','APPROVED_SENT',1,1)", []).unwrap();
    c.execute("INSERT INTO po_items(id, po_id, medicine_id, ordered_ea) VALUES (1,1,1,100)", [])
        .unwrap();
    let line = vec![
        FieldVal::Int(1),
        FieldVal::Int(1),
        FieldVal::Int(1),
        FieldVal::Int(1),
        FieldVal::text("B1"),
        FieldVal::text("2027-12-31"),
        FieldVal::text(""),
        FieldVal::Int(100),
        FieldVal::Int(0),
        FieldVal::Int(500),
        FieldVal::Int(900),
    ];
    let digest = chain::items_digest_from_lines(&[line]);
    let link = chain::next_link(c, &ctx.env.chain_key, "grns", 1, "C1").unwrap();
    let fields = [
        FieldVal::text("GRN-000001"),
        FieldVal::Int(1),
        FieldVal::Int(50),
        FieldVal::text(""),
        FieldVal::Int(50000),
        FieldVal::Int(1),
        FieldVal::Text(digest.clone()),
        FieldVal::text(T0),
    ];
    let h = chain::row_hash(&ctx.env.chain_key, &link.prev_hash, "grns", 1, link.chain_seq, &fields).unwrap();
    c.execute(
        "INSERT INTO grns(id, grn_number, counter_id, po_id, supplier_id, supplier_invoice_no, total_cost_paisa, received_by, items_digest, chain_seq, prev_hash, row_hash, created_at)
         VALUES (1,'GRN-000001',1,1,50,'',50000,1,?1,?2,?3,?4,?5)",
        params![digest, link.chain_seq, link.prev_hash, h, T0],
    )
    .unwrap();
    c.execute(
        "INSERT INTO grn_items(id, grn_id, po_item_id, medicine_id, batch_number, expiry_date, drap_serial, received_ea, received_foc_ea, cost_per_ea_paisa, mrp_per_ea_paisa)
         VALUES (1,1,1,1,'B1','2027-12-31','',100,0,500,900)",
        [],
    )
    .unwrap();
    assert!(chain::verify_chain(c, &ctx.env.chain_key, 1, "C1", "grns").unwrap().ok());
    c.execute_batch("DROP TRIGGER imm_grni_upd").unwrap();
    c.execute("UPDATE grn_items SET cost_per_ea_paisa = 1 WHERE id = 1", []).unwrap();
    let r = chain::verify_chain(c, &ctx.env.chain_key, 1, "C1", "grns").unwrap();
    assert!(r.issues.contains(&ChainIssue::ItemsDigestMismatch { seq: 1 }), "{:?}", r.issues);
}

// -------------------------------------------------------------- PIN security

fn locked_until(e: CoreError) -> String {
    match e {
        CoreError::Auth(AuthError::Locked { until }) => until,
        other => panic!("expected Locked, got {other:?}"),
    }
}

fn fail_five(ctx: &CoreContext, clock: &FixedClock, user: &str) -> CoreError {
    let mut last = None;
    for _ in 0..5 {
        last = auth::login(&ctx.conn, &ctx.env, user, "0000", &crate::util::Clock::now_utc(clock)).err();
    }
    last.unwrap()
}

#[test]
fn pin_lockout_schedule_1_5_15_60_and_reset() {
    let f = fx();
    let (ctx, _) = setup(&f);
    auth::create_user(&ctx.conn, 1, "cash1", "Cashier One", Role::Cashier, "1234", T0).unwrap();
    let now = || crate::util::Clock::now_utc(&f.clock);

    // first four failures only count down
    for left in (1..=4).rev() {
        match auth::login(&ctx.conn, &ctx.env, "cash1", "0000", &now()).unwrap_err() {
            CoreError::Auth(AuthError::Invalid { attempts_left: Some(n) }) => assert_eq!(n, left),
            e => panic!("{e:?}"),
        }
    }
    // 5th failure locks for 1 minute
    let e = auth::login(&ctx.conn, &ctx.env, "cash1", "0000", &now()).unwrap_err();
    assert_eq!(crate::util::diff_secs(&locked_until(e), &now()).unwrap(), 60);
    // correct PIN is refused while locked
    assert!(matches!(
        auth::login(&ctx.conn, &ctx.env, "cash1", "1234", &now()),
        Err(CoreError::Auth(AuthError::Locked { .. }))
    ));

    for expected in [300, 900, 3600, 3600] {
        f.clock.advance(3601);
        let e = fail_five(&ctx, &f.clock, "cash1");
        assert_eq!(crate::util::diff_secs(&locked_until(e), &now()).unwrap(), expected);
    }
    // a correct login after the lock expires resets the schedule
    f.clock.advance(3601);
    assert!(auth::login(&ctx.conn, &ctx.env, "cash1", "1234", &now()).is_ok());
    let e = fail_five(&ctx, &f.clock, "cash1");
    assert_eq!(crate::util::diff_secs(&locked_until(e), &now()).unwrap(), 60);
}

#[test]
fn locking_owner_does_not_block_cashiers_and_pin_rules_hold() {
    let f = fx();
    let (ctx, _) = setup(&f);
    auth::create_user(&ctx.conn, 1, "cash1", "Cashier One", Role::Cashier, "1234", T0).unwrap();
    let e = fail_five(&ctx, &f.clock, "owner");
    assert!(matches!(e, CoreError::Auth(AuthError::Locked { .. })));
    assert!(auth::login(&ctx.conn, &ctx.env, "cash1", "1234", T0).is_ok());
    assert!(auth::login(&ctx.conn, &ctx.env, "nobody", "1234", T0).is_err());

    assert!(auth::validate_pin(Role::Owner, "12345").is_err()); // owner needs >= 6
    assert!(auth::validate_pin(Role::Owner, "123456").is_ok());
    assert!(auth::validate_pin(Role::Cashier, "123").is_err());
    assert!(auth::validate_pin(Role::Cashier, "1234567").is_err());
    assert!(auth::validate_pin(Role::Cashier, "12a4").is_err());
    assert_eq!(auth::lock_minutes(1), 1);
    assert_eq!(auth::lock_minutes(9), 60);
    // PINs are stored as argon2id
    let h: String = ctx
        .conn
        .query_row("SELECT pin_hash FROM users WHERE username = 'cash1'", [], |r| r.get(0))
        .unwrap();
    assert!(h.starts_with("$argon2id$"));
}

#[test]
fn lock_shield_keeps_session_and_needs_pin_to_unlock() {
    let f = fx();
    let (ctx, _) = setup(&f);
    let user = auth::login(&ctx.conn, &ctx.env, "owner", "123456", T0).unwrap();
    let mut s = Session::new();
    s.login(user);
    assert!(s.require_user().is_ok());
    s.lock();
    assert!(s.is_locked());
    assert!(s.require_user().is_err());
    assert!(s.unlock(&ctx.conn, &ctx.env, "999999", T0).is_err());
    assert!(s.is_locked());
    s.unlock(&ctx.conn, &ctx.env, "123456", T0).unwrap();
    assert!(s.require_owner().is_ok());
    s.logout();
    assert!(s.require_user().is_err());
}

#[test]
fn owner_approvals_are_audited_and_owner_only() {
    let f = fx();
    let (ctx, _) = setup(&f);
    auth::create_user(&ctx.conn, 1, "cash1", "Cashier One", Role::Cashier, "1234", T0).unwrap();
    auth::approve_with_owner_pin(&ctx.conn, &ctx.env, 1, "123456", "WRITE_OFF", "WO-000001", T0).unwrap();
    let n: i64 = ctx
        .conn
        .query_row("SELECT count(*) FROM audit_log WHERE event_type = 'OWNER_APPROVAL'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(n, 1);
    let cashier_id: i64 = ctx
        .conn
        .query_row("SELECT id FROM users WHERE username = 'cash1'", [], |r| r.get(0))
        .unwrap();
    assert!(auth::approve_with_owner_pin(&ctx.conn, &ctx.env, cashier_id, "1234", "WRITE_OFF", "WO-000002", T0).is_err());
}

// ------------------------------------------------- setup, boot, custody, anchors

#[test]
fn setup_then_reopen_roundtrip() {
    let f = fx();
    let (ctx, res) = setup(&f);
    assert_eq!(res.machine_id, mid(&probe_a()).to_string());
    assert_eq!(res.recovery_code.replace('-', "").len(), 26);
    assert!(app::is_initialized(&f.paths));
    assert!(ctx.status().posting_allowed);
    drop(ctx);
    let ctx2 = app::open_app(&f.paths, &probe_a(), &f.pk, &f.clock).unwrap();
    assert_eq!(ctx2.status().plan, "SINGLE");
    assert_eq!(ctx2.env.counter_code, "C1");
    // a second setup is refused
    let key = license_for(&f.sk, &mid(&probe_a()), "SINGLE", "2026-12-01", "2027-12-07");
    assert!(app::first_time_setup(&f.paths, &input(key), &probe_a(), &f.pk, &f.clock).is_err());
    let n: i64 = ctx2
        .conn
        .query_row("SELECT count(*) FROM audit_log WHERE event_type = 'SETUP_COMPLETE'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(n, 1);
}

#[test]
fn setup_rejects_bad_license_and_weak_owner_pin_without_leaving_files() {
    let f = fx();
    let other = vendor::new_signing_key();
    let bad = license_for(&other, &mid(&probe_a()), "SINGLE", "2026-12-01", "2027-12-07");
    assert!(app::first_time_setup(&f.paths, &input(bad), &probe_a(), &f.pk, &f.clock).is_err());
    let good = license_for(&f.sk, &mid(&probe_a()), "SINGLE", "2026-12-01", "2027-12-07");
    let mut weak = input(good);
    weak.owner_pin = "1234".into();
    assert!(app::first_time_setup(&f.paths, &weak, &probe_a(), &f.pk, &f.clock).is_err());
    assert!(!app::is_initialized(&f.paths));
}

#[test]
fn keyring_hardware_two_of_three_and_recovery() {
    let m = mid(&probe_a());
    let (mut kr, master, code) = Keyring::create(&m).unwrap();
    let (k, full) = kr.unwrap_hw(&m).unwrap();
    assert_eq!(*k, *master);
    assert!(full);
    // one part replaced (disk): still opens, and reports that wraps need refreshing
    let disk_changed = MachineId::from_parts(&parts("BOARD-AAAA-1111", "CPU-AAAA-2222", "DISK-NEW"));
    let (k, full) = kr.unwrap_hw(&disk_changed).unwrap();
    assert_eq!(*k, *master);
    assert!(!full);
    kr.rewrap_hw(&disk_changed, &master).unwrap();
    assert!(kr.unwrap_hw(&disk_changed).unwrap().1);
    // two parts replaced: hardware mismatch
    let two = MachineId::from_parts(&parts("BOARD-NEW", "CPU-NEW", "DISK-NEW"));
    assert!(matches!(kr.unwrap_hw(&two), Err(CoreError::HardwareMismatch)));
    // recovery code works regardless of hardware, tolerates case and separators, rejects typos
    assert_eq!(*kr.unwrap_recovery(&code).unwrap(), *master);
    assert_eq!(*kr.unwrap_recovery(&code.to_lowercase().replace('-', " ")).unwrap(), *master);
    let mut wrong = code.clone().into_bytes();
    wrong[0] = if wrong[0] == b'A' { b'B' } else { b'A' };
    assert!(kr.unwrap_recovery(&String::from_utf8(wrong).unwrap()).is_err());
    assert!(keyring::normalize_code("short").is_err());
    // backups carry the recovery wrap only
    assert!(matches!(kr.recovery_only().unwrap_hw(&m), Err(CoreError::HardwareMismatch)));
    assert_eq!(*kr.recovery_only().unwrap_recovery(&code).unwrap(), *master);
}

#[test]
fn rehost_moves_installation_to_new_machine_with_recovery_code() {
    let f = fx();
    let (ctx, res) = setup(&f);
    drop(ctx);
    assert!(matches!(
        app::open_app(&f.paths, &probe_b(), &f.pk, &f.clock),
        Err(CoreError::HardwareMismatch)
    ));
    let new_key = license_for(&f.sk, &mid(&probe_b()), "SINGLE", "2026-12-07", "2027-12-07");
    assert!(app::rehost(&f.paths, "AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AA", &new_key, &probe_b(), &f.pk, &f.clock).is_err()); // wrong code
    app::rehost(&f.paths, &res.recovery_code, &new_key, &probe_b(), &f.pk, &f.clock).unwrap();
    let ctx = app::open_app(&f.paths, &probe_b(), &f.pk, &f.clock).unwrap();
    assert_eq!(ctx.status().machine_id, mid(&probe_b()).to_string());
    assert!(chain::is_healthy(&chain::verify_all(&ctx.conn, &ctx.env.chain_key).unwrap()));
    let n: i64 = ctx
        .conn
        .query_row("SELECT count(*) FROM audit_log WHERE event_type = 'REHOST'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1);
    drop(ctx);
    // the old machine no longer opens it
    assert!(matches!(
        app::open_app(&f.paths, &probe_a(), &f.pk, &f.clock),
        Err(CoreError::HardwareMismatch)
    ));
}

#[test]
fn deleting_db_does_not_restart_the_trial() {
    let f = fx();
    let (ctx, _) = setup_plan(&f, &probe_a(), "TRIAL_7D", "2026-12-08").unwrap();
    drop(ctx);
    // "reinstall": wipe the data folder, keep the external anchor
    std::fs::remove_dir_all(&f.paths.data_dir).unwrap();
    let key = license_for(&f.sk, &mid(&probe_a()), "TRIAL_7D", "2026-12-07", "2026-12-13");
    let err = app::first_time_setup(&f.paths, &input(key), &probe_a(), &f.pk, &f.clock)
        .err()
        .unwrap();
    assert!(
        matches!(err, CoreError::License(license::LicenseError::TrialAlreadyUsed)),
        "{err:?}"
    );
    // a paid license on the same machine is still fine
    let paid = license_for(&f.sk, &mid(&probe_a()), "SINGLE", "2026-12-07", "2027-12-07");
    assert!(app::first_time_setup(&f.paths, &input(paid), &probe_a(), &f.pk, &f.clock).is_ok());
}

#[test]
fn restoring_an_old_db_cannot_rewind_the_clock_guard() {
    let f = fx();
    let (ctx, _) = setup(&f);
    drop(ctx);
    let snapshot = f.paths.data_dir.join("old.db");
    std::fs::copy(f.paths.db_path(), &snapshot).unwrap(); // attacker's old copy (highest = T0)

    f.clock.set("2026-12-17 10:00:00"); // ten days of normal use
    drop(app::open_app(&f.paths, &probe_a(), &f.pk, &f.clock).unwrap());

    // attacker restores the old DB and sets the clock back so the DB alone looks consistent
    std::fs::copy(&snapshot, f.paths.db_path()).unwrap();
    f.clock.set("2026-12-07 10:30:00");
    let ctx = app::open_app(&f.paths, &probe_a(), &f.pk, &f.clock).unwrap();
    assert_eq!(ctx.clock_state, ClockState::Locked, "external anchor must expose the rollback");
    assert!(!ctx.status().posting_allowed);

    // Deleting the anchor file alone no longer helps: the registry mirror still holds the later value (fix 3b).
    drop(ctx);
    std::fs::remove_dir_all(&f.paths.anchor_dir).unwrap();
    std::fs::copy(&snapshot, f.paths.db_path()).unwrap();
    let ctx = app::open_app(&f.paths, &probe_a(), &f.pk, &f.clock).unwrap();
    assert_eq!(ctx.clock_state, ClockState::Locked);

    // control: with every external copy gone the same trick would go unnoticed, which is exactly why the anchors
    // exist; the boot records ANCHOR_MISSING.
    drop(ctx);
    std::fs::remove_dir_all(&f.paths.anchor_dir).unwrap();
    crate::anchor::MemAnchor::clear();
    std::fs::copy(&snapshot, f.paths.db_path()).unwrap();
    let ctx = app::open_app(&f.paths, &probe_a(), &f.pk, &f.clock).unwrap();
    assert_eq!(ctx.clock_state, ClockState::Ok);
    let missing: i64 = ctx
        .conn
        .query_row("SELECT count(*) FROM audit_log WHERE event_type = 'ANCHOR_MISSING'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(missing, 1);
}

#[test]
fn editing_the_anchor_file_locks_posting() {
    let f = fx();
    let (ctx, _) = setup(&f);
    drop(ctx);
    let p = anchor::path(&f.paths.anchor_dir);
    let mut txt = std::fs::read_to_string(&p).unwrap();
    txt = txt.replace("2026-12-07", "2020-01-01");
    std::fs::write(&p, txt).unwrap();
    assert!(anchor::read(&f.paths.anchor_dir).is_err());
    let ctx = app::open_app(&f.paths, &probe_a(), &f.pk, &f.clock).unwrap();
    assert_eq!(ctx.clock_state, ClockState::Locked);
}

// ------------------------------------------------------- recovery tokens

fn token(f: &Fx, nonce: &str, purpose: Purpose, machine: &MachineId, expires: &str) -> String {
    vendor::issue_token(
        &f.sk,
        &TokenPayload {
            v: 1,
            purpose: purpose.as_str().into(),
            machine_id: machine.to_string(),
            nonce: nonce.into(),
            expires_at: expires.into(),
        },
    )
    .unwrap()
}

#[test]
fn owner_pin_reset_token_is_single_use_and_bound() {
    let f = fx();
    let (mut ctx, _) = setup(&f);
    let nonce = ctx.challenge(Purpose::OwnerPinReset, &f.clock).unwrap();
    let m = mid(&probe_a());
    // lock the owner out first
    let _ = fail_five(&ctx, &f.clock, "owner");

    assert!(ctx
        .reset_owner_pin(
            &token(&f, &nonce, Purpose::ClockUnlock, &m, "2026-12-08 10:00:00"),
            "654321",
            &f.pk,
            &f.clock
        )
        .is_err()); // wrong purpose
    assert!(ctx
        .reset_owner_pin(
            &token(&f, &nonce, Purpose::OwnerPinReset, &mid(&probe_b()), "2026-12-08 10:00:00"),
            "654321",
            &f.pk,
            &f.clock
        )
        .is_err()); // wrong machine
    assert!(ctx
        .reset_owner_pin(
            &token(&f, "deadbeef", Purpose::OwnerPinReset, &m, "2026-12-08 10:00:00"),
            "654321",
            &f.pk,
            &f.clock
        )
        .is_err()); // unknown nonce
    assert!(ctx
        .reset_owner_pin(
            &token(&f, &nonce, Purpose::OwnerPinReset, &m, "2026-12-07 09:00:00"),
            "654321",
            &f.pk,
            &f.clock
        )
        .is_err()); // expired
    let other = vendor::new_signing_key();
    let forged = vendor::issue_token(
        &other,
        &TokenPayload {
            v: 1,
            purpose: "OWNER_PIN_RESET".into(),
            machine_id: m.to_string(),
            nonce: nonce.clone(),
            expires_at: "2026-12-08 10:00:00".into(),
        },
    )
    .unwrap();
    assert!(ctx.reset_owner_pin(&forged, "654321", &f.pk, &f.clock).is_err()); // wrong signer
    assert!(ctx
        .reset_owner_pin(
            &token(&f, &nonce, Purpose::OwnerPinReset, &m, "2026-12-08 10:00:00"),
            "123",
            &f.pk,
            &f.clock
        )
        .is_err()); // weak PIN, token not consumed

    let good = token(&f, &nonce, Purpose::OwnerPinReset, &m, "2026-12-08 10:00:00");
    ctx.reset_owner_pin(&good, "654321", &f.pk, &f.clock).unwrap();
    assert!(auth::login(&ctx.conn, &ctx.env, "owner", "654321", T0).is_ok()); // lockout cleared, new PIN works
    assert!(ctx.reset_owner_pin(&good, "111111", &f.pk, &f.clock).is_err()); // single use
    let n: i64 = ctx
        .conn
        .query_row("SELECT count(*) FROM audit_log WHERE event_type = 'OWNER_PIN_RESET'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(n, 1);
}

#[test]
fn clock_unlock_needs_owner_pin_and_vendor_token() {
    let f = fx();
    let (mut ctx, _) = setup(&f);
    // push the clock back more than 24 h and reopen so the guard locks
    drop(ctx);
    f.clock.set("2026-12-09 10:00:00");
    drop(app::open_app(&f.paths, &probe_a(), &f.pk, &f.clock).unwrap());
    f.clock.set("2026-12-07 10:00:00");
    ctx = app::open_app(&f.paths, &probe_a(), &f.pk, &f.clock).unwrap();
    assert_eq!(ctx.clock_state, ClockState::Locked);
    assert!(ctx.ensure_posting_allowed().is_err());

    let nonce = ctx.challenge(Purpose::ClockUnlock, &f.clock).unwrap();
    let tok = token(&f, &nonce, Purpose::ClockUnlock, &mid(&probe_a()), "2026-12-08 10:00:00");
    assert!(ctx.unlock_clock(1, "000000", &tok, &f.pk, &f.clock).is_err()); // wrong owner PIN
    ctx.unlock_clock(1, "123456", &tok, &f.pk, &f.clock).unwrap();
    assert_eq!(ctx.clock_state, ClockState::Ok);
    assert!(ctx.ensure_posting_allowed().is_ok());
    assert!(ctx.unlock_clock(1, "123456", &tok, &f.pk, &f.clock).is_err()); // token already used
}

// ------------------------------------------------------------ backup & restore

#[test]
fn backup_writes_layers_logs_sha_anchors_and_restores_on_clean_machine() {
    let f = fx();
    let (ctx, res) = setup(&f);
    let root = f._dir.path().to_path_buf();
    let (usb, sync) = (root.join("usb"), root.join("sync"));
    std::fs::create_dir_all(&usb).unwrap();
    std::fs::create_dir_all(&sync).unwrap();
    ctx.conn
        .execute(
            "UPDATE app_settings SET backup_usb_drive = ?1, backup_sync_folder = ?2",
            params![usb.display().to_string(), sync.display().to_string()],
        )
        .unwrap();

    let out = ctx.run_backup(&f.clock).unwrap();
    let layers: Vec<&str> = out.iter().map(|o| o.layer).collect();
    assert_eq!(layers, vec!["L2_LOCAL", "L2_USB", "L3_SYNC_FOLDER"]);
    assert!(out.iter().all(|o| o.ok), "{out:?}");
    // empty local dir setting falls back to the fallback folder
    assert!(out[0].path.starts_with(&f.paths.fallback_backup_dir.display().to_string()));
    // the chain head is embedded in the file name and mirrored in chain_anchors
    assert!(out[0].path.contains("trezqora_20261207_100000_"));
    let anchors: i64 = ctx
        .conn
        .query_row("SELECT count(*) FROM chain_anchors WHERE anchored_for = 'BACKUP'", [], |r| r.get(0))
        .unwrap();
    assert!(anchors >= 1);
    // backup_logs carries size + SHA-256
    let (n, sha): (i64, String) = ctx
        .conn
        .query_row(
            "SELECT count(*), max(sha256_hex) FROM backup_logs WHERE status = 'SUCCESS'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(n, 3);
    assert_eq!(sha.len(), 64);

    // "clean machine": different hardware, nothing but the backup file and the recovery code
    let bpath = std::path::PathBuf::from(&out[1].path);
    let scratch = root.join("restored.db");
    let kr = backup::extract_backup(&bpath, &scratch).unwrap();
    assert!(matches!(kr.unwrap_hw(&mid(&probe_b())), Err(CoreError::HardwareMismatch)));
    let key = kr.unwrap_recovery(&res.recovery_code).unwrap();
    let restored = db::open(&scratch, &key).unwrap();
    let name: String = restored
        .query_row("SELECT pharmacy_name FROM app_settings", [], |r| r.get(0))
        .unwrap();
    assert_eq!(name, "Test Pharmacy");
    // chain still verifies in the restored copy
    let secret_sealed: Vec<u8> = restored.query_row("SELECT value_enc FROM secrets", [], |r| r.get(0)).unwrap();
    let plain = crate::crypto::open(
        &crate::crypto::hkdf32(key.as_slice(), None, b"TREZQORA_SECRETS_V1"),
        b"chain_master_secret",
        &secret_sealed,
    )
    .unwrap();
    let ck = ChainKey::derive(&<[u8; 32]>::try_from(plain.as_slice()).unwrap());
    assert!(chain::is_healthy(&chain::verify_all(&restored, &ck).unwrap()));
    drop(restored);
    backup::verify_backup(&bpath, &key, &root.join("scratch2.db")).unwrap();
    // wrong key fails verification; corrupted container is rejected
    assert!(backup::verify_backup(&bpath, &[5u8; 32], &root.join("scratch3.db")).is_err());
    assert!(backup::parse_container(b"junk").is_err());
}

#[test]
fn backup_failure_on_one_layer_does_not_stop_the_others() {
    let f = fx();
    let (ctx, _) = setup(&f);
    let blocker = f._dir.path().join("not_a_dir");
    std::fs::write(&blocker, b"x").unwrap();
    ctx.conn
        .execute(
            "UPDATE app_settings SET backup_sync_folder = ?1",
            params![blocker.display().to_string()],
        )
        .unwrap();
    let out = ctx.run_backup(&f.clock).unwrap();
    assert!(out.iter().any(|o| o.layer == "L2_LOCAL" && o.ok));
    // the sync "folder" is really a file, so that layer fails and is logged as FAILED while local still succeeds
    let sync = out.iter().find(|o| o.layer == "L3_SYNC_FOLDER").expect("sync layer attempted");
    assert!(!sync.ok);
    let failed: i64 = ctx
        .conn
        .query_row(
            "SELECT count(*) FROM backup_logs WHERE layer = 'L3_SYNC_FOLDER' AND status = 'FAILED'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(failed, 1);
}

#[test]
fn backup_retention_keeps_30_daily_and_12_monthly() {
    let start = chrono::NaiveDate::from_ymd_opt(2025, 1, 1).unwrap();
    let mut names = Vec::new();
    for d in 0..400i64 {
        let date = start + chrono::Duration::days(d);
        names.push(format!("trezqora_{}_120000_aaaa.trezbackup", date.format("%Y%m%d")));
    }
    let last = start + chrono::Duration::days(399);
    let older_same_day = format!("trezqora_{}_080000_bbbb.trezbackup", last.format("%Y%m%d"));
    names.push(older_same_day.clone());
    let doomed = backup::plan_retention(&names, 30, 12);
    let kept: Vec<&String> = names.iter().filter(|n| !doomed.contains(n)).collect();

    // the 30 newest days are all kept
    let cutoff = format!("trezqora_{}", (last - chrono::Duration::days(29)).format("%Y%m%d"));
    assert_eq!(kept.iter().filter(|n| n.as_str() >= cutoff.as_str()).count(), 30);
    assert!(kept.len() <= 30 + 12);
    // one backup per day: the older copy from the same day is dropped, the newest stays
    assert!(doomed.contains(&older_same_day));
    assert!(kept.iter().any(|n| n.contains(&format!("{}_120000", last.format("%Y%m%d")))));
    // an old month (about 10 months back) still has its newest backup
    let old = last - chrono::Duration::days(300);
    let month_prefix = format!("trezqora_{}", old.format("%Y%m"));
    assert!(
        kept.iter().any(|n| n.starts_with(&month_prefix)),
        "monthly snapshot missing for {month_prefix}"
    );
    // something very old is gone, and foreign files are never touched
    assert!(doomed.iter().any(|n| n.contains("20250102")));
    assert!(backup::plan_retention(&["notes.txt".to_string()], 30, 12).is_empty());
    assert!(backup::parse_backup_name("trezqora_20261207_100000_ab12.trezbackup").is_some());
}

// -------------------------------------------------------------------- misc

#[test]
fn medicine_index_lookup() {
    let mut c = db::open_in_memory(&[4u8; 32]).unwrap();
    migrations::run(&mut c, &|| Ok(())).unwrap();
    c.execute("INSERT INTO medicines(id, product_code, brand_name, generic_formula, dedup_signature) VALUES (1,'MED-0001','Panadol','paracetamol','s1')", []).unwrap();
    c.execute(
        "INSERT INTO medicine_barcodes(id, medicine_id, barcode, pack_multiplier_ea, label) VALUES (1,1,'8961234567890',10,'STRIP')",
        [],
    )
    .unwrap();
    let idx = crate::index::MedicineIndex::load(&c).unwrap();
    assert_eq!(idx.len(), 1);
    assert_eq!(idx.lookup_barcode("8961234567890"), Some((1, 10)));
    assert_eq!(idx.lookup_barcode("nope"), None);
    assert_eq!(idx.get(1).unwrap().brand_name, "Panadol");
    idx.remove_medicine(1);
    assert!(idx.lookup_barcode("8961234567890").is_none());
}

/// Performance target (Blueprint 0): in-memory index lookup < 0.5 ms. Run with `cargo test -- --ignored perf_`.
#[test]
#[ignore = "performance: run on a reference machine, not on shared CI"]
fn perf_index_lookup_under_half_millisecond() {
    let idx = crate::index::MedicineIndex::new();
    for i in 0..50_000i64 {
        idx.upsert_barcode(&format!("89600{i:08}"), i, 1);
    }
    let start = std::time::Instant::now();
    let mut hits = 0;
    for i in (0..50_000i64).step_by(7) {
        if idx.lookup_barcode(&format!("89600{i:08}")).is_some() {
            hits += 1;
        }
    }
    let per = start.elapsed().as_secs_f64() * 1000.0 / hits as f64;
    assert!(per < 0.5, "lookup took {per} ms");
}

#[test]
fn hex_and_blob_helpers() {
    assert_eq!(crate::util::hex_encode(&[0, 15, 255]), "000fff");
    assert_eq!(crate::util::hex_decode("000FFF").unwrap(), vec![0, 15, 255]);
    assert!(crate::util::hex_decode("abc").is_err());
    assert!(crate::util::hex_decode("zz").is_err());
    let sealed = crate::crypto::seal(&[1u8; 32], b"aad", b"hello").unwrap();
    assert_eq!(crate::crypto::open(&[1u8; 32], b"aad", &sealed).unwrap(), b"hello");
    assert!(crate::crypto::open(&[1u8; 32], b"other", &sealed).is_err());
    assert!(crate::crypto::open(&[2u8; 32], b"aad", &sealed).is_err());
    let _ = Env {
        chain_key: ChainKey::derive(&[0u8; 32]),
        counter_id: 1,
        counter_code: "C1".into(),
    };
}
