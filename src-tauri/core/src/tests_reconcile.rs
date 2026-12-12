//! Control-total reconciliations A1-A7 (PRINCIPLES_GAP_REPORT section c, P11). Each test posts real documents through
//! the normal Rust paths and then checks one control total straight from the database rows.
use crate::custret::{self, CustomerReturnInput, ReturnLine};
use crate::discount::DiscountInput;
use crate::td;
use crate::tests_stage2::{fx, Fx, OWNER_PIN};
use crate::tests_stage4::{line, medicine, open, q, sale, sell, stock};
use crate::util::add_secs;
use crate::verifier;
use rusqlite::params;

const T0: &str = "2026-12-07 10:00:00";

/// A seeded shop week in one tax mode: three tax rates, an item discount, a FEFO split over two batches, an FOC batch,
/// 7 days of bills (two of them after 19:00 UTC, i.e. the next shop-local day in Karachi), partial and full returns.
/// Returns every invoice number posted.
fn seed_week(f: &Fx, inclusive: bool) -> Vec<String> {
    f.ctx
        .conn
        .execute("UPDATE app_settings SET tax_inclusive = ?1 WHERE id = 1", [i64::from(inclusive)])
        .unwrap();
    let a = medicine(f, "Weekzero", "TABLET", 0, false);
    let b = medicine(f, "Weekseventeen", "TABLET", 1700, false);
    let c = medicine(f, "Weekeighteen", "SYRUP", 1800, false);
    stock(f, a, &[("WA-1", "06/27", 20, 0, 333, 1_234)]);
    stock(f, a, &[("WA-2", "12/28", 60, 5, 340, 1_234)]);
    stock(f, b, &[("WB-1", "12/28", 100, 0, 3_000, 4_567)]);
    stock(f, c, &[("WC-1", "12/28", 150, 10, 40, 99)]);
    td::save_discount(
        &f.ctx,
        &f.owner,
        OWNER_PIN,
        &DiscountInput {
            scope_type: "ITEM".into(),
            medicine_id: Some(b),
            target_value: String::new(),
            discount_bp: 750,
            is_active: true,
        },
        &f.now(),
    )
    .unwrap();
    open(f, &f.owner);
    let mut numbers = Vec::new();
    for day in 0..7i64 {
        for (hour, lines) in [
            (0, vec![line(a, 3 + day), line(b, 1 + day % 3), line(c, 2)]),
            (9, vec![line(b, 2), line(c, 7 + day)]),
        ] {
            f.clock.set(&add_secs(T0, day * 86_400 + hour * 3_600 + day * 60).unwrap());
            let inv = sell(f, &f.owner, sale(lines)).unwrap();
            numbers.push(inv.invoice_number.clone());
            if day % 2 == 1 {
                // A partial return of the first line, and on day 3 also a full return of the last line.
                let items: Vec<(i64, i64)> = {
                    let mut st = f
                        .ctx
                        .conn
                        .prepare("SELECT id, sold_ea FROM sales_items WHERE invoice_id = ?1 ORDER BY id")
                        .unwrap();
                    let r = st.query_map(params![inv.invoice_id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
                    r.map(|x| x.unwrap()).collect()
                };
                return_one(f, &inv.invoice_number, items[0].0, 1, "CASH");
                if day == 3 {
                    let (id, sold) = items[items.len() - 1];
                    return_one(f, &inv.invoice_number, id, sold, "CASH");
                }
            }
        }
    }
    numbers
}

fn return_one(f: &Fx, invoice_number: &str, sales_item_id: i64, ea: i64, mode: &str) -> custret::CustomerReturnResult {
    custret::post(
        &f.ctx,
        &f.owner,
        &CustomerReturnInput {
            invoice_ref: invoice_number.into(),
            lines: vec![ReturnLine {
                sales_item_id,
                returned_ea: ea,
            }],
            refund_mode: mode.into(),
            owner_pin: OWNER_PIN.into(),
        },
        &f.now(),
    )
    .unwrap()
}

// ------------------------------------------------------------------ A1: returned_ea cache = Σ return items

#[test]
fn a1_verifier_reports_a_returned_ea_cache_that_disagrees_with_the_return_items() {
    let f = fx();
    let m = medicine(&f, "Recofen", "TABLET", 0, false);
    stock(&f, m, &[("RC-1", "12/28", 20, 0, 500, 1_000)]);
    open(&f, &f.owner);
    let inv = sell(&f, &f.owner, sale(vec![line(m, 4)])).unwrap();
    let item = q(&f, &format!("SELECT id FROM sales_items WHERE invoice_id = {}", inv.invoice_id));
    return_one(&f, &inv.invoice_number, item, 1, "CASH");
    return_one(&f, &inv.invoice_number, item, 1, "CASH");
    let clean = verifier::verify(&f.ctx.conn, &f.ctx.env.chain_key).unwrap();
    assert!(clean.ok, "{:?}", clean.issues);

    // `returned_ea` is a cache outside the hash; tampering it would let more be "returned" than was sold.
    f.ctx
        .conn
        .execute("UPDATE sales_items SET returned_ea = 4 WHERE id = ?1", [item])
        .unwrap();
    let r = verifier::verify(&f.ctx.conn, &f.ctx.env.chain_key).unwrap();
    assert!(!r.ok);
    let hits: Vec<_> = r.issues.iter().filter(|i| i.kind == "RETURNS").collect();
    assert_eq!(hits.len(), 1, "{:?}", r.issues);
    assert!(
        hits[0].detail.contains(&inv.invoice_number) && hits[0].detail.contains("cached 4") && hits[0].detail.contains("returns 2"),
        "{}",
        hits[0].detail
    );

    // Lowered below the real returns is caught too (it would hide a return from the next return's limit).
    f.ctx
        .conn
        .execute("UPDATE sales_items SET returned_ea = 0 WHERE id = ?1", [item])
        .unwrap();
    let r = verifier::verify(&f.ctx.conn, &f.ctx.env.chain_key).unwrap();
    assert_eq!(r.issues.iter().filter(|i| i.kind == "RETURNS").count(), 1, "{:?}", r.issues);
}

// ------------------------------------------------------------------ A2: header totals = Σ lines

fn header_vs_lines(f: &Fx) -> Vec<String> {
    let mut bad = Vec::new();
    let mut st = f
        .ctx
        .conn
        .prepare(
            "SELECT i.invoice_number, i.subtotal_paisa, i.discount_total_paisa, i.tax_total_paisa,
                SUM(s.mrp_per_ea_paisa * s.sold_ea), SUM(s.discount_paisa), SUM(s.tax_paisa)
             FROM sales_invoices i JOIN sales_items s ON s.invoice_id = i.id GROUP BY i.id ORDER BY i.id",
        )
        .unwrap();
    let rows = st
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                [r.get::<_, i64>(1)?, r.get(2)?, r.get(3)?],
                [r.get::<_, i64>(4)?, r.get(5)?, r.get(6)?],
            ))
        })
        .unwrap();
    for row in rows {
        let (n, head, lines) = row.unwrap();
        if head != lines {
            bad.push(format!("{n}: header {head:?} <> lines {lines:?}"));
        }
    }
    let mut st = f
        .ctx
        .conn
        .prepare(
            "SELECT r.return_number, r.refund_amount_paisa, SUM(ri.refund_line_total_paisa)
             FROM customer_returns r JOIN customer_return_items ri ON ri.return_id = r.id GROUP BY r.id ORDER BY r.id",
        )
        .unwrap();
    let rows = st
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))
        .unwrap();
    for row in rows {
        let (n, head, lines) = row.unwrap();
        if head != lines {
            bad.push(format!("{n}: refund {head} <> lines {lines}"));
        }
    }
    bad
}

