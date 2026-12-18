//! Stage 4 mandatory tests (Blueprint section 6): FEFO split across batches, skipped recalled/expired batches,
//! dose calculator table (tablet + liquid), rounding/arithmetic invariants, double-return lock, atomic rollback on
//! failure, tax-inclusive and tax-added modes, partial-return rounding, compact QR size cap, raw-spooler print path,
//! performance assertions from Section 0 (ignored by default; run with `cargo test -- --ignored perf_`).
//! Plus: blind verify, controlled guard + narcotics rows, split/credit payments, permissions, shifts, held bills.
use crate::auth::{self, AuthUser, Role};
use crate::chain;
use crate::customers::{self, CustomerInput};
use crate::custret::{self, line_refund, CustomerReturnInput, ReturnLine};
use crate::discount::DiscountInput;
use crate::dose;
use crate::grn::{self, GrnInput, LineInput};
use crate::index::{MedicineIndex, MedicineSummary};
use crate::money::{div_half_up, rupee_rounding_diff};
use crate::po::{self, PoInput, PoLineInput};
use crate::pos::{self, parse_scan, price_row, PatientInput, PaymentInput, SaleInput, SaleLineInput, Scan};
use crate::print::{print_raw, RawPrinter};
use crate::receipt;
use crate::returns::{self, RecallInput};
use crate::shift;
use crate::suppliers::{self, SupplierInput};
use crate::td::{self, NewBarcode};
use crate::tests_stage2::{fx, med, Fx, OWNER_PIN};
use crate::{CoreError, Result};
use rusqlite::params;

