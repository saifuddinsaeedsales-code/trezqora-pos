//! Stage 6 mandatory tests (Blueprint section 6): permission enforcement, unauthenticated LAN rejection, replay
//! rejection, two-counter sync convergence with no chain forks, SPAKE2 pairing (wrong code x5 invalidates it),
//! discrepancy detection, restore integrity. Plus: sync migration on a fresh and an upgraded database (backup +
//! rollback), FBR switch + offline queue (never sends), compliance reports. All data is synthetic.
use crate::app::{self, AppPaths, JoinInput, SetupInput, SetupResult};
use crate::auth::{self, AuthUser, Permissions, Role};
use crate::chain;
use crate::customers::{self, CustomerInput};
use crate::db;
use crate::index::MedicineIndex;
use crate::lan::{self, LanKeys, PairClient, ReplayGuard};
use crate::license::LicensePayload;
use crate::machine::{FixedProbe, HardwareProbe, MachineId, MachineParts};
use crate::migrations;
use crate::pos::PatientInput;
use crate::restore;
use crate::session::Session;
use crate::shift::{self, CloseInput};
use crate::sync::{self, LanTransport};
use crate::tests_stage2::{Fx, OWNER_PIN};
use crate::tests_stage4::{line, medicine, open, q, sale, sell, stock};
use crate::tv::{self, Compliance, NewCashier, NotConfigured};
use crate::util::{add_secs, Clock, FixedClock};
use crate::verifier;
use crate::{vendor, CoreError, Result};
use ed25519_dalek::{SigningKey, VerifyingKey};
use rusqlite::params;

const T0: &str = "2026-12-07 10:00:00";

pub(crate) struct Shop {
    pub(crate) f: Fx,
    pub(crate) paths: AppPaths,
    pub(crate) sk: SigningKey,
    pub(crate) pk: VerifyingKey,
    pub(crate) probe: FixedProbe,
    pub(crate) recovery_code: String,
}

fn probe(tag: &str) -> FixedProbe {
    FixedProbe(MachineParts {
        board: Some(format!("BOARD-{tag}-0001")),
        cpu: Some(format!("CPU-{tag}-0002")),
        disk: Some(format!("DISK-{tag}-0003")),
    })
}

fn machine_of(p: &FixedProbe) -> MachineId {
    MachineId::from_parts(&p.probe())
}

fn lic(sk: &SigningKey, p: &FixedProbe, plan: &str, max: i64) -> String {
    vendor::issue_license(
        sk,
        &LicensePayload {
            v: 1,
            license_id: format!("LIC-DEMO-{plan}"),
            customer: "Demo Pharmacy (test)".into(),
            machine_id: machine_of(p).to_string(),
            plan: plan.into(),
            max_counters: max,
            issued_at: "2026-12-01".into(),
            expiry_date: "2027-12-07".into(),
        },
    )
    .unwrap()
}

fn paths_in(root: &std::path::Path, name: &str) -> AppPaths {
    AppPaths {
        data_dir: root.join(name).join("data"),
        anchor_dir: root.join(name).join("anchor"),
        fallback_backup_dir: root.join(name).join("backups"),
    }
}

/// Primary shop on a PRO license allowing `max` counters, with a cashier `cash` (PIN 4321, POS only).
pub(crate) fn shop(max: i64) -> Shop {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_in(dir.path(), "primary");
    let sk = vendor::new_signing_key();
    let pk = sk.verifying_key();
    let pr = probe("PRIM");
    let clock = FixedClock::new(T0);
    let input = SetupInput {
        license_key: lic(&sk, &pr, "PRO", max),
        pharmacy_name: "Demo Pharmacy (test)".into(),
        pharmacy_address: String::new(),
        pharmacy_phone: String::new(),
        owner_username: "owner".into(),
        owner_full_name: "Demo Owner".into(),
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
    };
    let (ctx, SetupResult { recovery_code, .. }) = app::first_time_setup(&paths, &input, &pr, &pk, &clock).unwrap();
    auth::create_user(&ctx.conn, 1, "cash", "Demo Cashier", Role::Cashier, "4321", T0).unwrap();
    let owner = auth::login(&ctx.conn, &ctx.env, "owner", OWNER_PIN, T0).unwrap();
    let cashier = auth::login(&ctx.conn, &ctx.env, "cash", "4321", T0).unwrap();
    Shop {
        f: Fx {
            _dir: dir,
            ctx,
            clock,
            owner,
            cashier,
        },
        paths,
        sk,
        pk,
        probe: pr,
        recovery_code,
    }
}

/// In-memory transport: the secondary's request goes straight into the primary's handler (header-first
/// authentication against the key cache, then the DB re-check under the "lock").
pub(crate) struct Direct<'a> {
    primary: &'a Fx,
    guard: std::sync::Mutex<ReplayGuard>,
}

impl LanTransport for Direct<'_> {
    fn post(&self, path: &str, req: &lan::WireRequest) -> Result<Vec<u8>> {
        let cache = lan::KeyCache::new();
        cache.refresh(&self.primary.ctx.conn, &self.primary.ctx.db_key)?;
        sync::serve_wire(&self.primary.ctx, &cache, &self.guard, path, req, &self.primary.now())
    }
}

pub(crate) fn direct(p: &Fx) -> Direct<'_> {
    Direct {
        primary: p,
        guard: std::sync::Mutex::new(ReplayGuard::new()),
    }
}

/// Test helper: an old-style envelope JSON sent as a header-authenticated request.
fn serve(ctx: &app::CoreContext, guard: &std::sync::Mutex<ReplayGuard>, path: &str, raw: &[u8], now: &str) -> Result<Vec<u8>> {
    let cache = lan::KeyCache::new();
    cache.refresh(&ctx.conn, &ctx.db_key)?;
    let e: lan::Envelope = serde_json::from_slice(raw).map_err(|_| lan::unauthenticated())?;
    sync::serve_wire(ctx, &cache, guard, path, &lan::WireRequest::from_envelope(&e), now)
}