#[test]
fn a2_invoice_and_return_headers_equal_the_sum_of_their_lines_in_both_tax_modes() {
    for inclusive in [true, false] {
        let f = fx();
        let numbers = seed_week(&f, inclusive);
        assert_eq!(numbers.len(), 14);
        assert!(q(&f, "SELECT count(*) FROM customer_returns") >= 4);
        assert!(
            q(&f, "SELECT count(*) FROM sales_items WHERE discount_paisa > 0") > 0,
            "the seed must carry discounts"
        );
        let taxed = if inclusive {
            "SELECT count(*) FROM sales_items WHERE tax_included_paisa > 0"
        } else {
            "SELECT count(*) FROM sales_items WHERE tax_paisa > 0"
        };
        assert!(q(&f, taxed) > 0, "the seed must carry tax");
        assert!(
            q(
                &f,
                "SELECT count(*) FROM (SELECT invoice_id FROM sales_items GROUP BY invoice_id, medicine_id HAVING count(*) > 1)"
            ) > 0,
            "the seed must split a line over two batches (FEFO, paid and FOC)"
        );
        let bad = header_vs_lines(&f);
        assert!(bad.is_empty(), "inclusive={inclusive}: {bad:?}");
    }
}

// ------------------------------------------------------------------ A3: TF04 tax per shop day = that day's invoices

