//! EA-10 (enterprise audit): the supplier invoice number is required on every GRN (PO receive and urgent receive), and
//! the same number from the same supplier is refused unless the Owner approves the repeat with the Owner PIN (audited).
//! Older GRNs (blank or repeated numbers) stay valid. All data is synthetic.
use crate::grn::{self, GrnInput, LineInput, UrgentInput, UrgentLineInput};
use crate::po::{self, PoInput, PoLineInput};
use crate::suppliers::{self, SupplierInput};
use crate::tests_stage2::{fx, Fx, OWNER_PIN};
use crate::tests_stage4::{medicine, q, staff};
use crate::CoreError;

fn supplier(f: &Fx, name: &str) -> i64 {
    suppliers::create(
        &f.ctx,
        &f.owner,
        &SupplierInput {
            name: name.into(),
            whatsapp_phone: "03001234567".into(),
            address: String::new(),
            is_active: true,
        },
        &f.now(),
    )
    .unwrap()
    .id
}

/// An approved PO for `ea` EA of `med`; returns (po id, po item id).
fn approved_po(f: &Fx, sup: i64, med: i64, ea: i64) -> (i64, i64) {
    let d = po::create_draft(
        &f.ctx,
        &f.owner,
        &PoInput {
            supplier_id: sup,
            items: vec![PoLineInput {
                medicine_id: med,
                ordered_ea: ea,
                expected_foc_ea: 0,
                expected_cost_per_ea_paisa: 100,
            }],
        },
        &f.now(),
    )
    .unwrap();
    let p = po::approve(&f.ctx, &f.owner, OWNER_PIN, d.id, &f.now()).unwrap();
    (p.id, p.items[0].id)
}

fn input(po_id: i64, item: i64, invoice: &str, batch: &str) -> GrnInput {
    GrnInput {
        po_id,
        supplier_invoice_no: invoice.into(),
        lines: vec![LineInput {
            po_item_id: item,
            batch_number: batch.into(),
            expiry: "12/28".into(),
            drap_serial: String::new(),
            received_ea: 5,
            received_foc_ea: 0,
            cost_per_ea_paisa: 100,
            mrp_per_ea_paisa: 200,
        }],
    }
}

fn grns(f: &Fx) -> i64 {
    q(f, "SELECT count(*) FROM grns")
}

#[test]
fn a_grn_without_a_supplier_invoice_number_is_refused() {
    let f = fx();
    let sup = supplier(&f, "Alpha Dist");
    let med = medicine(&f, "Invocil", "TABLET", 0, false);
    let (po_id, item) = approved_po(&f, sup, med, 20);
    for blank in ["", "   "] {
        let e = grn::post(&f.ctx, &f.owner, &input(po_id, item, blank, "IV-1"), &f.now()).unwrap_err();
        assert!(e.to_string().contains("supplier invoice number is required"), "{e}");
    }
    let urgent = UrgentInput {
        supplier_id: sup,
        supplier_invoice_no: " ".into(),
        lines: vec![UrgentLineInput {
            medicine_id: med,
            batch_number: "IV-U".into(),
            expiry: "12/28".into(),
            drap_serial: String::new(),
            received_ea: 2,
            received_foc_ea: 0,
            cost_per_ea_paisa: 100,
            mrp_per_ea_paisa: 200,
        }],
        owner_pin: String::new(),
    };
    let e = grn::post_urgent(&f.ctx, &f.owner, &urgent, &f.now()).unwrap_err();
    assert!(e.to_string().contains("supplier invoice number is required"), "{e}");
    assert_eq!(grns(&f), 0);
}

