//! F1 (Owner decision 11 Dec 2026, PRINCIPLES_GAP_REPORT section c, P7): a non-Owner who returns an invoice they billed
//! themselves with a CASH refund needs the Owner PIN, even with `pos_return`. Checked in Rust, audit-logged
//! (`OWNER_APPROVAL`, action `CUSTOMER_RETURN_OWN_CASH`). Other returns keep the Stage 4 rule.
//! Inputs are built from JSON exactly as the screen sends them over IPC (`ownerPin`), so the contract is tested too.
use crate::custret::{self, CustomerReturnInput};
use crate::tests_stage2::{fx, Fx, OWNER_PIN};
use crate::tests_stage4::{line, medicine, open, q, sale, sell, staff, stock};
use crate::CoreError;

const RETURNER: &str = r#"{"pos_sale":true,"pos_return":true}"#;

fn ret(invoice: &str, item: i64, mode: &str, pin: &str) -> CustomerReturnInput {
    serde_json::from_value(serde_json::json!({
        "invoiceRef": invoice,
        "lines": [{"salesItemId": item, "returnedEa": 1}],
        "refundMode": mode,
        "ownerPin": pin,
    }))
    .unwrap()
}

/// (cashier, their invoice, its first line).
fn shop(f: &Fx) -> (crate::auth::AuthUser, String, i64) {
    let m = medicine(f, "Selfol", "TABLET", 0, false);
    stock(f, m, &[("SR-1", "12/28", 50, 0, 100, 1_000)]);
    let c = staff(f, "retcash", RETURNER);
    open(f, &c);
    let inv = sell(f, &c, sale(vec![line(m, 5)])).unwrap();
    let item = q(f, &format!("SELECT id FROM sales_items WHERE invoice_id = {}", inv.invoice_id));
    (c, inv.invoice_number, item)
}

fn approvals(f: &Fx) -> i64 {
    q(
        f,
        "SELECT count(*) FROM audit_log WHERE event_type = 'OWNER_APPROVAL' AND details = 'CUSTOMER_RETURN_OWN_CASH'",
    )
}

#[test]
fn f1_own_invoice_cash_refund_needs_the_owner_pin_even_with_pos_return() {
    let f = fx();
    let (c, inv, item) = shop(&f);
    let e = custret::post(&f.ctx, &c, &ret(&inv, item, "CASH", ""), &f.now()).unwrap_err();
    assert!(e.to_string().contains("Owner PIN"), "{e}");
    assert_eq!(q(&f, "SELECT count(*) FROM customer_returns"), 0);
    // A wrong PIN is refused and the failed attempt is kept.
    assert!(matches!(
        custret::post(&f.ctx, &c, &ret(&inv, item, "CASH", "999999"), &f.now()),
        Err(CoreError::Auth(_))
    ));
    assert_eq!(q(&f, "SELECT failed_attempts FROM users WHERE role = 'OWNER'"), 1);
    assert_eq!(q(&f, "SELECT count(*) FROM customer_returns"), 0);
    // With the Owner PIN: posted, approved by the Owner, and logged.
    custret::post(&f.ctx, &c, &ret(&inv, item, "CASH", OWNER_PIN), &f.now()).unwrap();
    assert_eq!(
        q(&f, "SELECT approved_by FROM customer_returns ORDER BY id DESC LIMIT 1"),
        f.owner.id
    );
    assert_eq!(approvals(&f), 1);
}

#[test]
fn f1_other_returns_keep_the_stage4_rule() {
    let f = fx();
    let (c, inv, item) = shop(&f);
    // Own invoice, refund to bank: self-approved as before.
    custret::post(&f.ctx, &c, &ret(&inv, item, "BANK_ONLINE", ""), &f.now()).unwrap();
    assert_eq!(q(&f, "SELECT approved_by FROM customer_returns ORDER BY id DESC LIMIT 1"), c.id);
    // Someone else's invoice, CASH refund: self-approved as before (the Owner decision covers own invoices only).
    let m = q(&f, "SELECT id FROM medicines WHERE brand_name = 'Selfol'");
    crate::tests_stage4::hand_over(&f, &c);
    open(&f, &f.owner);
    let other = sell(&f, &f.owner, sale(vec![line(m, 2)])).unwrap();
    let other_item = q(&f, &format!("SELECT id FROM sales_items WHERE invoice_id = {}", other.invoice_id));
    crate::tests_stage4::hand_over(&f, &f.owner);
    open(&f, &c);
    custret::post(&f.ctx, &c, &ret(&other.invoice_number, other_item, "CASH", ""), &f.now()).unwrap();
    assert_eq!(q(&f, "SELECT approved_by FROM customer_returns ORDER BY id DESC LIMIT 1"), c.id);
    assert_eq!(approvals(&f), 0);
}
