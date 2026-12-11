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