/// Full SPAKE2 pairing with the right code. Returns the grant for the new counter.
fn pair(s: &Shop, p: &FixedProbe) -> lan::JoinGrant {
    let now = s.f.now();
    let (mut session, code) = lan::start_pairing(&s.f.ctx, &s.f.owner, OWNER_PIN, &now).unwrap();
    let (mut client, hello) = PairClient::hello(&code.code, &machine_of(p).to_string(), "Counter Two").unwrap();
    let reply = lan::pair_hello(&s.f.ctx, &mut session, &hello, &now).unwrap();
    let confirm = client.confirm(&reply).unwrap();
    let done = lan::pair_confirm(&s.f.ctx, &mut session, &confirm, &now).unwrap();
    client.open_grant(&done).unwrap()
}

/// Pairs and sets up a secondary counter (its own SINGLE license), then runs the first sync.
pub(crate) fn secondary(s: &Shop, tag: &str) -> Fx {
    let p2 = probe(tag);
    let grant = pair(s, &p2);
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_in(dir.path(), tag);
    let clock = FixedClock::new(&s.f.now());
    let (mut ctx, _) = app::join_setup(
        &paths,
        &JoinInput {
            license_key: lic(&s.sk, &p2, "SINGLE", 1),
            counter_name: "Counter Two".into(),
        },
        &grant,
        &p2,
        &s.pk,
        &clock,
    )
    .unwrap();
    sync::sync_round(&ctx, &direct(&s.f), &s.f.now()).unwrap();
    ctx.index = MedicineIndex::load(&ctx.conn).unwrap();
    let owner = auth::login(&ctx.conn, &ctx.env, "owner", OWNER_PIN, &s.f.now()).unwrap();
    let cashier = auth::login(&ctx.conn, &ctx.env, "cash", "4321", &s.f.now()).unwrap();
    Fx {
        _dir: dir,
        ctx,
        clock,
        owner,
        cashier,
    }
}

pub(crate) fn round(s: &Shop, c: &mut Fx) -> sync::SyncReport {
    let r = sync::sync_round(&c.ctx, &direct(&s.f), &s.f.now()).unwrap();
    if r.applied.master_changed {
        c.ctx.index = MedicineIndex::load(&c.ctx.conn).unwrap();
    }
    r
}

