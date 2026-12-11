//! M2 (PRINCIPLES_GAP_REPORT section c): in-session clock rollback.
//! Blueprint 1.6 is unchanged: <= 10 min is ignored, 10 min..24 h WARNS and selling continues, > 24 h refuses.
//! M2 adds: (a) the in-session WARNING is persisted with ONE `CLOCK_WARNING` audit row per state change and is visible
//! to the screen through `status_at`; (b) no bill / customer return / voucher may be dated before the caller's open
//! shift `opened_at`.
use crate::clock::{self, ClockState};
use crate::custret::{self, CustomerReturnInput, ReturnLine};
use crate::finance::{self, VoucherInput};
use crate::tests_stage2::{fx, Fx};
use crate::tests_stage4::{line, medicine, open, q, sale, sell, staff, stock};
use crate::verifier;
use crate::CoreError;

const SELL_RET: &str = r#"{"pos_sale":true,"pos_return":true}"#;
/// `tests_stage2` clock starts here; every shift in these tests opens at this instant.
const OPENED: &str = "2026-12-07 10:00:00";
/// The highest business timestamp the band tests build (a bill posted by the clock-set-forward).
const HIGH: &str = "2026-12-09 12:00:00";
const BEFORE_SHIFT: &str = "before your shift opened";

fn clock_state(f: &Fx) -> String {
    f.ctx
        .conn
        .query_row("SELECT clock_state FROM license_state", [], |r| r.get(0))
        .unwrap()
}

fn warnings(f: &Fx) -> i64 {
    q(f, "SELECT count(*) FROM audit_log WHERE event_type = 'CLOCK_WARNING'")
}

fn invoices(f: &Fx) -> i64 {
    q(f, "SELECT count(*) FROM sales_invoices")
}

/// Shift opened at OPENED, then one bill at HIGH so `highest_tx_timestamp` = HIGH. Returns (fx, cashier, medicine).
fn banded() -> (Fx, crate::auth::AuthUser, i64) {
    let f = fx();
    let m = medicine(&f, "Band", "TABLET", 0, false);
    stock(&f, m, &[("BAND-1", "12/28", 500, 0, 1_000, 2_000)]);
    let c = staff(&f, "m2cash", SELL_RET);
    open(&f, &c);
    f.clock.set(HIGH);
    sell(&f, &c, sale(vec![line(m, 1)])).expect("first bill");
    assert_eq!(clock_state(&f), "OK");
    assert_eq!(warnings(&f), 0);
    (f, c, m)
}

fn bill_at(f: &Fx, c: &crate::auth::AuthUser, m: i64, ts: &str) -> crate::Result<crate::pos::SaleResult> {
    f.clock.set(ts);
    sell(f, c, sale(vec![line(m, 1)]))
}

/// Converted from the audit proof `gap_p8_clock_set_back_23h_backdates_a_bill_into_yesterday`.
#[test]
fn m2_clock_set_back_23h_warns_once_and_refuses_a_bill_before_the_shift_opened() {
    let f = fx();
    let m = medicine(&f, "BackDate", "TABLET", 0, false);
    stock(&f, m, &[("BD-1", "12/28", 100, 0, 1_000, 2_000)]);
    let c = staff(&f, "m2back", SELL_RET);
    open(&f, &c); // 2026-12-07 10:00:00 UTC
    f.clock.set("2026-12-08 05:00:00");
    let a = sell(&f, &c, sale(vec![line(m, 1)])).unwrap();
    assert_eq!(clock_state(&f), "OK");

    // PC clock moved back 17 h (inside the shift): selling continues, but the state is now WARNING with ONE audit row.
    f.clock.set("2026-12-07 12:00:00");
    let b = sell(&f, &c, sale(vec![line(m, 1)])).expect("Blueprint 1.6: posting is NOT refused under 24 h");
    assert!(b.created_at < a.created_at, "the rolled-back bill is still accepted");
    assert_eq!(clock_state(&f), "WARNING");
    assert_eq!(warnings(&f), 1, "exactly one CLOCK_WARNING audit row");
    assert_eq!(
        f.ctx.status_at(&f.now()).clock_state,
        "WARNING",
        "the running app reports it without a restart"
    );

    // Moved back 23 h (before the shift opened): refused with a clear message, nothing written.
    let before = invoices(&f);
    f.clock.set("2026-12-07 06:00:00");
    let e = sell(&f, &c, sale(vec![line(m, 1)])).expect_err("a bill before opened_at must be refused");
    assert!(e.to_string().contains(BEFORE_SHIFT), "{e}");
    assert!(e.to_string().contains(OPENED), "the message names the shift opening time: {e}");
    assert_eq!(invoices(&f), before);
    assert_eq!(warnings(&f), 1, "a refusal adds no audit row");
    let v = verifier::verify(&f.ctx.conn, &f.ctx.env.chain_key).unwrap();
    assert!(v.ok, "{:?}", v.issues);
}

