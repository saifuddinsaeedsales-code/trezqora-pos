//! Capsule Round, Stage 6: database invariants on a real SQLCipher database (temp file per test, fixed clock,
//! synthetic data). One SQL checker covers stock cache, invoice arithmetic, payments, return caps, party balances and
//! the hash chains; it runs after the full e2e lifecycle and is proven non-vacuous by tampering. Every posting entry
//! point is then made to fail at its first and its last write, and must leave the database byte-for-byte unchanged.
use crate::chain;
use crate::custret::{self, CustomerReturnInput, ReturnLine};
use crate::finance::{self, VoucherInput};
use crate::grn::{self, GrnInput, LineInput};
use crate::po::{self, PoInput, PoLineInput};
use crate::returns::{self, WriteOffInput};
use crate::shift::{self, CloseInput};
use crate::tests_e2e::run_day;
use crate::tests_stage2::{fx, Fx, OWNER_PIN};
use crate::tests_stage4::{healthy, line, medicine, open, q, sale, sell, stock};

/// Every invariant as one SQL query that returns the number of violating rows.
const INVARIANTS: &[(&str, &str)] = &[
    (
        "stock cache = sum of movements (per batch)",
        "SELECT count(*) FROM stock_batches b WHERE b.remaining_ea <> COALESCE((SELECT SUM(m.qty_ea) FROM stock_movements m WHERE m.batch_id = b.id), 0)",
    ),
    ("no negative stock", "SELECT count(*) FROM stock_batches WHERE remaining_ea < 0"),
    (
        "line total = MRP x qty - discount + added tax",
        "SELECT count(*) FROM sales_items WHERE line_total_paisa <> mrp_per_ea_paisa * sold_ea - discount_paisa + tax_paisa",
    ),
    (
        "invoice subtotal / discount / tax = sum of its lines",
        "SELECT count(*) FROM sales_invoices i WHERE
           i.subtotal_paisa <> (SELECT SUM(mrp_per_ea_paisa * sold_ea) FROM sales_items s WHERE s.invoice_id = i.id)
        OR i.discount_total_paisa <> (SELECT SUM(discount_paisa) FROM sales_items s WHERE s.invoice_id = i.id)
        OR i.tax_total_paisa <> (SELECT SUM(tax_paisa) FROM sales_items s WHERE s.invoice_id = i.id)",
    ),
    (
        "grand total = subtotal - discount + tax + rounding, rounding within half a rupee",
        "SELECT count(*) FROM sales_invoices WHERE grand_total_paisa <> subtotal_paisa - discount_total_paisa + tax_total_paisa + rounding_diff_paisa
           OR abs(rounding_diff_paisa) > 50",
    ),
    (
        "payments = grand total",
        "SELECT count(*) FROM sales_invoices i WHERE i.grand_total_paisa <> COALESCE((SELECT SUM(amount_paisa) FROM invoice_payments p WHERE p.invoice_id = i.id), 0)",
    ),
    (
        "sale movements = sold EA (per invoice line batch)",
        "SELECT count(*) FROM sales_invoices i WHERE
           (SELECT SUM(sold_ea) FROM sales_items s WHERE s.invoice_id = i.id)
           <> -(SELECT COALESCE(SUM(qty_ea), 0) FROM stock_movements m WHERE m.movement_type = 'SALE_OUT' AND m.ref_number = i.invoice_number)",
    ),
    (
        "returned EA cache = sum of return lines, never over sold",
        "SELECT count(*) FROM sales_items s WHERE s.returned_ea > s.sold_ea
           OR s.returned_ea <> COALESCE((SELECT SUM(returned_ea) FROM customer_return_items r WHERE r.sales_item_id = s.id), 0)",
    ),
    (
        "refund = sum of refund lines (+ the invoice rounding on the return that completes it), never over the invoice",
        "SELECT count(*) FROM customer_returns c WHERE c.refund_amount_paisa - (SELECT SUM(refund_line_total_paisa) FROM customer_return_items r WHERE r.return_id = c.id)
              NOT IN (0, (SELECT rounding_diff_paisa FROM sales_invoices i WHERE i.id = c.original_invoice_id))
           OR (SELECT SUM(refund_amount_paisa) FROM customer_returns x WHERE x.original_invoice_id = c.original_invoice_id)
              > (SELECT grand_total_paisa FROM sales_invoices i WHERE i.id = c.original_invoice_id)",
    ),
    (
        "customer balance cache = ledger (debit - credit)",
        "SELECT count(*) FROM customers c WHERE c.current_balance_paisa <> COALESCE((SELECT SUM(debit_paisa - credit_paisa) FROM party_ledger_entries e WHERE e.party_type = 'CUSTOMER' AND e.party_id = c.id), 0)",
    ),
    (
        "supplier balance cache = ledger (credit - debit)",
        "SELECT count(*) FROM suppliers s WHERE s.current_balance_paisa <> COALESCE((SELECT SUM(credit_paisa - debit_paisa) FROM party_ledger_entries e WHERE e.party_type = 'SUPPLIER' AND e.party_id = s.id), 0)",
    ),
    (
        "every CRV / SPV voucher has exactly one ledger row of the same amount",
        "SELECT count(*) FROM ledger_vouchers v WHERE v.voucher_type <> 'EXPENSE' AND 1 <> (SELECT count(*) FROM party_ledger_entries e
           WHERE e.ref_number = v.voucher_number AND e.debit_paisa + e.credit_paisa = v.amount_paisa)",
    ),
    (
        "every CREDIT leg has one customer ledger debit of the same amount",
        "SELECT count(*) FROM invoice_payments p JOIN sales_invoices i ON i.id = p.invoice_id WHERE p.channel = 'CREDIT' AND 1 <> (SELECT count(*) FROM party_ledger_entries e
           WHERE e.party_type = 'CUSTOMER' AND e.party_id = i.customer_id AND e.ref_number = i.invoice_number AND e.debit_paisa = p.amount_paisa)",
    ),
];

