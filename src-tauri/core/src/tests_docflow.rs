//! SAP-grade item 4: document flow. Real documents through the real posting paths, then the read-only flow from each
//! kind of start document, with the view rules checked in Rust (a hidden document is only counted, never shown, and
//! the walk does not continue through it). The flow writes nothing.
use crate::custret::{self, CustomerReturnInput, ReturnLine};
use crate::docflow::{self, DocFlow};
use crate::finance::{self, VoucherInput};
use crate::returns::{self, ReturnLineInput};
use crate::tests_stage2::{fx, Fx, OWNER_PIN};
use crate::tests_stage4::{line, medicine, open, q, sale, sell, staff, stock};
use crate::CoreError;

fn tags(f: &DocFlow) -> Vec<String> {
    let mut v: Vec<String> = f.nodes.iter().map(|n| format!("{}:{}", n.kind, n.number)).collect();
    v.sort();
    v
}

fn links(f: &DocFlow) -> Vec<String> {
    f.links.iter().map(|l| format!("{} -> {}", l.from, l.to)).collect()
}

struct Docs {
    po: String,
    grn: String,
    gate_pass: String,
    inv: String,
    ret: String,
    spv: String,
}

fn docs(f: &Fx) -> Docs {
    let m = medicine(f, "Flowcillin", "TABLET", 0, false);
    let batches = stock(f, m, &[("FL1", "12/28", 100, 0, 1_000, 1_500)]);
    let grn: String = f
        .ctx
        .conn
        .query_row("SELECT grn_number FROM grns ORDER BY id DESC LIMIT 1", [], |r| r.get(0))
        .unwrap();
    let po: String = f
        .ctx
        .conn
        .query_row(
            "SELECT p.po_number FROM grns g JOIN purchase_orders p ON p.id = g.po_id WHERE g.grn_number = ?1",
            [&grn],
            |r| r.get(0),
        )
        .unwrap();
    let gate_pass = returns::post_supplier_return(
        &f.ctx,
        &f.owner,
        &grn,
        &[ReturnLineInput {
            batch_id: batches[0],
            returned_ea: 5,
        }],
        "",
        &f.now(),
    )
    .unwrap()
    .gate_pass_number;
    open(f, &f.owner);
    let s = sell(f, &f.owner, sale(vec![line(m, 4)])).unwrap();
    let item = q(f, &format!("SELECT id FROM sales_items WHERE invoice_id = {}", s.invoice_id));
    let ret = custret::post(
        &f.ctx,
        &f.owner,
        &CustomerReturnInput {
            invoice_ref: s.invoice_number.clone(),
            lines: vec![ReturnLine {
                sales_item_id: item,
                returned_ea: 1,
            }],
            refund_mode: "CASH".into(),
            owner_pin: OWNER_PIN.into(),
        },
        &f.now(),
    )
    .unwrap()
    .return_number;
    let sup = q(f, "SELECT supplier_id FROM grns ORDER BY id DESC LIMIT 1");
    let spv = finance::post_voucher(
        &f.ctx,
        &f.owner,
        &VoucherInput {
            kind: "SPV".into(),
            party_id: Some(sup),
            expense_category: String::new(),
            payment_channel: "BANK_ONLINE".into(),
            amount_paisa: 10_000,
            notes: String::new(),
            owner_pin: String::new(),
        },
        &f.now(),
    )
    .unwrap()
    .voucher_number;
    Docs {
        po,
        grn,
        gate_pass,
        inv: s.invoice_number,
        ret,
        spv,
    }
}

/// Every table a posting writes to: the flow must leave all of them unchanged.
fn fingerprint(f: &Fx) -> Vec<i64> {
    [
        "audit_log",
        "stock_movements",
        "sales_invoices",
        "customer_returns",
        "grns",
        "purchase_orders",
        "ledger_vouchers",
        "party_ledger_entries",
        "supplier_returns",
    ]
    .iter()
    .map(|t| q(f, &format!("SELECT count(*) FROM {t}")))
    .collect()
}