pub(crate) fn q(f: &Fx, sql: &str) -> i64 {
    f.ctx.conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

pub(crate) fn staff(f: &Fx, name: &str, perms: &str) -> AuthUser {
    auth::create_user(&f.ctx.conn, 1, name, name, Role::Cashier, "5678", &f.now()).unwrap();
    f.ctx
        .conn
        .execute("UPDATE users SET permissions_json = ?1 WHERE username = ?2", params![perms, name])
        .unwrap();
    auth::login(&f.ctx.conn, &f.ctx.env, name, "5678", &f.now()).unwrap()
}

pub(crate) fn medicine(f: &Fx, brand: &str, form: &str, tax_bp: i64, controlled: bool) -> i64 {
    let mut m = med(brand, &format!("{brand} salt"), form);
    m.tax_bp = tax_bp;
    m.is_controlled_drug = controlled;
    td::create(&f.ctx, &f.owner, &m, &[], &f.now()).unwrap().id
}

/// Receives stock for one medicine: (batch, expiry MM/YY, paid, foc, cost, mrp) per row, one GRN.
pub(crate) fn stock(f: &Fx, mid: i64, rows: &[(&str, &str, i64, i64, i64, i64)]) -> Vec<i64> {
    let sup = match f
        .ctx
        .conn
        .query_row("SELECT id FROM suppliers WHERE name = 'Dist'", [], |r| r.get::<_, i64>(0))
    {
        Ok(id) => id,
        Err(_) => {
            suppliers::create(
                &f.ctx,
                &f.owner,
                &SupplierInput {
                    name: "Dist".into(),
                    whatsapp_phone: "03001234567".into(),
                    address: String::new(),
                    is_active: true,
                },
                &f.now(),
            )
            .unwrap()
            .id
        }
    };
    let paid: i64 = rows.iter().map(|r| r.2).sum();
    let foc: i64 = rows.iter().map(|r| r.3).sum();
    let d = po::create_draft(
        &f.ctx,
        &f.owner,
        &PoInput {
            supplier_id: sup,
            items: vec![PoLineInput {
                medicine_id: mid,
                ordered_ea: paid,
                expected_foc_ea: foc,
                expected_cost_per_ea_paisa: rows[0].4,
            }],
        },
        &f.now(),
    )
    .unwrap();
    let p = po::approve(&f.ctx, &f.owner, OWNER_PIN, d.id, &f.now()).unwrap();
    let item = p.items[0].id;
    grn::post(
        &f.ctx,
        &f.owner,
        &GrnInput {
            po_id: p.id,
            // EA-10: a supplier invoice number is required and unique per supplier; one GRN per PO here.
            supplier_invoice_no: format!("TEST-SI-{}", p.id),
            lines: rows
                .iter()
                .map(|r| LineInput {
                    po_item_id: item,
                    batch_number: r.0.into(),
                    expiry: r.1.into(),
                    drap_serial: String::new(),
                    received_ea: r.2,
                    received_foc_ea: r.3,
                    cost_per_ea_paisa: r.4,
                    mrp_per_ea_paisa: r.5,
                })
                .collect(),
        },
        &f.now(),
    )
    .unwrap()
    .batch_ids
}

pub(crate) fn open(f: &Fx, u: &AuthUser) {
    shift::open(&f.ctx, u, 50_000, &f.now()).unwrap();
}

/// EA-08: one drawer, one shift. Closes `u`'s shift (blind closing, zero declarations) so the next user can open.
pub(crate) fn hand_over(f: &Fx, u: &AuthUser) {
    shift::close(&f.ctx, u, &shift::CloseInput::default(), &f.now()).unwrap();
}

pub(crate) fn line(mid: i64, qty: i64) -> SaleLineInput {
    SaleLineInput {
        medicine_id: mid,
        qty_ea: qty,
        dose_pattern: String::new(),
        duration_code: String::new(),
        verify: vec![],
    }
}

pub(crate) fn cash(amount: i64) -> Vec<PaymentInput> {
    vec![PaymentInput {
        channel: "CASH".into(),
        amount_paisa: amount,
    }]
}

pub(crate) fn sale(lines: Vec<SaleLineInput>) -> SaleInput {
    SaleInput {
        lines,
        ..Default::default()
    }
}

/// Quotes, then pays the exact total in cash.
pub(crate) fn sell(f: &Fx, u: &AuthUser, mut input: SaleInput) -> Result<pos::SaleResult> {
    let total = pos::quote(&f.ctx, u, &input, &f.now())?.grand_total_paisa;
    if input.payments.is_empty() && total > 0 {
        input.payments = cash(total);
    }
    pos::post_sale(&f.ctx, u, &input, &f.now())
}

fn rows_of(f: &Fx, inv: i64) -> Vec<(i64, i64, i64)> {
    let mut st = f
        .ctx
        .conn
        .prepare("SELECT batch_id, is_foc, sold_ea FROM sales_items WHERE invoice_id = ?1 ORDER BY id")
        .unwrap();
    let r = st.query_map(params![inv], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
    r.map(|x| x.unwrap()).collect()
}

pub(crate) fn healthy(f: &Fx) {
    assert_eq!(
        q(f, "SELECT count(*) FROM v_stock_discrepancies"),
        0,
        "movement sums must equal the batch cache"
    );
    let reports = chain::verify_all(&f.ctx.conn, &f.ctx.env.chain_key).unwrap();
    assert!(
        chain::is_healthy(&reports),
        "{:?}",
        reports.iter().filter(|r| !r.ok()).collect::<Vec<_>>()
    );
    assert_eq!(
        q(f, "SELECT count(*) FROM sales_invoices i WHERE grand_total_paisa <> (SELECT COALESCE(SUM(amount_paisa),0) FROM invoice_payments p WHERE p.invoice_id = i.id)"),
        0,
        "payments must equal the grand total"
    );
    let custs: Vec<(i64, i64)> = {
        let mut st = f.ctx.conn.prepare("SELECT id, current_balance_paisa FROM customers").unwrap();
        let r = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        r.map(|x| x.unwrap()).collect()
    };
    for (id, bal) in custs {
        assert_eq!(customers::balance_from_ledger(&f.ctx.conn, id).unwrap(), bal);
    }
}

// ------------------------------------------------------------------ FEFO

#[test]
fn fefo_split_across_batches_paid_before_foc() {
    let f = fx();
    let m = medicine(&f, "Panadol", "TABLET", 0, false);
    // later paid, earlier paid, same-expiry paid + FOC
    let late = stock(&f, m, &[("LATE", "12/28", 50, 0, 100, 150)]);
    let early = stock(&f, m, &[("EARLY", "06/27", 10, 0, 100, 150)]);
    let mid = stock(&f, m, &[("MID", "09/27", 5, 5, 100, 150)]); // [paid, foc]
    open(&f, &f.owner);
    let r = sell(&f, &f.owner, sale(vec![line(m, 22)])).unwrap();
    // 10 EARLY, then MID paid 5 before MID FOC 5, then 2 from LATE.
    assert_eq!(
        rows_of(&f, r.invoice_id),
        vec![(early[0], 0, 10), (mid[0], 0, 5), (mid[1], 1, 5), (late[0], 0, 2)]
    );
    assert_eq!(r.grand_total_paisa, 22 * 150);
    // An earlier-expiring FOC batch sells before a later paid batch.
    let foc_first = stock(&f, m, &[("FOCX", "01/27", 1, 3, 100, 150)]);
    let r2 = sell(&f, &f.owner, sale(vec![line(m, 4)])).unwrap();
    assert_eq!(rows_of(&f, r2.invoice_id), vec![(foc_first[0], 0, 1), (foc_first[1], 1, 3)]);
    healthy(&f);
}

#[test]
fn fefo_skips_recalled_expired_and_reports_shortage() {
    let f = fx();
    let m = medicine(&f, "Brufen", "TABLET", 0, false);
    let soon = stock(&f, m, &[("SOON", "01/27", 10, 0, 100, 200)]); // expires 2027-01-31
    let bad = stock(&f, m, &[("BAD", "03/27", 10, 0, 100, 200)]);
    let good = stock(&f, m, &[("GOOD", "12/28", 10, 0, 100, 200)]);
    returns::record_recall(
        &f.ctx,
        &f.owner,
        &RecallInput {
            recall_ref: "DRAP-1".into(),
            medicine_id: m,
            batch_number: "BAD".into(),
            reason: "test".into(),
        },
        &f.now(),
    )
    .unwrap();
    open(&f, &f.owner);
    // After SOON expires (local date 2027-02-01) only GOOD is sellable.
    f.clock.set("2027-02-01 00:30:00");
    let r = sell(&f, &f.owner, sale(vec![line(m, 4)])).unwrap();
    assert_eq!(rows_of(&f, r.invoice_id), vec![(good[0], 0, 4)]);
    let e = sell(&f, &f.owner, sale(vec![line(m, 7)])).unwrap_err();
    assert!(e.to_string().contains("Line 1: only 6 EA"), "{e}");
    // Expiry uses the local date: 2027-01-31 19:30 UTC is already 2027-02-01 in Karachi.
    f.clock.set("2027-01-31 19:30:00");
    assert!(pos::quote(&f.ctx, &f.owner, &sale(vec![line(m, 7)]), &f.now()).is_err());
    f.clock.set("2027-01-31 18:00:00");
    let r = sell(&f, &f.owner, sale(vec![line(m, 2)])).unwrap();
    assert_eq!(rows_of(&f, r.invoice_id), vec![(soon[0], 0, 2)]);
    let _ = bad;
    healthy(&f);
}

// ------------------------------------------------------------------ dose calculator

#[test]
fn dose_calculator_table() {
    // (pattern, duration, form, ml/bottle) -> (days, qty)
    let table: &[(&str, &str, &str, i64, i64, i64)] = &[
        ("1-0-1", "5D", "TABLET", 0, 5, 10),
        ("1-1-1", "1W", "CAPSULE", 0, 7, 21),
        ("0-0-1", "1M", "TABLET", 0, 30, 30),
        ("0.5-0-0.5", "5D", "TABLET", 0, 5, 5),
        ("0.5-0-0", "5D", "TABLET", 0, 5, 3), // 2.5 tablets -> 3
        ("Q8H", "5D", "TABLET", 0, 5, 15),
        ("Q6H", "2D", "INJECTION_VIAL", 0, 2, 8),
        ("BD", "2W", "TABLET", 0, 14, 28),
        ("TDS", "3", "CAPSULE", 0, 3, 9),
        ("OD", "6M", "TABLET", 0, 180, 180),
        ("1-1-1-1", "10D", "DRIP_IV", 0, 10, 40),
        ("5ml 1-1-1", "5D", "SYRUP", 60, 5, 2),  // 75 ml / 60 -> 2 bottles
        ("5ml 1-0-1", "6D", "SYRUP", 60, 6, 1),  // 60 ml exactly -> 1
        ("2.5ml BD", "7D", "DROPS", 15, 7, 3),   // 35 ml / 15 -> 3
        ("10ml TDS", "1M", "SYRUP", 120, 30, 8), // 900 ml / 120 -> 8
        ("5ml 0.5-0-0.5", "4D", "SYRUP", 100, 4, 1),
    ];
    for (p, d, form, ml, days, qty) in table {
        let r = dose::calculate(p, d, form, *ml).unwrap_or_else(|e| panic!("{p} {d}: {e}"));
        assert_eq!((r.days_supply, r.qty_ea), (*days, *qty), "{p} {d} {form}");
    }
    let r = dose::calculate("1-0-1", "7D", "TABLET", 0).unwrap();
    assert_eq!(r.schedule_roman_ur, "Subah 1, Dopahar 0, Raat 1 - 7 din / 7 Days");
    assert_eq!(r.schedule_en, "Morning 1, Noon 0, Night 1 - 7 Days");
    let r = dose::calculate("5ml 1-1-1", "5D", "SYRUP", 60).unwrap();
    assert_eq!(
        (r.total_ml, r.schedule_roman_ur.as_str()),
        (75, "Subah 5ml, Dopahar 5ml, Raat 5ml - 5 din / 5 Days")
    );
    // Rejections
    for (p, d, form) in [
        ("1-0-1", "5D", "SYRUP"),   // liquid needs ml
        ("5ml BD", "5D", "TABLET"), // ml only for liquids
        ("0-0-0", "5D", "TABLET"),
        ("0.3-0-1", "5D", "TABLET"),
        ("Q5H", "5D", "TABLET"),
        ("1-0-1", "0D", "TABLET"),
        ("1-0-1", "2Y", "TABLET"),
        ("1-0-1", "400", "TABLET"),
        ("", "5D", "TABLET"),
    ] {
        assert!(dose::calculate(p, d, form, 60).is_err(), "{p} {d} {form} should fail");
    }
}

// ------------------------------------------------------------------ arithmetic and tax

#[test]
fn rounding_and_arithmetic_invariants() {
    assert_eq!(rupee_rounding_diff(12_349), -49);
    assert_eq!(rupee_rounding_diff(12_350), 50);
    assert_eq!(rupee_rounding_diff(12_300), 0);
    assert_eq!(div_half_up(5, 2, "x").unwrap(), 3);
    assert_eq!(div_half_up(4, 3, "x").unwrap(), 1);
    // Deterministic sweep over prices, quantities, discounts and tax rates in both modes.
    let mut seed: u64 = 42;
    let mut rnd = |n: u64| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) % n
    };
    for _ in 0..20_000 {
        let mrp = 1 + rnd(500_000) as i64;
        let qty = 1 + rnd(500) as i64;
        let dbp = rnd(10_001) as i64;
        let tbp = rnd(3_000) as i64;
        for inclusive in [true, false] {
            let (gross, disc, tax, incl, total) = price_row(mrp, qty, dbp, tbp, inclusive).unwrap();
            assert_eq!(gross, mrp * qty);
            assert!(disc >= 0 && disc <= gross);
            assert_eq!(total, gross - disc + tax, "line arithmetic (schema CHECK)");
            if inclusive {
                assert_eq!(tax, 0);
                assert!(incl <= gross - disc);
            } else {
                assert_eq!(incl, 0);
            }
            let rd = rupee_rounding_diff(total);
            assert!((-49..=50).contains(&rd));
            assert_eq!((total + rd) % 100, 0);
        }
    }
    // Overflow is an error, never a wrap.
    assert!(price_row(i64::MAX / 2, 3, 0, 0, true).is_err());
}