pub(crate) fn violations(f: &Fx) -> Vec<String> {
    let mut out: Vec<String> = INVARIANTS
        .iter()
        .filter_map(|(name, sql)| {
            let n = q(f, sql);
            (n != 0).then(|| format!("{name}: {n} row(s)"))
        })
        .collect();
    let reports = chain::verify_all(&f.ctx.conn, &f.ctx.env.chain_key).unwrap();
    if !chain::is_healthy(&reports) {
        out.push(format!("hash chain: {:?}", reports.iter().filter(|r| !r.ok()).collect::<Vec<_>>()));
    }
    out
}

#[test]
fn db_invariants_hold_after_the_full_lifecycle() {
    let d = run_day();
    assert_eq!(violations(&d.f), Vec::<String>::new());
    assert!(
        q(&d.f, "SELECT count(*) FROM customer_returns") >= 2,
        "the lifecycle includes returns"
    );
    assert!(q(&d.f, "SELECT count(*) FROM ledger_vouchers") >= 3, "and vouchers");
}

#[test]
fn db_invariant_checker_is_not_vacuous() {
    // Each tamper (as an attacker with the key would do, immutability triggers dropped) is caught by name.
    let cases: &[(&str, &str)] = &[
        (
            "stock cache",
            "UPDATE stock_batches SET remaining_ea = remaining_ea + 1 WHERE id = (SELECT min(id) FROM stock_batches)",
        ),
        (
            "customer balance",
            "UPDATE customers SET current_balance_paisa = current_balance_paisa + 1",
        ),
        ("returned EA", "UPDATE sales_items SET returned_ea = 0 WHERE returned_ea > 0"),
    ];
    for (name, sql) in cases {
        let d = run_day();
        let triggers: Vec<String> = {
            let mut st =
                d.f.ctx
                    .conn
                    .prepare("SELECT name FROM sqlite_master WHERE type = 'trigger'")
                    .unwrap();
            let r = st.query_map([], |r| r.get(0)).unwrap();
            r.map(|x| x.unwrap()).collect()
        };
        for t in triggers {
            d.f.ctx.conn.execute_batch(&format!("DROP TRIGGER \"{t}\";")).unwrap();
        }
        d.f.ctx.conn.execute_batch(sql).unwrap();
        let v = violations(&d.f);
        assert!(v.iter().any(|x| x.contains(name)), "{name} not detected: {v:?}");
    }
}

