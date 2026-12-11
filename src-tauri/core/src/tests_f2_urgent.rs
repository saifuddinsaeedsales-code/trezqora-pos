//! F2 (PRINCIPLES_GAP_REPORT section c, P7): an urgent receive creates and approves an `URGENT_AUTO` PO. When the
//! receiver is not the Owner, that approval needs the Owner PIN (checked in Rust, in its own step, audit-logged), so a
//! `tm_grn` cashier can no longer approve their own PO and type their own MRP alone.
//! Inputs are built from JSON exactly as the screen sends them over IPC (`ownerPin`), so the contract is tested too.
use crate::grn::{self, UrgentInput};
use crate::tests_stage2::{fx, Fx, OWNER_PIN};
use crate::tests_stage4::{medicine, q, staff, stock};
use crate::CoreError;

fn urgent(sup: i64, mid: i64, pin: &str) -> UrgentInput {
    serde_json::from_value(serde_json::json!({
        "supplierId": sup,
        "supplierInvoiceNo": "LOCAL-9",
        "lines": [{
            "medicineId": mid, "batchNumber": "URG-1", "expiry": "12/28",
            "receivedEa": 10, "receivedFocEa": 0, "costPerEaPaisa": 500, "mrpPerEaPaisa": 9_900
        }],
        "ownerPin": pin,
    }))
    .unwrap()
}

fn setup(f: &Fx) -> (i64, i64) {
    let m = medicine(f, "Urgentol", "TABLET", 0, false);
    // Creates the supplier "Dist" (and a normal GRN, which is not counted below).
    stock(f, m, &[("NORMAL-1", "12/28", 1, 0, 100, 200)]);
    (q(f, "SELECT id FROM suppliers WHERE name = 'Dist'"), m)
}

fn urgent_pos(f: &Fx) -> i64 {
    q(f, "SELECT count(*) FROM purchase_orders WHERE po_type = 'URGENT_AUTO'")
}

#[test]
fn f2_a_non_owner_urgent_receive_without_the_owner_pin_is_refused_and_posts_nothing() {
    let f = fx();
    let (sup, m) = setup(&f);
    let clerk = staff(&f, "grnclerk", r#"{"tm_grn":true}"#);
    let e = grn::post_urgent(&f.ctx, &clerk, &urgent(sup, m, ""), &f.now()).unwrap_err();
    assert!(e.to_string().contains("Owner PIN"), "{e}");
    assert_eq!(urgent_pos(&f), 0);
    assert_eq!(q(&f, "SELECT count(*) FROM stock_batches WHERE batch_number = 'URG-1'"), 0);
}

#[test]
fn f2_a_wrong_owner_pin_is_refused_and_the_failed_attempt_is_kept() {
    let f = fx();
    let (sup, m) = setup(&f);
    let clerk = staff(&f, "grnclerk", r#"{"tm_grn":true}"#);
    let e = grn::post_urgent(&f.ctx, &clerk, &urgent(sup, m, "999999"), &f.now()).unwrap_err();
    assert!(matches!(e, CoreError::Auth(_)), "{e:?}");
    assert_eq!(urgent_pos(&f), 0);
    assert_eq!(q(&f, "SELECT failed_attempts FROM users WHERE role = 'OWNER'"), 1);
}

#[test]
fn f2_with_the_owner_pin_the_po_is_approved_by_the_owner_and_audited() {
    let f = fx();
    let (sup, m) = setup(&f);
    let clerk = staff(&f, "grnclerk", r#"{"tm_grn":true}"#);
    grn::post_urgent(&f.ctx, &clerk, &urgent(sup, m, OWNER_PIN), &f.now()).unwrap();
    assert_eq!(urgent_pos(&f), 1);
    let (created, approved): (i64, i64) = f
        .ctx
        .conn
        .query_row(
            "SELECT created_by, approved_by FROM purchase_orders WHERE po_type = 'URGENT_AUTO'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((created, approved), (clerk.id, f.owner.id));
    assert_eq!(
        q(
            &f,
            "SELECT count(*) FROM audit_log WHERE event_type = 'OWNER_APPROVAL' AND details = 'URGENT_PO'"
        ),
        1
    );
}

#[test]
fn f2_the_owner_receives_urgent_stock_without_a_pin_as_before() {
    let f = fx();
    let (sup, m) = setup(&f);
    grn::post_urgent(&f.ctx, &f.owner, &urgent(sup, m, ""), &f.now()).unwrap();
    assert_eq!(
        q(&f, "SELECT approved_by FROM purchase_orders WHERE po_type = 'URGENT_AUTO'"),
        f.owner.id
    );
}
