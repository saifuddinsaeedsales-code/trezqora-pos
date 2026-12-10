//! Stage 5 mandatory tests (Blueprint section 6): variance per channel, closing lock, running balances,
//! cycle-count adjustments. Plus TI01 radar views and TF01 voucher permissions. Fixed clock, temp DB per test,
//! synthetic data only.
use crate::chain;
use crate::customers::{self, CustomerInput};
use crate::custret::{self, CustomerReturnInput, ReturnLine};
use crate::finance::{self, VoucherInput};
use crate::inventory::{self, CountEntry, StockFilter};
use crate::pos::{self, PaymentInput};
use crate::shift::{self, CloseInput};
use crate::tests_stage2::{fx, Fx, OWNER_PIN};
use crate::tests_stage4::{healthy, line, medicine, open, q, sale, sell, staff, stock};
use crate::CoreError;
use rusqlite::params;
use std::collections::BTreeMap;

fn pays(legs: &[(&str, i64)]) -> Vec<PaymentInput> {
    legs.iter()
        .map(|(c, a)| PaymentInput {
            channel: (*c).into(),
            amount_paisa: *a,
        })
        .collect()
}

fn customer(f: &Fx, name: &str, phone: &str, limit: i64) -> i64 {
    customers::create(
        &f.ctx,
        &f.owner,
        &CustomerInput {
            name: name.into(),
            phone: phone.into(),
            cnic: String::new(),
            credit_limit_paisa: limit,
        },
        &f.now(),
    )
    .unwrap()
    .id
}

fn voucher(kind: &str, party: Option<i64>, channel: &str, amount: i64, category: &str) -> VoucherInput {
    VoucherInput {
        kind: kind.into(),
        party_id: party,
        expense_category: category.into(),
        payment_channel: channel.into(),
        amount_paisa: amount,
        notes: String::new(),
        owner_pin: String::new(),
    }
}

fn ret(f: &Fx, inv: &str, item: i64, n: i64, mode: &str) -> custret::CustomerReturnResult {
    custret::post(
        &f.ctx,
        &f.owner,
        &CustomerReturnInput {
            invoice_ref: inv.into(),
            lines: vec![ReturnLine {
                sales_item_id: item,
                returned_ea: n,
            }],
            refund_mode: mode.into(),
            owner_pin: OWNER_PIN.into(),
        },
        &f.now(),
    )
    .unwrap()
}

fn item_of(f: &Fx, invoice_id: i64) -> i64 {
    f.ctx
        .conn
        .query_row(
            "SELECT id FROM sales_items WHERE invoice_id = ?1 ORDER BY id LIMIT 1",
            params![invoice_id],
            |r| r.get(0),
        )
        .unwrap()
}

fn denoms(d: &[(&str, i64)]) -> BTreeMap<String, i64> {
    d.iter().map(|(k, n)| ((*k).to_string(), *n)).collect()
}

fn supplier_id(f: &Fx) -> i64 {
    q(f, "SELECT id FROM suppliers WHERE name = 'Dist'")
}

// ------------------------------------------------------------------ variance per channel