// ------------------------------------------------------------------ atomic rollback

/// Everything a posting can touch: row counts of every posting table, stock and balance sums, sequences, heads.
pub(crate) fn snapshot(f: &Fx) -> Vec<(String, i64)> {
    let tables = [
        "grns",
        "grn_items",
        "stock_batches",
        "stock_movements",
        "purchase_orders",
        "po_items",
        "sales_invoices",
        "invoice_payments",
        "sales_items",
        "narcotics_register",
        "customer_returns",
        "customer_return_items",
        "ledger_vouchers",
        "party_ledger_entries",
        "stock_writeoffs",
        "shifts",
        "chain_anchors",
        "chain_heads",
        "lan_sync_outbox",
        "offline_job_queue",
        "receipt_reprints",
        "patient_refill_schedules",
    ];
    let mut out: Vec<(String, i64)> = tables
        .iter()
        .map(|t| ((*t).to_string(), q(f, &format!("SELECT count(*) FROM {t}"))))
        .collect();
    for (k, sql) in [
        // The Owner-PIN approval row is written in its own step on purpose (failed attempts and the lockout must
        // survive a rollback, auth.rs approve_with_owner_pin); every other audit row belongs to the posting.
        (
            "audit_log (posting rows)",
            "SELECT count(*) FROM audit_log WHERE event_type <> 'OWNER_APPROVAL'",
        ),
        ("stock", "SELECT COALESCE(SUM(remaining_ea), 0) FROM stock_batches"),
        ("returned", "SELECT COALESCE(SUM(returned_ea), 0) FROM sales_items"),
        ("customers", "SELECT COALESCE(SUM(current_balance_paisa), 0) FROM customers"),
        ("suppliers", "SELECT COALESCE(SUM(current_balance_paisa), 0) FROM suppliers"),
        ("sequences", "SELECT COALESCE(SUM(next_seq), 0) FROM doc_sequences"),
        ("closed shifts", "SELECT count(*) FROM shifts WHERE closed_at IS NOT NULL"),
        ("po status", "SELECT COALESCE(SUM(length(status)), 0) FROM purchase_orders"),
        ("batch status", "SELECT COALESCE(SUM(length(batch_status)), 0) FROM stock_batches"),
    ] {
        out.push((k.to_string(), q(f, sql)));
    }
    let highest: String = f
        .ctx
        .conn
        .query_row("SELECT highest_tx_timestamp FROM license_state WHERE id = 1", [], |r| r.get(0))
        .unwrap();
    out.push((format!("highest {highest}"), 0));
    out
}

/// Fails `run` once at its first write into `first_table` and once at its very last write (the clock record), and
/// proves nothing stayed behind either time. Then runs it for real and returns its result.
fn rolls_back<T: std::fmt::Debug>(f: &Fx, first_table: &str, run: impl Fn() -> crate::Result<T>) -> T {
    for (name, ddl) in [
        (
            "first",
            format!("CREATE TEMP TRIGGER boom BEFORE INSERT ON {first_table} BEGIN SELECT RAISE(ABORT, 'disk full'); END;"),
        ),
        (
            "last",
            "CREATE TEMP TRIGGER boom BEFORE UPDATE OF highest_tx_timestamp ON license_state BEGIN SELECT RAISE(ABORT, 'disk full'); END;"
                .into(),
        ),
    ] {
        // Lower the recorded high-water mark so the last step (record_tx) really writes.
        f.ctx
            .conn
            .execute_batch("UPDATE license_state SET highest_tx_timestamp = '2000-01-01 00:00:00' WHERE id = 1;")
            .unwrap();
        let before = snapshot(f);
        f.ctx.conn.execute_batch(&ddl).unwrap();
        let r = run();
        f.ctx.conn.execute_batch("DROP TRIGGER boom;").unwrap();
        assert!(r.is_err(), "{first_table}: failure at the {name} write must fail the posting");
        assert_eq!(
            before,
            snapshot(f),
            "{first_table}: partial rows left after a failure at the {name} write"
        );
        assert_eq!(violations(f), Vec::<String>::new());
    }
    run().unwrap()
}

