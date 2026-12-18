//! F3 (PRINCIPLES_GAP_REPORT section c, P7): reprint scope. A user without `tx_view_sales` may reprint only invoices
//! of their own open shift (the same bills TS04 lists for them); the Owner and `tx_view_sales` users may reprint any.
use crate::pos;
use crate::tests_stage2::fx;
use crate::tests_stage4::{line, medicine, open, q, sale, sell, staff, stock};
use crate::CoreError;

fn reprints(f: &crate::tests_stage2::Fx) -> i64 {
    q(f, "SELECT count(*) FROM receipt_reprints")
}

#[test]
fn f3_a_cashier_reprints_only_their_own_open_shift_bills() {
    let f = fx();
    let m = medicine(&f, "Printol", "TABLET", 0, false);
    stock(&f, m, &[("PR-1", "12/28", 50, 0, 100, 1_000)]);
    let a = staff(&f, "casha", r#"{"pos_sale":true}"#);
    let b = staff(&f, "cashb", r#"{"pos_sale":true}"#);
    let viewer = staff(&f, "viewer", r#"{"pos_sale":true,"tx_view_sales":true}"#);
    // EA-08: one drawer, one shift: cashier B's shift is closed before cashier A opens.
    open(&f, &b);
    let other = sell(&f, &b, sale(vec![line(m, 1)])).unwrap().invoice_number;
    crate::tests_stage4::hand_over(&f, &b);
    open(&f, &a);
    let own = sell(&f, &a, sale(vec![line(m, 1)])).unwrap().invoice_number;

    // Own open shift: allowed and logged.
    pos::receipt_for(&f.ctx, &a, &own, true, &f.now()).unwrap();
    assert_eq!(reprints(&f), 1);
    // Another cashier's bill: refused, nothing logged.
    let e = pos::receipt_for(&f.ctx, &a, &other, true, &f.now()).unwrap_err();
    assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    assert_eq!(reprints(&f), 1);

    // After cashier A closes the shift, even their own bill is out of scope.
    crate::shift::close(&f.ctx, &a, &crate::shift::CloseInput::default(), &f.now()).unwrap();
    assert!(matches!(
        pos::receipt_for(&f.ctx, &a, &own, true, &f.now()),
        Err(CoreError::Forbidden(_))
    ));
    // A new shift does not bring the old bill back.
    open(&f, &a);
    assert!(matches!(
        pos::receipt_for(&f.ctx, &a, &own, true, &f.now()),
        Err(CoreError::Forbidden(_))
    ));

    // The Owner and a tx_view_sales user may reprint any bill.
    pos::receipt_for(&f.ctx, &f.owner, &own, true, &f.now()).unwrap();
    pos::receipt_for(&f.ctx, &viewer, &other, true, &f.now()).unwrap();
    assert_eq!(reprints(&f), 3);
}
