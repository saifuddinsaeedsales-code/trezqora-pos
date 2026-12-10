//! M1 (PRINCIPLES_GAP_REPORT section c): cash EXPENSE vouchers.
//! - A CASH expense posted by a non-Owner needs the Owner PIN (same pattern as customer returns).
//! - No CASH expense may make the open shift's expected cash negative ("expense is more than the cash in the drawer");
//!   this also applies to the Owner, who needs no PIN.
//!
//! Inputs are built from JSON exactly as the screen sends them over IPC (`ownerPin`), so the contract is tested too.
use crate::finance::{self, VoucherInput};
use crate::shift;
use crate::tests_stage2::{fx, Fx, OWNER_PIN};
use crate::tests_stage4::{line, medicine, open, q, sale, sell, staff, stock};
use crate::CoreError;

const SELL: &str = r#"{"pos_sale":true}"#;
const DRAWER_MSG: &str = "expense is more than the cash in the drawer";
/// `tests_stage4::open` opens every shift with this float.
const FLOAT: i64 = 50_000;

fn expense(amount: i64, channel: &str, pin: &str) -> VoucherInput {
    serde_json::from_value(serde_json::json!({
        "kind": "EXPENSE",
        "expenseCategory": "Tea",
        "paymentChannel": channel,
        "amountPaisa": amount,
        "ownerPin": pin,
    }))
    .unwrap()
}

fn shift_id(f: &Fx, user_id: i64) -> i64 {
    f.ctx
        .conn
        .query_row("SELECT id FROM shifts WHERE status = 'OPEN' AND cashier_id = ?1", [user_id], |r| {
            r.get(0)
        })
        .unwrap()
}

fn expected_cash(f: &Fx, user_id: i64) -> i64 {
    shift::expected_for(&f.ctx.conn, shift_id(f, user_id)).unwrap().cash_paisa
}

fn vouchers(f: &Fx) -> i64 {
    q(f, "SELECT count(*) FROM ledger_vouchers WHERE voucher_type = 'EXPENSE'")
}

fn audits(f: &Fx, event: &str) -> i64 {
    f.ctx
        .conn
        .query_row("SELECT count(*) FROM audit_log WHERE event_type = ?1", [event], |r| r.get(0))
        .unwrap()
}

fn is_drawer_refusal(e: &CoreError) -> bool {
    e.to_string().contains(DRAWER_MSG)
}

/// Converted from the audit proof `gap_p7_cashier_cash_expense_without_approval_lowers_expected_cash`.
#[test]
fn m1_cashier_cash_expense_without_owner_pin_is_refused() {
    let f = fx();
    let c = staff(&f, "m1a", SELL);
    open(&f, &c);
    let e = finance::post_voucher(&f.ctx, &c, &expense(30_000, "CASH", ""), &f.now())
        .expect_err("a cashier's cash expense must need the Owner PIN");
    assert!(e.to_string().contains("Owner PIN"), "{e}");
    assert_eq!(vouchers(&f), 0);
    assert_eq!(expected_cash(&f, c.id), FLOAT, "expected cash must not move");
}

#[test]
fn m1_cashier_cash_expense_with_wrong_owner_pin_is_refused_and_counted() {
    let f = fx();
    let c = staff(&f, "m1b", SELL);
    open(&f, &c);
    let before: i64 = q(&f, "SELECT failed_attempts FROM users WHERE role = 'OWNER'");
    finance::post_voucher(&f.ctx, &c, &expense(30_000, "CASH", "999999"), &f.now()).expect_err("a wrong Owner PIN must be refused");
    assert_eq!(vouchers(&f), 0);
    assert_eq!(audits(&f, "OWNER_APPROVAL"), 0);
    assert_eq!(audits(&f, "CASH_EXPENSE_APPROVED"), 0);
    let after: i64 = q(&f, "SELECT failed_attempts FROM users WHERE role = 'OWNER'");
    assert_eq!(after, before + 1, "the failed attempt survives the refusal (lockout counter)");
    assert_eq!(expected_cash(&f, c.id), FLOAT);
}