#[test]
fn m2_bill_before_opened_at_is_refused_even_inside_the_ignored_band() {
    let f = fx();
    let m = medicine(&f, "Early", "TABLET", 0, false);
    stock(&f, m, &[("E-1", "12/28", 100, 0, 1_000, 2_000)]);
    let c = staff(&f, "m2early", SELL_RET);
    open(&f, &c);
    // 5 min behind: the 10-minute band ignores it, but it is still earlier than opened_at.
    let e = bill_at(&f, &c, m, "2026-12-07 09:55:00").expect_err("before opened_at");
    assert!(e.to_string().contains(BEFORE_SHIFT), "{e}");
    assert_eq!(invoices(&f), 0);
    // Exactly at opened_at is not earlier: accepted.
    bill_at(&f, &c, m, OPENED).expect("at opened_at");
}

#[test]
fn m2_owner_is_bound_by_opened_at_too() {
    let f = fx();
    let m = medicine(&f, "OwnerEarly", "TABLET", 0, false);
    stock(&f, m, &[("OE-1", "12/28", 100, 0, 1_000, 2_000)]);
    open(&f, &f.owner);
    let e = bill_at(&f, &f.owner, m, "2026-12-07 09:00:00").expect_err("owner bill before opened_at");
    assert!(e.to_string().contains(BEFORE_SHIFT), "{e}");
}

#[test]
fn m2_customer_return_before_opened_at_is_refused() {
    let f = fx();
    let m = medicine(&f, "RetEarly", "TABLET", 0, false);
    stock(&f, m, &[("RE-1", "12/28", 100, 0, 1_000, 2_000)]);
    let c = staff(&f, "m2ret", SELL_RET);
    open(&f, &c);
    f.clock.set("2026-12-07 10:30:00");
    let inv = sell(&f, &c, sale(vec![line(m, 2)])).unwrap();
    let item: i64 = q(&f, "SELECT id FROM sales_items");
    let input = CustomerReturnInput {
        invoice_ref: inv.invoice_number.clone(),
        lines: vec![ReturnLine {
            sales_item_id: item,
            returned_ea: 1,
        }],
        refund_mode: "CASH".into(),
        owner_pin: String::new(),
    };
    f.clock.set("2026-12-07 09:30:00"); // 1 h back: WARNING band, and before the shift opened
    let e = custret::post(&f.ctx, &c, &input, &f.now()).expect_err("return before opened_at");
    assert!(e.to_string().contains(BEFORE_SHIFT), "{e}");
    assert_eq!(q(&f, "SELECT count(*) FROM customer_returns"), 0);
    f.clock.set("2026-12-07 10:45:00");
    // F1: a cash refund on the cashier's own bill needs the Owner PIN.
    let input = CustomerReturnInput {
        owner_pin: crate::tests_stage2::OWNER_PIN.into(),
        ..input
    };
    custret::post(&f.ctx, &c, &input, &f.now()).expect("the same return at a time inside the shift is accepted");
}

fn voucher(kind: &str, channel: &str) -> VoucherInput {
    serde_json::from_value(serde_json::json!({
        "kind": kind, "expenseCategory": "Tea", "paymentChannel": channel, "amountPaisa": 1_000, "ownerPin": "",
    }))
    .unwrap()
}

#[test]
fn m2_voucher_before_opened_at_is_refused() {
    let f = fx();
    open(&f, &f.owner);
    f.clock.set("2026-12-07 08:00:00");
    let e = finance::post_voucher(&f.ctx, &f.owner, &voucher("EXPENSE", "CASH"), &f.now()).expect_err("voucher before opened_at");
    assert!(e.to_string().contains(BEFORE_SHIFT), "{e}");
    assert_eq!(q(&f, "SELECT count(*) FROM ledger_vouchers"), 0);
    f.clock.set("2026-12-07 10:05:00");
    finance::post_voucher(&f.ctx, &f.owner, &voucher("EXPENSE", "CASH"), &f.now()).expect("inside the shift");
}

#[test]
fn m2_cashier_expense_before_opened_at_is_refused_before_the_pin_step() {
    let f = fx();
    let c = staff(&f, "m2exp", SELL_RET);
    open(&f, &c);
    f.clock.set("2026-12-07 08:00:00");
    let mut v = voucher("EXPENSE", "CASH");
    v.owner_pin = crate::tests_stage2::OWNER_PIN.into();
    let e = finance::post_voucher(&f.ctx, &c, &v, &f.now()).expect_err("before opened_at");
    assert!(e.to_string().contains(BEFORE_SHIFT), "{e}");
    assert_eq!(
        q(&f, "SELECT count(*) FROM audit_log WHERE event_type = 'OWNER_APPROVAL'"),
        0,
        "no PIN step ran"
    );
}

// ---- bands (behaviour unchanged) -------------------------------------------------------------------------------