#[test]
fn variance_per_channel_with_refund_and_expense_netting() {
    let f = fx();
    let m = medicine(&f, "Brufen", "TABLET", 0, false);
    stock(&f, m, &[("B1", "12/28", 200, 0, 50, 100)]); // MRP Rs 1.00 per EA; GRN payable 10,000
    let c = customer(&f, "Test Credit Customer", "03000000501", 100_000);
    open(&f, &f.owner); // float 50,000
    let s1 = sell(&f, &f.owner, sale(vec![line(m, 10)])).unwrap(); // CASH 1,000
    let mut i2 = sale(vec![line(m, 20)]);
    i2.payments = pays(&[("CARD", 1000), ("BANK_ONLINE", 1000)]);
    pos::post_sale(&f.ctx, &f.owner, &i2, &f.now()).unwrap();
    let mut i3 = sale(vec![line(m, 30)]);
    i3.customer_id = Some(c);
    i3.payments = pays(&[("CASH", 1000), ("CREDIT", 2000)]);
    let s3 = pos::post_sale(&f.ctx, &f.owner, &i3, &f.now()).unwrap();
    let s4 = sell(&f, &f.owner, sale(vec![line(m, 5)])).unwrap(); // CASH 500
                                                                  // Refunds: 2 of 10 cash (200), 5 of 30 to Customer Credit (500), S4 fully by bank (500).
    assert_eq!(
        ret(&f, &s1.invoice_number, item_of(&f, s1.invoice_id), 2, "CASH").refund_amount_paisa,
        200
    );
    assert_eq!(
        ret(&f, &s3.invoice_number, item_of(&f, s3.invoice_id), 5, "CREDIT_ADJUST").refund_amount_paisa,
        500
    );
    assert_eq!(
        ret(&f, &s4.invoice_number, item_of(&f, s4.invoice_id), 5, "BANK_ONLINE").refund_amount_paisa,
        500
    );
    // Customer Credit recovery, expenses and supplier payments in the same shift.
    let now = f.now();
    finance::post_voucher(&f.ctx, &f.owner, &voucher("CRV", Some(c), "CASH", 700, ""), &now).unwrap();
    finance::post_voucher(&f.ctx, &f.owner, &voucher("CRV", Some(c), "BANK_ONLINE", 300, ""), &now).unwrap();
    finance::post_voucher(&f.ctx, &f.owner, &voucher("EXPENSE", None, "CASH", 150, "Tea"), &now).unwrap();
    finance::post_voucher(&f.ctx, &f.owner, &voucher("EXPENSE", None, "BANK_ONLINE", 250, "Internet"), &now).unwrap();
    finance::post_voucher(&f.ctx, &f.owner, &voucher("EXPENSE", None, "CHEQUE", 100, "Repair"), &now).unwrap();
    let sup = supplier_id(&f);
    finance::post_voucher(&f.ctx, &f.owner, &voucher("SPV", Some(sup), "CASH", 400, ""), &now).unwrap();
    finance::post_voucher(&f.ctx, &f.owner, &voucher("SPV", Some(sup), "BANK_ONLINE", 100, ""), &now).unwrap();
    finance::post_voucher(&f.ctx, &f.owner, &voucher("SPV", Some(sup), "CHEQUE", 1000, ""), &now).unwrap();

    let sid = shift::current(&f.ctx.conn, 1, f.owner.id).unwrap().unwrap().id;
    let e = shift::expected_for(&f.ctx.conn, sid).unwrap();
    // cash = 50,000 float + (1,000 + 1,000 + 500) legs + 700 CRV - 200 refund - 150 expense - 400 SPV
    assert_eq!(e.cash_paisa, 52_450);
    assert_eq!(e.card_paisa, 1_000);
    // bank = 1,000 leg + 300 CRV - 500 refund - 250 expense - 100 SPV
    assert_eq!(e.bank_online_paisa, 450);
    // credit = 2,000 credit leg - 500 CREDIT_ADJUST refund
    assert_eq!(e.credit_paisa, 1_500);
    // expenses = all EXPENSE vouchers (cash + bank + cheque)
    assert_eq!(e.expenses_paisa, 500);

    // Blind declaration: Rs 524 counted (short 0.50), card 11.00 (excess 1.00), the rest exact.
    let input = CloseInput {
        denominations: denoms(&[("500", 1), ("20", 1), ("2", 2), ("5000", 0)]),
        declared_credit_paisa: 1_500,
        declared_expenses_paisa: 500,
        declared_card_paisa: 1_100,
        declared_bank_online_paisa: 450,
    };
    let r = shift::close(&f.ctx, &f.owner, &input, &now).unwrap();
    assert_eq!(r.declared_cash_paisa, 52_400);
    let stored: String = f
        .ctx
        .conn
        .query_row("SELECT cash_denominations_json FROM shifts WHERE id = ?1", params![sid], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(stored, r#"{"500":1,"20":1,"2":2}"#, "canonical, zero counts dropped");

    let rep = shift::report(&f.ctx, &f.owner, sid).unwrap();
    let got: Vec<(&str, i64, i64, i64, &str)> = rep
        .channels
        .iter()
        .map(|c| {
            (
                c.channel.as_str(),
                c.declared_paisa,
                c.expected_paisa,
                c.variance_paisa,
                c.status.as_str(),
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            ("CASH", 52_400, 52_450, -50, "SHORT"),
            ("CREDIT", 1_500, 1_500, 0, "BALANCED"),
            ("EXPENSES", 500, 500, 0, "BALANCED"),
            ("CARD", 1_100, 1_000, 100, "EXCESS"),
            ("BANK_ONLINE", 450, 450, 0, "BALANCED"),
        ]
    );
    // Variance is Owner-only.
    let cashier = staff(&f, "c5", r#"{"pos_sale":true,"tf_khata_recovery":true}"#);
    assert!(matches!(shift::report(&f.ctx, &cashier, sid), Err(CoreError::Forbidden(_))));
    assert!(matches!(shift::list(&f.ctx, &cashier, 10), Err(CoreError::Forbidden(_))));
    assert_eq!(shift::list(&f.ctx, &f.owner, 10).unwrap()[0].status, "CLOSED_LOCKED");
    // Customer Credit after it all: 2,000 credit - 500 return - 700 - 300 recovered.
    assert_eq!(customers::get(&f.ctx.conn, c).unwrap().current_balance_paisa, 500);
    healthy(&f);
}

// ------------------------------------------------------------------ closing lock + blind

#[test]
fn closing_lock_blind_result_and_anchors() {
    let f = fx();
    let m = medicine(&f, "Ponstan", "TABLET", 0, false);
    stock(&f, m, &[("P1", "12/28", 100, 0, 50, 100)]);
    let cashier = staff(&f, "c6", r#"{"pos_sale":true}"#);
    open(&f, &cashier);
    sell(&f, &cashier, sale(vec![line(m, 10)])).unwrap(); // expected cash 50,000 + 1,000
    let bad = |d: &[(&str, i64)]| {
        shift::close(
            &f.ctx,
            &cashier,
            &CloseInput {
                denominations: denoms(d),
                ..Default::default()
            },
            &f.now(),
        )
    };
    assert!(bad(&[("3000", 1)]).is_err(), "unknown note");
    assert!(bad(&[("500", 1), (" 500", 1)]).is_err(), "same note twice");
    assert!(bad(&[("10", -1)]).is_err(), "negative count");
    let neg = CloseInput {
        declared_card_paisa: -1,
        ..Default::default()
    };
    assert!(shift::close(&f.ctx, &cashier, &neg, &f.now()).is_err());
    assert_eq!(
        q(&f, "SELECT count(*) FROM shifts WHERE status = 'OPEN'"),
        1,
        "failed closes change nothing"
    );

    let r = shift::close(
        &f.ctx,
        &cashier,
        &CloseInput {
            denominations: denoms(&[("500", 1), ("100", 1)]), // Rs 600
            ..Default::default()
        },
        &f.now(),
    )
    .unwrap();
    assert_eq!(r.declared_cash_paisa, 60_000);
    let (sid, hash): (i64, String) = f
        .ctx
        .conn
        .query_row("SELECT id, row_hash FROM shifts WHERE cashier_id = ?1", params![cashier.id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(r.head_hash, hash);
    // The cashier's result is blind: serialized, it names no expected value.
    let json = serde_json::to_string(&r).unwrap();
    assert!(!json.to_lowercase().contains("expected"), "{json}");
    // Anchors recorded for the shift close (including the shifts chain itself) and an audit row.
    assert!(r.anchors_recorded >= 3);
    assert_eq!(
        q(
            &f,
            "SELECT count(*) FROM chain_anchors WHERE anchored_for = 'SHIFT_CLOSE' AND table_name = 'shifts'"
        ),
        1
    );
    assert_eq!(q(&f, "SELECT count(*) FROM audit_log WHERE event_type = 'SHIFT_CLOSED'"), 1);
    let slip = shift::closing_slip(&f.ctx.conn, &r).unwrap();
    assert!(slip.lines.iter().any(|l| l.text.contains(&hash[..16])));
    assert!(!slip.lines.iter().any(|l| l.text.to_lowercase().contains("expected")));

    // Locked: no more sales, vouchers or a second close on that shift; direct edits are refused.
    assert!(sell(&f, &cashier, sale(vec![line(m, 1)])).is_err());
    assert!(finance::post_voucher(&f.ctx, &cashier, &voucher("EXPENSE", None, "CASH", 100, "Tea"), &f.now()).is_err());
    assert!(shift::close(&f.ctx, &cashier, &CloseInput::default(), &f.now()).is_err());
    assert!(f
        .ctx
        .conn
        .execute("UPDATE shifts SET declared_cash_paisa = 51000 WHERE id = ?1", params![sid])
        .is_err());
    let e = f.ctx.conn.execute(
        "INSERT INTO sales_invoices(id, invoice_number, counter_id, shift_id, cashier_id, payment_mode, subtotal_paisa, grand_total_paisa,
            offline_qr_payload, items_digest, chain_seq, prev_hash, row_hash, created_at)
         VALUES (999, 'X', 1, ?1, ?2, 'CASH', 0, 0, '', '', 999, '', '', '2026-12-07 10:00:00')",
        params![sid, cashier.id],
    );
    assert!(e.unwrap_err().to_string().contains("shift not open"));
    // Owner sees the variance: Rs 600 counted against 510.00 expected.
    let rep = shift::report(&f.ctx, &f.owner, sid).unwrap();
    assert_eq!((rep.channels[0].variance_paisa, rep.channels[0].status.as_str()), (9_000, "EXCESS"));
    // A new shift opens and its close continues the same chain.
    f.clock.advance(3600);
    open(&f, &cashier);
    shift::close(&f.ctx, &cashier, &CloseInput::default(), &f.now()).unwrap();
    assert_eq!(q(&f, "SELECT MAX(chain_seq) FROM shifts"), 2);
    let rep = chain::verify_chain(&f.ctx.conn, &f.ctx.env.chain_key, 1, "C1", "shifts").unwrap();
    assert!(rep.ok() && rep.rows == 2, "{rep:?}");
    healthy(&f);
}

// ------------------------------------------------------------------ running balances

#[test]
fn party_statements_running_balances() {
    let f = fx();
    let m = medicine(&f, "Augmentin", "TABLET", 0, false);
    stock(&f, m, &[("A1", "12/28", 100, 0, 100, 200)]); // supplier payable 10,000
    let c = customer(&f, "Test Party", "03000000502", 100_000);
    open(&f, &f.owner);
    let credit = |qty: i64| {
        let mut i = sale(vec![line(m, qty)]);
        i.customer_id = Some(c);
        i.payments = pays(&[("CREDIT", qty * 200)]);
        pos::post_sale(&f.ctx, &f.owner, &i, &f.now()).unwrap()
    };
    let a = credit(5); // +1,000
    f.clock.advance(60);
    credit(10); // +2,000
    f.clock.advance(60);
    finance::post_voucher(&f.ctx, &f.owner, &voucher("CRV", Some(c), "CASH", 500, ""), &f.now()).unwrap(); // -500
    f.clock.advance(60);
    ret(&f, &a.invoice_number, item_of(&f, a.invoice_id), 2, "CREDIT_ADJUST"); // -400
    let st = finance::party_statement(&f.ctx, &f.owner, "CUSTOMER", c).unwrap();
    let run: Vec<(&str, i64, i64, i64)> = st
        .rows
        .iter()
        .map(|r| (r.ref_type.as_str(), r.debit_paisa, r.credit_paisa, r.running_balance_paisa))
        .collect();
    assert_eq!(
        run,
        vec![
            ("INVOICE", 1_000, 0, 1_000),
            ("INVOICE", 2_000, 0, 3_000),
            ("CRV", 0, 500, 2_500),
            ("RET_INV", 0, 400, 2_100),
        ]
    );
    assert_eq!(st.closing_balance_paisa, 2_100);
    assert_eq!(st.cached_balance_paisa, 2_100);
    assert_eq!(customers::balance_from_ledger(&f.ctx.conn, c).unwrap(), 2_100);
    // Recovery cannot exceed what is owed.
    let e = finance::post_voucher(&f.ctx, &f.owner, &voucher("CRV", Some(c), "CASH", 2_101, ""), &f.now()).unwrap_err();
    assert!(e.to_string().contains("more than the customer owes"), "{e}");

    // Supplier: GRN credit, SPV by bank (no shift needed), then a claim-free statement.
    let sup = supplier_id(&f);
    f.clock.advance(60);
    finance::post_voucher(&f.ctx, &f.owner, &voucher("SPV", Some(sup), "BANK_ONLINE", 4_000, ""), &f.now()).unwrap();
    let ss = finance::party_statement(&f.ctx, &f.owner, "SUPPLIER", sup).unwrap();
    let run: Vec<(&str, i64)> = ss.rows.iter().map(|r| (r.ref_type.as_str(), r.running_balance_paisa)).collect();
    assert_eq!(run, vec![("GRN", 10_000), ("SPV", 6_000)]);
    assert_eq!((ss.closing_balance_paisa, ss.cached_balance_paisa), (6_000, 6_000));
    assert!(finance::post_voucher(&f.ctx, &f.owner, &voucher("SPV", Some(sup), "CHEQUE", 6_001, ""), &f.now()).is_err());
    let opening = q(&f, "SELECT id FROM suppliers WHERE supplier_code = 'SYS-OPENING'");
    assert!(finance::post_voucher(&f.ctx, &f.owner, &voucher("SPV", Some(opening), "CHEQUE", 1, ""), &f.now()).is_err());

    // Permissions: Customer Credit needs tf_khata_recovery; supplier money is Owner-only; cash needs the poster's shift.
    let plain = staff(&f, "c7", r#"{"pos_sale":true}"#);
    let crv_user = staff(&f, "c8", r#"{"tf_khata_recovery":true}"#);
    assert!(matches!(
        finance::post_voucher(&f.ctx, &plain, &voucher("CRV", Some(c), "BANK_ONLINE", 100, ""), &f.now()),
        Err(CoreError::Forbidden(_))
    ));
    assert!(matches!(
        finance::party_statement(&f.ctx, &plain, "CUSTOMER", c),
        Err(CoreError::Forbidden(_))
    ));
    assert!(matches!(
        finance::party_statement(&f.ctx, &crv_user, "SUPPLIER", sup),
        Err(CoreError::Forbidden(_))
    ));
    assert!(matches!(
        finance::post_voucher(&f.ctx, &crv_user, &voucher("SPV", Some(sup), "BANK_ONLINE", 100, ""), &f.now()),
        Err(CoreError::Forbidden(_))
    ));
    let e = finance::post_voucher(&f.ctx, &crv_user, &voucher("CRV", Some(c), "CASH", 100, ""), &f.now()).unwrap_err();
    assert!(e.to_string().contains("open your shift"), "{e}");
    finance::post_voucher(&f.ctx, &crv_user, &voucher("CRV", Some(c), "BANK_ONLINE", 100, ""), &f.now()).unwrap();
    assert_eq!(
        finance::party_statement(&f.ctx, &crv_user, "CUSTOMER", c)
            .unwrap()
            .closing_balance_paisa,
        2_000
    );
    assert!(finance::post_voucher(&f.ctx, &f.owner, &voucher("EXPENSE", Some(c), "CASH", 1, "Tea"), &f.now()).is_err());
    assert!(finance::post_voucher(&f.ctx, &f.owner, &voucher("EXPENSE", None, "CASH", 1, " "), &f.now()).is_err());
    assert!(finance::post_voucher(&f.ctx, &f.owner, &voucher("CRV", Some(c), "CARD", 1, ""), &f.now()).is_err());
    // Vouchers are chained and immutable; cashiers list only their own.
    assert!(f.ctx.conn.execute("UPDATE ledger_vouchers SET amount_paisa = 1", []).is_err());
    assert_eq!(finance::list_vouchers(&f.ctx, &crv_user, 50).unwrap().len(), 1);
    assert_eq!(finance::list_vouchers(&f.ctx, &f.owner, 50).unwrap().len(), 3);
    healthy(&f);
}

// ------------------------------------------------------------------ cycle count

#[test]
fn cycle_count_adjustments_blind_and_locked() {
    let f = fx();
    let m = medicine(&f, "Disprin", "TABLET", 0, false);
    let b = stock(&f, m, &[("D1", "12/28", 50, 10, 30, 60)]); // [paid, foc]
    let n = medicine(&f, "Lexotanil", "TABLET", 0, true);
    let nb = stock(&f, n, &[("L1", "12/28", 20, 0, 40, 80)]);
    let counter = staff(&f, "c9", r#"{"ti_view_stock":true}"#);
    let nobody = staff(&f, "c10", r#"{"pos_sale":true}"#);
    assert!(matches!(
        inventory::start_count(&f.ctx, &nobody, &[m], &f.now()),
        Err(CoreError::Forbidden(_))
    ));
    let cc = inventory::start_count(&f.ctx, &counter, &[m, n, m], &f.now()).unwrap();
    assert_eq!(cc.count_number, "CNT-000001");
    assert_eq!(cc.lines.len(), 3);
    assert!(
        cc.lines.iter().all(|l| l.system_ea.is_none() && l.variance_ea.is_none()),
        "blind for the counter"
    );
    let item = |bid: i64| cc.lines.iter().find(|l| l.batch_id == bid).unwrap().item_id;
    let entry = |bid: i64, ea: i64| CountEntry {
        item_id: item(bid),
        physical_ea: ea,
    };
    inventory::record_counts(&f.ctx, &counter, cc.id, &[entry(b[0], 47), entry(b[1], 10)], &f.now()).unwrap();
    let e = inventory::approve_count(&f.ctx, &f.owner, OWNER_PIN, cc.id, &f.now()).unwrap_err();
    assert!(e.to_string().contains("count every line"), "{e}");
    inventory::record_counts(&f.ctx, &counter, cc.id, &[entry(nb[0], 22)], &f.now()).unwrap();
    assert!(inventory::record_counts(&f.ctx, &counter, cc.id, &[entry(nb[0], -1)], &f.now()).is_err());
    // Owner sees the snapshot and the variance before approving.
    let sheet = inventory::get_count(&f.ctx, &f.owner, cc.id).unwrap();
    let paid = sheet.lines.iter().find(|l| l.batch_id == b[0]).unwrap();
    assert_eq!((paid.system_ea, paid.variance_ea), (Some(50), Some(-3)));
    // Only the Owner approves, with the right PIN; a failed PIN changes nothing.
    assert!(matches!(
        inventory::approve_count(&f.ctx, &counter, OWNER_PIN, cc.id, &f.now()),
        Err(CoreError::Forbidden(_))
    ));
    assert!(inventory::approve_count(&f.ctx, &f.owner, "000000", cc.id, &f.now()).is_err());
    assert_eq!(
        q(&f, "SELECT count(*) FROM stock_movements WHERE movement_type = 'COUNT_ADJUST'"),
        0
    );
    let r = inventory::approve_count(&f.ctx, &f.owner, OWNER_PIN, cc.id, &f.now()).unwrap();
    assert_eq!((r.adjustments, r.net_variance_ea), (2, -1));
    let adj = |bid: i64| -> i64 {
        f.ctx
            .conn
            .query_row(
                "SELECT qty_ea FROM stock_movements WHERE movement_type = 'COUNT_ADJUST' AND batch_id = ?1 AND ref_number = 'CNT-000001'",
                params![bid],
                |r| r.get(0),
            )
            .unwrap()
    };
    assert_eq!((adj(b[0]), adj(nb[0])), (-3, 2));
    let rem = |bid: i64| -> i64 {
        f.ctx
            .conn
            .query_row("SELECT remaining_ea FROM stock_batches WHERE id = ?1", params![bid], |r| r.get(0))
            .unwrap()
    };
    assert_eq!((rem(b[0]), rem(b[1]), rem(nb[0])), (47, 10, 22));
    // The controlled drug's register follows the stock.
    assert_eq!(q(&f, "SELECT qty_in_ea FROM narcotics_register WHERE entry_type = 'ADJUSTMENT'"), 2);
    assert_eq!(
        q(
            &f,
            &format!("SELECT SUM(qty_in_ea - qty_out_ea) FROM narcotics_register WHERE medicine_id = {n}")
        ),
        22
    );
    // Locked: no more edits or approvals; the approval is audit-logged.
    assert_eq!(
        q(
            &f,
            "SELECT count(*) FROM cycle_counts WHERE status = 'COMPLETED_LOCKED' AND approved_by_owner_id IS NOT NULL"
        ),
        1
    );
    assert!(inventory::record_counts(&f.ctx, &counter, cc.id, &[entry(b[0], 50)], &f.now()).is_err());
    assert!(inventory::approve_count(&f.ctx, &f.owner, OWNER_PIN, cc.id, &f.now()).is_err());
    assert!(
        q(
            &f,
            "SELECT count(*) FROM audit_log WHERE event_type = 'OWNER_APPROVAL' AND details = 'CYCLE_COUNT_APPROVAL'"
        ) >= 2
    );

    // Stock that moves after the snapshot makes the count stale until the Owner refreshes those lines.
    let c2 = inventory::start_count(&f.ctx, &counter, &[m], &f.now()).unwrap();
    open(&f, &f.owner);
    sell(&f, &f.owner, sale(vec![line(m, 1)])).unwrap(); // FEFO: paid D1 first
    let all: Vec<CountEntry> = c2
        .lines
        .iter()
        .map(|l| CountEntry {
            item_id: l.item_id,
            physical_ea: if l.is_foc { 10 } else { 46 },
        })
        .collect();
    inventory::record_counts(&f.ctx, &counter, c2.id, &all, &f.now()).unwrap();
    let e = inventory::approve_count(&f.ctx, &f.owner, OWNER_PIN, c2.id, &f.now()).unwrap_err();
    assert!(e.to_string().contains("stock moved"), "{e}");
    let fresh = inventory::refresh_count(&f.ctx, &f.owner, c2.id, &f.now()).unwrap();
    let moved = fresh.lines.iter().find(|l| !l.is_foc).unwrap();
    assert_eq!((moved.system_ea, moved.physical_counted_ea), (Some(46), None));
    inventory::record_counts(
        &f.ctx,
        &counter,
        c2.id,
        &[CountEntry {
            item_id: moved.item_id,
            physical_ea: 46,
        }],
        &f.now(),
    )
    .unwrap();
    let r2 = inventory::approve_count(&f.ctx, &f.owner, OWNER_PIN, c2.id, &f.now()).unwrap();
    assert_eq!((r2.adjustments, r2.net_variance_ea), (0, 0));
    assert_eq!(inventory::list_counts(&f.ctx, &counter).unwrap().len(), 2);
    healthy(&f);
}

// ------------------------------------------------------------------ TI01 radar views

#[test]
fn stock_radar_expiry_dead_stock_and_discrepancies() {
    let f = fx();
    let m = medicine(&f, "Risek", "CAPSULE", 0, false);
    let soon = stock(&f, m, &[("R1", "01/27", 30, 0, 100, 200)]); // 2027-01-31: 55 days from 2026-12-07
    stock(&f, m, &[("R2", "12/28", 100, 20, 100, 200)]);
    let q1 = stock(&f, m, &[("R3", "12/28", 7, 0, 100, 200)]);
    f.ctx
        .conn
        .execute("UPDATE stock_batches SET batch_status = 'QUARANTINE' WHERE id = ?1", params![q1[0]])
        .unwrap();
    let sold = medicine(&f, "Seclo", "CAPSULE", 0, false);
    stock(&f, sold, &[("S1", "12/28", 10, 0, 100, 200)]);
    open(&f, &f.owner);
    sell(&f, &f.owner, sale(vec![line(sold, 1)])).unwrap();

    let viewer = staff(&f, "c11", r#"{"ti_view_stock":true}"#);
    let nobody = staff(&f, "c12", r#"{"pos_sale":true}"#);
    assert!(matches!(
        inventory::stock_radar(&f.ctx, &nobody, &StockFilter::default(), &f.now()),
        Err(CoreError::Forbidden(_))
    ));
    let rows = inventory::stock_radar(&f.ctx, &f.owner, &StockFilter::default(), &f.now()).unwrap();
    let r = rows.iter().find(|r| r.medicine_id == m).unwrap();
    assert_eq!((r.regular_ea, r.foc_ea, r.total_ea, r.blocked_ea), (130, 20, 150, 7));
    assert_eq!((r.boxes, r.strips, r.loose_ea), (1, 5, 0), "10x10 pack: 150 EA = 1 box 5 strips");
    // Stock equals the sum of batches and the sum of movements.
    assert_eq!(
        r.total_ea + r.blocked_ea,
        q(&f, &format!("SELECT SUM(remaining_ea) FROM stock_batches WHERE medicine_id = {m}"))
    );
    assert_eq!(
        r.total_ea + r.blocked_ea,
        q(&f, &format!("SELECT SUM(qty_ea) FROM stock_movements WHERE medicine_id = {m}"))
    );
    assert_eq!(r.cost_value_paisa, Some(130 * 100), "FOC batches carry zero cost");
    let cashier_view = inventory::stock_radar(&f.ctx, &viewer, &StockFilter::default(), &f.now()).unwrap();
    assert!(
        cashier_view.iter().all(|r| r.cost_value_paisa.is_none()),
        "cost hidden from cashiers"
    );
    let cold = StockFilter {
        cold_only: true,
        ..Default::default()
    };
    assert!(inventory::stock_radar(&f.ctx, &f.owner, &cold, &f.now()).unwrap().is_empty());
    let text = StockFilter {
        text: "seclo".into(),
        ..Default::default()
    };
    assert_eq!(inventory::stock_radar(&f.ctx, &f.owner, &text, &f.now()).unwrap().len(), 1);

    // Expiry radar by local date: R1 is inside 60 and 90 days, not 30.
    assert!(inventory::expiry_radar(&f.ctx, &viewer, 30, &f.now()).unwrap().is_empty());
    let e60 = inventory::expiry_radar(&f.ctx, &viewer, 60, &f.now()).unwrap();
    assert_eq!(e60.len(), 1);
    assert_eq!((e60[0].batch_id, e60[0].days_left, e60[0].cost_value_paisa), (soon[0], 55, None));
    assert!(inventory::expiry_radar(&f.ctx, &viewer, 45, &f.now()).is_err());
    let blocked = inventory::blocked_batches(&f.ctx, &viewer, &f.now()).unwrap();
    assert_eq!(blocked.len(), 1);
    assert_eq!(blocked[0].batch_status, "QUARANTINE");

    // Dead stock: Risek never sold; Seclo sold today.
    let dead = inventory::dead_stock(&f.ctx, &f.owner, 30, &f.now()).unwrap();
    assert_eq!(dead.iter().map(|d| d.medicine_id).collect::<Vec<_>>(), vec![m]);
    assert_eq!(dead[0].total_ea, 157);
    f.clock.advance(31 * 86_400);
    let dead = inventory::dead_stock(&f.ctx, &f.owner, 30, &f.now()).unwrap();
    assert_eq!(dead.len(), 2, "after 31 quiet days Seclo is dead stock too");
    assert!(dead.iter().any(|d| d.medicine_id == sold && d.last_sale_at.is_some()));

    // Discrepancy list: empty, then a cache that disagrees with the movements shows up.
    assert!(inventory::discrepancies(&f.ctx, &viewer).unwrap().is_empty());
    f.ctx
        .conn
        .execute(
            "UPDATE stock_batches SET remaining_ea = remaining_ea - 1 WHERE id = ?1",
            params![soon[0]],
        )
        .unwrap();
    let d = inventory::discrepancies(&f.ctx, &viewer).unwrap();
    assert_eq!((d.len(), d[0].cached_ea, d[0].movement_sum_ea), (1, 29, 30));
}