#[test]
fn m1_cashier_cash_expense_with_owner_pin_is_posted_and_audited() {
    let f = fx();
    let c = staff(&f, "m1c", SELL);
    open(&f, &c);
    let v = finance::post_voucher(&f.ctx, &c, &expense(30_000, "CASH", OWNER_PIN), &f.now())
        .expect("the Owner PIN approves the cashier's expense");
    assert_eq!(v.voucher_type, "EXPENSE");
    assert_eq!(expected_cash(&f, c.id), FLOAT - 30_000);
    assert_eq!(audits(&f, "OWNER_APPROVAL"), 1, "the PIN step is audit-logged");
    let (who, reference, details): (Option<i64>, String, String) = f
        .ctx
        .conn
        .query_row(
            "SELECT user_id, reference_code, details FROM audit_log WHERE event_type = 'CASH_EXPENSE_APPROVED'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("a CASH_EXPENSE_APPROVED event ties the approval to the voucher");
    assert_eq!(who, Some(c.id), "the event names the cashier who posted");
    assert_eq!(reference, v.voucher_number);
    assert!(details.contains("30000"), "{details}");
    assert!(details.contains(&format!("approved by {}", f.owner.id)), "{details}");
    let r = crate::verifier::verify(&f.ctx.conn, &f.ctx.env.chain_key).unwrap();
    assert!(r.ok, "{:?}", r.issues);
}

#[test]
fn m1_owner_cash_expense_needs_no_pin_and_writes_no_approval() {
    let f = fx();
    open(&f, &f.owner);
    finance::post_voucher(&f.ctx, &f.owner, &expense(10_000, "CASH", ""), &f.now()).expect("the Owner needs no PIN");
    assert_eq!(expected_cash(&f, f.owner.id), FLOAT - 10_000);
    assert_eq!(audits(&f, "OWNER_APPROVAL"), 0);
    assert_eq!(audits(&f, "CASH_EXPENSE_APPROVED"), 0);
}

/// Converted from the audit proof `gap_p11_cash_expense_can_exceed_drawer_cash`.
#[test]
fn m1_cash_expense_cannot_exceed_the_drawer_even_for_the_owner() {
    let f = fx();
    open(&f, &f.owner);
    let e = finance::post_voucher(&f.ctx, &f.owner, &expense(450_000, "CASH", ""), &f.now())
        .expect_err("Rs 4,500 against Rs 500 in the drawer must be refused");
    assert!(is_drawer_refusal(&e), "{e}");
    assert_eq!(vouchers(&f), 0);
    assert!(expected_cash(&f, f.owner.id) >= 0);
}

#[test]
fn m1_cash_expense_of_exactly_the_drawer_is_accepted() {
    let f = fx();
    let c = staff(&f, "m1d", SELL);
    open(&f, &c);
    finance::post_voucher(&f.ctx, &c, &expense(FLOAT, "CASH", OWNER_PIN), &f.now()).expect("exact drawer amount");
    assert_eq!(expected_cash(&f, c.id), 0);
}

#[test]
fn m1_cash_expense_one_paisa_over_the_drawer_is_refused() {
    let f = fx();
    let c = staff(&f, "m1e", SELL);
    open(&f, &c);
    let e =
        finance::post_voucher(&f.ctx, &c, &expense(FLOAT + 1, "CASH", OWNER_PIN), &f.now()).expect_err("one paisa over must be refused");
    assert!(is_drawer_refusal(&e), "{e}");
    assert!(
        !e.to_string().chars().any(|ch| ch.is_ascii_digit()),
        "the refusal must not reveal the drawer amount: {e}"
    );
    assert_eq!(vouchers(&f), 0);
    assert_eq!(audits(&f, "CASH_EXPENSE_APPROVED"), 0);
    assert_eq!(expected_cash(&f, c.id), FLOAT);
}

/// Blind closing: without the Owner PIN a cashier learns nothing about the drawer, so the cap cannot be used to
/// probe the expected cash. The PIN is checked before the drawer.
#[test]
fn m1_cashier_cannot_probe_the_drawer_without_the_owner_pin() {
    let f = fx();
    let c = staff(&f, "m1g", SELL);
    open(&f, &c);
    for (amount, pin) in [(FLOAT + 1, ""), (FLOAT + 1, "999999"), (1, "")] {
        let e = finance::post_voucher(&f.ctx, &c, &expense(amount, "CASH", pin), &f.now()).unwrap_err();
        assert!(
            !is_drawer_refusal(&e),
            "amount {amount}: the drawer must not be checked before the PIN: {e}"
        );
    }
    assert_eq!(vouchers(&f), 0);
}

#[test]
fn m1_drawer_cap_counts_cash_sales_and_earlier_expenses() {
    let f = fx();
    let m = medicine(&f, "M1Cap", "TABLET", 0, false);
    stock(&f, m, &[("M1-1", "12/28", 50, 0, 1_000, 2_000)]);
    open(&f, &f.owner);
    sell(&f, &f.owner, sale(vec![line(m, 3)])).unwrap(); // + Rs 60 cash
    let drawer = expected_cash(&f, f.owner.id);
    assert_eq!(drawer, FLOAT + 6_000);
    finance::post_voucher(&f.ctx, &f.owner, &expense(drawer - 1_000, "CASH", ""), &f.now()).unwrap();
    let e = finance::post_voucher(&f.ctx, &f.owner, &expense(1_001, "CASH", ""), &f.now()).unwrap_err();
    assert!(is_drawer_refusal(&e), "{e}");
    finance::post_voucher(&f.ctx, &f.owner, &expense(1_000, "CASH", ""), &f.now()).unwrap();
    assert_eq!(expected_cash(&f, f.owner.id), 0);
}

/// Scope of the Owner decision: the PIN and the drawer cap apply to CASH expenses only.
#[test]
fn m1_non_cash_expense_by_a_cashier_is_unchanged() {
    let f = fx();
    let c = staff(&f, "m1f", SELL);
    open(&f, &c);
    finance::post_voucher(&f.ctx, &c, &expense(900_000, "BANK_ONLINE", ""), &f.now())
        .expect("bank expenses do not leave the drawer and need no PIN");
    assert_eq!(expected_cash(&f, c.id), FLOAT);
}
