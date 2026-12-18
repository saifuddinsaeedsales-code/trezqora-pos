//! Capsule Round (8 Dec 2026): tests written before the fixes/features they cover (red first, then green).
//! CP-05 credit limit path, CP-07 TS04 invoice list + reprint, CP-08 TF04 sales/margin/tax report,
//! CP-09 Dashboard KPIs, and the permission matrix of the new read commands. Synthetic data only.
use crate::customers::{self, CustomerInput};
use crate::finance::{self, VoucherInput};
use crate::pos::{self, PaymentInput};
use crate::reports::{self, InvoiceFilter};
use crate::tests_stage2::{fx, Fx};
use crate::tests_stage4::{healthy, line, medicine, open, q, sale, sell, staff, stock};
use crate::CoreError;

fn pays(legs: &[(&str, i64)]) -> Vec<PaymentInput> {
    legs.iter()
        .map(|(c, a)| PaymentInput {
            channel: (*c).into(),
            amount_paisa: *a,
        })
        .collect()
}

/// One medicine with a paid batch (cost Rs 1.00, MRP Rs 2.00) and a FOC batch, shift open for the Owner.
fn shop() -> (Fx, i64) {
    let f = fx();
    let m = medicine(&f, "CAPS-Testamol", "TABLET", 0, false);
    stock(&f, m, &[("CAP-1", "12/29", 100, 10, 100, 200)]);
    open(&f, &f.owner);
    (f, m)
}

fn new_customer(f: &Fx, u: &crate::auth::AuthUser, limit: i64) -> customers::Customer {
    customers::create(
        &f.ctx,
        u,
        &CustomerInput {
            name: "CAPS Customer (synthetic)".into(),
            phone: "03001112222".into(),
            cnic: String::new(),
            credit_limit_paisa: limit,
        },
        &f.now(),
    )
    .unwrap()
}

#[test]
fn cp05_new_customer_has_zero_limit_until_the_owner_sets_one() {
    let (f, m) = shop();
    let cashier = staff(&f, "cap.cash", r#"{"pos_sale":true}"#);
    let c = new_customer(&f, &cashier, 0);
    let mut s = sale(vec![line(m, 5)]);
    s.customer_id = Some(c.id);
    s.payments = pays(&[("CREDIT", 1_000)]);
    let e = pos::post_sale(&f.ctx, &f.owner, &s, &f.now()).unwrap_err();
    assert!(e.to_string().contains("credit limit"), "{e}");
    // A cashier cannot raise it; the Owner can (the UI path added in TF02 / POS new customer).
    assert!(customers::set_credit_limit(&f.ctx, &cashier, c.id, 5_000, &f.now()).is_err());
    customers::set_credit_limit(&f.ctx, &f.owner, c.id, 5_000, &f.now()).unwrap();
    let r = pos::post_sale(&f.ctx, &f.owner, &s, &f.now()).unwrap();
    assert_eq!(r.grand_total_paisa, 1_000);
    assert_eq!(q(&f, "SELECT count(*) FROM audit_log WHERE event_type = 'CREDIT_LIMIT_SET'"), 1);
    healthy(&f);
}

#[test]
fn cp07_invoice_list_search_and_reprint_is_logged() {
    let (f, m) = shop();
    let a = sell(&f, &f.owner, sale(vec![line(m, 3)])).unwrap();
    let b = sell(&f, &f.owner, sale(vec![line(m, 4)])).unwrap();
    let all = reports::invoice_list(&f.ctx, &f.owner, &InvoiceFilter::default(), &f.now()).unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].invoice_number, b.invoice_number, "newest first");
    assert_eq!(all[0].grand_total_paisa, 800);
    let one = reports::invoice_list(
        &f.ctx,
        &f.owner,
        &InvoiceFilter {
            text: a.invoice_number.to_lowercase(),
            ..Default::default()
        },
        &f.now(),
    )
    .unwrap();
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].items_ea, 3);
    // Reprint: marked on the slip, a receipt_reprints row and an audit row; the list counts it.
    let r = pos::receipt_for(&f.ctx, &f.owner, &a.invoice_number, true, &f.now()).unwrap();
    assert!(r.lines.iter().any(|l| l.text.contains("REPRINT")));
    let again = reports::invoice_list(
        &f.ctx,
        &f.owner,
        &InvoiceFilter {
            text: a.invoice_number.clone(),
            ..Default::default()
        },
        &f.now(),
    )
    .unwrap();
    assert_eq!(again[0].reprints, 1);
    assert_eq!(q(&f, "SELECT count(*) FROM audit_log WHERE event_type = 'RECEIPT_REPRINT'"), 1);
    healthy(&f);
}