#[test]
fn a_repeated_invoice_from_the_same_supplier_needs_the_owner_pin() {
    let f = fx();
    let alpha = supplier(&f, "Alpha Dist");
    let beta = supplier(&f, "Beta Dist");
    let med = medicine(&f, "Invocil", "TABLET", 0, false);
    let (po_a, item_a) = approved_po(&f, alpha, med, 20);
    let first = grn::post(&f.ctx, &f.owner, &input(po_a, item_a, "INV-77", "IV-1"), &f.now()).unwrap();

    // The same number from another supplier is fine.
    let (po_b, item_b) = approved_po(&f, beta, med, 20);
    grn::post(&f.ctx, &f.owner, &input(po_b, item_b, "INV-77", "IV-2"), &f.now()).unwrap();
    assert_eq!(grns(&f), 2);

    // Same supplier, same number (spaces and letter case ignored): refused, nothing written, earlier GRN named.
    let cashier = staff(&f, "store1", r#"{"tm_grn":true}"#);
    let e = grn::post(&f.ctx, &cashier, &input(po_a, item_a, " inv-77 ", "IV-3"), &f.now()).unwrap_err();
    assert!(e.to_string().contains(&first.grn_number), "{e}");
    assert!(e.to_string().contains("Owner PIN"), "{e}");
    assert_eq!(grns(&f), 2);
    // The Tauri command always calls the override function; an empty PIN means "no override" and gives the same
    // refusal (the screen looks for it to show the Owner PIN box).
    let e = grn::post_with_invoice_override(&f.ctx, &cashier, &input(po_a, item_a, "INV-77", "IV-3"), "", &f.now()).unwrap_err();
    assert!(e.to_string().contains(&first.grn_number), "{e}");
    assert!(e.to_string().contains("the Owner PIN can accept the repeat"), "{e}");
    assert_eq!(grns(&f), 2);

    // A wrong Owner PIN is refused, and the failed attempt is kept.
    let e = grn::post_with_invoice_override(&f.ctx, &cashier, &input(po_a, item_a, "INV-77", "IV-3"), "000000", &f.now()).unwrap_err();
    assert!(matches!(e, CoreError::Auth(_)), "{e:?}");
    assert_eq!(q(&f, "SELECT failed_attempts FROM users WHERE id = 1"), 1);
    assert_eq!(grns(&f), 2);

    // The Owner PIN accepts the repeat; the approval and the accepted repeat are both audit-logged.
    let r = grn::post_with_invoice_override(&f.ctx, &cashier, &input(po_a, item_a, "INV-77", "IV-3"), OWNER_PIN, &f.now()).unwrap();
    assert_eq!(grns(&f), 3);
    assert_eq!(
        q(
            &f,
            "SELECT count(*) FROM audit_log WHERE event_type = 'OWNER_APPROVAL' AND details = 'GRN_DUPLICATE_INVOICE'"
        ),
        1
    );
    let accepted: String = f
        .ctx
        .conn
        .query_row(
            "SELECT details FROM audit_log WHERE event_type = 'GRN_DUPLICATE_INVOICE_ACCEPTED' AND reference_code = ?1",
            [&r.grn_number],
            |row| row.get(0),
        )
        .unwrap();
    assert!(accepted.contains("INV-77") && accepted.contains(&first.grn_number), "{accepted}");
}

#[test]
fn an_urgent_receive_is_checked_against_earlier_grns_of_that_supplier() {
    let f = fx();
    let alpha = supplier(&f, "Alpha Dist");
    let med = medicine(&f, "Invocil", "TABLET", 0, false);
    let (po_a, item_a) = approved_po(&f, alpha, med, 20);
    grn::post(&f.ctx, &f.owner, &input(po_a, item_a, "BILL-5", "IV-1"), &f.now()).unwrap();
    let urgent = UrgentInput {
        supplier_id: alpha,
        supplier_invoice_no: "bill-5".into(),
        lines: vec![UrgentLineInput {
            medicine_id: med,
            batch_number: "IV-U".into(),
            expiry: "12/28".into(),
            drap_serial: String::new(),
            received_ea: 2,
            received_foc_ea: 0,
            cost_per_ea_paisa: 100,
            mrp_per_ea_paisa: 200,
        }],
        owner_pin: String::new(),
    };
    let pos_before = q(&f, "SELECT count(*) FROM purchase_orders");
    assert!(grn::post_urgent(&f.ctx, &f.owner, &urgent, &f.now()).is_err());
    assert_eq!(
        q(&f, "SELECT count(*) FROM purchase_orders"),
        pos_before,
        "no URGENT PO is left behind"
    );
    let e = grn::post_urgent_with_invoice_override(&f.ctx, &f.owner, &urgent, "", &f.now()).unwrap_err();
    assert!(e.to_string().contains("the Owner PIN can accept the repeat"), "{e}");
    assert_eq!(q(&f, "SELECT count(*) FROM purchase_orders"), pos_before);
    grn::post_urgent_with_invoice_override(&f.ctx, &f.owner, &urgent, OWNER_PIN, &f.now()).unwrap();
    assert_eq!(grns(&f), 2);
}

#[test]
fn older_grns_with_blank_or_repeated_numbers_stay_valid() {
    let f = fx();
    let alpha = supplier(&f, "Alpha Dist");
    let med = medicine(&f, "Invocil", "TABLET", 0, false);
    let (po_a, item_a) = approved_po(&f, alpha, med, 30);
    // Two GRNs written the way older versions could (blank invoice), straight through the shared writer.
    for batch in ["OLD-1", "OLD-2"] {
        crate::db::posting(
            &f.ctx.conn,
            &f.ctx.env,
            &f.now(),
            |_| false,
            || {
                let line = grn::DocLine {
                    po_item_id: item_a,
                    medicine_id: med,
                    batch_number: batch.into(),
                    expiry_date: "2028-12-31".into(),
                    drap_serial: String::new(),
                    received_ea: 5,
                    received_foc_ea: 0,
                    cost_per_ea_paisa: 100,
                    mrp_per_ea_paisa: 200,
                };
                let n = crate::ids::next_doc_number(&f.ctx.conn, f.ctx.env.counter_id, &f.ctx.env.counter_code, "GRN")?;
                grn::write_doc(
                    &f.ctx.conn,
                    &f.ctx.env,
                    &grn::Doc {
                        grn_number: &n,
                        po_id: po_a,
                        supplier_id: alpha,
                        supplier_invoice_no: "",
                        received_by: f.owner.id,
                        movement_type: "GRN_IN",
                        ref_type: "GRN",
                    },
                    &[line],
                    &f.now(),
                )
                .map(|_| ())
            },
        )
        .unwrap();
    }
    assert_eq!(q(&f, "SELECT count(*) FROM grns WHERE supplier_invoice_no = ''"), 2);
    // A blank number on old rows never counts as a repeat, and the chains still verify.
    grn::post(&f.ctx, &f.owner, &input(po_a, item_a, "NEW-1", "IV-1"), &f.now()).unwrap();
    let r = crate::chain::verify_chain(&f.ctx.conn, &f.ctx.env.chain_key, 1, "C1", "grns").unwrap();
    assert!(r.issues.is_empty(), "{:?}", r.issues);
}