#[test]
fn docflow_links_po_grn_return_invoice_and_return_for_the_owner() {
    let f = fx();
    let d = docs(&f);
    let before = fingerprint(&f);

    let from_po = docflow::related(&f.ctx, &f.owner, "PO", &d.po).unwrap();
    assert_eq!(
        tags(&from_po),
        vec![
            format!("GRN:{}", d.grn),
            format!("PAYMENT:{}", d.spv),
            format!("PO:{}", d.po),
            format!("SUPPLIER_RETURN:{}", d.gate_pass)
        ]
    );
    // EA-11: the supplier payment is matched to the GRN it pays, so it is linked.
    assert_eq!(
        links(&from_po),
        vec![
            format!("GRN:{} -> PAYMENT:{}", d.grn, d.spv),
            format!("GRN:{} -> SUPPLIER_RETURN:{}", d.grn, d.gate_pass),
            format!("PO:{} -> GRN:{}", d.po, d.grn)
        ]
    );
    assert_eq!(from_po.nodes.iter().filter(|n| n.is_start).count(), 1);
    assert!(from_po.nodes[0].is_start && from_po.nodes[0].kind == "PO");
    assert_eq!((from_po.hidden, from_po.truncated), (0, false));

    // The same flow from the GRN and from the gate pass.
    assert_eq!(tags(&docflow::related(&f.ctx, &f.owner, "GRN", &d.grn).unwrap()), tags(&from_po));
    assert_eq!(
        tags(&docflow::related(&f.ctx, &f.owner, "SUPPLIER_RETURN", &d.gate_pass).unwrap()),
        tags(&from_po)
    );

    let from_inv = docflow::related(&f.ctx, &f.owner, "INVOICE", &d.inv).unwrap();
    assert_eq!(
        tags(&from_inv),
        vec![format!("CUSTOMER_RETURN:{}", d.ret), format!("INVOICE:{}", d.inv)]
    );
    assert_eq!(links(&from_inv), vec![format!("INVOICE:{} -> CUSTOMER_RETURN:{}", d.inv, d.ret)]);
    assert_eq!(
        tags(&docflow::related(&f.ctx, &f.owner, "CUSTOMER_RETURN", &d.ret).unwrap()),
        tags(&from_inv)
    );

    // EA-11: a supplier payment is matched to the oldest open GRN, so from the payment the same flow is shown.
    let pay = docflow::related(&f.ctx, &f.owner, "PAYMENT", &d.spv).unwrap();
    assert_eq!(tags(&pay), tags(&from_po));
    let node = pay.nodes.iter().find(|n| n.is_start).unwrap();
    assert_eq!((node.kind.as_str(), node.number.as_str()), ("PAYMENT", d.spv.as_str()));
    assert_eq!(node.detail, "SPV_SUPPLIER_PAYMENT");
    assert_eq!(node.amount_paisa, Some(10_000));

    // Read-only: nothing was written by any of the calls above.
    assert_eq!(fingerprint(&f), before);
}

#[test]
fn docflow_checks_rights_in_rust_and_never_walks_through_a_hidden_document() {
    let f = fx();
    let d = docs(&f);
    // GRN clerk: sees GRNs, POs and gate passes; not sales or the Owner's supplier payment.
    let clerk = staff(&f, "clerk", r#"{"tm_grn":true}"#);
    let fl = docflow::related(&f.ctx, &clerk, "GRN", &d.grn).unwrap();
    assert_eq!(fl.nodes.len(), 3);
    assert!(matches!(
        docflow::related(&f.ctx, &clerk, "INVOICE", &d.inv),
        Err(CoreError::Forbidden(_))
    ));
    assert!(matches!(
        docflow::related(&f.ctx, &clerk, "PAYMENT", &d.spv),
        Err(CoreError::Forbidden(_))
    ));

    // A buyer with only tp_create_po sees the PO; the GRN behind it is hidden, so the gate pass behind the GRN is
    // neither shown nor counted (the walk stops at the hidden GRN).
    let buyer = staff(&f, "buyer", r#"{"tp_create_po":true}"#);
    let fl = docflow::related(&f.ctx, &buyer, "PO", &d.po).unwrap();
    assert_eq!(tags(&fl), vec![format!("PO:{}", d.po)]);
    assert_eq!(fl.hidden, 1);
    assert!(fl.links.is_empty(), "no link may name a hidden document");

    // A seller without the view-sales right: only their own bill while its shift is open; the Owner's bill is refused.
    let seller = staff(&f, "seller", r#"{"pos_sale":true}"#);
    assert!(matches!(
        docflow::related(&f.ctx, &seller, "INVOICE", &d.inv),
        Err(CoreError::Forbidden(_))
    ));
    crate::tests_stage4::hand_over(&f, &f.owner);
    open(&f, &seller);
    let own = sell(&f, &seller, sale(vec![line(q(&f, "SELECT min(id) FROM medicines"), 1)])).unwrap();
    let fl = docflow::related(&f.ctx, &seller, "INVOICE", &own.invoice_number).unwrap();
    assert_eq!(tags(&fl), vec![format!("INVOICE:{}", own.invoice_number)]);

    // A viewer with tx_view_sales sees every bill and its returns.
    let viewer = staff(&f, "viewer", r#"{"pos_sale":true,"tx_view_sales":true}"#);
    assert_eq!(docflow::related(&f.ctx, &viewer, "INVOICE", &d.inv).unwrap().nodes.len(), 2);
}

#[test]
fn docflow_refuses_unknown_kinds_and_numbers() {
    let f = fx();
    assert!(matches!(
        docflow::related(&f.ctx, &f.owner, "INVOICE", "INV-999999"),
        Err(CoreError::Invalid(m)) if m.contains("not found")
    ));
    assert!(matches!(
        docflow::related(&f.ctx, &f.owner, "SHIFT", "1"),
        Err(CoreError::Invalid(_))
    ));
    // The opening-stock import PO is internal and never a start document.
    assert!(docflow::related(&f.ctx, &f.owner, "PO", "' OR 1=1 --").is_err());
}