/// TF04 shows, per shop-local day, the tax on that day's bills: Σ `tax_total_paisa` (tax added) + Σ line
/// `tax_included_paisa` (tax inside the MRP). Recomputed here independently with the Karachi offset (UTC+5, no DST).
/// Note: TF04 does not deduct a share of tax for customer returns (returns appear only as `returns_paisa`); the gap
/// report's "minus the return share" is NOT built, because it would change TF04 and `pkr_golden.txt` (Owner decision).
#[test]
fn a3_tf04_tax_per_shop_day_equals_the_tax_of_that_days_invoices_in_both_tax_modes() {
    for inclusive in [true, false] {
        let f = fx();
        seed_week(&f, inclusive);
        assert_eq!(
            q(&f, "SELECT timezone = 'Asia/Karachi' FROM app_settings WHERE id = 1"),
            1,
            "the seed assumes the default shop zone"
        );
        let mut st = f
            .ctx
            .conn
            .prepare(
                "SELECT date(i.created_at, '+5 hours') AS d, COUNT(*),
                    SUM(i.tax_total_paisa + (SELECT COALESCE(SUM(tax_included_paisa), 0) FROM sales_items WHERE invoice_id = i.id))
                 FROM sales_invoices i GROUP BY d ORDER BY d",
            )
            .unwrap();
        let expected: Vec<(String, i64, i64)> = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(|x| x.unwrap())
            .collect();
        assert_eq!(
            expected.len(),
            8,
            "7 days of bills plus the late bills of the last day falling on day 8"
        );
        let rep = crate::reports::sales_report(&f.ctx, &f.owner, "2026-12-07", "2026-12-14", &f.now()).unwrap();
        let got: Vec<(String, i64, i64)> = rep
            .days
            .iter()
            .filter(|d| d.bills > 0)
            .map(|d| (d.date.clone(), d.bills, d.tax_paisa))
            .collect();
        assert_eq!(got, expected, "inclusive={inclusive}");
        let total: i64 = expected.iter().map(|e| e.2).sum();
        assert!(total > 0);
        assert_eq!(rep.total.tax_paisa, total);
    }
}

// ------------------------------------------------------------------ A4: each document has exactly its movements