#[test]
fn cp07_cashier_without_sales_view_sees_only_own_open_shift_and_no_right_is_refused() {
    let (f, m) = shop();
    sell(&f, &f.owner, sale(vec![line(m, 2)])).unwrap();
    let cashier = staff(&f, "cap.c2", r#"{"pos_sale":true}"#);
    crate::tests_stage4::hand_over(&f, &f.owner);
    open(&f, &cashier);
    sell(&f, &cashier, sale(vec![line(m, 1)])).unwrap();
    let mine = reports::invoice_list(&f.ctx, &cashier, &InvoiceFilter::default(), &f.now()).unwrap();
    assert_eq!(mine.len(), 1, "a blind cashier lists only the bills of their own open shift");
    let nobody = staff(&f, "cap.none", r#"{"ti_view_stock":true}"#);
    assert!(reports::invoice_list(&f.ctx, &nobody, &InvoiceFilter::default(), &f.now()).is_err());
}

#[test]
fn cp08_sales_report_totals_channels_returns_and_owner_only_margin() {
    let (f, m) = shop();
    let cust = new_customer(&f, &f.owner, 100_000);
    // Bill 1: 10 EA cash = Rs 20.00. Bill 2: 5 EA split 4.00 card + 6.00 credit.
    let b1 = sell(&f, &f.owner, sale(vec![line(m, 10)])).unwrap();
    let mut s2 = sale(vec![line(m, 5)]);
    s2.customer_id = Some(cust.id);
    s2.payments = pays(&[("CARD", 400), ("CREDIT", 600)]);
    pos::post_sale(&f.ctx, &f.owner, &s2, &f.now()).unwrap();
    // Return 2 EA of bill 1 in cash: refund Rs 4.00.
    let inv = crate::custret::lookup(&f.ctx, &f.owner, &b1.invoice_number).unwrap();
    crate::custret::post(
        &f.ctx,
        &f.owner,
        &crate::custret::CustomerReturnInput {
            invoice_ref: b1.invoice_number.clone(),
            lines: vec![crate::custret::ReturnLine {
                sales_item_id: inv.items[0].sales_item_id,
                returned_ea: 2,
            }],
            refund_mode: "CASH".into(),
            owner_pin: crate::tests_stage2::OWNER_PIN.into(),
        },
        &f.now(),
    )
    .unwrap();
    let today = crate::expiry::local_today(&f.ctx.conn, &f.now()).unwrap();
    let r = reports::sales_report(&f.ctx, &f.owner, &today, &today, &f.now()).unwrap();
    assert_eq!(r.days.len(), 1);
    let t = &r.total;
    assert_eq!(t.bills, 2);
    assert_eq!(t.sales_paisa, 3_000);
    assert_eq!(
        (t.cash_paisa, t.card_paisa, t.bank_online_paisa, t.credit_paisa),
        (2_000, 400, 0, 600)
    );
    assert_eq!(t.cash_paisa + t.card_paisa + t.bank_online_paisa + t.credit_paisa, t.sales_paisa);
    assert_eq!((t.returns, t.returns_paisa, t.net_paisa), (1, 400, 2_600));
    // FEFO sells the paid batch before FOC at the same expiry: 13 EA net at Rs 1.00 cost.
    assert_eq!(t.cost_paisa, Some(1_300));
    assert_eq!(t.margin_paisa, Some(1_300));
    // Sales view without Owner: totals yes, cost and margin never.
    let viewer = staff(&f, "cap.view", r#"{"pos_sale":true,"tx_view_sales":true}"#);
    let v = reports::sales_report(&f.ctx, &viewer, &today, &today, &f.now()).unwrap();
    assert_eq!(v.total.sales_paisa, 3_000);
    assert_eq!((v.total.cost_paisa, v.total.margin_paisa), (None, None));
    let blind = staff(&f, "cap.blind", r#"{"pos_sale":true}"#);
    assert!(reports::sales_report(&f.ctx, &blind, &today, &today, &f.now()).is_err());
    assert!(
        reports::sales_report(&f.ctx, &f.owner, &today, "2020-01-01", &f.now()).is_err(),
        "from after to"
    );
    healthy(&f);
}

#[test]
fn cp09_dashboard_kpis_are_permission_checked_and_match_the_report() {
    let (f, m) = shop();
    sell(&f, &f.owner, sale(vec![line(m, 10)])).unwrap();
    finance::post_voucher(
        &f.ctx,
        &f.owner,
        &VoucherInput {
            kind: "EXPENSE".into(),
            party_id: None,
            expense_category: "Tea".into(),
            payment_channel: "CASH".into(),
            amount_paisa: 300,
            notes: String::new(),
            owner_pin: String::new(),
        },
        &f.now(),
    )
    .unwrap();
    let d = reports::dashboard(&f.ctx, &f.owner, &f.now()).unwrap();
    assert_eq!((d.bills_today, d.sales_today_paisa, d.credit_today_paisa), (1, 2_000, 0));
    assert_eq!(d.paid_today_paisa, 2_000);
    assert_eq!(d.week.len(), 7);
    let last = d.week.last().unwrap();
    assert_eq!((last.sales_paisa, last.expenses_paisa), (2_000, 300));
    let blind = staff(&f, "cap.dash", r#"{"pos_sale":true}"#);
    assert!(reports::dashboard(&f.ctx, &blind, &f.now()).is_err());
}

#[test]
fn capsule_commands_refuse_a_cashier_one_by_one() {
    // Every command added or given a screen in the Capsule Round, called as a Cashier without the right.
    let f = fx();
    let now = f.now();
    let none = staff(&f, "norights", "{}");
    let seller = staff(&f, "seller", r#"{"pos_sale":true}"#);
    let forbidden = |what: &str, r: crate::Result<()>| assert!(matches!(r, Err(CoreError::Forbidden(_))), "{what}: {r:?}");
    forbidden(
        "rpt_invoices",
        reports::invoice_list(&f.ctx, &none, &InvoiceFilter::default(), &now).map(|_| ()),
    );
    forbidden(
        "rpt_sales",
        reports::sales_report(&f.ctx, &seller, "2026-12-01", "2026-12-07", &now).map(|_| ()),
    );
    forbidden("rpt_dashboard", reports::dashboard(&f.ctx, &seller, &now).map(|_| ()));
    let c = customers::create(
        &f.ctx,
        &f.owner,
        &CustomerInput {
            name: "DEMO Limit".into(),
            phone: "03009998877".into(),
            cnic: String::new(),
            credit_limit_paisa: 0,
        },
        &now,
    )
    .unwrap();
    forbidden(
        "cust_set_limit",
        customers::set_credit_limit(&f.ctx, &seller, c.id, 100, &now).map(|_| ()),
    );
    assert_eq!(customers::get(&f.ctx.conn, c.id).unwrap().credit_limit_paisa, 0);
    // apply_renewal is gated by the session (Owner only); a locked session refuses everything.
    let mut s = crate::session::Session::new();
    s.login(seller.clone());
    assert!(s.require_owner().is_err(), "apply_renewal needs the Owner");
    s.lock();
    assert!(s.require_user().is_err(), "a locked session runs no command");
}