#[test]
fn tax_inclusive_and_tax_added_modes_with_discount() {
    let f = fx();
    let m = medicine(&f, "Augmentin", "TABLET", 1700, false); // 17 %
    stock(&f, m, &[("A1", "12/28", 100, 0, 5000, 11_700)]); // MRP 117.00
    td::save_discount(
        &f.ctx,
        &f.owner,
        OWNER_PIN,
        &DiscountInput {
            scope_type: "ITEM".into(),
            medicine_id: Some(m),
            target_value: String::new(),
            discount_bp: 1000, // 10 %
            is_active: true,
        },
        &f.now(),
    )
    .unwrap();
    open(&f, &f.owner);
    // Inclusive (default): gross 3 x 117 = 351.00, discount 35.10, net 315.90, tax inside = 315.90*17/117 = 45.90.
    let r = sell(&f, &f.owner, sale(vec![line(m, 3)])).unwrap();
    let (tax, incl, total, sub, disc, tt, rd, grand): (i64, i64, i64, i64, i64, i64, i64, i64) = f
        .ctx
        .conn
        .query_row(
            "SELECT s.tax_paisa, s.tax_included_paisa, s.line_total_paisa, i.subtotal_paisa, i.discount_total_paisa, i.tax_total_paisa,
                i.rounding_diff_paisa, i.grand_total_paisa FROM sales_items s JOIN sales_invoices i ON i.id = s.invoice_id WHERE i.id = ?1",
            params![r.invoice_id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            },
        )
        .unwrap();
    assert_eq!((tax, incl, total), (0, 4590, 31_590));
    assert_eq!((sub, disc, tt, rd, grand), (35_100, 3510, 0, 10, 31_600));
    // Tax added on top: net 315.90 + 17 % = 53.70 -> 369.60, rounds to 370.00.
    f.ctx.conn.execute("UPDATE app_settings SET tax_inclusive = 0", []).unwrap();
    let r = sell(&f, &f.owner, sale(vec![line(m, 3)])).unwrap();
    let (tax, incl, total, grand): (i64, i64, i64, i64) = f
        .ctx
        .conn
        .query_row(
            "SELECT s.tax_paisa, s.tax_included_paisa, s.line_total_paisa, i.grand_total_paisa FROM sales_items s
             JOIN sales_invoices i ON i.id = s.invoice_id WHERE i.id = ?1",
            params![r.invoice_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!((tax, incl, total, grand), (5370, 0, 36_960, 37_000));
    healthy(&f);
}

// ------------------------------------------------------------------ payments, controlled, verify

#[test]
fn split_and_credit_payments() {
    let f = fx();
    let m = medicine(&f, "Flagyl", "TABLET", 0, false);
    stock(&f, m, &[("F1", "12/28", 100, 0, 100, 1000)]);
    open(&f, &f.owner);
    let input = |pays: Vec<(&str, i64)>, cust: Option<i64>| SaleInput {
        customer_id: cust,
        lines: vec![line(m, 10)], // 100.00
        payments: pays
            .into_iter()
            .map(|(c, a)| PaymentInput {
                channel: c.into(),
                amount_paisa: a,
            })
            .collect(),
        ..Default::default()
    };
    let e = pos::post_sale(&f.ctx, &f.owner, &input(vec![("CASH", 5000), ("CARD", 4000)], None), &f.now()).unwrap_err();
    assert!(e.to_string().starts_with("Payment:"), "{e}");
    let r = pos::post_sale(
        &f.ctx,
        &f.owner,
        &input(vec![("CASH", 6000), ("CARD", 2500), ("BANK_ONLINE", 1500)], None),
        &f.now(),
    )
    .unwrap();
    let mode: String = f
        .ctx
        .conn
        .query_row(
            "SELECT payment_mode FROM sales_invoices WHERE id = ?1",
            params![r.invoice_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(mode, "SPLIT");
    // CREDIT needs a customer, then the limit applies.
    assert!(pos::post_sale(&f.ctx, &f.owner, &input(vec![("CREDIT", 10_000)], None), &f.now()).is_err());
    let c = customers::create(
        &f.ctx,
        &f.owner,
        &CustomerInput {
            name: "Ali".into(),
            phone: "0300 7654321".into(),
            cnic: String::new(),
            credit_limit_paisa: 15_000,
        },
        &f.now(),
    )
    .unwrap();
    pos::post_sale(
        &f.ctx,
        &f.owner,
        &input(vec![("CASH", 2000), ("CREDIT", 8000)], Some(c.id)),
        &f.now(),
    )
    .unwrap();
    let e = pos::post_sale(&f.ctx, &f.owner, &input(vec![("CREDIT", 10_000)], Some(c.id)), &f.now()).unwrap_err();
    assert!(e.to_string().contains("credit limit"), "{e}");
    assert_eq!(customers::get(&f.ctx.conn, c.id).unwrap().current_balance_paisa, 8000);
    // A cashier cannot give credit limits.
    let cashier = staff(&f, "c1", r#"{"pos_sale":true}"#);
    assert!(matches!(
        customers::create(
            &f.ctx,
            &cashier,
            &CustomerInput {
                name: "B".into(),
                phone: "03001111111".into(),
                cnic: String::new(),
                credit_limit_paisa: 100
            },
            &f.now()
        ),
        Err(CoreError::Forbidden(_))
    ));
    healthy(&f);
}

#[test]
fn controlled_guard_writes_narcotics_rows_per_batch() {
    let f = fx();
    let m = medicine(&f, "Tramal", "CAPSULE", 0, true);
    stock(&f, m, &[("T1", "06/27", 5, 0, 100, 500)]);
    stock(&f, m, &[("T2", "12/27", 10, 0, 100, 500)]);
    open(&f, &f.owner);
    let mut input = sale(vec![line(m, 8)]);
    let e = sell(&f, &f.owner, input.clone()).unwrap_err();
    assert!(e.to_string().starts_with("Patient:"), "{e}");
    assert!(pos::quote(&f.ctx, &f.owner, &input, &f.now()).unwrap().needs_patient);
    input.patient = PatientInput {
        name: "Bilal".into(),
        id_phone: "35202-1234567-1".into(),
        doctor: "Dr Khan".into(),
        prescription_ref: "RX-77".into(),
    };
    let r = sell(&f, &f.owner, input).unwrap();
    let rows: Vec<(i64, String)> = {
        let mut st = f
            .ctx
            .conn
            .prepare("SELECT qty_out_ea, patient_name FROM narcotics_register WHERE entry_type = 'SALE' AND ref_number = ?1 ORDER BY id")
            .unwrap();
        let x = st.query_map(params![r.invoice_number], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        x.map(|v| v.unwrap()).collect()
    };
    assert_eq!(rows, vec![(5, "Bilal".to_string()), (3, "Bilal".to_string())]);
    // Narcotics balance equals batch stock.
    assert_eq!(
        q(&f, "SELECT COALESCE(SUM(qty_in_ea - qty_out_ea),0) FROM narcotics_register"),
        q(&f, "SELECT SUM(remaining_ea) FROM stock_batches")
    );
    healthy(&f);
}

#[test]
fn blind_verify_scans() {
    let f = fx();
    let m = td::create(
        &f.ctx,
        &f.owner,
        &med("Risek", "Omeprazole", "CAPSULE"),
        &[NewBarcode {
            barcode: "8964000123456".into(),
            label: "UNIT".into(),
        }],
        &f.now(),
    )
    .unwrap()
    .id;
    stock(&f, m, &[("AB12", "03/27", 2, 0, 100, 900)]);
    stock(&f, m, &[("CD34", "08/28", 10, 0, 100, 900)]);
    open(&f, &f.owner);
    assert_eq!(
        parse_scan("01089640001234561727033110AB12\u{1d}21SER9"),
        Scan::Batch {
            batch: "AB12".into(),
            year_month: "2027-03".into()
        }
    );
    assert_eq!(
        parse_scan("(01)08964000123456(17)270331(10)AB12"),
        Scan::Batch {
            batch: "AB12".into(),
            year_month: "2027-03".into()
        }
    );
    assert_eq!(
        parse_scan("ab12 03/27"),
        Scan::Batch {
            batch: "AB12".into(),
            year_month: "2027-03".into()
        }
    );
    let mut l = line(m, 3); // 2 from AB12 + 1 from CD34
    assert_eq!(
        pos::quote(&f.ctx, &f.owner, &sale(vec![l.clone()]), &f.now()).unwrap().lines[0].verify_needed,
        2
    );
    // Wrong (later) pack scanned first is refused without naming the right batch.
    l.verify = vec!["CD34 08/28".into()];
    let e = sell(&f, &f.owner, sale(vec![l.clone()])).unwrap_err();
    assert!(e.to_string().contains("scan 2 pack"), "{e}");
    l.verify = vec!["ZZ99 03/27".into(), "CD34 08/28".into()];
    let e = sell(&f, &f.owner, sale(vec![l.clone()])).unwrap_err();
    assert!(
        e.to_string().contains("not the one to sell first") && !e.to_string().contains("AB12"),
        "{e}"
    );
    l.verify = vec!["4000000000000".into(), "CD34 08/28".into()];
    assert!(sell(&f, &f.owner, sale(vec![l.clone()]))
        .unwrap_err()
        .to_string()
        .contains("different product"));
    // 2D for the first pack + 1D product barcode for the second.
    l.verify = vec!["01089640001234561727033110AB12".into(), "8964000123456".into()];
    sell(&f, &f.owner, sale(vec![l])).unwrap();
    // DRAP 2D switched on: verification becomes mandatory.
    f.ctx.conn.execute("UPDATE app_settings SET drap_2d_enabled = 1", []).unwrap();
    assert!(sell(&f, &f.owner, sale(vec![line(m, 1)])).is_err());
    healthy(&f);
}

#[test]
fn permissions_shift_and_held_bills() {
    let f = fx();
    let m = medicine(&f, "Disprin", "TABLET", 0, false);
    stock(&f, m, &[("D1", "12/28", 20, 0, 10, 50)]);
    // No pos_sale -> forbidden; pos_sale without an open shift -> asked to open one.
    let none = staff(&f, "noperm", "{}");
    assert!(matches!(sell(&f, &none, sale(vec![line(m, 1)])), Err(CoreError::Forbidden(_))));
    let c = staff(&f, "seller", r#"{"pos_sale":true}"#);
    assert!(sell(&f, &c, sale(vec![line(m, 1)]))
        .unwrap_err()
        .to_string()
        .contains("open your shift"));
    open(&f, &c);
    assert!(shift::open(&f.ctx, &c, 0, &f.now()).is_err(), "one open shift per user");
    let r = sell(&f, &c, sale(vec![line(m, 2)])).unwrap();
    assert_eq!(r.invoice_number, "INV-000001");
    assert_eq!(r.grand_total_paisa, 100);
    // F2 / F3
    let h = pos::hold(&f.ctx, &c, None, r#"{"lines":[1]}"#, &f.now()).unwrap();
    assert!(pos::hold(&f.ctx, &c, None, "not json", &f.now()).is_err());
    assert_eq!(pos::list_held(&f.ctx, &c).unwrap().len(), 1);
    pos::recall_held(&f.ctx, &c, h.id, &f.now()).unwrap();
    assert_eq!(pos::list_held(&f.ctx, &c).unwrap().len(), 0);
    assert_eq!(q(&f, "SELECT count(*) FROM audit_log WHERE event_type = 'HELD_BILL_RECALLED'"), 1);
    pos::log_line_cancel(&f.ctx, &c, m, 3, &f.now()).unwrap();
    assert_eq!(q(&f, "SELECT count(*) FROM audit_log WHERE event_type = 'LINE_CANCELLED_F8'"), 1);
    healthy(&f);
}

// ------------------------------------------------------------------ rollback

#[test]
fn sale_is_atomic_and_rolls_back_on_failure() {
    let f = fx();
    let m = medicine(&f, "Ponstan", "TABLET", 0, false);
    stock(&f, m, &[("P1", "12/28", 10, 0, 10, 100)]);
    open(&f, &f.owner);
    let before = (
        q(&f, "SELECT count(*) FROM sales_invoices"),
        q(&f, "SELECT count(*) FROM stock_movements"),
        q(&f, "SELECT remaining_ea FROM stock_batches"),
        q(&f, "SELECT count(*) FROM audit_log"),
    );
    // Fail at the very last insert (payments), after header, items and movements were written.
    f.ctx
        .conn
        .execute_batch("CREATE TEMP TRIGGER boom BEFORE INSERT ON invoice_payments BEGIN SELECT RAISE(ABORT, 'disk full'); END;")
        .unwrap();
    assert!(sell(&f, &f.owner, sale(vec![line(m, 4)])).is_err());
    let after = (
        q(&f, "SELECT count(*) FROM sales_invoices"),
        q(&f, "SELECT count(*) FROM stock_movements"),
        q(&f, "SELECT remaining_ea FROM stock_batches"),
        q(&f, "SELECT count(*) FROM audit_log"),
    );
    assert_eq!(before, after);
    f.ctx.conn.execute_batch("DROP TRIGGER boom;").unwrap();
    // The invoice number was not burned.
    assert_eq!(sell(&f, &f.owner, sale(vec![line(m, 4)])).unwrap().invoice_number, "INV-000001");
    healthy(&f);
}

// ------------------------------------------------------------------ returns

#[test]
fn partial_return_rounding_and_full_return() {
    // Unit rule: 1000 over 3 EA -> 333, 333, then the remainder 334.
    assert_eq!(line_refund(1000, 3, 0, 0, 1).unwrap(), 333);
    assert_eq!(line_refund(1000, 3, 1, 333, 1).unwrap(), 333);
    assert_eq!(line_refund(1000, 3, 2, 666, 1).unwrap(), 334);
    assert_eq!(line_refund(1000, 3, 0, 0, 2).unwrap(), 667);
    assert!(line_refund(1000, 3, 3, 1000, 1).is_err());
    let f = fx();
    let m = medicine(&f, "Calpol", "SYRUP", 0, false);
    stock(&f, m, &[("S1", "12/28", 20, 0, 100, 333)]); // 3.33 each
    open(&f, &f.owner);
    let r = sell(&f, &f.owner, sale(vec![line(m, 3)])).unwrap(); // 9.99 -> 10.00 (rounding +1)
    assert_eq!((r.grand_total_paisa, r.rounding_diff_paisa), (1000, 1));
    let item = q(&f, "SELECT id FROM sales_items");
    let ret = |n: i64| {
        custret::post(
            &f.ctx,
            &f.owner,
            &CustomerReturnInput {
                invoice_ref: r.qr_payload.clone(),
                lines: vec![ReturnLine {
                    sales_item_id: item,
                    returned_ea: n,
                }],
                refund_mode: "CASH".into(),
                owner_pin: OWNER_PIN.into(),
            },
            &f.now(),
        )
    };
    let a = ret(1).unwrap();
    assert_eq!((a.refund_amount_paisa, a.full_return), (333, false));
    let b = ret(2).unwrap(); // remainder of the line 666 + rounding 1
    assert_eq!((b.refund_amount_paisa, b.full_return), (667, true));
    assert_eq!(a.refund_amount_paisa + b.refund_amount_paisa, r.grand_total_paisa);
    assert_eq!(q(&f, "SELECT remaining_ea FROM stock_batches"), 20);
    healthy(&f);
}

#[test]
fn double_return_is_locked_and_permissions() {
    let f = fx();
    let m = medicine(&f, "Arinac", "TABLET", 0, true);
    stock(&f, m, &[("R1", "12/28", 10, 0, 100, 1000)]);
    let cust = customers::create(
        &f.ctx,
        &f.owner,
        &CustomerInput {
            name: "Sana".into(),
            phone: "03215550000".into(),
            cnic: String::new(),
            credit_limit_paisa: 100_000,
        },
        &f.now(),
    )
    .unwrap();
    open(&f, &f.owner);
    let mut input = sale(vec![line(m, 4)]);
    input.customer_id = Some(cust.id);
    input.payments = vec![PaymentInput {
        channel: "CREDIT".into(),
        amount_paisa: 4000,
    }];
    input.patient = PatientInput {
        name: "Sana".into(),
        id_phone: "03215550000".into(),
        doctor: "Dr A".into(),
        prescription_ref: "RX1".into(),
    };
    let r = pos::post_sale(&f.ctx, &f.owner, &input, &f.now()).unwrap();
    let item = q(&f, "SELECT id FROM sales_items");
    let req = |n: i64, pin: &str, mode: &str| CustomerReturnInput {
        invoice_ref: r.invoice_number.clone(),
        lines: vec![ReturnLine {
            sales_item_id: item,
            returned_ea: n,
        }],
        refund_mode: mode.into(),
        owner_pin: pin.into(),
    };
    // A pos_sale cashier needs the Owner PIN; wrong PIN is refused and logged as a failed attempt.
    let c = staff(&f, "c2", r#"{"pos_sale":true}"#);
    hand_over(&f, &f.owner);
    open(&f, &c);
    assert!(custret::post(&f.ctx, &c, &req(1, "", "CASH"), &f.now()).is_err());
    assert!(custret::post(&f.ctx, &c, &req(1, "999999", "CASH"), &f.now()).is_err());
    let a = custret::post(&f.ctx, &c, &req(3, OWNER_PIN, "CREDIT_ADJUST"), &f.now()).unwrap();
    assert_eq!(a.refund_amount_paisa, 3000);
    assert_eq!(customers::get(&f.ctx.conn, cust.id).unwrap().current_balance_paisa, 1000);
    // Double return: only 1 EA is left.
    let e = custret::post(&f.ctx, &c, &req(2, OWNER_PIN, "CASH"), &f.now()).unwrap_err();
    assert!(e.to_string().contains("only 1 EA left"), "{e}");
    // Even a direct DB write cannot over-return (schema CHECK).
    assert!(f
        .ctx
        .conn
        .execute("UPDATE sales_items SET returned_ea = 5 WHERE id = ?1", params![item])
        .is_err());
    // A cashier with pos_return approves their own return without a PIN.
    let rr = staff(&f, "c3", r#"{"pos_return":true}"#);
    hand_over(&f, &c);
    open(&f, &rr);
    // Credit invoice: the return goes back to the Credit Account, never cash (audit fix 3d).
    assert!(custret::post(&f.ctx, &rr, &req(1, "", "CASH"), &f.now()).is_err());
    let b = custret::post(&f.ctx, &rr, &req(1, "", "CREDIT_ADJUST"), &f.now()).unwrap();
    assert!(b.full_return);
    assert!(custret::post(&f.ctx, &rr, &req(1, "", "CREDIT_ADJUST"), &f.now()).is_err());
    assert_eq!(q(&f, "SELECT returned_ea FROM sales_items"), 4);
    assert_eq!(
        q(&f, "SELECT count(*) FROM narcotics_register WHERE entry_type = 'CUSTOMER_RETURN'"),
        2
    );
    // Tampered QR is refused.
    let mut bad = r.qr_payload.clone();
    bad.replace_range(bad.len() - 1.., if bad.ends_with('0') { "1" } else { "0" });
    assert!(custret::lookup(&f.ctx, &f.owner, &bad).is_err());
    healthy(&f);
}

// ------------------------------------------------------------------ QR, receipt, print

#[test]
fn compact_qr_size_cap_and_receipt() {
    let f = fx();
    let key = &f.ctx.env.chain_key;
    let worst = receipt::qr_payload(key, "INV-C99-999999999", "2099-12-31 23:59:59", 9_999_999_999_999).unwrap();
    assert!(worst.len() <= receipt::QR_MAX_BYTES, "{} bytes", worst.len());
    assert_eq!(receipt::verify_qr(key, &worst).unwrap(), "INV-C99-999999999");
    let forged = worst.replace("9999999999999|", "1|");
    assert!(receipt::verify_qr(key, &forged).is_err());
    assert!(receipt::qr_payload(key, &"X".repeat(100), "2099-12-31 23:59:59", 1).is_err());

    let m = medicine(&f, "Amoxil", "CAPSULE", 0, false);
    stock(&f, m, &[("AX1", "12/28", 30, 0, 100, 1250)]);
    open(&f, &f.owner);
    let mut l = line(m, 21);
    l.dose_pattern = "1-1-1".into();
    l.duration_code = "1W".into();
    let r = sell(&f, &f.owner, sale(vec![l])).unwrap();
    let rc = receipt::build(&f.ctx.conn, r.invoice_id, false).unwrap();
    let text: Vec<&str> = rc.lines.iter().map(|l| l.text.as_str()).collect();
    assert!(text.iter().any(|t| t.contains("B:AX1 Exp:2028-12")), "{text:?}");
    assert!(text.iter().any(|t| t.contains("Morning 1, Noon 1, Night 1 - 7 Days")), "{text:?}");
    assert!(rc.lines.iter().all(|l| l.text.is_ascii() && l.text.len() <= rc.width_chars));
    let bytes = receipt::escpos(&rc);
    assert_eq!(&bytes[..2], &[0x1b, b'@']);
    let qr = r.qr_payload.as_bytes();
    assert!(bytes.windows(qr.len()).any(|w| w == qr), "QR data is embedded");
    assert_eq!(&bytes[bytes.len() - 4..], &[0x1d, b'V', 66, 0], "ends with a cut");
    assert!(receipt::build(&f.ctx.conn, r.invoice_id, true)
        .unwrap()
        .lines
        .iter()
        .any(|l| l.text.contains("REPRINT")));
}

#[derive(Default)]
struct FakeSpooler {
    calls: Vec<String>,
    data: Vec<u8>,
    chunk: usize,
    fail_write: bool,
}

impl RawPrinter for FakeSpooler {
    fn open(&mut self, printer: &str) -> Result<()> {
        self.calls.push(format!("open:{printer}"));
        Ok(())
    }
    fn start_doc(&mut self, doc: &str, datatype: &str) -> Result<()> {
        self.calls.push(format!("start:{doc}:{datatype}"));
        Ok(())
    }
    fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        if self.fail_write {
            return Err(CoreError::Invalid("paper out".into()));
        }
        let n = bytes.len().min(self.chunk);
        self.data.extend_from_slice(&bytes[..n]);
        self.calls.push("write".into());
        Ok(n)
    }
    fn end_doc(&mut self) -> Result<()> {
        self.calls.push("end".into());
        Ok(())
    }
    fn close(&mut self) {
        self.calls.push("close".into());
    }
}

#[test]
fn raw_spooler_print_path() {
    let bytes: Vec<u8> = (0..=255u8).cycle().take(1000).collect();
    let mut p = FakeSpooler {
        chunk: 300,
        ..Default::default()
    };
    print_raw(&mut p, "POS-80", "INV-000001", &bytes).unwrap();
    assert_eq!(p.data, bytes, "every byte reaches the spooler unchanged, in order");
    assert_eq!(p.calls.first().map(String::as_str), Some("open:POS-80"));
    assert_eq!(
        p.calls[1], "start:INV-000001:RAW",
        "RAW datatype: no driver rendering, no print dialog"
    );
    assert_eq!(p.calls.iter().filter(|c| *c == "write").count(), 4);
    assert_eq!(&p.calls[p.calls.len() - 2..], &["end".to_string(), "close".to_string()]);
    // A failing write still closes the printer and reports the error.
    let mut p = FakeSpooler {
        chunk: 10,
        fail_write: true,
        ..Default::default()
    };
    assert!(print_raw(&mut p, "POS-80", "INV-000002", &bytes).is_err());
    assert_eq!(p.calls.last().map(String::as_str), Some("close"));
    assert!(!p.calls.contains(&"end".to_string()));
}

// ------------------------------------------------------------------ performance (Section 0)

fn ms(d: std::time::Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Reference-machine targets: index lookup < 0.5 ms with 50,000 SKUs; scan to line <= 5 ms p95; Ctrl+S to print job
/// submitted <= 300 ms. Shared CI runners are too noisy to gate on, so this is ignored by default.
#[test]
#[ignore]
fn perf_section0_targets() {
    use std::time::Instant;
    let idx = MedicineIndex::new();
    for i in 0..50_000i64 {
        idx.upsert_medicine(MedicineSummary {
            id: i,
            product_code: format!("MED-{i:05}"),
            brand_name: format!("Brand {i}"),
            generic_formula: "x".into(),
            strength: String::new(),
            is_controlled: false,
        });
        idx.upsert_barcode(&format!("896{i:010}"), i, 1);
    }
    let t = Instant::now();
    for i in 0..10_000i64 {
        assert!(idx.lookup_barcode(&format!("896{:010}", (i * 7) % 50_000)).is_some());
    }
    let per = ms(t.elapsed()) / 10_000.0;
    println!("index lookup: {per:.4} ms");
    assert!(per < 0.5);

    let f = fx();
    let m = td::create(
        &f.ctx,
        &f.owner,
        &med("Perf", "Perf salt", "TABLET"),
        &[NewBarcode {
            barcode: "1234567890123".into(),
            label: "UNIT".into(),
        }],
        &f.now(),
    )
    .unwrap()
    .id;
    stock(&f, m, &[("P1", "12/28", 5000, 0, 10, 50), ("P2", "12/29", 5000, 0, 10, 60)]);
    open(&f, &f.owner);
    let mut scan_times = Vec::new();
    for _ in 0..200 {
        let t = Instant::now();
        let hit = pos::scan(&f.ctx, &f.owner, "1234567890123").unwrap();
        pos::quote(&f.ctx, &f.owner, &sale(vec![line(hit[0].medicine_id, 3)]), &f.now()).unwrap();
        scan_times.push(ms(t.elapsed()));
    }
    scan_times.sort_by(|a, b| a.total_cmp(b));
    let p95 = scan_times[189];
    println!("scan to priced line p95: {p95:.3} ms");
    assert!(p95 <= 5.0);
    let mut post_times = Vec::new();
    for _ in 0..50 {
        let lines: Vec<SaleLineInput> = (0..10).map(|_| line(m, 2)).collect();
        let t = Instant::now();
        let r = sell(&f, &f.owner, sale(lines)).unwrap();
        let bytes = receipt::escpos(&receipt::build(&f.ctx.conn, r.invoice_id, false).unwrap());
        let mut sink = FakeSpooler {
            chunk: usize::MAX,
            ..Default::default()
        };
        print_raw(&mut sink, "POS", &r.invoice_number, &bytes).unwrap();
        post_times.push(ms(t.elapsed()));
    }
    post_times.sort_by(|a, b| a.total_cmp(b));
    let p95 = post_times[47];
    println!("Ctrl+S (10 lines) to print job p95: {p95:.3} ms");
    assert!(p95 <= 300.0);
}