/// Lists every (document, batch) whose document quantity differs from its stock movements, in both directions (a
/// missing movement and a movement with no document line both show).
fn documents_vs_movements(f: &Fx) -> Vec<String> {
    let checks = [
        (
            "INV",
            "SALE_OUT",
            "SELECT i.invoice_number, s.batch_id, -SUM(s.sold_ea) FROM sales_items s
             JOIN sales_invoices i ON i.id = s.invoice_id GROUP BY i.id, s.batch_id",
        ),
        (
            "GRN",
            "GRN_IN",
            "SELECT g.grn_number, b.id, CASE b.is_foc WHEN 1 THEN gi.received_foc_ea ELSE gi.received_ea END
             FROM stock_batches b JOIN grn_items gi ON gi.id = b.grn_item_id JOIN grns g ON g.id = gi.grn_id",
        ),
        (
            "RET-INV",
            "CUSTOMER_RETURN_IN",
            "SELECT r.return_number, ri.batch_id, SUM(ri.returned_ea) FROM customer_return_items ri
             JOIN customer_returns r ON r.id = ri.return_id GROUP BY r.id, ri.batch_id",
        ),
    ];
    let mut bad = Vec::new();
    for (ref_type, kind, sql) in checks {
        let mut docs: std::collections::BTreeMap<(String, i64), i64> = std::collections::BTreeMap::new();
        let mut st = f.ctx.conn.prepare(sql).unwrap();
        for r in st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))
            .unwrap()
        {
            let (n, b, ea) = r.unwrap();
            *docs.entry((n, b)).or_default() += ea;
        }
        let mut moves: std::collections::BTreeMap<(String, i64), i64> = std::collections::BTreeMap::new();
        let mut st = f
            .ctx
            .conn
            .prepare(
                "SELECT ref_number, batch_id, SUM(qty_ea) FROM stock_movements
                 WHERE ref_type = ?1 OR movement_type = ?2 GROUP BY ref_number, batch_id",
            )
            .unwrap();
        for r in st
            .query_map(params![ref_type, kind], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
            })
            .unwrap()
        {
            let (n, b, ea) = r.unwrap();
            moves.insert((n, b), ea);
        }
        if docs.is_empty() {
            bad.push(format!("{ref_type}: the seed has no documents"));
        }
        if docs != moves {
            bad.push(format!("{ref_type}/{kind}: documents {docs:?} <> movements {moves:?}"));
        }
    }
    bad
}

#[test]
fn a4_every_invoice_grn_and_return_has_exactly_its_stock_movements() {
    let f = fx();
    seed_week(&f, true);
    assert!(
        q(&f, "SELECT count(*) FROM stock_batches WHERE is_foc = 1") > 0,
        "the seed must hold FOC batches"
    );
    let bad = documents_vs_movements(&f);
    assert!(bad.is_empty(), "{bad:#?}");
    // Every movement is one of the document kinds above or opening stock (none in this seed).
    assert_eq!(
        q(
            &f,
            "SELECT count(*) FROM stock_movements WHERE movement_type NOT IN ('SALE_OUT', 'GRN_IN', 'CUSTOMER_RETURN_IN')"
        ),
        0
    );
}

// ------------------------------------------------------------------ A5: non-cash vouchers outside every closing

fn voucher(f: &Fx, u: &crate::auth::AuthUser, kind: &str, party: i64, channel: &str, amount: i64) -> crate::finance::Voucher {
    crate::finance::post_voucher(
        &f.ctx,
        u,
        &crate::finance::VoucherInput {
            kind: kind.into(),
            party_id: Some(party),
            expense_category: String::new(),
            payment_channel: channel.into(),
            amount_paisa: amount,
            notes: String::new(),
            owner_pin: String::new(),
        },
        &f.now(),
    )
    .unwrap()
}

