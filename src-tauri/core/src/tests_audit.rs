//! Audit Fix Round regression tests (audit of 6a6d007). Each test was run on the baseline first and failed there
//! (see MANIFEST.md, finding -> test map). Only baseline-era public APIs and SQL are used where possible, so the
//! same file shows red on the baseline.
use crate::auth::AuthUser;
use crate::customers::{self, CustomerInput};
use crate::custret::{self, CustomerReturnInput, ReturnLine};
use crate::finance::{self, VoucherInput};
use crate::shift::{self, CloseInput};
use crate::tests_stage2::{fx, med, Fx, OWNER_PIN};
use crate::tests_stage4::{line, medicine, open, q, sale, sell, stock};
use crate::util::add_secs;
use crate::{td, CoreError};

fn blocked<T: std::fmt::Debug>(what: &str, r: crate::Result<T>) {
    match r {
        Err(CoreError::PostingBlocked(_)) => {}
        other => panic!("{what}: expected PostingBlocked, got {other:?}"),
    }
}

/// Every row count that a posting could change.
fn footprint(f: &Fx) -> Vec<(String, i64)> {
    let tables: Vec<String> = {
        let mut st = f
            .ctx
            .conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '%fts%' ORDER BY name",
            )
            .unwrap();
        let r = st.query_map([], |r| r.get::<_, String>(0)).unwrap();
        r.map(|x| x.unwrap()).collect()
    };
    tables
        .into_iter()
        .filter(|t| t != "license_state")
        .map(|t| {
            let n = q(f, &format!("SELECT count(*) FROM {t}"));
            (t, n)
        })
        .collect()
}

fn customer(f: &Fx, u: &AuthUser, phone: &str) -> crate::customers::Customer {
    customers::create(
        &f.ctx,
        u,
        &CustomerInput {
            name: "Demo Credit Customer".into(),
            phone: phone.into(),
            cnic: String::new(),
            credit_limit_paisa: 0,
        },
        &f.now(),
    )
    .unwrap()
}

// ------------------------------------------------------------------ B1: licence + clock guard on every posting

#[test]
fn b1_running_app_refuses_postings_after_clock_set_back_over_24h() {
    let f = fx();
    let m = medicine(&f, "Demofen", "TABLET", 0, false);
    stock(&f, m, &[("B1-1", "12/28", 100, 0, 1_000, 2_000)]);
    open(&f, &f.owner);
    // M2: the warning-band sale below must not be dated before the shift opened, so the first bill is 6 h into it.
    f.clock.set(&add_secs(&f.now(), 6 * 3600).unwrap());
    sell(&f, &f.owner, sale(vec![line(m, 1)])).unwrap();
    let before = footprint(&f);
    f.clock.set(&add_secs(&f.now(), -48 * 3600).unwrap());
    blocked("sale", sell(&f, &f.owner, sale(vec![line(m, 1)])));
    assert_eq!(footprint(&f), before, "a refused posting must leave no rows");
    // 10 min .. 24 h behind is the WARNING band: selling continues (Blueprint 1.6).
    f.clock.set(&add_secs(&f.now(), 48 * 3600 - 3 * 3600).unwrap());
    sell(&f, &f.owner, sale(vec![line(m, 1)])).unwrap();
}

#[test]
fn b1_licence_expiry_is_rechecked_while_the_app_runs() {
    let f = fx();
    let m = medicine(&f, "Demofen", "TABLET", 0, false);
    stock(&f, m, &[("B1-2", "12/30", 100, 0, 1_000, 2_000)]);
    open(&f, &f.owner);
    // Fixture licence expires 2027-12-07; 7-day grace ends 2027-12-14.
    f.clock.set("2027-12-14 10:00:00");
    sell(&f, &f.owner, sale(vec![line(m, 1)])).unwrap();
    f.clock.set("2027-12-15 10:00:00");
    let before = footprint(&f);
    blocked("sale after grace", sell(&f, &f.owner, sale(vec![line(m, 1)])));
    assert_eq!(footprint(&f), before);
}

#[test]
fn b1_posting_entry_points_fail_closed_under_a_clock_rollback() {
    let f = fx();
    let m = medicine(&f, "Demofen", "TABLET", 0, false);
    let batches = stock(&f, m, &[("B1-3", "12/28", 100, 0, 1_000, 2_000)]);
    open(&f, &f.owner);
    let cust = customer(&f, &f.owner, "03000000071");
    let inv = sell(&f, &f.owner, sale(vec![line(m, 2)])).unwrap();
    let item: i64 = q(&f, &format!("SELECT id FROM sales_items WHERE invoice_id = {}", inv.invoice_id));
    f.clock.set(&add_secs(&f.now(), -30 * 3600).unwrap());
    let now = f.now();
    let before = footprint(&f);
    blocked("sale", sell(&f, &f.owner, sale(vec![line(m, 1)])));
    blocked(
        "customer return",
        custret::post(
            &f.ctx,
            &f.owner,
            &CustomerReturnInput {
                invoice_ref: inv.invoice_number.clone(),
                lines: vec![ReturnLine {
                    sales_item_id: item,
                    returned_ea: 1,
                }],
                refund_mode: "CASH".into(),
                owner_pin: OWNER_PIN.into(),
            },
            &now,
        ),
    );
    blocked(
        "expense voucher",
        finance::post_voucher(
            &f.ctx,
            &f.owner,
            &VoucherInput {
                kind: "EXPENSE".into(),
                party_id: None,
                expense_category: "Tea".into(),
                payment_channel: "CASH".into(),
                amount_paisa: 100,
                notes: String::new(),
                owner_pin: String::new(),
            },
            &now,
        ),
    );
    blocked(
        "customer receipt (CRV)",
        finance::post_voucher(
            &f.ctx,
            &f.owner,
            &VoucherInput {
                kind: "CRV".into(),
                party_id: Some(cust.id),
                expense_category: String::new(),
                payment_channel: "CASH".into(),
                amount_paisa: 100,
                notes: String::new(),
                owner_pin: String::new(),
            },
            &now,
        ),
    );
    blocked(
        "write-off",
        crate::returns::write_off(
            &f.ctx,
            &f.owner,
            OWNER_PIN,
            &crate::returns::WriteOffInput {
                batch_id: batches[0],
                qty_ea: 1,
                reason: "Damaged".into(),
            },
            &now,
        ),
    );
    blocked(
        "new customer",
        customers::create(
            &f.ctx,
            &f.owner,
            &CustomerInput {
                name: "Demo B".into(),
                phone: "03000000072".into(),
                cnic: String::new(),
                credit_limit_paisa: 0,
            },
            &now,
        ),
    );
    blocked(
        "new medicine",
        td::create(&f.ctx, &f.owner, &med("Demoxil", "Demo Formula", "TABLET"), &[], &now),
    );
    blocked("shift close", shift::close(&f.ctx, &f.owner, &CloseInput::default(), &now));
    assert_eq!(footprint(&f), before, "a refused posting must leave no rows");
}