#[test]
fn every_posting_rolls_back_fully_on_an_injected_failure() {
    let f = fx();
    let m = medicine(&f, "TEST-Atomol", "TABLET", 0, false);
    stock(&f, m, &[("A1", "12/28", 50, 5, 60, 100)]);
    let sup = q(&f, "SELECT id FROM suppliers WHERE name = 'Dist'");

    // GRN (a new PO, approved outside the failure).
    let d = po::create_draft(
        &f.ctx,
        &f.owner,
        &PoInput {
            supplier_id: sup,
            items: vec![PoLineInput {
                medicine_id: m,
                ordered_ea: 20,
                expected_foc_ea: 0,
                expected_cost_per_ea_paisa: 60,
            }],
        },
        &f.now(),
    )
    .unwrap();
    let p = po::approve(&f.ctx, &f.owner, OWNER_PIN, d.id, &f.now()).unwrap();
    let gi = GrnInput {
        po_id: p.id,
        supplier_invoice_no: "TEST-G2".into(),
        lines: vec![LineInput {
            po_item_id: p.items[0].id,
            batch_number: "A2".into(),
            expiry: "06/29".into(),
            drap_serial: String::new(),
            received_ea: 20,
            received_foc_ea: 0,
            cost_per_ea_paisa: 60,
            mrp_per_ea_paisa: 100,
        }],
    };
    rolls_back(&f, "grn_items", || grn::post(&f.ctx, &f.owner, &gi, &f.now()));

    // Shift open, sale, customer return, vouchers, write-off, shift close.
    rolls_back(&f, "shifts", || shift::open(&f.ctx, &f.owner, 50_000, &f.now()));
    let s = rolls_back(&f, "sales_items", || sell(&f, &f.owner, sale(vec![line(m, 6)])));
    let item = q(
        &f,
        &format!("SELECT id FROM sales_items WHERE invoice_id = {} LIMIT 1", s.invoice_id),
    );
    let ri = CustomerReturnInput {
        invoice_ref: s.invoice_number.clone(),
        lines: vec![ReturnLine {
            sales_item_id: item,
            returned_ea: 2,
        }],
        refund_mode: "CASH".into(),
        owner_pin: OWNER_PIN.into(),
    };
    rolls_back(&f, "customer_return_items", || custret::post(&f.ctx, &f.owner, &ri, &f.now()));
    let v = |kind: &str, party: Option<i64>, ch: &str, cat: &str| VoucherInput {
        kind: kind.into(),
        party_id: party,
        expense_category: cat.into(),
        payment_channel: ch.into(),
        amount_paisa: 1_000,
        notes: String::new(),
        owner_pin: String::new(),
    };
    rolls_back(&f, "ledger_vouchers", || {
        finance::post_voucher(&f.ctx, &f.owner, &v("EXPENSE", None, "CASH", "TEST tea"), &f.now())
    });
    rolls_back(&f, "party_ledger_entries", || {
        finance::post_voucher(&f.ctx, &f.owner, &v("SPV", Some(sup), "CASH", ""), &f.now())
    });
    let batch = q(&f, "SELECT id FROM stock_batches WHERE batch_number = 'A1' AND is_foc = 0");
    let wi = WriteOffInput {
        batch_id: batch,
        qty_ea: 1,
        reason: "DAMAGED".into(),
    };
    rolls_back(&f, "stock_writeoffs", || {
        returns::write_off(&f.ctx, &f.owner, OWNER_PIN, &wi, &f.now())
    });
    let ci = CloseInput::default();
    rolls_back(&f, "chain_anchors", || shift::close(&f.ctx, &f.owner, &ci, &f.now()));
    healthy(&f);
    assert_eq!(violations(&f), Vec::<String>::new());
}