#[test]
fn a5_non_cash_vouchers_with_no_shift_are_listed_in_a_not_in_any_closing_total_per_day() {
    let f = fx();
    let m = medicine(&f, "Vouchfen", "TABLET", 0, false);
    stock(&f, m, &[("VF-1", "12/28", 100, 0, 500, 1_000)]);
    let sup = q(&f, "SELECT id FROM suppliers WHERE name = 'Dist'");
    let cust = crate::customers::create(
        &f.ctx,
        &f.owner,
        &crate::customers::CustomerInput {
            name: "Bilal".into(),
            phone: "0300 1112223".into(),
            cnic: String::new(),
            credit_limit_paisa: 50_000,
        },
        &f.now(),
    )
    .unwrap()
    .id;
    // Day 1 (12-07): the Owner pays the supplier by cheque before opening a shift: no shift, so no closing.
    let spv = voucher(&f, &f.owner, "SPV", sup, "CHEQUE", 7_000);
    open(&f, &f.owner);
    let mut credit = sale(vec![line(m, 20)]);
    credit.customer_id = Some(cust);
    credit.payments = vec![crate::pos::PaymentInput {
        channel: "CREDIT".into(),
        amount_paisa: 20_000,
    }];
    crate::pos::post_sale(&f.ctx, &f.owner, &credit, &f.now()).unwrap();
    // Inside the Owner's open shift: netted by the blind closing, so NOT listed.
    let in_shift = voucher(&f, &f.owner, "CRV", cust, "BANK_ONLINE", 1_000);
    // Day 2 (12-08): a recovery clerk with no shift takes a bank transfer.
    f.clock.set("2026-12-08 06:00:00");
    let clerk = crate::tests_stage4::staff(&f, "clerk", r#"{"tf_khata_recovery":true}"#);
    let crv = voucher(&f, &clerk, "CRV", cust, "BANK_ONLINE", 2_500);
    assert_eq!(
        q(
            &f,
            &format!(
                "SELECT count(*) FROM ledger_vouchers WHERE shift_id IS NULL AND id IN ({}, {})",
                spv.id, crv.id
            )
        ),
        2
    );
    assert_eq!(
        q(
            &f,
            &format!("SELECT shift_id IS NOT NULL FROM ledger_vouchers WHERE id = {}", in_shift.id)
        ),
        1
    );

    let r = crate::reports::vouchers_outside_closing(&f.ctx, &f.owner, "2026-12-07", "2026-12-08", &f.now()).unwrap();
    let days: Vec<(String, i64, i64)> = r.days.iter().map(|d| (d.date.clone(), d.count, d.total_paisa)).collect();
    assert_eq!(
        days,
        vec![("2026-12-07".to_string(), 1, 7_000), ("2026-12-08".to_string(), 1, 2_500)]
    );
    assert_eq!(r.total_paisa, 9_500);
    let numbers: Vec<&str> = r.vouchers.iter().map(|v| v.voucher_number.as_str()).collect();
    assert_eq!(numbers, vec![spv.voucher_number.as_str(), crv.voucher_number.as_str()]);
    assert!(!numbers.contains(&in_shift.voucher_number.as_str()));
    // One day only.
    let one = crate::reports::vouchers_outside_closing(&f.ctx, &f.owner, "2026-12-08", "2026-12-08", &f.now()).unwrap();
    assert_eq!((one.total_paisa, one.vouchers.len()), (2_500, 1));
    // Owner only (it lists supplier payments).
    assert!(matches!(
        crate::reports::vouchers_outside_closing(&f.ctx, &clerk, "", "", &f.now()),
        Err(crate::CoreError::Forbidden(_))
    ));
}

// ------------------------------------------------------------------ A6: closed shift expected_* = recomputed

/// Every closed shift's stored `expected_*` equals `shift::expected_for` recomputed now from the immutable rows. A row
/// added to a closed shift later (bypassing `guard_inv_shift` / `guard_cret_shift` / `guard_vch_shift`) breaks this.
fn closed_shifts_vs_recomputed(f: &Fx) -> Vec<String> {
    let mut st = f
        .ctx
        .conn
        .prepare(
            "SELECT id, expected_cash_paisa, expected_credit_paisa, expected_card_paisa, expected_bank_online_paisa
             FROM shifts WHERE status = 'CLOSED_LOCKED' ORDER BY id",
        )
        .unwrap();
    let rows: Vec<(i64, [i64; 4])> = st
        .query_map([], |r| Ok((r.get(0)?, [r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?])))
        .unwrap()
        .map(|x| x.unwrap())
        .collect();
    let mut bad = Vec::new();
    for (id, stored) in rows {
        let e = crate::shift::expected_for(&f.ctx.conn, id).unwrap();
        let now = [e.cash_paisa, e.credit_paisa, e.card_paisa, e.bank_online_paisa];
        if stored != now {
            bad.push(format!("shift {id}: stored {stored:?} <> recomputed {now:?}"));
        }
    }
    bad
}

#[test]
fn a6_each_closed_shift_keeps_the_expected_totals_recomputed_from_its_rows() {
    let f = fx();
    let numbers = seed_week(&f, true);
    let m = medicine(&f, "Shiftfen", "TABLET", 0, false);
    stock(&f, m, &[("SF-1", "12/28", 50, 0, 100, 2_000)]);
    let mut split = sale(vec![line(m, 3)]);
    split.payments = vec![
        crate::pos::PaymentInput {
            channel: "CARD".into(),
            amount_paisa: 2_500,
        },
        crate::pos::PaymentInput {
            channel: "BANK_ONLINE".into(),
            amount_paisa: 3_500,
        },
    ];
    crate::pos::post_sale(&f.ctx, &f.owner, &split, &f.now()).unwrap();
    crate::finance::post_voucher(
        &f.ctx,
        &f.owner,
        &crate::finance::VoucherInput {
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
    assert!(numbers.len() > 1);
    let close = |u: &crate::auth::AuthUser| {
        crate::shift::close(
            &f.ctx,
            u,
            &crate::shift::CloseInput {
                denominations: [("100".to_string(), 3)].into_iter().collect(),
                ..Default::default()
            },
            &f.now(),
        )
        .unwrap()
    };
    close(&f.owner);
    // A second shift, by a cashier, closed with nothing sold.
    let cashier = crate::tests_stage4::staff(&f, "a6cash", r#"{"pos_sale":true}"#);
    open(&f, &cashier);
    sell(&f, &cashier, sale(vec![line(m, 1)])).unwrap();
    close(&cashier);
    assert_eq!(q(&f, "SELECT count(*) FROM shifts WHERE status = 'CLOSED_LOCKED'"), 2);
    assert!(q(&f, "SELECT expected_card_paisa FROM shifts WHERE cashier_id = 1") > 0);
    let bad = closed_shifts_vs_recomputed(&f);
    assert!(bad.is_empty(), "{bad:?}");
}

// ------------------------------------------------------------------ A7: GRN total = supplier ledger = Σ lines

#[test]
fn a7_each_grn_total_equals_its_supplier_ledger_credit_and_its_paid_lines_at_cost() {
    let f = fx();
    seed_week(&f, true);
    let m = medicine(&f, "Urgentfen", "TABLET", 0, false);
    let sup = q(&f, "SELECT id FROM suppliers WHERE name = 'Dist'");
    crate::grn::post_urgent(
        &f.ctx,
        &f.owner,
        &crate::grn::UrgentInput {
            supplier_id: sup,
            supplier_invoice_no: "LOCAL-1".into(),
            lines: vec![crate::grn::UrgentLineInput {
                medicine_id: m,
                batch_number: "UR-1".into(),
                expiry: "12/28".into(),
                drap_serial: String::new(),
                received_ea: 7,
                received_foc_ea: 2,
                cost_per_ea_paisa: 1_234,
                mrp_per_ea_paisa: 2_000,
            }],
            owner_pin: String::new(),
        },
        &f.now(),
    )
    .unwrap();
    let mut st = f
        .ctx
        .conn
        .prepare(
            "SELECT g.grn_number, g.total_cost_paisa,
                (SELECT COALESCE(SUM(gi.received_ea * gi.cost_per_ea_paisa), 0) FROM grn_items gi WHERE gi.grn_id = g.id),
                (SELECT COALESCE(SUM(e.credit_paisa - e.debit_paisa), 0) FROM party_ledger_entries e
                  WHERE e.party_type = 'SUPPLIER' AND e.party_id = g.supplier_id AND e.ref_type = 'GRN' AND e.ref_number = g.grn_number),
                (SELECT count(*) FROM party_ledger_entries e WHERE e.ref_type = 'GRN' AND e.ref_number = g.grn_number)
             FROM grns g ORDER BY g.id",
        )
        .unwrap();
    let rows: Vec<(String, i64, i64, i64, i64)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
        .unwrap()
        .map(|x| x.unwrap())
        .collect();
    assert_eq!(rows.len(), 5, "four seeded GRNs and one urgent GRN");
    for (n, total, lines, ledger, entries) in &rows {
        assert!(*total > 0, "{n}");
        assert_eq!(
            (*total, *total, *entries),
            (*lines, *ledger, 1),
            "{n}: total {total}, lines {lines}, ledger {ledger}"
        );
    }
    // FOC costs nothing: the urgent GRN is 7 x 12.34, not 9 x 12.34.
    assert!(rows.iter().any(|r| r.1 == 7 * 1_234));
    // And the supplier's balance is exactly the GRN credits (no payment or return in this seed).
    let all: i64 = rows.iter().map(|r| r.1).sum();
    assert_eq!(q(&f, &format!("SELECT current_balance_paisa FROM suppliers WHERE id = {sup}")), all);
}

// ------------------------------------------------------------------ EA-29 / EA-39: A2, A4, A6, A7 in the runtime verifier

/// A seeded week (both tax modes) plus an opening-stock import, an urgent GRN with FOC, a credit sale and two closed
/// shifts: every document kind the new verifier checks, posted through the normal Rust paths.
fn seed_everything(inclusive: bool) -> Fx {
    let mut f = fx();
    let header = "Brand_Name,Generic_Formula,Strength,Company,Dosage_Form,Pack_Label,Storage_Temp,Strips_Per_Box,EA_Per_Strip,Ml_Per_Bottle,Rack_Location,Min_Stock_EA,Tax_Percent,Controlled_Drug,Barcode_1D,Default_Supplier,Opening_Batch,Opening_Expiry,Opening_Qty_EA,Opening_Cost_PKR,Opening_MRP_PKR";
    let bytes =
        format!("{header}\r\nOpenfen,Openol,500mg,X,TABLET,1x10,ROOM_15_25C,1,10,0,A-1,0,0,N,,,OP1,12/28,40,1.50,2.00").into_bytes();
    let now = f.now();
    let pv = td::import_preview(&f.ctx, &f.owner, "open.csv", &bytes, &now).unwrap();
    assert!(pv.can_import, "{:?}", pv.rows);
    td::import_commit(&mut f.ctx, &f.owner, OWNER_PIN, "open.csv", &bytes, &pv.file_digest, &now).unwrap();
    seed_week(&f, inclusive);
    let m = medicine(&f, "Urgentnine", "TABLET", 0, false);
    let sup = q(&f, "SELECT id FROM suppliers WHERE name = 'Dist'");
    crate::grn::post_urgent(
        &f.ctx,
        &f.owner,
        &crate::grn::UrgentInput {
            supplier_id: sup,
            supplier_invoice_no: "LOCAL-9".into(),
            lines: vec![crate::grn::UrgentLineInput {
                medicine_id: m,
                batch_number: "UN-1".into(),
                expiry: "12/28".into(),
                drap_serial: String::new(),
                received_ea: 7,
                received_foc_ea: 2,
                cost_per_ea_paisa: 1_234,
                mrp_per_ea_paisa: 2_000,
            }],
            owner_pin: String::new(),
        },
        &f.now(),
    )
    .unwrap();
    let cust = crate::customers::create(
        &f.ctx,
        &f.owner,
        &crate::customers::CustomerInput {
            name: "Credit Demo".into(),
            phone: "03000000099".into(),
            cnic: String::new(),
            credit_limit_paisa: 1_000_000,
        },
        &f.now(),
    )
    .unwrap();
    let mut credit = sale(vec![line(m, 2)]);
    credit.customer_id = Some(cust.id);
    let total = crate::pos::quote(&f.ctx, &f.owner, &credit, &f.now()).unwrap().grand_total_paisa;
    credit.payments = vec![crate::pos::PaymentInput {
        channel: "CREDIT".into(),
        amount_paisa: total,
    }];
    crate::pos::post_sale(&f.ctx, &f.owner, &credit, &f.now()).unwrap();
    crate::shift::close(
        &f.ctx,
        &f.owner,
        &crate::shift::CloseInput {
            denominations: [("100".to_string(), 3)].into_iter().collect(),
            ..Default::default()
        },
        &f.now(),
    )
    .unwrap();
    f
}

fn kinds(f: &Fx) -> Vec<(String, String)> {
    let r = verifier::verify(&f.ctx.conn, &f.ctx.env.chain_key).unwrap();
    r.issues.into_iter().map(|i| (i.kind, i.detail)).collect()
}

fn has_kind(found: &[(String, String)], kind: &str, needle: &str) -> bool {
    found.iter().any(|(k, d)| k == kind && d.contains(needle))
}

#[test]
fn ea29_the_runtime_verifier_is_clean_on_real_documents_in_both_tax_modes() {
    for inclusive in [true, false] {
        let f = seed_everything(inclusive);
        assert_eq!(q(&f, "SELECT count(*) FROM shifts WHERE status = 'CLOSED_LOCKED'"), 1);
        assert_eq!(q(&f, "SELECT count(*) FROM stock_movements WHERE movement_type = 'OPENING_IN'"), 1);
        assert!(kinds(&f).is_empty(), "inclusive={inclusive}: {:?}", kinds(&f));
    }
}

#[test]
fn ea29_a2_a_header_total_that_differs_from_its_lines_is_reported() {
    let f = seed_everything(true);
    let n: String = f
        .ctx
        .conn
        .query_row("SELECT invoice_number FROM sales_invoices ORDER BY id LIMIT 1", [], |r| r.get(0))
        .unwrap();
    f.ctx
        .conn
        .execute_batch("DROP TRIGGER imm_inv_upd; UPDATE sales_invoices SET subtotal_paisa = subtotal_paisa + 1, discount_total_paisa = discount_total_paisa + 1 WHERE id = (SELECT MIN(id) FROM sales_invoices);")
        .unwrap();
    let r = kinds(&f);
    assert!(has_kind(&r, "TOTALS", &n), "{r:?}");
}

#[test]
fn ea29_a4_a_stock_movement_that_differs_from_its_document_is_reported() {
    let f = seed_everything(true);
    let n: String = f
        .ctx
        .conn
        .query_row(
            "SELECT ref_number FROM stock_movements WHERE movement_type = 'SALE_OUT' ORDER BY id LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    f.ctx
        .conn
        .execute_batch("DROP TRIGGER imm_move_upd; UPDATE stock_movements SET qty_ea = qty_ea - 1 WHERE id = (SELECT MIN(id) FROM stock_movements WHERE movement_type = 'SALE_OUT');")
        .unwrap();
    let r = kinds(&f);
    assert!(has_kind(&r, "MOVEMENTS", &n), "{r:?}");
}

#[test]
fn ea29_a6_a_closed_shift_whose_expected_totals_changed_is_reported() {
    let f = seed_everything(true);
    let id = q(&f, "SELECT id FROM shifts WHERE status = 'CLOSED_LOCKED'");
    f.ctx
        .conn
        .execute_batch(
            "DROP TRIGGER imm_shift_upd; UPDATE shifts SET expected_card_paisa = expected_card_paisa + 500 WHERE status = 'CLOSED_LOCKED';",
        )
        .unwrap();
    let r = kinds(&f);
    assert!(has_kind(&r, "SHIFT", &format!("shift {id}")), "{r:?}");
}

#[test]
fn ea29_a7_a_grn_total_that_differs_from_its_lines_or_ledger_is_reported() {
    let f = seed_everything(true);
    let n: String = f
        .ctx
        .conn
        .query_row(
            "SELECT grn_number FROM grns WHERE grn_number LIKE 'GRN-0%' ORDER BY id LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    f.ctx
        .conn
        .execute_batch("DROP TRIGGER imm_grn_upd; UPDATE grns SET total_cost_paisa = total_cost_paisa + 1 WHERE id = (SELECT MIN(id) FROM grns WHERE grn_number LIKE 'GRN-0%');")
        .unwrap();
    let r = kinds(&f);
    assert!(has_kind(&r, "GRN", &n), "{r:?}");
}

#[test]
fn ea39_a_ledger_row_whose_party_does_not_exist_is_reported() {
    let f = seed_everything(true);
    f.ctx
        .conn
        .execute_batch("DROP TRIGGER imm_ple_upd; UPDATE party_ledger_entries SET party_id = 987654 WHERE id = (SELECT MIN(id) FROM party_ledger_entries WHERE party_type = 'CUSTOMER');")
        .unwrap();
    let r = kinds(&f);
    assert!(has_kind(&r, "LINKS", "987654"), "{r:?}");
}