#[test]
fn m2_band_599s_back_is_ignored() {
    let (f, c, m) = banded();
    bill_at(&f, &c, m, "2026-12-09 11:50:01").expect("599 s back");
    assert_eq!(clock_state(&f), "OK");
    assert_eq!(warnings(&f), 0);
    assert_eq!(f.ctx.status_at(&f.now()).clock_state, "OK");
}

#[test]
fn m2_band_exactly_600s_back_is_still_ignored() {
    let (f, c, m) = banded();
    bill_at(&f, &c, m, "2026-12-09 11:50:00").expect("600 s back");
    assert_eq!(clock_state(&f), "OK");
    assert_eq!(warnings(&f), 0);
}

#[test]
fn m2_band_601s_back_warns_and_keeps_selling() {
    let (f, c, m) = banded();
    bill_at(&f, &c, m, "2026-12-09 11:49:59").expect("601 s back still posts");
    assert_eq!(clock_state(&f), "WARNING");
    assert_eq!(warnings(&f), 1);
    assert_eq!(f.ctx.status_at(&f.now()).clock_state, "WARNING");
    assert!(f.ctx.status_at(&f.now()).posting_allowed);
}

#[test]
fn m2_band_exactly_24h_back_warns_and_keeps_selling() {
    let (f, c, m) = banded();
    bill_at(&f, &c, m, "2026-12-08 12:00:00").expect("exactly 24 h back still posts");
    assert_eq!(clock_state(&f), "WARNING");
    assert_eq!(warnings(&f), 1);
}

#[test]
fn m2_band_24h_and_1s_back_is_refused_exactly_as_before() {
    let (f, c, m) = banded();
    let n = invoices(&f);
    let e = bill_at(&f, &c, m, "2026-12-08 11:59:59").expect_err("over 24 h");
    assert!(matches!(e, CoreError::PostingBlocked(_)), "{e:?}");
    assert!(
        e.to_string()
            .contains("more than 24 hours behind the last posting (2026-12-09 12:00:00 UTC)"),
        "{e}"
    );
    assert_eq!(invoices(&f), n);
    assert_eq!(warnings(&f), 0, "the refusal writes nothing");
    assert_eq!(clock_state(&f), "OK");
}

// ---- one audit row per state change; recovery as the existing code defines it ------------------------------------

#[test]
fn m2_repeated_bills_in_warning_do_not_repeat_the_audit_row() {
    let (f, c, m) = banded();
    for ts in [
        "2026-12-09 10:00:00",
        "2026-12-09 10:01:00",
        "2026-12-09 10:02:00",
        "2026-12-09 09:00:00",
    ] {
        bill_at(&f, &c, m, ts).expect("posts in the warning window");
    }
    assert_eq!(clock_state(&f), "WARNING");
    assert_eq!(warnings(&f), 1, "one row for the state change, none per bill");
    let v = verifier::verify(&f.ctx.conn, &f.ctx.env.chain_key).unwrap();
    assert!(v.ok, "{:?}", v.issues);
}

#[test]
fn m2_audit_row_carries_the_same_text_as_the_boot_path() {
    let (f, c, m) = banded();
    bill_at(&f, &c, m, "2026-12-09 10:00:00").unwrap();
    let d: String = f
        .ctx
        .conn
        .query_row("SELECT details FROM audit_log WHERE event_type = 'CLOCK_WARNING'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(d, format!("highest {HIGH} now 2026-12-09 10:00:00"));
}

/// Describes recovery exactly as `clock::evaluate` / `clock::apply` already define it (no new rule):
/// the screen follows `evaluate` live; the STORED state is rewritten by `clock::apply` (boot) when the clock is
/// ahead of the highest timestamp again; LOCKED stays LOCKED until the vendor-token unlock.
#[test]
fn m2_recovery_follows_the_existing_evaluate_and_apply_rules() {
    let (f, c, m) = banded();
    bill_at(&f, &c, m, "2026-12-09 10:00:00").unwrap();
    assert_eq!(clock_state(&f), "WARNING");
    // Clock corrected (ahead of the highest again): the live status clears; a bill does not rewrite the stored state.
    f.clock.set("2026-12-09 12:30:00");
    assert_eq!(f.ctx.status_at(&f.now()).clock_state, "OK");
    sell(&f, &c, sale(vec![line(m, 1)])).unwrap();
    assert_eq!(
        clock_state(&f),
        "WARNING",
        "only boot-time clock::apply rewrites the stored state (existing rule)"
    );
    assert_eq!(warnings(&f), 1);
    let check = clock::apply(&f.ctx.conn, &f.now(), None).unwrap();
    assert_eq!((check.previous, check.state), (ClockState::Warning, ClockState::Ok));
    assert!(check.changed());
    assert_eq!(clock_state(&f), "OK");
    // LOCKED is sticky for evaluate, whatever the clock says.
    let l = clock::evaluate("2026-12-10 00:00:00", HIGH, ClockState::Locked).unwrap();
    assert_eq!(l.state, ClockState::Locked);
}