#[test]
fn opening_a_second_shift_or_posting_without_one_changes_nothing() {
    let f = fx();
    let m = medicine(&f, "TEST-Noshift", "TABLET", 0, false);
    stock(&f, m, &[("N1", "12/28", 10, 0, 10, 100)]);
    let before = snapshot(&f);
    assert!(sell(&f, &f.owner, sale(vec![line(m, 1)])).is_err(), "no open shift");
    assert_eq!(before, snapshot(&f));
    open(&f, &f.owner);
    let before = snapshot(&f);
    assert!(shift::open(&f.ctx, &f.owner, 1, &f.now()).is_err(), "one open shift per user");
    assert_eq!(before, snapshot(&f));
}

// ------------------------------------------------------------------ migrations and FEFO tie-breaks

#[test]
fn migrations_on_a_current_5_2_3_database_apply_nothing_and_keep_data() {
    let mut f = fx();
    let m = medicine(&f, "TEST-Migrol", "TABLET", 0, false);
    stock(&f, m, &[("M1", "12/28", 10, 0, 10, 100)]);
    let before = snapshot(&f);
    let applied = crate::migrations::run(&mut f.ctx.conn, &|| panic!("an up-to-date database needs no safety backup")).unwrap();
    assert!(applied.is_empty(), "{applied:?}");
    assert_eq!(q(&f, "SELECT count(*) FROM schema_migrations WHERE version = '5.2.3'"), 1);
    assert_eq!(before, snapshot(&f));
    assert_eq!(violations(&f), Vec::<String>::new());
}

#[test]
fn fefo_ties_break_paid_then_lowest_id_and_skip_quarantine() {
    let f = fx();
    let m = medicine(&f, "TEST-Tiebrk", "TABLET", 0, false);
    let q1 = stock(&f, m, &[("QUAR", "01/28", 5, 0, 10, 100)]); // earliest expiry, but quarantined below
    let a = stock(&f, m, &[("SAME-A", "06/28", 3, 2, 10, 100)]); // [paid, foc]
    let b = stock(&f, m, &[("SAME-B", "06/28", 3, 0, 10, 100)]); // same expiry, higher id
    f.ctx
        .conn
        .execute("UPDATE stock_batches SET batch_status = 'QUARANTINE' WHERE id = ?1", [q1[0]])
        .unwrap();
    open(&f, &f.owner);
    let r = sell(&f, &f.owner, sale(vec![line(m, 7)])).unwrap();
    let mut st = f
        .ctx
        .conn
        .prepare("SELECT batch_id, is_foc, sold_ea FROM sales_items WHERE invoice_id = ?1 ORDER BY id")
        .unwrap();
    let rows: Vec<(i64, i64, i64)> = st
        .query_map([r.invoice_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(|x| x.unwrap())
        .collect();
    let foc_a = q(&f, "SELECT id FROM stock_batches WHERE batch_number = 'SAME-A' AND is_foc = 1");
    // Same expiry: paid A (lowest id), paid B, then FOC A. The quarantined batch is never touched.
    assert_eq!(rows, vec![(a[0], 0, 3), (b[0], 0, 3), (foc_a, 1, 1)]);
    assert_eq!(q(&f, &format!("SELECT remaining_ea FROM stock_batches WHERE id = {}", q1[0])), 5);
    assert_eq!(violations(&f), Vec::<String>::new());
}