fn chained_rows(f: &Fx) -> Vec<(String, i64, i64, i64, String)> {
    let mut out = Vec::new();
    for s in chain::specs() {
        let mut st = f
            .ctx
            .conn
            .prepare(&format!(
                "SELECT id, counter_id, chain_seq, row_hash FROM {} WHERE chain_seq IS NOT NULL ORDER BY id",
                s.table
            ))
            .unwrap();
        let rows = st
            .query_map([], |r| Ok((s.table.to_string(), r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap();
        out.extend(rows.map(|r| r.unwrap()));
    }
    out
}

fn forbidden<T: std::fmt::Debug>(r: Result<T>) -> String {
    match r {
        Err(CoreError::Forbidden(m)) => m,
        other => panic!("expected Forbidden, got {other:?}"),
    }
}

fn controlled_patient() -> PatientInput {
    PatientInput {
        name: "Test Patient A".into(),
        id_phone: "00000-0000000-0".into(),
        doctor: "Dr Test".into(),
        prescription_ref: "RX-TEST-1".into(),
    }
}

// ------------------------------------------------------------------ permission enforcement

#[test]
fn permission_enforcement() {
    let s = shop(1);
    let f = &s.f;
    let c = f.cashier.clone();
    let now = f.now();
    // Every TV01 action is refused to a cashier, in Rust.
    forbidden(tv::list_users(&f.ctx, &c));
    forbidden(tv::set_permissions(&f.ctx, &c, "4321", c.id, &Permissions::all(), &now));
    forbidden(tv::get_compliance(&f.ctx, &c));
    forbidden(tv::set_compliance(
        &f.ctx,
        &c,
        "4321",
        &Compliance {
            drap_2d_enabled: true,
            fbr_pos_enabled: true,
            srb_tax_enabled: true,
        },
        &now,
    ));
    forbidden(tv::narcotics_report(&f.ctx, &c, "2026-12-01", "2026-12-31", false));
    forbidden(tv::recall_report(&f.ctx, &c, false));
    forbidden(tv::fbr_queue(&f.ctx, &c));
    forbidden(verifier::run(&f.ctx, &c, &now));
    forbidden(lan::start_pairing(&f.ctx, &c, "4321", &now).map(|_| ()));
    forbidden(sync::set_listen_lan(&f.ctx, &c, "4321", true, 47815, &now));

    // A cashier without ti_view_stock cannot see stock.
    let mut session = Session::new();
    session.login(c.clone());
    forbidden(crate::inventory::stock_radar(
        &f.ctx,
        session.require_user().unwrap(),
        &Default::default(),
        &now,
    ));

    // Wrong Owner PIN: refused, nothing changed, the failed attempt is kept.
    let grant = Permissions {
        pos_sale: true,
        ti_view_stock: true,
        ..Permissions::default()
    };
    assert!(matches!(
        tv::set_permissions(&f.ctx, &f.owner, "999999", c.id, &grant, &now),
        Err(CoreError::Auth(_))
    ));
    assert_eq!(q(f, &format!("SELECT failed_attempts FROM users WHERE id = {}", f.owner.id)), 1);
    assert_eq!(q(f, &format!("SELECT entity_version FROM users WHERE id = {}", c.id)), 1);

    let row = tv::set_permissions(&f.ctx, &f.owner, OWNER_PIN, c.id, &grant, &now).unwrap();
    assert_eq!(row.permissions, grant);
    assert_eq!(row.entity_version, 2);
    assert_eq!(q(f, "SELECT count(*) FROM audit_log WHERE event_type = 'PERMISSIONS_SET'"), 1);
    assert!(q(f, "SELECT count(*) FROM audit_log WHERE event_type = 'OWNER_APPROVAL'") >= 1);
    // The open session picks the change up without a new login.
    session.reload(&f.ctx.conn).unwrap();
    assert!(crate::inventory::stock_radar(&f.ctx, session.require_user().unwrap(), &Default::default(), &now).is_ok());

    // The Owner account cannot be edited as a cashier.
    assert!(matches!(
        tv::set_permissions(&f.ctx, &f.owner, OWNER_PIN, f.owner.id, &grant, &now),
        Err(CoreError::Invalid(_))
    ));

    // New cashier + deactivation signs the open session out and blocks login.
    let nc = tv::create_cashier(
        &f.ctx,
        &f.owner,
        OWNER_PIN,
        &NewCashier {
            username: "demo.cashier2".into(),
            full_name: "Demo Cashier Two".into(),
            pin: "2468".into(),
            permissions: Permissions {
                pos_sale: true,
                ..Permissions::default()
            },
        },
        &now,
    )
    .unwrap();
    assert_eq!(nc.role, "CASHIER");
    tv::set_user_active(&f.ctx, &f.owner, OWNER_PIN, c.id, false, &now).unwrap();
    session.reload(&f.ctx.conn).unwrap();
    assert!(session.require_user().is_err());
    assert!(auth::login(&f.ctx.conn, &f.ctx.env, "cash", "4321", &now).is_err());
    let users = tv::list_users(&f.ctx, &f.owner).unwrap();
    assert_eq!(users.len(), 3);
    healthy_verifier(f);
}

fn healthy_verifier(f: &Fx) {
    let r = verifier::verify(&f.ctx.conn, &f.ctx.env.chain_key).unwrap();
    assert!(r.ok, "{:?}", r.issues);
}

// ------------------------------------------------------------------ FBR switch + queue, reports

#[test]
fn fbr_switch_queue_never_sends_and_receipt_shows_pending_only() {
    let s = shop(1);
    let f = &s.f;
    let m = medicine(f, "Demotab", "TABLET", 0, false);
    stock(f, m, &[("DB-1", "12/28", 100, 0, 1_000, 2_000)]);
    open(f, &f.owner);
    let off = sell(f, &f.owner, sale(vec![line(m, 1)])).unwrap();
    assert_eq!(
        q(
            f,
            &format!(
                "SELECT count(*) FROM sales_invoices WHERE id = {} AND fbr_status = 'NOT_REQUIRED'",
                off.invoice_id
            )
        ),
        1
    );
    assert_eq!(
        q(f, "SELECT count(*) FROM offline_job_queue WHERE job_type = 'FBR_INVOICE_SUBMIT'"),
        0
    );

    let now = f.now();
    // Setup only (11 Dec 2026 FBR gate): turning FBR on needs a connector; inject one for this test thread.
    crate::test_seams::set_fbr_connector_for_test(true);
    let v = tv::set_compliance(
        &f.ctx,
        &f.owner,
        OWNER_PIN,
        &Compliance {
            drap_2d_enabled: false,
            fbr_pos_enabled: true,
            srb_tax_enabled: true,
        },
        &now,
    );
    crate::test_seams::set_fbr_connector_for_test(false);
    let v = v.unwrap();
    assert!(v.switches.fbr_pos_enabled && !v.fbr_transport_configured);
    assert_eq!(q(f, "SELECT count(*) FROM audit_log WHERE event_type = 'COMPLIANCE_SET'"), 1);

    let on = sell(f, &f.owner, sale(vec![line(m, 2)])).unwrap();
    assert_eq!(
        q(
            f,
            &format!(
                "SELECT count(*) FROM sales_invoices WHERE id = {} AND fbr_status = 'PENDING'",
                on.invoice_id
            )
        ),
        1
    );
    assert_eq!(
        q(
            f,
            "SELECT count(*) FROM offline_job_queue WHERE job_type = 'FBR_INVOICE_SUBMIT' AND status = 'PENDING'"
        ),
        1
    );
    // Idempotent: enqueueing the same invoice again adds nothing.
    tv::fbr_on_sale(&f.ctx.conn, on.invoice_id, &on.invoice_number, &now).unwrap();
    assert_eq!(
        q(f, "SELECT count(*) FROM offline_job_queue WHERE job_type = 'FBR_INVOICE_SUBMIT'"),
        1
    );

    // The only transport refuses; the job stays PENDING and is rescheduled, never lost.
    let r = tv::fbr_process_due(&f.ctx.conn, &NotConfigured, &now).unwrap();
    assert_eq!((r.attempted, r.submitted, r.still_pending), (1, 0, 1));
    let r2 = tv::fbr_process_due(&f.ctx.conn, &NotConfigured, &now).unwrap();
    assert_eq!(r2.attempted, 0, "not due again before the backoff");
    let later = add_secs(&now, 3_600).unwrap();
    assert_eq!(tv::fbr_process_due(&f.ctx.conn, &NotConfigured, &later).unwrap().attempted, 1);
    assert_eq!(
        q(f, "SELECT attempts FROM offline_job_queue WHERE job_type = 'FBR_INVOICE_SUBMIT'"),
        2
    );
    assert_eq!(
        q(f, "SELECT count(*) FROM offline_job_queue WHERE job_type = 'FBR_INVOICE_SUBMIT' AND status = 'PENDING' AND last_error LIKE '%not configured%'"),
        1
    );
    assert_eq!(
        q(
            f,
            "SELECT count(*) FROM sales_invoices WHERE fbr_status = 'SUBMITTED' OR fbr_invoice_no <> ''"
        ),
        0
    );
    let receipt = crate::pos::receipt_for(&f.ctx, &f.owner, &on.invoice_number, false, &now).unwrap();
    let text = receipt.lines.iter().map(|l| l.text.clone()).collect::<Vec<_>>().join("\n");
    assert!(text.contains("FBR PENDING"));
    assert!(!text.contains("FBR #") && !text.to_ascii_lowercase().contains("verified"));
    assert_eq!(tv::fbr_queue(&f.ctx, &f.owner).unwrap().len(), 1);
    healthy_verifier(f);
}

#[test]
fn narcotics_and_recall_reports() {
    let s = shop(1);
    let f = &s.f;
    let m = medicine(f, "Democodone", "TABLET", 0, true);
    stock(f, m, &[("NB-1", "12/28", 50, 0, 1_000, 2_000)]);
    open(f, &f.owner);
    let mut input = sale(vec![line(m, 3)]);
    input.patient = controlled_patient();
    sell(f, &f.owner, input).unwrap();
    let rep = tv::narcotics_report(&f.ctx, &f.owner, "2026-12-07", "2026-12-07", true).unwrap();
    assert_eq!(rep.rows.len(), 2);
    assert_eq!(rep.rows[0].entry_type, "RECEIPT");
    assert_eq!(rep.rows[1].entry_type, "SALE");
    assert_eq!(rep.rows[1].running_balance_ea, 47);
    assert_eq!(rep.rows[1].patient_name, "Test Patient A");
    assert!(std::fs::read(&rep.pdf_path).unwrap().starts_with(b"%PDF"));
    assert!(tv::narcotics_report(&f.ctx, &f.owner, "2026-12-08", "2026-12-31", false)
        .unwrap()
        .rows
        .is_empty());
    assert!(tv::narcotics_report(&f.ctx, &f.owner, "2026-12-31", "2026-12-01", false).is_err());

    crate::returns::record_recall(
        &f.ctx,
        &f.owner,
        &crate::returns::RecallInput {
            recall_ref: "DEMO-RCL-1".into(),
            medicine_id: m,
            batch_number: "NB-1".into(),
            reason: "Synthetic recall for test".into(),
        },
        &f.now(),
    )
    .unwrap();
    let r = tv::recall_report(&f.ctx, &f.owner, true).unwrap();
    assert_eq!(r.rows.len(), 1);
    assert_eq!((r.rows[0].stock_left_ea, r.rows[0].sold_ea, r.rows[0].invoices), (47, 3, 1));
    assert!(std::fs::read(&r.pdf_path).unwrap().starts_with(b"%PDF"));
}

// ------------------------------------------------------------------ SPAKE2 pairing

#[test]
fn spake2_pairing_wrong_code_five_times_invalidates() {
    let s = shop(2);
    let f = &s.f;
    let now = f.now();
    let (mut session, code) = lan::start_pairing(&f.ctx, &f.owner, OWNER_PIN, &now).unwrap();
    assert_eq!(code.code.len(), 6);
    let wrong = if code.code == "000000" { "111111" } else { "000000" };
    for i in 1..=5 {
        let (mut client, hello) = PairClient::hello(wrong, "MACHINE-DEMO-X", "Counter X").unwrap();
        let reply = lan::pair_hello(&f.ctx, &mut session, &hello, &now).unwrap();
        let confirm = client.confirm(&reply).unwrap();
        let e = lan::pair_confirm(&f.ctx, &mut session, &confirm, &now).unwrap_err();
        assert!(e.to_string().contains("wrong pairing code"), "{e}");
        assert_eq!(session.wrong_attempts(), i);
    }
    assert!(!session.is_open(&now));
    // Even the right code is refused now.
    let (_c, hello) = PairClient::hello(&code.code, "MACHINE-DEMO-X", "Counter X").unwrap();
    forbidden(lan::pair_hello(&f.ctx, &mut session, &hello, &now));
    assert_eq!(q(f, "SELECT count(*) FROM counters"), 1);
    assert_eq!(q(f, "SELECT count(*) FROM audit_log WHERE event_type = 'PAIRING_WRONG_CODE'"), 5);
    assert_eq!(q(f, "SELECT count(*) FROM audit_log WHERE event_type = 'PAIRING_INVALIDATED'"), 1);

    // A fresh window expires after 5 minutes.
    let (mut s2, code2) = lan::start_pairing(&f.ctx, &f.owner, OWNER_PIN, &now).unwrap();
    let late = add_secs(&now, 301).unwrap();
    let (_c, hello) = PairClient::hello(&code2.code, "MACHINE-DEMO-X", "Counter X").unwrap();
    forbidden(lan::pair_hello(&f.ctx, &mut s2, &hello, &late));

    // The right code pairs, both sides prove the key, and the grant carries the secrets.
    let p2 = probe("SEC2");
    let grant = pair(&s, &p2);
    assert_eq!((grant.counter_id, grant.counter_code.as_str()), (2, "C2"));
    assert_eq!(
        grant.chain_master_secret().unwrap().as_slice(),
        f.ctx.chain_master_secret().unwrap().as_slice()
    );
    assert_eq!(
        q(
            f,
            "SELECT count(*) FROM counters WHERE id = 2 AND is_primary = 0 AND shared_secret_enc IS NOT NULL"
        ),
        1
    );
    // The license allows 2 counters: a third is refused.
    assert!(lan::start_pairing(&f.ctx, &f.owner, OWNER_PIN, &now).is_err());

    // A client that typed the wrong code also rejects the primary (mutual key confirmation).
    let s3 = shop(3);
    let (mut sess, code3) = lan::start_pairing(&s3.f.ctx, &s3.f.owner, OWNER_PIN, &now).unwrap();
    let other = if code3.code == "222222" { "333333" } else { "222222" };
    let (mut cl, hello) = PairClient::hello(other, "MACHINE-DEMO-Y", "Y").unwrap();
    let reply = lan::pair_hello(&s3.f.ctx, &mut sess, &hello, &now).unwrap();
    let confirm = cl.confirm(&reply).unwrap();
    assert!(lan::pair_confirm(&s3.f.ctx, &mut sess, &confirm, &now).is_err());
}

// ------------------------------------------------------------------ LAN authentication and replay

fn sec_keys(c: &Fx) -> LanKeys {
    LanKeys::derive(&app::load_secret(&c.ctx.conn, &c.ctx.db_key, "lan_shared_secret").unwrap())
}

fn pull_body() -> Vec<u8> {
    serde_json::to_vec(&sync::PullRequest { after_id: 0 }).unwrap()
}

#[test]
fn unauthenticated_lan_requests_are_rejected() {
    let s = shop(2);
    // Before any pairing the server answers nobody.
    let bogus = LanKeys::derive(&[7u8; 32]);
    let env = lan::seal_envelope(&bogus, "POST", sync::PATH_PULL, 2, &s.f.now(), "", &pull_body()).unwrap();
    let g = std::sync::Mutex::new(ReplayGuard::new());
    forbidden(serve(&s.f.ctx, &g, sync::PATH_PULL, &serde_json::to_vec(&env).unwrap(), &s.f.now()));

    let c = secondary(&s, "SEC2");
    let now = s.f.now();
    let keys = sec_keys(&c);
    let send = |raw: Vec<u8>, path: &str, at: &str| serve(&s.f.ctx, &std::sync::Mutex::new(ReplayGuard::new()), path, &raw, at);
    let seal = |k: &LanKeys, cid: i64, at: &str| {
        serde_json::to_vec(&lan::seal_envelope(k, "POST", sync::PATH_PULL, cid, at, "", &pull_body()).unwrap()).unwrap()
    };

    // Sanity: the genuine request works.
    assert!(send(seal(&keys, 2, &now), sync::PATH_PULL, &now).is_ok());
    let cases: Vec<(&str, Vec<u8>, &str)> = vec![
        ("garbage", b"not json".to_vec(), sync::PATH_PULL),
        ("unknown counter", seal(&keys, 9, &now), sync::PATH_PULL),
        ("primary id", seal(&keys, 1, &now), sync::PATH_PULL),
        ("wrong key", seal(&bogus, 2, &now), sync::PATH_PULL),
        ("other path than signed", seal(&keys, 2, &now), sync::PATH_PUSH),
        ("stale", seal(&keys, 2, &add_secs(&now, -61).unwrap()), sync::PATH_PULL),
        ("future", seal(&keys, 2, &add_secs(&now, 61).unwrap()), sync::PATH_PULL),
        ("unknown path", seal(&keys, 2, &now), "/lan/other"),
    ];
    for (name, raw, path) in cases {
        let m = forbidden(send(raw, path, &now));
        assert_eq!(m, "unauthenticated LAN request", "{name}");
    }
    // Tampered ciphertext and tampered signature.
    let mut e = lan::seal_envelope(&keys, "POST", sync::PATH_PULL, 2, &now, "", &pull_body()).unwrap();
    let mut ct = e.ct.into_bytes();
    ct[20] = if ct[20] == b'A' { b'B' } else { b'A' };
    e.ct = String::from_utf8(ct).unwrap();
    forbidden(send(serde_json::to_vec(&e).unwrap(), sync::PATH_PULL, &now));
    let mut e = lan::seal_envelope(&keys, "POST", sync::PATH_PULL, 2, &now, "", &pull_body()).unwrap();
    e.sig = "00".repeat(32);
    forbidden(send(serde_json::to_vec(&e).unwrap(), sync::PATH_PULL, &now));

    // A retired counter is locked out at once.
    lan::deactivate_counter(&s.f.ctx, &s.f.owner, OWNER_PIN, 2, &now).unwrap();
    forbidden(send(seal(&keys, 2, &now), sync::PATH_PULL, &now));
    assert!(sync::sync_round(&c.ctx, &direct(&s.f), &now).is_err());
}

#[test]
fn replayed_lan_requests_are_rejected() {
    let s = shop(2);
    let c = secondary(&s, "SEC2");
    let now = s.f.now();
    let keys = sec_keys(&c);
    let env = lan::seal_envelope(&keys, "POST", sync::PATH_PULL, 2, &now, "", &pull_body()).unwrap();
    let raw = serde_json::to_vec(&env).unwrap();
    let guard = std::sync::Mutex::new(ReplayGuard::new());
    let resp = serve(&s.f.ctx, &guard, sync::PATH_PULL, &raw, &now).unwrap();
    let m = forbidden(serve(&s.f.ctx, &guard, sync::PATH_PULL, &raw, &add_secs(&now, 5).unwrap()));
    assert_eq!(m, "replayed LAN request");
    // A push replay is refused the same way (no double apply).
    let push = lan::seal_envelope(
        &keys,
        "POST",
        sync::PATH_PUSH,
        2,
        &now,
        "",
        &serde_json::to_vec(&sync::PushRequest { rows: vec![] }).unwrap(),
    )
    .unwrap();
    let raw_push = serde_json::to_vec(&push).unwrap();
    serve(&s.f.ctx, &guard, sync::PATH_PUSH, &raw_push, &now).unwrap();
    forbidden(serve(&s.f.ctx, &guard, sync::PATH_PUSH, &raw_push, &now));
    // The response is bound to the request nonce and fresh.
    assert!(lan::open_response(&keys, "POST", sync::PATH_PULL, 2, &env.nonce, &resp, &now).is_ok());
    assert!(lan::open_response(&keys, "POST", sync::PATH_PULL, 2, "00ff", &resp, &now).is_err());
    assert!(lan::open_response(&keys, "POST", sync::PATH_PULL, 2, &env.nonce, &resp, &add_secs(&now, 120).unwrap()).is_err());
    // The guard forgets nonces only after the skew window, when the timestamp check already refuses them.
    let mut g = ReplayGuard::new();
    assert!(g.check_and_record(2, "aa", &now));
    assert!(!g.check_and_record(2, "aa", &add_secs(&now, 100).unwrap()));
    assert!(g.check_and_record(3, "aa", &now));
}

// ------------------------------------------------------------------ two-counter sync

#[test]
fn two_counter_sync_converges_with_no_chain_forks() {
    let s = shop(2);
    let f = &s.f;
    let m = medicine(f, "Demofen", "TABLET", 0, false);
    let batches = stock(f, m, &[("SY-1", "12/28", 100, 0, 1_000, 2_000)]);
    let mut c = secondary(&s, "SEC2");
    assert_eq!(c.ctx.env.counter_id, 2);
    assert_eq!(app::self_counter(&c.ctx.conn).unwrap(), (2, "C2".to_string()));
    // First sync brought users, the medicine, the stock and the settings.
    assert_eq!(q(&c, "SELECT count(*) FROM users"), 2);
    assert_eq!(
        q(&c, &format!("SELECT remaining_ea FROM stock_batches WHERE id = {}", batches[0])),
        100
    );
    assert_eq!(
        c.ctx
            .conn
            .query_row("SELECT pharmacy_name FROM app_settings WHERE id = 1", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "Demo Pharmacy (test)"
    );
    // Master data stays primary-only on the secondary.
    assert!(tv::set_permissions(&c.ctx, &c.owner, OWNER_PIN, c.cashier.id, &Permissions::all(), &c.now()).is_err());

    // Both counters sell at the same time; the secondary also adds a Customer Credit customer.
    open(&c, &c.cashier);
    let s2 = sell(&c, &c.cashier, sale(vec![line(m, 10)])).unwrap();
    assert!(s2.invoice_number.contains("C2"), "{}", s2.invoice_number);
    let cust = customers::create(
        &c.ctx,
        &c.cashier,
        &CustomerInput {
            name: "Demo Customer".into(),
            phone: "03000000001".into(),
            cnic: String::new(),
            credit_limit_paisa: 0,
        },
        &c.now(),
    )
    .unwrap();
    open(f, &f.owner);
    sell(f, &f.owner, sale(vec![line(m, 5)])).unwrap();

    let r = round(&s, &mut c);
    assert!(r.pushed > 0 && r.pulled > 0);
    // Close the secondary shift; it syncs too.
    shift::close(&c.ctx, &c.cashier, &CloseInput::default(), &c.now()).unwrap();
    round(&s, &mut c);
    let again = round(&s, &mut c);
    assert_eq!((again.pushed, again.pulled), (0, 0), "nothing left to move");

    // Converged: same stock, same customer, same closed shift, identical chains.
    for x in [f, &c] {
        assert_eq!(
            q(x, &format!("SELECT remaining_ea FROM stock_batches WHERE id = {}", batches[0])),
            85
        );
        assert_eq!(q(x, &format!("SELECT count(*) FROM customers WHERE id = {}", cust.id)), 1);
        assert_eq!(
            q(x, "SELECT count(*) FROM shifts WHERE counter_id = 2 AND status = 'CLOSED_LOCKED'"),
            1
        );
        assert_eq!(q(x, "SELECT count(*) FROM sales_invoices"), 2);
        healthy_verifier(x);
    }
    assert_eq!(chained_rows(f), chained_rows(&c));
    // No forks: one row per (counter, table, seq) and every chain verifies on both machines.
    for x in [f, &c] {
        for t in chain::specs() {
            let dup = q(
                x,
                &format!("SELECT count(*) FROM (SELECT counter_id, chain_seq FROM {} WHERE chain_seq IS NOT NULL GROUP BY 1, 2 HAVING count(*) > 1)", t.table),
            );
            assert_eq!(dup, 0, "{}", t.table);
        }
        assert!(chain::is_healthy(&chain::verify_all(&x.ctx.conn, &x.ctx.env.chain_key).unwrap()));
    }
    assert!(q(f, "SELECT count(*) FROM audit_log WHERE counter_id = 2") > 0);
    assert_eq!(
        q(f, "SELECT count(*) FROM audit_log WHERE counter_id = 2"),
        q(&c, "SELECT count(*) FROM audit_log WHERE counter_id = 2")
    );

    // A permission change on the primary reaches the secondary and its open session.
    let mut session = Session::new();
    session.login(c.cashier.clone());
    tv::set_permissions(
        &f.ctx,
        &f.owner,
        OWNER_PIN,
        f.cashier.id,
        &Permissions {
            pos_sale: true,
            ti_view_stock: true,
            ..Permissions::default()
        },
        &f.now(),
    )
    .unwrap();
    round(&s, &mut c);
    session.reload(&c.ctx.conn).unwrap();
    assert!(session.require_user().unwrap().permissions.ti_view_stock);
    assert_eq!(chained_rows(f), chained_rows(&c));
}

#[test]
fn capture_is_off_until_lan_is_enabled_and_local_columns_never_leave() {
    let s = shop(2);
    let f = &s.f;
    assert_eq!(q(f, "SELECT count(*) FROM lan_sync_outbox"), 0);
    let l = sync::lan_local(&f.ctx.conn).unwrap();
    assert!(!l.lan_enabled && !l.listen_lan && l.is_primary);
    assert_eq!(l.lan_port, 47815);
    medicine(f, "Demolax", "TABLET", 0, false);
    assert_eq!(q(f, "SELECT count(*) FROM lan_sync_outbox"), 0);
    sync::set_listen_lan(&f.ctx, &f.owner, OWNER_PIN, true, 47900, &f.now()).unwrap();
    assert!(sync::lan_local(&f.ctx.conn).unwrap().listen_lan);
    let _c = secondary(&s, "SEC2");
    let users = q(f, "SELECT count(*) FROM lan_sync_outbox WHERE entity_table = 'users'");
    assert!(users >= 2);
    assert_eq!(q(f, "SELECT count(*) FROM lan_sync_outbox WHERE payload_json LIKE '%failed_attempts%' OR payload_json LIKE '%remaining_ea%' OR payload_json LIKE '%current_balance%' OR payload_json LIKE '%fbr_pos_id%' OR payload_json LIKE '%printer%'"), 0);
}

// ------------------------------------------------------------------ discrepancy detection

#[test]
fn verifier_detects_every_discrepancy_kind_and_raises_tamper_alert() {
    let s = shop(1);
    let f = &s.f;
    let plain = medicine(f, "Demozole", "TABLET", 0, false);
    let ctrl = medicine(f, "Demodone", "TABLET", 0, true);
    let b1 = stock(f, plain, &[("DZ-1", "12/28", 50, 0, 1_000, 2_000)]);
    let b2 = stock(f, ctrl, &[("DD-1", "12/28", 20, 0, 1_000, 2_000)]);
    open(f, &f.owner);
    let inv = sell(f, &f.owner, sale(vec![line(plain, 2)])).unwrap();
    let ok = verifier::run(&f.ctx, &f.owner, &f.now()).unwrap();
    assert!(ok.ok && ok.chains_checked > 0 && ok.rows_checked > 0);
    assert_eq!(q(f, "SELECT count(*) FROM audit_log WHERE event_type = 'VERIFIER_OK'"), 1);

    let c = &f.ctx.conn;
    c.execute(
        "UPDATE stock_batches SET remaining_ea = remaining_ea + 5 WHERE id = ?1",
        params![b1[0]],
    )
    .unwrap();
    c.execute(
        "UPDATE stock_batches SET remaining_ea = remaining_ea - 1 WHERE id = ?1",
        params![b2[0]],
    )
    .unwrap();
    c.execute("UPDATE suppliers SET current_balance_paisa = current_balance_paisa + 1", [])
        .unwrap();
    c.execute_batch("DROP TRIGGER imm_pay_upd; DROP TRIGGER imm_audit_upd;").unwrap();
    c.execute(
        "UPDATE invoice_payments SET amount_paisa = amount_paisa - 100 WHERE invoice_id = ?1",
        params![inv.invoice_id],
    )
    .unwrap();
    c.execute(
        "UPDATE audit_log SET details = 'edited' WHERE id = (SELECT MIN(id) FROM audit_log)",
        [],
    )
    .unwrap();

    let r = verifier::run(&f.ctx, &f.owner, &f.now()).unwrap();
    assert!(!r.ok);
    let kinds: std::collections::BTreeSet<&str> = r.issues.iter().map(|i| i.kind.as_str()).collect();
    for k in ["CHAIN", "PAYMENTS", "STOCK", "PARTY_BALANCE", "NARCOTICS"] {
        assert!(kinds.contains(k), "missing {k}: {:?}", r.issues);
    }
    assert_eq!(q(f, "SELECT count(*) FROM audit_log WHERE event_type = 'TAMPER_ALERT'"), 1);
    // Never repaired: the tampered values are still there.
    assert_eq!(q(f, &format!("SELECT remaining_ea FROM stock_batches WHERE id = {}", b1[0])), 53);
}

#[test]
fn lan_merge_overselling_surfaces_as_a_stock_discrepancy() {
    let s = shop(2);
    let f = &s.f;
    let m = medicine(f, "Democin", "TABLET", 0, false);
    let b = stock(f, m, &[("DC-1", "12/28", 10, 0, 1_000, 2_000)]);
    let mut c = secondary(&s, "SEC2");
    open(&c, &c.cashier);
    open(f, &f.owner);
    // Primary down: both sell 8 of the same 10 EA.
    sell(&c, &c.cashier, sale(vec![line(m, 8)])).unwrap();
    sell(f, &f.owner, sale(vec![line(m, 8)])).unwrap();
    round(&s, &mut c);
    for x in [f, &c] {
        assert_eq!(q(x, &format!("SELECT remaining_ea FROM stock_batches WHERE id = {}", b[0])), -6);
        assert_eq!(q(x, "SELECT count(*) FROM v_stock_discrepancies"), 1);
        let r = verifier::verify(&x.ctx.conn, &x.ctx.env.chain_key).unwrap();
        assert!(r.issues.iter().any(|i| i.kind == "STOCK"), "{:?}", r.issues);
        assert!(
            r.issues.iter().all(|i| i.kind == "STOCK"),
            "only the oversell, chains intact: {:?}",
            r.issues
        );
    }
}

// ------------------------------------------------------------------ restore integrity

#[test]
fn restore_verifies_sha_chain_and_code_before_switching() {
    let s = shop(1);
    let m = medicine(&s.f, "Demorest", "TABLET", 0, false);
    stock(&s.f, m, &[("DR-1", "12/28", 40, 0, 1_000, 2_000)]);
    open(&s.f, &s.f.owner);
    sell(&s.f, &s.f.owner, sale(vec![line(m, 4)])).unwrap();
    let outcomes = s.f.ctx.run_backup(&s.f.clock).unwrap();
    let path = std::path::PathBuf::from(&outcomes[0].path);
    let name = path.file_name().unwrap().to_string_lossy().to_string();
    let sha = restore::recorded_sha(&s.f.ctx.conn, &name).unwrap();
    assert!(sha.is_some());

    let good = restore::check_backup(&s.paths, &path, &s.recovery_code, sha.as_deref(), &s.probe).unwrap();
    assert!(good.ok, "{:?}", good.checks);
    for n in ["sha256", "format", "recovery_code", "integrity", "verifier", "anchor"] {
        assert!(good.checks.iter().any(|c| c.name == n && c.ok), "{n}");
    }
    let wrong = restore::check_backup(&s.paths, &path, "AAAA-BBBB-CCCC-DDDD-EEEE-FFFF", sha.as_deref(), &s.probe).unwrap();
    assert!(!wrong.ok);
    // A changed byte fails the recorded SHA-256; without a record the file still fails its own checks.
    let bad = s.paths.data_dir.join("tampered.trezbackup");
    let mut bytes = std::fs::read(&path).unwrap();
    let mid = bytes.len() - 2_000;
    bytes[mid] ^= 0x55;
    std::fs::write(&bad, &bytes).unwrap();
    let r = restore::check_backup(&s.paths, &bad, &s.recovery_code, sha.as_deref(), &s.probe).unwrap();
    assert!(!r.ok && r.checks.iter().any(|c| c.name == "sha256" && !c.ok));
    assert!(!restore::check_backup(&s.paths, &bad, &s.recovery_code, None, &s.probe).unwrap().ok);

    // Live data moves on after the backup.
    sell(&s.f, &s.f.owner, sale(vec![line(m, 1)])).unwrap();
    assert_eq!(q(&s.f, "SELECT count(*) FROM sales_invoices"), 2);
    // A failed restore leaves the live database untouched.
    let Shop {
        f,
        paths,
        pk,
        probe,
        recovery_code,
        ..
    } = s;
    let Fx {
        _dir, ctx, clock, owner, ..
    } = f;
    drop(ctx);
    let failed = restore::restore(&paths, &bad, &recovery_code, sha.as_deref(), &probe, &clock, None).unwrap();
    assert!(!failed.ok && !failed.restored);
    let still = app::open_app(&paths, &probe, &pk, &clock).unwrap();
    assert_eq!(
        still
            .conn
            .query_row("SELECT count(*) FROM sales_invoices", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );
    drop(still);

    // M3: this backup is older than the live data, so a plain restore is refused and nothing is switched.
    let refused = restore::restore(&paths, &path, &recovery_code, sha.as_deref(), &probe, &clock, None).unwrap();
    assert!(!refused.ok && !refused.restored && refused.rollback_needed, "{:?}", refused.checks);
    // Accepted only with the explicit rollback flag and the Owner PIN.
    let approval = restore::RollbackApproval {
        owner_id: owner.id,
        owner_pin: OWNER_PIN,
    };
    let done = restore::restore(&paths, &path, &recovery_code, sha.as_deref(), &probe, &clock, Some(&approval)).unwrap();
    assert!(done.ok && done.restored, "{:?}", done.checks);
    assert!(std::path::Path::new(&done.previous_db).exists());
    let back = app::open_app(&paths, &probe, &pk, &clock).unwrap();
    let n = |sql: &str| back.conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(n("SELECT count(*) FROM sales_invoices"), 1);
    assert_eq!(n("SELECT count(*) FROM audit_log WHERE event_type = 'RESTORE'"), 1);
    assert_eq!(n("SELECT count(*) FROM backup_logs WHERE layer = 'RESTORE'"), 1);
    assert_eq!(n("SELECT count(*) FROM audit_log WHERE event_type = 'RESTORE_ROLLBACK'"), 1);
    let r = verifier::verify(&back.conn, &back.env.chain_key).unwrap();
    assert!(r.ok, "{:?}", r.issues);
    drop(back);
    drop(_dir);
}

#[test]
fn restore_refuses_a_backup_whose_chain_was_tampered() {
    let s = shop(1);
    s.f.ctx
        .conn
        .execute_batch("DROP TRIGGER imm_audit_upd; UPDATE audit_log SET details = 'edited' WHERE id = (SELECT MIN(id) FROM audit_log);")
        .unwrap();
    let outcomes = s.f.ctx.run_backup(&s.f.clock).unwrap();
    let path = std::path::PathBuf::from(&outcomes[0].path);
    let r = restore::check_backup(&s.paths, &path, &s.recovery_code, None, &s.probe).unwrap();
    assert!(!r.ok);
    assert!(
        r.checks.iter().any(|c| c.name == "verifier" && !c.ok && c.detail.contains("CHAIN")),
        "{:?}",
        r.checks
    );
}

// ------------------------------------------------------------------ sync migration

fn key() -> [u8; 32] {
    [9u8; 32]
}

/// A v5.2.1 database (before Stage 6) with one counter and one user.
fn old_db(path: &std::path::Path) -> rusqlite::Connection {
    let conn = db::open(path, &key()).unwrap();
    for m in migrations::all().into_iter().take(2) {
        conn.execute_batch(&m.sql).unwrap();
        conn.execute(
            "INSERT OR IGNORE INTO schema_migrations(version, description) VALUES (?1, ?2)",
            params![m.version, m.description],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO counters(id, counter_code, machine_id, counter_name, is_primary) VALUES (1, 'C1', 'demo-machine', 'Main', 1)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users(id, username, full_name, role, pin_hash) VALUES (1, 'demo.owner', 'Demo Owner', 'OWNER', 'x')",
        [],
    )
    .unwrap();
    conn
}

fn versions(conn: &rusqlite::Connection) -> Vec<String> {
    // Application order (rowid): a text sort would put "5.2.10" before "5.2.2".
    let mut st = conn.prepare("SELECT version FROM schema_migrations ORDER BY rowid").unwrap();
    let r = st.query_map([], |r| r.get(0)).unwrap();
    r.map(|x| x.unwrap()).collect()
}

#[test]
fn sync_migration_on_fresh_and_upgraded_databases_with_backup_and_rollback() {
    // Fresh.
    let mut fresh = db::open_in_memory(&key()).unwrap();
    let applied = migrations::run(&mut fresh, &|| panic!("a fresh database needs no backup")).unwrap();
    assert_eq!(
        applied,
        vec!["5.2.0", "5.2.1", "5.2.2", "5.2.3", "5.2.4", "5.2.5", "5.2.6", "5.2.7", "5.2.8", "5.2.9", "5.2.10"]
    );
    assert_eq!(
        fresh
            .query_row("SELECT lan_enabled + applying + listen_lan FROM lan_local", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );

    // Upgraded: a verified safety copy is taken first, data survives, capture stays off.
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("trezqora.db");
    let mut old = old_db(&p);
    let called = std::cell::Cell::new(false);
    let applied = migrations::run(&mut old, &|| {
        called.set(true);
        app::conn_checkpoint_copy(&p, &key(), T0)
    })
    .unwrap();
    assert!(called.get());
    assert_eq!(
        applied,
        vec!["5.2.2", "5.2.3", "5.2.4", "5.2.5", "5.2.6", "5.2.7", "5.2.8", "5.2.9", "5.2.10"]
    );
    assert_eq!(
        versions(&old),
        vec!["5.2.0", "5.2.1", "5.2.2", "5.2.3", "5.2.4", "5.2.5", "5.2.6", "5.2.7", "5.2.8", "5.2.9", "5.2.10"]
    );
    assert_eq!(
        old.query_row("SELECT username FROM users WHERE id = 1", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "demo.owner"
    );
    old.execute(
        "INSERT INTO users(id, username, full_name, role, pin_hash) VALUES (2, 'demo.cashier', 'Demo Cashier', 'CASHIER', 'x')",
        [],
    )
    .unwrap();
    assert_eq!(
        old.query_row("SELECT count(*) FROM lan_sync_outbox", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    let copy = p.with_extension("premigrate-20261207100000");
    let backup = db::open(&copy, &key()).unwrap();
    assert_eq!(versions(&backup), vec!["5.2.0", "5.2.1"]);
    assert_eq!(
        backup.query_row("SELECT count(*) FROM users", [], |r| r.get::<_, i64>(0)).unwrap(),
        1
    );
    assert!(migrations::run(&mut old, &|| panic!("nothing pending")).unwrap().is_empty());

    // Rollback: a failing migration leaves the old schema exactly as it was.
    let p2 = dir.path().join("broken.db");
    let mut broken = old_db(&p2);
    broken.execute_batch("CREATE TABLE lan_local(x INTEGER);").unwrap();
    assert!(migrations::run(&mut broken, &|| Ok(())).is_err());
    assert_eq!(versions(&broken), vec!["5.2.0", "5.2.1"]);
    assert_eq!(
        broken
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'trigger' AND name LIKE 'lan_%'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    // And a failed safety copy stops the migration before anything changes.
    let p3 = dir.path().join("nobackup.db");
    let mut nb = old_db(&p3);
    assert!(migrations::run(&mut nb, &|| Err(CoreError::Invalid("disk full".into()))).is_err());
    assert_eq!(versions(&nb), vec!["5.2.0", "5.2.1"]);
}

#[test]
fn beacon_mac_only_verifies_for_paired_counters() {
    let secret = [5u8; 32];
    let b = lan::make_beacon(&secret, "C1", 47815, true).unwrap();
    assert!(lan::beacon_is_from_our_shop(&secret, &b));
    assert!(!lan::beacon_is_from_our_shop(&[6u8; 32], &b));
    let mut forged = b.clone();
    forged.port = 1234;
    assert!(!lan::beacon_is_from_our_shop(&secret, &forged));
    let json = serde_json::to_string(&b).unwrap();
    for field in ["counter_code", "port", "pairing_available", "mac"] {
        assert!(json.contains(field));
    }
    assert!(!json.contains("pharmacy") && !json.contains("machine"));
}

#[allow(dead_code)]
fn _uses(_: &dyn Clock, _: &AuthUser) {}
