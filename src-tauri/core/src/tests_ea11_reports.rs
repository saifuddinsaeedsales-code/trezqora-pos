//! EA-11 (enterprise audit): supplier payments are matched to GRNs and the Owner sees supplier ageing; Customer
//! Credit ageing; stock value, purchase and refills-due reports. Every report total is checked against its ledger
//! (party ledger, stock movements). All data is synthetic.
use crate::ageing;
use crate::bookreports;
use crate::custret::{self, CustomerReturnInput, ReturnLine};
use crate::finance::{self, VoucherInput};
use crate::pos::{self, PaymentInput};
use crate::returns::{self, ReturnLineInput, SettlementInput};
use crate::tests_stage2::{fx, Fx, OWNER_PIN};
use crate::tests_stage4::{hand_over, line, medicine, open, q, sale, sell, staff, stock};
use crate::CoreError;

fn dist(f: &Fx) -> i64 {
    q(f, "SELECT id FROM suppliers WHERE name = 'Dist'")
}

fn last_grn(f: &Fx) -> (i64, String) {
    f.ctx
        .conn
        .query_row("SELECT id, grn_number FROM grns ORDER BY id DESC LIMIT 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap()
}

fn pay(f: &Fx, kind: &str, party: i64, amount: i64) -> finance::Voucher {
    finance::post_voucher(
        &f.ctx,
        &f.owner,
        &VoucherInput {
            kind: kind.into(),
            party_id: Some(party),
            expense_category: String::new(),
            payment_channel: "BANK_ONLINE".into(),
            amount_paisa: amount,
            notes: String::new(),
            owner_pin: String::new(),
        },
        &f.now(),
    )
    .unwrap()
}

fn allocations(f: &Fx, voucher_id: i64) -> Vec<(i64, i64)> {
    let mut st = f
        .ctx
        .conn
        .prepare("SELECT grn_id, amount_paisa FROM supplier_payment_allocations WHERE voucher_id = ?1 ORDER BY grn_id")
        .unwrap();
    let r = st.query_map([voucher_id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    r.map(|x| x.unwrap()).collect()
}

fn ledger_balance(f: &Fx, party_type: &str, id: i64) -> i64 {
    let sign = if party_type == "SUPPLIER" {
        "credit_paisa - debit_paisa"
    } else {
        "debit_paisa - credit_paisa"
    };
    q(
        f,
        &format!("SELECT COALESCE(SUM({sign}), 0) FROM party_ledger_entries WHERE party_type = '{party_type}' AND party_id = {id}"),
    )
}

/// Each row's buckets plus unmatched add up to its total, the total is the ledger balance and the cached balance,
/// and the report totals are the sums of the rows.
fn reconciles(f: &Fx, a: &ageing::Ageing) {
    let mut sums = [0i64; 4];
    let (mut unmatched, mut total) = (0, 0);
    for r in &a.rows {
        assert_eq!(r.buckets_paisa.iter().sum::<i64>() + r.unmatched_paisa, r.total_paisa, "{r:?}");
        assert_eq!(r.total_paisa, ledger_balance(f, &a.party_type, r.party_id), "{r:?}");
        assert_eq!(r.total_paisa, r.balance_paisa, "{r:?}");
        for (s, b) in sums.iter_mut().zip(r.buckets_paisa) {
            *s += b;
        }
        unmatched += r.unmatched_paisa;
        total += r.total_paisa;
    }
    assert_eq!((a.buckets_paisa, a.unmatched_paisa, a.total_paisa), (sums, unmatched, total));
    let table = if a.party_type == "SUPPLIER" { "suppliers" } else { "customers" };
    assert_eq!(total, q(f, &format!("SELECT COALESCE(SUM(current_balance_paisa), 0) FROM {table}")));
}

#[test]
fn fifo_matches_oldest_first_and_moves_over_allocation_to_the_next_bill() {
    // Plain FIFO: 70 paid against bills of 50 and 40.
    assert_eq!(ageing::fifo(&[(50, 0), (40, 0)], 70), (vec![0, 20], 0));
    // A bill allocated beyond its amount (two counters paying the same GRN before a sync): the excess pays the next.
    assert_eq!(ageing::fifo(&[(100, 120), (50, 0)], 0), (vec![0, 30], 0));
    // Paid beyond every bill: the rest stays unmatched as a credit (negative).
    assert_eq!(ageing::fifo(&[(100, 0)], 130), (vec![0], -30));
    // Nothing paid.
    assert_eq!(ageing::fifo(&[(10, 0), (20, 5)], 0), (vec![10, 15], 0));
}

#[test]
fn supplier_payments_are_matched_to_the_oldest_open_grns_and_ageing_reconciles_to_the_ledger() {
    let f = fx();
    // Day 0, day 40 and day 65: three GRNs from the same supplier.
    let a = medicine(&f, "Ageone", "TABLET", 0, false);
    let b = medicine(&f, "Agetwo", "TABLET", 0, false);
    let c = medicine(&f, "Agethree", "TABLET", 0, false);
    stock(&f, a, &[("AG-1", "12/28", 100, 0, 500, 1_000)]);
    let (g1, _) = last_grn(&f);
    f.clock.set("2027-01-16 10:00:00");
    stock(&f, b, &[("AG-2", "12/28", 100, 0, 700, 1_400)]);
    let (g2, g2_number) = last_grn(&f);
    f.clock.set("2027-02-10 10:00:00");
    let g3_batch = stock(&f, c, &[("AG-3", "12/28", 100, 0, 300, 600)])[0];
    let (g3, g3_number) = last_grn(&f);
    let sup = dist(&f);

    // A payment of 60,000 pays GRN 1 in full and 10,000 of GRN 2.
    let p1 = pay(&f, "SPV", sup, 60_000);
    assert_eq!(allocations(&f, p1.id), vec![(g1, 50_000), (g2, 10_000)]);

    // A credit note of 6,000 (supplier return from GRN 3) is not linked to a GRN: it is applied to the oldest open GRN.
    let r = returns::post_supplier_return(
        &f.ctx,
        &f.owner,
        &g3_number,
        &[ReturnLineInput {
            batch_id: g3_batch,
            returned_ea: 20,
        }],
        "",
        &f.now(),
    )
    .unwrap();
    returns::settle_claim(
        &f.ctx,
        &f.owner,
        &SettlementInput {
            return_id: r.return_id,
            settlement_type: "CREDIT_NOTE".into(),
            credit_amount_paisa: 6_000,
            replacement_grn_id: None,
            notes: "CN-1".into(),
        },
        &f.now(),
    )
    .unwrap();

    // Day 103: GRN 2 is 63 days old (54,000 open), GRN 3 is 38 days old (30,000 open).
    f.clock.set("2027-03-20 10:00:00");
    let ag = ageing::supplier_ageing(&f.ctx, &f.owner, &f.now()).unwrap();
    assert_eq!(ag.as_of, "2027-03-20");
    assert_eq!(ag.rows.len(), 1);
    assert_eq!(ag.rows[0].buckets_paisa, [0, 30_000, 54_000, 0]);
    assert_eq!(ag.rows[0].unmatched_paisa, 0);
    assert_eq!(ag.rows[0].total_paisa, 84_000);
    reconciles(&f, &ag);

    // The next payment goes to what is still open after the credit note: 54,000 to GRN 2 and 16,000 to GRN 3.
    let p2 = pay(&f, "SPV", sup, 70_000);
    assert_eq!(allocations(&f, p2.id), vec![(g2, 54_000), (g3, 16_000)]);
    let ag = ageing::supplier_ageing(&f.ctx, &f.owner, &f.now()).unwrap();
    assert_eq!(ag.rows[0].buckets_paisa, [0, 14_000, 0, 0]);
    reconciles(&f, &ag);
    let bills = ageing::open_bills(&f.ctx, &f.owner, "SUPPLIER", sup, &f.now()).unwrap();
    let open: Vec<(String, i64, i64, i64)> = bills
        .bills
        .iter()
        .map(|b| (b.ref_type.clone(), b.age_days, b.amount_paisa, b.open_paisa))
        .collect();
    assert_eq!(open, vec![("GRN".to_string(), 38, 30_000, 14_000)]);
    assert_eq!((bills.total_paisa, bills.balance_paisa), (14_000, 14_000));

    // The payment now shows its GRNs in the document flow (and, through GRN 2, the first payment and GRN 1).
    let flow = crate::docflow::related(&f.ctx, &f.owner, "PAYMENT", &p2.voucher_number).unwrap();
    let grns: Vec<&str> = flow.nodes.iter().filter(|n| n.kind == "GRN").map(|n| n.number.as_str()).collect();
    assert!(grns.contains(&g2_number.as_str()) && grns.contains(&g3_number.as_str()), "{grns:?}");
    assert!(flow.nodes.iter().any(|n| n.kind == "PAYMENT" && n.number == p1.voucher_number));

    // Owner only.
    let e = ageing::supplier_ageing(&f.ctx, &f.cashier, &f.now()).unwrap_err();
    assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    let e = ageing::open_bills(&f.ctx, &f.cashier, "SUPPLIER", sup, &f.now()).unwrap_err();
    assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
}

#[test]
fn customer_credit_ageing_applies_receipts_and_returns_to_the_oldest_bills() {
    let f = fx();
    let m = medicine(&f, "Credfen", "TABLET", 0, false);
    stock(&f, m, &[("CF-1", "12/28", 200, 0, 500, 1_000)]);
    let cust = crate::customers::create(
        &f.ctx,
        &f.owner,
        &crate::customers::CustomerInput {
            name: "Bilal".into(),
            phone: "0300 1112223".into(),
            cnic: String::new(),
            credit_limit_paisa: 1_000_000,
        },
        &f.now(),
    )
    .unwrap()
    .id;
    let credit_sale = |qty: i64, amount: i64| {
        let mut s = sale(vec![line(m, qty)]);
        s.customer_id = Some(cust);
        s.payments = vec![PaymentInput {
            channel: "CREDIT".into(),
            amount_paisa: amount,
        }];
        pos::post_sale(&f.ctx, &f.owner, &s, &f.now()).unwrap()
    };
    open(&f, &f.owner);
    credit_sale(20, 20_000);
    hand_over(&f, &f.owner);
    f.clock.set("2027-01-21 10:00:00");
    open(&f, &f.owner);
    let second = credit_sale(10, 10_000);
    // A receipt of 5,000 pays the oldest bill first.
    pay(&f, "CRV", cust, 5_000);
    hand_over(&f, &f.owner);

    // Day 70: bill 1 (70 days, 15,000 open), bill 2 (25 days, 10,000 open).
    f.clock.set("2027-02-15 10:00:00");
    let ag = ageing::customer_ageing(&f.ctx, &f.owner, &f.now()).unwrap();
    assert_eq!(ag.rows.len(), 1);
    assert_eq!(ag.rows[0].party_name, "Bilal");
    assert_eq!(ag.rows[0].buckets_paisa, [10_000, 0, 15_000, 0]);
    reconciles(&f, &ag);

    // A return of 2 EA from bill 2 credits the account; it is also applied to the oldest bill.
    open(&f, &f.owner);
    let item = q(&f, &format!("SELECT id FROM sales_items WHERE invoice_id = {}", second.invoice_id));
    custret::post(
        &f.ctx,
        &f.owner,
        &CustomerReturnInput {
            invoice_ref: second.invoice_number.clone(),
            lines: vec![ReturnLine {
                sales_item_id: item,
                returned_ea: 2,
            }],
            refund_mode: "CREDIT_ADJUST".into(),
            owner_pin: OWNER_PIN.into(),
        },
        &f.now(),
    )
    .unwrap();
    let ag = ageing::customer_ageing(&f.ctx, &f.owner, &f.now()).unwrap();
    assert_eq!(ag.rows[0].buckets_paisa, [10_000, 0, 13_000, 0]);
    reconciles(&f, &ag);
    let bills = ageing::open_bills(&f.ctx, &f.owner, "CUSTOMER", cust, &f.now()).unwrap();
    assert_eq!(
        bills.bills.iter().map(|b| (b.age_days, b.open_paisa)).collect::<Vec<_>>(),
        vec![(70, 13_000), (25, 10_000)]
    );

    // Needs tf_khata_recovery (or the Owner); no cost is shown.
    let e = ageing::customer_ageing(&f.ctx, &f.cashier, &f.now()).unwrap_err();
    assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    let clerk = staff(&f, "clerk", r#"{"tf_khata_recovery":true}"#);
    assert_eq!(ageing::customer_ageing(&f.ctx, &clerk, &f.now()).unwrap().total_paisa, 23_000);
    let e = ageing::open_bills(&f.ctx, &clerk, "SUPPLIER", dist(&f), &f.now()).unwrap_err();
    assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
}

#[test]
fn stock_value_reconciles_to_the_stock_movement_ledger() {
    let f = fx();
    let m = medicine(&f, "Valufen", "TABLET", 0, false);
    let first = stock(&f, m, &[("SV-1", "12/28", 100, 10, 500, 1_000)]);
    stock(&f, m, &[("SV-2", "06/28", 50, 0, 400, 900)]);
    open(&f, &f.owner);
    sell(&f, &f.owner, sale(vec![line(m, 30)])).unwrap(); // FEFO: 30 EA from SV-2
    returns::hold_batch(&f.ctx, &f.owner, OWNER_PIN, first[0], "damaged carton", &f.now()).unwrap();

    let v = bookreports::stock_value(&f.ctx, &f.owner, &f.now()).unwrap();
    let row = v.rows.iter().find(|r| r.medicine_id == m).unwrap();
    // Sellable: 20 EA of SV-2 (cost 400, MRP 900) and 10 FOC EA of SV-1 (cost 0, MRP 1,000). Held: 100 EA of SV-1.
    assert_eq!(
        (
            row.sellable_ea,
            row.sellable_cost_paisa,
            row.sellable_mrp_paisa,
            row.blocked_ea,
            row.blocked_cost_paisa
        ),
        (30, 8_000, 28_000, 100, 50_000)
    );
    // Totals reconcile with the stock movement ledger, batch by batch.
    assert_eq!(
        v.total.sellable_ea + v.total.blocked_ea,
        q(&f, "SELECT COALESCE(SUM(qty_ea), 0) FROM stock_movements")
    );
    assert_eq!(
        v.total.sellable_cost_paisa + v.total.blocked_cost_paisa,
        q(
            &f,
            "SELECT COALESCE(SUM(m.qty_ea * b.cost_per_ea_paisa), 0) FROM stock_movements m JOIN stock_batches b ON b.id = m.batch_id"
        )
    );
    assert_eq!(v.total.sellable_ea, v.rows.iter().map(|r| r.sellable_ea).sum::<i64>());
    // Cost data: Owner only.
    let e = bookreports::stock_value(&f.ctx, &f.cashier, &f.now()).unwrap_err();
    assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
}

#[test]
fn purchase_report_lists_the_days_grns_and_reconciles_to_the_supplier_ledger() {
    let f = fx();
    let m = medicine(&f, "Buyfen", "TABLET", 0, false);
    stock(&f, m, &[("PB-1", "12/28", 100, 5, 500, 1_000)]);
    f.clock.set("2026-12-09 10:00:00");
    let batch = stock(&f, m, &[("PB-2", "12/28", 60, 0, 500, 1_000)])[0];
    let (_, second) = last_grn(&f);
    let r = returns::post_supplier_return(
        &f.ctx,
        &f.owner,
        &second,
        &[ReturnLineInput {
            batch_id: batch,
            returned_ea: 6,
        }],
        "",
        &f.now(),
    )
    .unwrap();
    returns::settle_claim(
        &f.ctx,
        &f.owner,
        &SettlementInput {
            return_id: r.return_id,
            settlement_type: "CREDIT_NOTE".into(),
            credit_amount_paisa: 3_000,
            replacement_grn_id: None,
            notes: "CN-2".into(),
        },
        &f.now(),
    )
    .unwrap();

    let one = bookreports::purchase_report(&f.ctx, &f.owner, "2026-12-07", "2026-12-08", &f.now()).unwrap();
    assert_eq!(one.grns.len(), 1);
    assert_eq!((one.grns[0].paid_ea, one.grns[0].foc_ea, one.grns[0].cost_paisa), (100, 5, 50_000));
    assert_eq!((one.cost_paisa, one.credit_notes_paisa), (50_000, 0));

    let both = bookreports::purchase_report(&f.ctx, &f.owner, "2026-12-07", "2026-12-09", &f.now()).unwrap();
    assert_eq!(both.grns.len(), 2);
    assert_eq!((both.cost_paisa, both.credit_notes_paisa), (80_000, 3_000));
    assert_eq!(both.suppliers.len(), 1);
    assert_eq!(
        (
            both.suppliers[0].grns,
            both.suppliers[0].cost_paisa,
            both.suppliers[0].credit_notes_paisa
        ),
        (2, 80_000, 3_000)
    );
    // Reconciles with the supplier ledger: GRN credits and credit-note debits of the same days.
    assert_eq!(
        both.cost_paisa,
        q(
            &f,
            "SELECT SUM(credit_paisa) FROM party_ledger_entries WHERE party_type = 'SUPPLIER' AND ref_type = 'GRN'"
        )
    );
    assert_eq!(
        both.credit_notes_paisa,
        q(
            &f,
            "SELECT SUM(debit_paisa) FROM party_ledger_entries WHERE party_type = 'SUPPLIER' AND ref_type = 'RET_GP_CREDIT'"
        )
    );
    let e = bookreports::purchase_report(&f.ctx, &f.cashier, "", "", &f.now()).unwrap_err();
    assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
}

#[test]
fn refills_due_lists_courses_that_are_due_and_not_yet_refilled() {
    let f = fx();
    let m = medicine(&f, "Refilfen", "TABLET", 0, false);
    stock(&f, m, &[("RF-1", "12/28", 500, 0, 100, 200)]);
    let course = |qty: i64| {
        let mut l = line(m, qty);
        l.dose_pattern = "1-0-1".into();
        l.duration_code = "30D".into();
        let mut s = sale(vec![l]);
        s.refill_phone = "0300 7654321".into();
        s
    };
    open(&f, &f.owner);
    let r = sell(&f, &f.owner, course(60)).unwrap();
    assert_eq!(r.refills_registered, 1);
    hand_over(&f, &f.owner);
    let next: String = f
        .ctx
        .conn
        .query_row("SELECT next_refill_date FROM patient_refill_schedules", [], |r| r.get(0))
        .unwrap();
    assert_eq!(next, "2027-01-06");

    // Five days before: listed within 7 days, not within 3.
    f.clock.set("2027-01-01 10:00:00");
    let due = bookreports::refills_due(&f.ctx, &f.owner, 7, &f.now()).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(
        (
            due[0].days_left,
            due[0].medicine_label.as_str(),
            due[0].invoice_number.as_str(),
            due[0].days_supply
        ),
        (5, "Refilfen 500mg", r.invoice_number.as_str(), 30)
    );
    assert!(bookreports::refills_due(&f.ctx, &f.owner, 3, &f.now()).unwrap().is_empty());

    // Overdue courses stay listed (up to 30 days late) for a cashier with pos_sale.
    f.clock.set("2027-01-20 10:00:00");
    let cashier = staff(&f, "seller", r#"{"pos_sale":true}"#);
    let due = bookreports::refills_due(&f.ctx, &cashier, 7, &f.now()).unwrap();
    assert_eq!(due.iter().map(|d| d.days_left).collect::<Vec<_>>(), vec![-14]);

    // Once the patient buys the medicine again, the old course is no longer due.
    open(&f, &f.owner);
    sell(&f, &f.owner, course(60)).unwrap();
    assert!(bookreports::refills_due(&f.ctx, &f.owner, 7, &f.now()).unwrap().is_empty());

    let nobody = staff(&f, "viewer", r#"{"ti_view_stock":true}"#);
    let e = bookreports::refills_due(&f.ctx, &nobody, 7, &f.now()).unwrap_err();
    assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    let e = bookreports::refills_due(&f.ctx, &f.owner, 61, &f.now()).unwrap_err();
    assert!(matches!(e, CoreError::Invalid(_)), "{e:?}");
}