/// Structural check: every write transaction in the core either goes through `db::posting` (which runs the
/// guard first) or is on this reviewed list of non-posting writers (login/PIN state, recovery flows, sync of
/// other counters' postings, verifier/FBR bookkeeping, F8 and reprint audit rows).
#[test]
fn b1_no_posting_path_bypasses_the_guard() {
    const ALLOWED_ATOMIC: &[(&str, &str)] = &[
        ("auth.rs", "login"),
        ("auth.rs", "verify_user_pin"),
        ("auth.rs", "approve_with_owner_pin"),
        ("db.rs", "posting"),
        ("lan.rs", "record_wrong"),
        ("pos.rs", "log_line_cancel"),
        ("pos.rs", "receipt_for"),
        ("sync.rs", "apply_rows"),
        ("sync.rs", "serve_authed"),
        ("sync.rs", "finish_pull"),
        ("tv.rs", "fbr_process_due"),
        // R0: the write moved out of `run` (same audit-only row, not a posting) into `record`; backup `finish`
        // writes only backup_logs + a chained audit row, never a posting, and must keep working under a clock rollback.
        ("verifier.rs", "record"),
        ("backup.rs", "finish"),
        // F5 (C2): one audit-only row when the stored tax mode disagrees with the licence (at start-up or after a sync
        // round); it refuses pricing, never posts, and must be recorded even under a clock rollback.
        ("app.rs", "check_tax_mode"),
        // EA-33: the Owner marking cashier PIN lockout alerts as seen writes one audit-only row (no posting, no stock or
        // money); it must work even while posting is blocked, so the alert can always be cleared.
        ("auth.rs", "ack_pin_lock_alerts"),
    ];
    const ALLOWED_TX: &[&str] = &["app.rs", "migrations.rs", "restore.rs"];
    // R0 follow-up: financial posting and protected workflows may NEVER be on the allowlist, whatever a future change
    // argues. Exact names, no wildcards. Adding any of these to ALLOWED_ATOMIC makes this test fail.
    const NEVER_ALLOWLISTED: &[(&str, &str)] = &[
        ("pos.rs", "post_sale"),
        ("custret.rs", "post"),
        ("grn.rs", "post"),
        ("grn.rs", "post_urgent"),
        ("returns.rs", "post_supplier_return"),
        ("returns.rs", "write_off"),
        ("returns.rs", "settle_claim"),
        ("finance.rs", "post_voucher"),
        ("shift.rs", "open"),
        ("shift.rs", "close"),
        ("po.rs", "approve"),
        ("po.rs", "finish_auto_pos"),
        ("inventory.rs", "approve_count"),
        ("importer.rs", "commit"),
    ];
    for e in NEVER_ALLOWLISTED {
        assert!(
            !ALLOWED_ATOMIC.contains(e),
            "{e:?} is a financial posting / protected workflow and must stay behind db::posting"
        );
    }
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut bad = Vec::new();
    for e in std::fs::read_dir(&dir).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if !name.ends_with(".rs") || name.starts_with("tests") {
            continue;
        }
        let text = std::fs::read_to_string(&p).unwrap();
        let body = text.split("#[cfg(test)]").next().unwrap_or("");
        let mut current_fn = String::new();
        for (i, l) in body.lines().enumerate() {
            let t = l.trim_start();
            if let Some(rest) = t
                .strip_prefix("pub fn ")
                .or_else(|| t.strip_prefix("fn "))
                .or_else(|| t.strip_prefix("pub(crate) fn "))
            {
                current_fn = rest.split(['(', '<']).next().unwrap_or("").to_string();
            }
            if t.contains("db::atomic(") && !t.starts_with("//") && !ALLOWED_ATOMIC.contains(&(name.as_str(), current_fn.as_str())) {
                bad.push(format!("{name}:{} in fn {current_fn}", i + 1));
            }
            if t.contains(".transaction()") && !ALLOWED_TX.contains(&name.as_str()) {
                bad.push(format!("{name}:{} raw transaction in fn {current_fn}", i + 1));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "write paths that bypass db::posting (the posting guard):\n{}",
        bad.join("\n")
    );
}

// ---------------------------------------------------------------------------------------------------------------
// MEDIUM 3a: blind-verify input is decoded on char boundaries only (no panic on multibyte text).

#[test]
fn m3a_blind_verify_parser_never_panics_on_multibyte_text() {
    use crate::pos::{parse_scan, Scan};
    let inputs = [
        "(17)1é234",
        "(17)é12345",
        "(17)🙂🙂(10)AB12",
        "(10)دوا(17)27😀3",
        "(01)08964000123456(17)٢٧٠٣٣١(10)AB12",
        "01089640001234561727033110دوا",
        "دوا 03/27",
        "B12 ٠٣/٢٧",
        "😀😀 03/2027",
        "B1 é3/27",
        "B1 03/2é",
        "(17)+1+234(10)X",
        "",
        "(",
        "()",
        "(17)",
    ];
    for raw in inputs {
        let got = std::panic::catch_unwind(|| parse_scan(raw));
        assert!(got.is_ok(), "parse_scan panicked on {raw:?}");
    }
    // Non-ASCII digits are not an expiry: the scan falls back to a plain product code, never a wrong month.
    match parse_scan("(01)08964000123456(17)٢٧٠٣٣١(10)AB12") {
        Scan::Batch { .. } => panic!("Arabic-Indic digits must not decode as an expiry"),
        Scan::Product(_) => {}
    }
    match parse_scan("(17)+1+234(10)X") {
        Scan::Batch { .. } => panic!("signs are not digits"),
        Scan::Product(_) => {}
    }
    // Normal scans still decode, with a multibyte batch kept intact.
    match parse_scan("(01)08964000123456(17)270331(10)دوا1") {
        Scan::Batch { batch, year_month } => {
            assert_eq!(batch, "دوا1");
            assert_eq!(year_month, "2027-03");
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn m3a_blind_verify_with_emoji_and_urdu_codes_is_refused_not_panicked() {
    let f = fx();
    let m = medicine(&f, "Demofen", "TABLET", 0, false);
    stock(&f, m, &[("B1-3", "12/28", 100, 0, 1_000, 2_000)]);
    open(&f, &f.owner);
    for code in ["(17)1é234", "(17)🙂🙂", "دوا ٠٣/٢٧"] {
        let mut s = sale(vec![line(m, 1)]);
        s.lines[0].verify = vec![code.to_string()];
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sell(&f, &f.owner, s)));
        let r = r.unwrap_or_else(|_| panic!("sale panicked on verify code {code:?}"));
        assert!(r.is_err(), "a wrong verify code must not pass: {code:?}");
    }
    // The app connection is still usable after the refused scans (no poisoned state).
    assert!(sell(&f, &f.owner, sale(vec![line(m, 1)])).is_ok());
}

// ---------------------------------------------------------------------------------------------------------------
// MEDIUM 3c: strict 2-of-3 hardware match for every counter PC's licence.

fn hw(b: Option<&str>, c: Option<&str>, d: Option<&str>) -> crate::machine::MachineId {
    crate::machine::MachineId::from_parts(&crate::machine::MachineParts {
        board: b.map(Into::into),
        cpu: c.map(Into::into),
        disk: d.map(Into::into),
    })
}

fn licence_for(sk: &ed25519_dalek::SigningKey, m: &crate::machine::MachineId) -> String {
    crate::vendor::issue_license(
        sk,
        &crate::license::LicensePayload {
            v: 1,
            license_id: "LIC-AUDIT-3C".into(),
            customer: "Demo Pharmacy".into(),
            machine_id: m.to_string(),
            plan: "SINGLE".into(),
            max_counters: 1,
            issued_at: "2026-12-07".into(),
            expiry_date: "2027-12-07".into(),
        },
    )
    .unwrap()
}

#[test]
fn m3c_machine_match_needs_two_of_three_parts() {
    let lic = hw(Some("BOARD-1"), Some("CPU-2"), Some("DISK-3"));
    let cases = [
        (0, hw(Some("BOARD-X"), Some("CPU-X"), Some("DISK-X")), false),
        (1, hw(Some("BOARD-1"), Some("CPU-X"), Some("DISK-X")), false),
        (1, hw(Some("BOARD-1"), None, None), false),
        (2, hw(Some("BOARD-1"), Some("CPU-2"), Some("DISK-X")), true),
        (2, hw(Some("BOARD-1"), None, Some("DISK-3")), true),
        (3, hw(Some("BOARD-1"), Some("CPU-2"), Some("DISK-3")), true),
    ];
    for (n, local, ok) in cases {
        assert_eq!(lic.matches(&local), ok, "{n} matching part(s)");
    }
    // A licence identity with fewer than 2 usable parts can never satisfy 2-of-3, even on the same PC.
    let one = hw(Some("To be filled by O.E.M."), Some("CPU-2"), None);
    assert!(!one.matches(&one), "1 usable part must not be enough");
    let none = hw(None, None, None);
    assert!(!none.matches(&none));
}

#[test]
fn m3c_each_counter_licence_is_checked_two_of_three() {
    let sk = ed25519_dalek::SigningKey::from_bytes(&[7u8; 32]);
    let pk = sk.verifying_key();
    // Counter PC 2 (a secondary): its own machine-bound licence.
    let counter2 = hw(Some("BOARD-C2"), Some("CPU-C2"), Some("DISK-C2"));
    let key = licence_for(&sk, &counter2);
    let today = "2026-12-08";
    let ok = |local: &crate::machine::MachineId| crate::license::verify_license(&pk, &key, local, today).is_ok();
    assert!(ok(&counter2), "3 of 3");
    assert!(
        ok(&hw(Some("BOARD-C2"), Some("CPU-C2"), Some("DISK-NEW"))),
        "2 of 3 (disk replaced)"
    );
    assert!(!ok(&hw(Some("BOARD-C2"), Some("CPU-NEW"), Some("DISK-NEW"))), "1 of 3");
    assert!(
        !ok(&hw(Some("BOARD-C1"), Some("CPU-C1"), Some("DISK-C1"))),
        "0 of 3 (the primary PC)"
    );
    // A licence issued for an identity with only one usable part is refused.
    let thin = hw(None, Some("CPU-C2"), None);
    let thin_key = licence_for(&sk, &thin);
    assert!(crate::license::verify_license(&pk, &thin_key, &thin, today).is_err());
}

// ---------------------------------------------------------------------------------------------------------------
// MEDIUM 3d: credit invoices never refund cash; split invoices refund cash only up to the cash received.

fn credit_customer(f: &Fx, phone: &str) -> i64 {
    customers::create(
        &f.ctx,
        &f.owner,
        &CustomerInput {
            name: "Demo Credit Customer".into(),
            phone: phone.into(),
            cnic: String::new(),
            credit_limit_paisa: 1_000_000,
        },
        &f.now(),
    )
    .unwrap()
    .id
}

fn pay(legs: &[(&str, i64)]) -> Vec<crate::pos::PaymentInput> {
    legs.iter()
        .map(|(c, a)| crate::pos::PaymentInput {
            channel: (*c).into(),
            amount_paisa: *a,
        })
        .collect()
}

fn give_back(f: &Fx, inv: &crate::pos::SaleResult, n: i64, mode: &str) -> crate::Result<custret::CustomerReturnResult> {
    let item: i64 = q(
        f,
        &format!(
            "SELECT id FROM sales_items WHERE invoice_id = {} ORDER BY id LIMIT 1",
            inv.invoice_id
        ),
    );
    custret::post(
        &f.ctx,
        &f.owner,
        &CustomerReturnInput {
            invoice_ref: inv.invoice_number.clone(),
            lines: vec![ReturnLine {
                sales_item_id: item,
                returned_ea: n,
            }],
            refund_mode: mode.into(),
            owner_pin: OWNER_PIN.into(),
        },
        &f.now(),
    )
}

fn refused<T: std::fmt::Debug>(what: &str, r: crate::Result<T>) {
    match r {
        Err(CoreError::Invalid(_)) => {}
        other => panic!("{what}: expected a refusal, got {other:?}"),
    }
}

fn balance(f: &Fx, cust: i64) -> i64 {
    q(
        f,
        &format!(
            "SELECT COALESCE(SUM(debit_paisa - credit_paisa), 0) FROM party_ledger_entries WHERE party_type = 'CUSTOMER' AND party_id = {cust}"
        ),
    )
}

#[test]
fn m3d_credit_invoice_returns_reverse_against_the_credit_account_never_cash() {
    let f = fx();
    let m = medicine(&f, "Demofen", "TABLET", 0, false);
    stock(&f, m, &[("B1-3", "12/28", 100, 0, 50, 100)]); // Rs 1.00 per EA
    open(&f, &f.owner);
    let c = credit_customer(&f, "03000000081");
    let mut s = sale(vec![line(m, 10)]);
    s.customer_id = Some(c);
    s.payments = pay(&[("CREDIT", 1_000)]);
    let inv = crate::pos::post_sale(&f.ctx, &f.owner, &s, &f.now()).unwrap();
    assert_eq!(balance(&f, c), 1_000);
    // Owner-PIN approvals stay in the audit log by design (Owner-PIN actions are always logged).
    let rows = |f: &Fx| footprint(f).into_iter().filter(|(t, _)| t != "audit_log").collect::<Vec<_>>();
    let before = rows(&f);
    refused("cash refund of a credit invoice", give_back(&f, &inv, 2, "CASH"));
    refused("bank refund of a credit invoice", give_back(&f, &inv, 2, "BANK_ONLINE"));
    assert_eq!(rows(&f), before, "a refused refund leaves no rows");
    let r = give_back(&f, &inv, 2, "CREDIT_ADJUST").unwrap();
    assert_eq!(r.refund_amount_paisa, 200);
    assert_eq!(balance(&f, c), 800, "the return reduces what the customer owes");
}

#[test]
fn m3d_fully_paid_credit_invoice_still_refunds_to_the_credit_account() {
    let f = fx();
    let m = medicine(&f, "Demofen", "TABLET", 0, false);
    stock(&f, m, &[("B1-3", "12/28", 100, 0, 50, 100)]);
    open(&f, &f.owner);
    let c = credit_customer(&f, "03000000082");
    let mut s = sale(vec![line(m, 10)]);
    s.customer_id = Some(c);
    s.payments = pay(&[("CREDIT", 1_000)]);
    let inv = crate::pos::post_sale(&f.ctx, &f.owner, &s, &f.now()).unwrap();
    // The customer pays the whole amount later (customer credit receipt).
    finance::post_voucher(
        &f.ctx,
        &f.owner,
        &VoucherInput {
            kind: "CRV".into(),
            party_id: Some(c),
            expense_category: String::new(),
            payment_channel: "CASH".into(),
            amount_paisa: 1_000,
            notes: String::new(),
            owner_pin: String::new(),
        },
        &f.now(),
    )
    .unwrap();
    assert_eq!(balance(&f, c), 0);
    refused("cash refund of a settled credit invoice", give_back(&f, &inv, 3, "CASH"));
    give_back(&f, &inv, 3, "CREDIT_ADJUST").unwrap();
    assert_eq!(
        balance(&f, c),
        -300,
        "PROPOSED rule: the customer now holds a 300 credit balance; no cash out"
    );
}

#[test]
fn m3d_split_invoice_cash_refund_is_capped_at_cash_received() {
    let f = fx();
    let m = medicine(&f, "Demofen", "TABLET", 0, false);
    stock(&f, m, &[("B1-3", "12/28", 100, 0, 50, 100)]);
    open(&f, &f.owner);
    let c = credit_customer(&f, "03000000083");
    // Cash + credit: cash out only up to the 300 cash received; the rest goes to the Credit Account.
    let mut s = sale(vec![line(m, 10)]);
    s.customer_id = Some(c);
    s.payments = pay(&[("CASH", 300), ("CREDIT", 700)]);
    let mixed = crate::pos::post_sale(&f.ctx, &f.owner, &s, &f.now()).unwrap();
    refused("cash refund above the cash leg", give_back(&f, &mixed, 4, "CASH"));
    assert_eq!(give_back(&f, &mixed, 3, "CASH").unwrap().refund_amount_paisa, 300);
    refused("cash leg already refunded", give_back(&f, &mixed, 1, "CASH"));
    refused(
        "the credit part must not leave by bank either",
        give_back(&f, &mixed, 1, "BANK_ONLINE"),
    );
    assert_eq!(give_back(&f, &mixed, 7, "CREDIT_ADJUST").unwrap().refund_amount_paisa, 700);

    // Cash + card, no credit: cash out only up to the 400 cash received.
    let mut s = sale(vec![line(m, 10)]);
    s.payments = pay(&[("CASH", 400), ("CARD", 600)]);
    let split = crate::pos::post_sale(&f.ctx, &f.owner, &s, &f.now()).unwrap();
    refused("cash refund above the cash leg", give_back(&f, &split, 5, "CASH"));
    assert_eq!(give_back(&f, &split, 4, "CASH").unwrap().refund_amount_paisa, 400);
    refused("second cash refund past the cash leg", give_back(&f, &split, 1, "CASH"));
    assert_eq!(give_back(&f, &split, 6, "BANK_ONLINE").unwrap().refund_amount_paisa, 600);

    // Plain cash sale is unchanged.
    let cash = sell(&f, &f.owner, sale(vec![line(m, 4)])).unwrap();
    assert_eq!(give_back(&f, &cash, 4, "CASH").unwrap().refund_amount_paisa, 400);
}

// ---------------------------------------------------------------------------------------------------------------
// HIGH: LAN sync quarantines conflicting rows (and rows depending on them) instead of halting.

fn held_rows(f: &Fx) -> Vec<(String, String)> {
    let mut st = f
        .ctx
        .conn
        .prepare("SELECT entity_table, reason FROM lan_sync_quarantine ORDER BY id")
        .unwrap();
    let r = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    r.map(|x| x.unwrap()).collect()
}

fn chains_ok(f: &Fx) -> bool {
    crate::chain::is_healthy(&crate::chain::verify_all(&f.ctx.conn, &f.ctx.env.chain_key).unwrap())
}

#[test]
fn h_duplicate_customer_credit_phone_is_quarantined_and_sync_continues() {
    use crate::tests_stage6::{round, secondary, shop};
    let s = shop(2);
    let f = &s.f;
    let mut c = secondary(&s, "SEC9");
    let m = medicine(f, "Demofen", "TABLET", 0, false);
    stock(f, m, &[("B1-3", "12/28", 100, 0, 50, 100)]);
    round(&s, &mut c);
    let cust = |x: &Fx, name: &str| {
        customers::create(
            &x.ctx,
            &x.owner,
            &CustomerInput {
                name: name.into(),
                phone: "03000000009".into(),
                cnic: String::new(),
                credit_limit_paisa: 100_000,
            },
            &x.now(),
        )
        .unwrap()
        .id
    };
    cust(f, "Demo A");
    let dup = cust(&c, "Demo B");
    open(&c, &c.owner);
    // A credit sale to the conflicting customer (depends on it) and an independent cash sale.
    let mut credit = sale(vec![line(m, 2)]);
    credit.customer_id = Some(dup);
    credit.payments = pay(&[("CREDIT", 200)]);
    let held_inv = crate::pos::post_sale(&c.ctx, &c.owner, &credit, &c.now()).unwrap();
    let cash_inv = sell(&c, &c.owner, sale(vec![line(m, 1)])).unwrap();

    // Sync no longer stops, round after round.
    round(&s, &mut c);
    round(&s, &mut c);
    // The independent sale arrived on the primary; the conflicting customer and its credit sale did not.
    let on_primary = |n: &str| q(f, &format!("SELECT count(*) FROM sales_invoices WHERE invoice_number = '{n}'"));
    assert_eq!(on_primary(&cash_inv.invoice_number), 1);
    assert_eq!(on_primary(&held_inv.invoice_number), 0);
    assert_eq!(q(f, "SELECT count(*) FROM customers WHERE phone LIKE '%3000000009'"), 1);
    let held = held_rows(f);
    assert!(held.iter().any(|(t, r)| t == "customers" && r.contains("UNIQUE")), "{held:?}");
    assert!(held.iter().any(|(t, _)| t == "sales_invoices"), "{held:?}");
    assert!(held.iter().any(|(t, _)| t == "party_ledger_entries"), "{held:?}");
    // Nothing was merged or discarded: the held rows are kept exactly as received.
    let kept: i64 = q(
        f,
        &format!(
            "SELECT count(*) FROM lan_sync_quarantine WHERE entity_table = 'sales_invoices' AND entity_id = {}",
            held_inv.invoice_id
        ),
    );
    assert_eq!(kept, 1);
    // Chains still verify on the primary (held chained rows are walked from the quarantine) and on the secondary.
    assert!(chains_ok(f));
    assert!(chains_ok(&c));
    // The secondary still holds its own rows unchanged.
    assert_eq!(q(&c, &format!("SELECT count(*) FROM customers WHERE id = {dup}")), 1);
}

#[test]
fn h_double_return_across_counters_is_quarantined_and_sync_continues() {
    use crate::tests_stage6::{round, secondary, shop};
    let s = shop(2);
    let f = &s.f;
    let mut c = secondary(&s, "SEC8");
    let m = medicine(f, "Demofen", "TABLET", 0, false);
    stock(f, m, &[("B1-3", "12/28", 100, 0, 50, 100)]);
    open(f, &f.owner);
    let inv = sell(f, &f.owner, sale(vec![line(m, 1)])).unwrap();
    round(&s, &mut c);
    open(&c, &c.owner);
    // The same single pack is returned at both counters before they sync.
    give_back(f, &inv, 1, "CASH").unwrap();
    give_back(&c, &inv, 1, "CASH").unwrap();
    round(&s, &mut c);
    round(&s, &mut c);
    let held = held_rows(f);
    assert!(held.iter().any(|(t, _)| t == "customer_return_items"), "{held:?}");
    // The hard lock still holds on the primary: the line is returned once.
    assert_eq!(
        q(
            f,
            &format!("SELECT returned_ea FROM sales_items WHERE invoice_id = {}", inv.invoice_id)
        ),
        1
    );
    // Later independent work still syncs.
    let later = sell(&c, &c.owner, sale(vec![line(m, 1)])).unwrap();
    round(&s, &mut c);
    assert_eq!(
        q(
            f,
            &format!(
                "SELECT count(*) FROM sales_invoices WHERE invoice_number = '{}'",
                later.invoice_number
            )
        ),
        1
    );
    assert!(chains_ok(f));
}

// ---------------------------------------------------------------------------------------------------------------
// MEDIUM 3f: the verifier detects tail truncation against the head/anchor kept outside the chain.

fn cut_tail(f: &Fx, table: &str, n: i64) {
    let c = &f.ctx.conn;
    let triggers: Vec<String> = {
        let mut st = c
            .prepare("SELECT name FROM sqlite_master WHERE type = 'trigger' AND tbl_name = ?1 AND sql LIKE '%BEFORE DELETE%'")
            .unwrap();
        let r = st.query_map([table], |r| r.get::<_, String>(0)).unwrap();
        r.map(|x| x.unwrap()).collect()
    };
    for t in triggers {
        c.execute_batch(&format!("DROP TRIGGER {t}")).unwrap();
    }
    c.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    c.execute(
        &format!(
            "DELETE FROM {table} WHERE id IN (SELECT id FROM {table} WHERE counter_id = 1 AND chain_seq IS NOT NULL ORDER BY chain_seq DESC LIMIT ?1)"
        ),
        [n],
    )
    .unwrap();
}

fn truncation_fixture() -> Fx {
    let f = fx();
    let m = medicine(&f, "Demofen", "TABLET", 0, false);
    stock(&f, m, &[("B1-3", "12/28", 100, 0, 50, 100)]);
    open(&f, &f.owner);
    for _ in 0..5 {
        sell(&f, &f.owner, sale(vec![line(m, 1)])).unwrap();
    }
    assert!(chains_ok(&f));
    f
}

#[test]
fn m3f_verifier_detects_truncation_of_one_tail_row() {
    for table in ["sales_invoices", "audit_log", "stock_movements"] {
        let f = truncation_fixture();
        cut_tail(&f, table, 1);
        let r = crate::chain::verify_chain(&f.ctx.conn, &f.ctx.env.chain_key, 1, "C1", table).unwrap();
        assert!(!r.ok(), "{table}: cutting the last row must be reported");
        assert!(!chains_ok(&f));
    }
}

#[test]
fn m3f_verifier_detects_truncation_of_n_tail_rows() {
    for table in ["sales_invoices", "audit_log"] {
        let f = truncation_fixture();
        cut_tail(&f, table, 3);
        let r = crate::chain::verify_chain(&f.ctx.conn, &f.ctx.env.chain_key, 1, "C1", table).unwrap();
        assert!(!r.ok(), "{table}: cutting the last 3 rows must be reported");
    }
}

#[test]
fn m3f_verifier_detects_truncation_below_the_latest_shift_close_anchor() {
    let f = truncation_fixture();
    shift::close(&f.ctx, &f.owner, &CloseInput::default(), &f.now()).unwrap();
    let anchors = q(&f, "SELECT count(*) FROM chain_anchors WHERE table_name = 'sales_invoices'");
    assert!(anchors > 0);
    cut_tail(&f, "sales_invoices", 2);
    let rep = crate::verifier::verify(&f.ctx.conn, &f.ctx.env.chain_key).unwrap();
    assert!(!rep.ok);
    assert!(
        rep.issues.iter().any(|i| i.kind == "CHAIN" && i.detail.contains("sales_invoices")),
        "{:?}",
        rep.issues
    );
}

// ---------------------------------------------------------------------------------------------------------------
// Migration 5.2.3 (quarantine + chain heads): fresh, upgraded with a verified backup, and rollback.

fn mkey() -> [u8; 32] {
    [11u8; 32]
}

fn versions(conn: &rusqlite::Connection) -> Vec<String> {
    // Application order (rowid): a text sort would put "5.2.10" before "5.2.2".
    let mut st = conn.prepare("SELECT version FROM schema_migrations ORDER BY rowid").unwrap();
    let r = st.query_map([], |r| r.get(0)).unwrap();
    r.map(|x| x.unwrap()).collect()
}

/// A v5.2.2 database (Stage 6) with two counters and chained audit rows on both.
fn db_522(path: &std::path::Path) -> rusqlite::Connection {
    let conn = crate::db::open(path, &mkey()).unwrap();
    for m in crate::migrations::all().into_iter().take(3) {
        conn.execute_batch(&m.sql).unwrap();
        conn.execute(
            "INSERT OR IGNORE INTO schema_migrations(version, description) VALUES (?1, ?2)",
            rusqlite::params![m.version, m.description],
        )
        .unwrap();
    }
    conn.execute_batch(
        "INSERT INTO counters(id, counter_code, machine_id, counter_name, is_primary) VALUES (1, 'C1', 'demo-1', 'Main', 1), (2, 'C2', 'demo-2', 'Two', 0);
         INSERT INTO audit_log(id, counter_id, chain_seq, event_type, details, prev_hash, row_hash, created_at) VALUES
            (1, 1, 1, 'DEMO', 'a', 'g', 'h1', '2026-12-07 10:00:00'),
            (2, 1, 2, 'DEMO', 'b', 'h1', 'h2', '2026-12-07 10:00:01'),
            (3, 1, 3, 'DEMO', 'c', 'h2', 'h3', '2026-12-07 10:00:02'),
            (4, 2, 1, 'DEMO', 'd', 'g2', 'k1', '2026-12-07 10:00:03');",
    )
    .unwrap();
    conn
}

fn has_table(conn: &rusqlite::Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [name],
        |r| r.get::<_, i64>(0),
    )
    .unwrap()
        == 1
}

#[test]
fn h_migration_523_fresh_upgraded_backup_and_rollback() {
    // Fresh install: every migration, no backup needed.
    let mut fresh = crate::db::open_in_memory(&mkey()).unwrap();
    let applied = crate::migrations::run(&mut fresh, &|| panic!("a fresh database needs no backup")).unwrap();
    assert_eq!(
        applied,
        vec!["5.2.0", "5.2.1", "5.2.2", "5.2.3", "5.2.4", "5.2.5", "5.2.6", "5.2.7", "5.2.8", "5.2.9", "5.2.10"]
    );
    assert!(has_table(&fresh, "lan_sync_quarantine") && has_table(&fresh, "chain_heads"));

    // Upgrade: verified safety copy first, data kept, heads back-filled from the existing chains.
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("trezqora.db");
    let mut old = db_522(&p);
    let called = std::cell::Cell::new(false);
    let applied = crate::migrations::run(&mut old, &|| {
        called.set(true);
        crate::app::conn_checkpoint_copy(&p, &mkey(), "2026-12-07 10:00:00")
    })
    .unwrap();
    assert!(called.get());
    assert_eq!(
        applied,
        vec!["5.2.3", "5.2.4", "5.2.5", "5.2.6", "5.2.7", "5.2.8", "5.2.9", "5.2.10"]
    );
    assert_eq!(
        versions(&old),
        vec!["5.2.0", "5.2.1", "5.2.2", "5.2.3", "5.2.4", "5.2.5", "5.2.6", "5.2.7", "5.2.8", "5.2.9", "5.2.10"]
    );
    let head = |c: &rusqlite::Connection, counter: i64| -> (i64, String) {
        c.query_row(
            "SELECT chain_seq, row_hash FROM chain_heads WHERE counter_id = ?1 AND table_name = 'audit_log'",
            [counter],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    };
    assert_eq!(head(&old, 1), (3, "h3".to_string()));
    assert_eq!(head(&old, 2), (1, "k1".to_string()));
    assert_eq!(
        old.query_row("SELECT count(*) FROM audit_log", [], |r| r.get::<_, i64>(0)).unwrap(),
        4
    );
    let backup = crate::db::open(&p.with_extension("premigrate-20261207100000"), &mkey()).unwrap();
    assert_eq!(versions(&backup), vec!["5.2.0", "5.2.1", "5.2.2"]);
    assert!(!has_table(&backup, "chain_heads"));
    // Heads move with each chained insert, in the same transaction, and never move back.
    old.execute(
        "INSERT INTO audit_log(id, counter_id, chain_seq, event_type, details, prev_hash, row_hash, created_at) VALUES (5, 1, 4, 'DEMO', 'e', 'h3', 'h4', '2026-12-07 10:00:04')",
        [],
    )
    .unwrap();
    assert_eq!(head(&old, 1), (4, "h4".to_string()));
    assert!(old
        .execute("UPDATE chain_heads SET chain_seq = 1 WHERE counter_id = 1", [])
        .is_err());
    assert!(old.execute("DELETE FROM chain_heads", []).is_err());
    // Quarantined rows are immutable here (no automatic discard).
    old.execute(
        "INSERT INTO lan_sync_quarantine(outbox_id, origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, reason, held_at)
         VALUES (1, 2, 'customers', 7, 'INSERT', 1, '{}', 'demo', '2026-12-07 10:00:05')",
        [],
    )
    .unwrap();
    assert!(old.execute("DELETE FROM lan_sync_quarantine", []).is_err());
    assert!(old.execute("UPDATE lan_sync_quarantine SET reason = 'x'", []).is_err());
    assert!(crate::migrations::run(&mut old, &|| panic!("nothing pending")).unwrap().is_empty());

    // Rollback: a failing 5.2.3 leaves the 5.2.2 schema exactly as it was.
    let p2 = dir.path().join("broken.db");
    let mut broken = db_522(&p2);
    broken.execute_batch("CREATE TABLE chain_heads(x INTEGER);").unwrap();
    assert!(crate::migrations::run(&mut broken, &|| Ok(())).is_err());
    assert_eq!(versions(&broken), vec!["5.2.0", "5.2.1", "5.2.2"]);
    assert!(!has_table(&broken, "lan_sync_quarantine"));
    let heads_triggers: i64 = broken
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'trigger' AND name LIKE 'head_%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(heads_triggers, 0);
    // A failed safety copy stops the migration before anything changes.
    let p3 = dir.path().join("nobackup.db");
    let mut nb = db_522(&p3);
    assert!(crate::migrations::run(&mut nb, &|| Err(CoreError::Invalid("disk full".into()))).is_err());
    assert_eq!(versions(&nb), vec!["5.2.0", "5.2.1", "5.2.2"]);
}

#[test]
fn h_quarantine_list_is_owner_only_and_view_only() {
    let f = fx();
    f.ctx
        .conn
        .execute(
            "INSERT INTO lan_sync_quarantine(outbox_id, origin_counter_id, entity_table, entity_id, operation, entity_version, payload_json, reason, held_at)
             VALUES (9, 1, 'customers', 7, 'INSERT', 1, '{\"id\":7}', 'conflict: UNIQUE constraint failed: customers.phone', '2026-12-07 10:00:05')",
            [],
        )
        .unwrap();
    let list = crate::sync::quarantine_list(&f.ctx, &f.owner).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].entity_table, "customers");
    assert!(list[0].reason.contains("UNIQUE"));
    match crate::sync::quarantine_list(&f.ctx, &f.cashier) {
        Err(CoreError::Forbidden(_)) => {}
        other => panic!("cashier must be refused, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// MEDIUM 3b: registry mirror of the monotonic anchor; effective anchor = max(DB, file, registry).

fn boot(f: &crate::tests::Fx) -> crate::app::CoreContext {
    crate::app::open_app(&f.paths, &crate::tests::probe_a(), &f.pk, &f.clock).unwrap()
}

#[test]
fn m3b_deleting_the_anchor_file_and_restoring_an_old_db_does_not_rewind_the_guard() {
    let f = crate::tests::fx();
    let (ctx, _) = crate::tests::setup(&f);
    drop(ctx);
    let snapshot = f.paths.data_dir.join("old.db");
    std::fs::copy(f.paths.db_path(), &snapshot).unwrap();
    f.clock.set("2026-12-17 10:00:00");
    drop(boot(&f));
    // Old DB back, anchor file deleted, clock set back: the registry mirror still holds the later value.
    std::fs::copy(&snapshot, f.paths.db_path()).unwrap();
    std::fs::remove_dir_all(&f.paths.anchor_dir).unwrap();
    f.clock.set("2026-12-07 10:30:00");
    let ctx = boot(&f);
    assert_eq!(
        ctx.clock_state,
        crate::clock::ClockState::Locked,
        "the rollback must still be detected"
    );
    assert!(!ctx.status().posting_allowed);
}

#[test]
fn m3b_anchor_moves_with_the_days_postings_not_only_at_boot() {
    let f = crate::tests::fx();
    let (ctx, _) = crate::tests::setup(&f);
    drop(ctx);
    let ctx = boot(&f);
    let snapshot = f.paths.data_dir.join("morning.db");
    std::fs::copy(f.paths.db_path(), &snapshot).unwrap();
    // The app runs for ten days without a restart; postings raise highest_tx_timestamp in the DB.
    f.clock.set("2026-12-17 10:00:00");
    crate::clock::record_tx(&ctx.conn, "2026-12-17 10:00:00").unwrap();
    ctx.refresh_anchor().unwrap();
    drop(ctx);
    std::fs::copy(&snapshot, f.paths.db_path()).unwrap();
    f.clock.set("2026-12-08 10:00:00");
    let ctx = boot(&f);
    assert_eq!(ctx.clock_state, crate::clock::ClockState::Locked);
}

#[test]
fn m3b_effective_anchor_is_the_latest_of_file_and_registry_and_tamper_locks() {
    use crate::anchor::{self, AnchorData, AnchorStore, FileAnchor, MemAnchor};
    let dir = tempfile::tempdir().unwrap();
    MemAnchor::clear();
    let stores = anchor::stores(dir.path());
    let at = |t: &str, c: i64| AnchorData {
        highest_tx_timestamp: t.into(),
        trial_started: None,
        counter: c,
        highest_issued_at: None,
    };
    // Nothing yet: both missing.
    let c = anchor::read_all(&stores).unwrap();
    assert!(c.data.is_none());
    assert_eq!(c.missing, vec!["file", "registry"]);
    // File older, registry newer: the registry wins; and the other way round.
    FileAnchor(dir.path().to_path_buf()).write(&at("2026-12-07 10:00:00", 1)).unwrap();
    MemAnchor.write(&at("2026-12-09 10:00:00", 3)).unwrap();
    let c = anchor::read_all(&stores).unwrap().data.unwrap();
    assert_eq!((c.highest_tx_timestamp.as_str(), c.counter), ("2026-12-09 10:00:00", 3));
    FileAnchor(dir.path().to_path_buf()).write(&at("2026-12-11 10:00:00", 2)).unwrap();
    let c = anchor::read_all(&stores).unwrap().data.unwrap();
    assert_eq!((c.highest_tx_timestamp.as_str(), c.counter), ("2026-12-11 10:00:00", 3));
    // The DB value still wins when it is the latest.
    assert_eq!(
        anchor::reconcile_highest("2026-12-12 10:00:00", Some(&c)).unwrap(),
        "2026-12-12 10:00:00"
    );
    // An edited registry record is reported as tampered (the boot then locks, like an edited file).
    MemAnchor::set_raw(r#"{"data":{"highest_tx_timestamp":"2020-01-01 00:00:00","trial_started":null,"counter":1},"mac":"00"}"#);
    let c = anchor::read_all(&stores).unwrap();
    assert_eq!(c.tampered, vec!["registry"]);
}

#[test]
fn m3b_tampered_registry_mirror_locks_posting_at_boot() {
    let f = crate::tests::fx();
    let (ctx, _) = crate::tests::setup(&f);
    drop(ctx);
    crate::anchor::MemAnchor::set_raw("not a record");
    let ctx = boot(&f);
    assert_eq!(ctx.clock_state, crate::clock::ClockState::Locked);
}

/// Real registry round trip under a throw-away test key (Windows only; not run on the Linux build machine).
#[cfg(windows)]
#[test]
fn m3b_windows_registry_round_trip() {
    use crate::anchor::{AnchorData, AnchorStore, RegistryAnchor};
    let sub = format!("Software\\TREZQORA-test-{}", std::process::id());
    let r = RegistryAnchor::at(&sub);
    assert_eq!(RegistryAnchor::default().name(), "registry");
    assert!(r.read().unwrap().is_none());
    let d = AnchorData {
        highest_tx_timestamp: "2026-12-07 10:00:00".into(),
        trial_started: None,
        counter: 4,
        highest_issued_at: None,
    };
    r.write(&d).unwrap();
    assert_eq!(r.read().unwrap(), Some(d));
    let _ = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).delete_subkey_all(&sub);
}

// ---------------------------------------------------------------------------------------------------------------
// Terminology (audit fix 4): "Customer Credit" in user-facing text; stored keys and chained rows unchanged.

const OLD_WORD: [&str; 2] = ["Kh", "ata"];

#[test]
fn t4_rust_user_facing_text_uses_customer_credit() {
    let old = OLD_WORD.concat().to_lowercase();
    let key = format!("tf_{old}_recovery");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut bad = Vec::new();
    for e in std::fs::read_dir(&dir).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if !name.ends_with(".rs") || name.starts_with("tests") {
            continue;
        }
        for (i, l) in std::fs::read_to_string(&p).unwrap().lines().enumerate() {
            if l.replace(&key, "").to_lowercase().contains(&old) {
                bad.push(format!("{name}:{}", i + 1));
            }
        }
    }
    assert!(bad.is_empty(), "retired word in core text: {bad:?}");
}

#[test]
fn t4_permission_key_and_payloads_keep_their_serialized_names() {
    let old = OLD_WORD.concat().to_lowercase();
    let key = format!("tf_{old}_recovery");
    // IPC: the permissions object keeps its key both ways.
    let v = serde_json::to_value(crate::auth::Permissions::all()).unwrap();
    assert_eq!(v.get(&key), Some(&serde_json::Value::Bool(true)));
    let p: crate::auth::Permissions = serde_json::from_str(&format!(r#"{{"pos_sale":true,"{key}":true}}"#)).unwrap();
    assert!(p.tf_khata_recovery);
    // DB default for new users still uses the same key.
    let f = fx();
    let default_json: String = f
        .ctx
        .conn
        .query_row(
            "SELECT dflt_value FROM pragma_table_info('users') WHERE name = 'permissions_json'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(default_json.contains(&key));
}

#[test]
fn t4_rows_with_the_old_wording_still_verify_unchanged() {
    // A pre-change voucher whose notes and customer name use the old word: stored as written, chain still verifies.
    let old = OLD_WORD.concat();
    let f = fx();
    let m = medicine(&f, "Demofen", "TABLET", 0, false);
    stock(&f, m, &[("B1-3", "12/28", 100, 0, 50, 100)]);
    open(&f, &f.owner);
    let c = customers::create(
        &f.ctx,
        &f.owner,
        &CustomerInput {
            name: format!("Demo {old} Customer"),
            phone: "03000000091".into(),
            cnic: String::new(),
            credit_limit_paisa: 100_000,
        },
        &f.now(),
    )
    .unwrap();
    let mut s = sale(vec![line(m, 5)]);
    s.customer_id = Some(c.id);
    s.payments = pay(&[("CREDIT", 500)]);
    crate::pos::post_sale(&f.ctx, &f.owner, &s, &f.now()).unwrap();
    let notes = format!("{old} recovery, old wording");
    finance::post_voucher(
        &f.ctx,
        &f.owner,
        &VoucherInput {
            kind: "CRV".into(),
            party_id: Some(c.id),
            expense_category: String::new(),
            payment_channel: "CASH".into(),
            amount_paisa: 100,
            notes: notes.clone(),
            owner_pin: String::new(),
        },
        &f.now(),
    )
    .unwrap();
    let stored: String = q_text(&f, "SELECT notes FROM ledger_vouchers ORDER BY id DESC LIMIT 1");
    assert_eq!(stored, notes, "stored text is never rewritten");
    assert!(chains_ok(&f));
}

fn q_text(f: &Fx, sql: &str) -> String {
    f.ctx.conn.query_row(sql, [], |r| r.get(0)).unwrap()
}
