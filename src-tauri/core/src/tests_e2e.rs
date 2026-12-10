//! End-to-end lifecycle tests (Owner-approved extra for Stage 5; tests and test helpers only, no production
//! logic). One pharmacy day on a fresh temp database with a fixed clock (2026-12-07 10:00 UTC) and clearly synthetic
//! data: Opening GRN -> PO -> Supplier GRN -> POS sale (Box/Strip/EA, FEFO) -> Split/Customer Credit payment -> Customer
//! Return -> Shift open/close + ledger balance -> tamper detection. Money assertions are exact paisa.
use crate::chain::{self, ChainIssue};
use crate::customers;
use crate::finance::{self, VoucherInput};
use crate::grn::{self, GrnInput, LineInput};
use crate::importer;
use crate::inventory::{self, StockFilter};
use crate::money::div_half_up;
use crate::po::{self, PoInput, PoLineInput};
use crate::pos::{self, PaymentInput, SaleInput, SaleLineInput};
use crate::shift::{self, CloseInput};
use crate::suppliers::{self, SupplierInput};
use crate::td::{self, NewBarcode};
use crate::tests_stage2::{fx, Fx, OWNER_PIN};
use crate::tests_stage4::{healthy, q, staff};
use crate::units::{Pack, PackQty};
use rusqlite::params;
use std::collections::BTreeMap;

const UNIT_BARCODE: &str = "8960000000017";
const BOX_BARCODE: &str = "8960000000024";

/// The lifecycle state the tamper tests start from.
pub(crate) struct Day {
    pub(crate) f: Fx,
    med: i64,
    supplier: i64,
    customer: i64,
    shift_id: i64,
    invoices: Vec<i64>,
}

fn csv_opening() -> Vec<u8> {
    let header = importer::template_csv().lines().next().unwrap_or_default().to_string();
    // Brand, formula, strength, company, form, pack, temp, strips/box, EA/strip, ml, rack, min, tax %, controlled,
    // barcode, default supplier, opening batch, expiry, qty, cost PKR, MRP PKR
    let row = format!(
        "TEST-Synthomol,Synthetic Salt,500mg,TEST Pharma,TABLET,10x10,ROOM_15_25C,10,10,0,T-01,20,17,N,{UNIT_BARCODE},,OPN-1,03/27,30,1.00,2.00"
    );
    format!("{header}\r\n{row}").into_bytes()
}

fn pays(legs: &[(&str, i64)]) -> Vec<PaymentInput> {
    legs.iter()
        .map(|(c, a)| PaymentInput {
            channel: (*c).into(),
            amount_paisa: *a,
        })
        .collect()
}

fn sale_line(mid: i64, qty: i64) -> SaleLineInput {
    SaleLineInput {
        medicine_id: mid,
        qty_ea: qty,
        dose_pattern: String::new(),
        duration_code: String::new(),
        verify: vec![],
    }
}

/// (batch_number, is_foc, sold_ea, tax_included_paisa, line_total_paisa) per sales row, in posting order.
fn rows_of(f: &Fx, invoice_id: i64) -> Vec<(String, i64, i64, i64, i64)> {
    let mut st = f
        .ctx
        .conn
        .prepare(
            "SELECT b.batch_number, s.is_foc, s.sold_ea, s.tax_included_paisa, s.line_total_paisa FROM sales_items s
             JOIN stock_batches b ON b.id = s.batch_id WHERE s.invoice_id = ?1 ORDER BY s.id",
        )
        .unwrap();
    let r = st
        .query_map(params![invoice_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
        .unwrap();
    r.map(|x| x.unwrap()).collect()
}

fn remaining(f: &Fx, batch: &str, foc: i64) -> i64 {
    f.ctx
        .conn
        .query_row(
            "SELECT remaining_ea FROM stock_batches WHERE batch_number = ?1 AND is_foc = ?2",
            params![batch, foc],
            |r| r.get(0),
        )
        .unwrap()
}

fn sales_item(f: &Fx, invoice_id: i64, batch: &str) -> i64 {
    f.ctx
        .conn
        .query_row(
            "SELECT s.id FROM sales_items s JOIN stock_batches b ON b.id = s.batch_id WHERE s.invoice_id = ?1 AND b.batch_number = ?2 AND s.is_foc = 0",
            params![invoice_id, batch],
            |r| r.get(0),
        )
        .unwrap()
}

/// Runs the whole lifecycle with exact assertions at each step and returns the posted day.
pub(crate) fn run_day() -> Day {
    let mut f = fx();
    let now = f.now();

    // 1) Opening GRN: one synthetic medicine imported with an opening batch (paid, 03/27, 30 EA at Rs 2.00 MRP).
    let bytes = csv_opening();
    let pv = td::import_preview(&f.ctx, &f.owner, "opening.csv", &bytes, &now).unwrap();
    assert!(pv.can_import, "{:?} {:?}", pv.file_errors, pv.rows);
    assert_eq!(pv.opening_cost_paisa, 3_000);
    let imp = td::import_commit(&mut f.ctx, &f.owner, OWNER_PIN, "opening.csv", &bytes, &pv.file_digest, &now).unwrap();
    assert_eq!(imp.grn_number.as_deref(), Some("GRN-OPENING-000001"));
    let med = imp.medicine_ids[0];
    assert_eq!(
        q(
            &f,
            "SELECT count(*) FROM stock_movements WHERE movement_type = 'OPENING_IN' AND qty_ea = 30"
        ),
        1
    );
    td::add_barcode(
        &f.ctx,
        &f.owner,
        med,
        &NewBarcode {
            barcode: BOX_BARCODE.into(),
            label: "BOX".into(),
        },
        &now,
    )
    .unwrap();

    // 2) PO: 200 paid + 20 FOC at Rs 1.20 cost, approved with the Owner PIN.
    let supplier = suppliers::create(
        &f.ctx,
        &f.owner,
        &SupplierInput {
            name: "TEST Supplier (synthetic)".into(),
            whatsapp_phone: "03000000000".into(),
            address: String::new(),
            is_active: true,
        },
        &now,
    )
    .unwrap()
    .id;
    let draft = po::create_draft(
        &f.ctx,
        &f.owner,
        &PoInput {
            supplier_id: supplier,
            items: vec![PoLineInput {
                medicine_id: med,
                ordered_ea: 200,
                expected_foc_ea: 20,
                expected_cost_per_ea_paisa: 120,
            }],
        },
        &now,
    )
    .unwrap();
    let approved = po::approve(&f.ctx, &f.owner, OWNER_PIN, draft.id, &now).unwrap();
    assert_eq!(approved.status, "APPROVED_SENT");

    // 3) Supplier GRN: SUP-A (03/27, same expiry as the opening batch) 100 paid + 20 FOC; SUP-B (12/28) 100 paid.
    let item = approved.items[0].id;
    let g = grn::post(
        &f.ctx,
        &f.owner,
        &GrnInput {
            po_id: approved.id,
            supplier_invoice_no: "TEST-INV-1".into(),
            lines: vec![
                LineInput {
                    po_item_id: item,
                    batch_number: "SUP-A".into(),
                    expiry: "03/27".into(),
                    drap_serial: String::new(),
                    received_ea: 100,
                    received_foc_ea: 20,
                    cost_per_ea_paisa: 120,
                    mrp_per_ea_paisa: 200,
                },
                LineInput {
                    po_item_id: item,
                    batch_number: "SUP-B".into(),
                    expiry: "12/28".into(),
                    drap_serial: String::new(),
                    received_ea: 100,
                    received_foc_ea: 0,
                    cost_per_ea_paisa: 120,
                    mrp_per_ea_paisa: 200,
                },
            ],
        },
        &now,
    )
    .unwrap();
    assert_eq!((g.total_cost_paisa, g.po_status.as_str()), (24_000, "COMPLETED_LOCKED"));
    assert_eq!(suppliers::get(&f.ctx.conn, supplier).unwrap().current_balance_paisa, 24_000);
    assert_eq!(remaining(&f, "SUP-A", 1), 20, "FOC is a separate batch");

    // 4) Shift open: cashier with a Rs 1,000.00 float.
    let cashier = staff(&f, "test-cashier", r#"{"pos_sale":true,"tf_khata_recovery":true}"#);
    let sh = shift::open(&f.ctx, &cashier, 100_000, &now).unwrap();
    let customer = customers::create(
        &f.ctx,
        &f.owner,
        &customers::CustomerInput {
            name: "TEST Credit Customer".into(),
            phone: "03000000001".into(),
            cnic: String::new(),
            credit_limit_paisa: 1_000_000,
        },
        &now,
    )
    .unwrap()
    .id;

    // 5) POS sale with Box/Strip/EA conversion: the box barcode adds 100 EA; 1 box + 2 strips + 3 EA = 123 EA.
    let hits = pos::scan(&f.ctx, &cashier, BOX_BARCODE).unwrap();
    assert_eq!((hits[0].medicine_id, hits[0].qty_ea), (med, 100));
    assert_eq!(pos::scan(&f.ctx, &cashier, UNIT_BARCODE).unwrap()[0].qty_ea, 1);
    let qty = Pack::new(10, 10)
        .unwrap()
        .to_ea(PackQty {
            boxes: 1,
            strips: 2,
            ea: 3,
        })
        .unwrap();
    assert_eq!(qty, 123);
    // Split + Customer Credit: CASH 100.00 + CARD 46.00 + CREDIT 100.00 = 246.00 (123 EA x Rs 2.00, MRP tax-inclusive).
    let s1 = pos::post_sale(
        &f.ctx,
        &cashier,
        &SaleInput {
            customer_id: Some(customer),
            lines: vec![sale_line(med, qty)],
            payments: pays(&[("CASH", 10_000), ("CARD", 4_600), ("CREDIT", 10_000)]),
            ..Default::default()
        },
        &now,
    )
    .unwrap();
    assert_eq!((s1.grand_total_paisa, s1.rounding_diff_paisa), (24_600, 0));
    // FEFO first; at equal expiry the paid batches go before FOC, then the lowest id (opening batch first).
    // Tax-inclusive 17%: tax_paisa 0, contained tax = line * 1700 / 11700 rounded half up per row.
    let inc = |line: i64| div_half_up(i128::from(line) * 1700, 11_700, "t").unwrap();
    assert_eq!(
        rows_of(&f, s1.invoice_id),
        vec![
            ("OPN-1".to_string(), 0, 30, inc(6_000), 6_000),
            ("SUP-A".to_string(), 0, 93, inc(18_600), 18_600),
        ]
    );
    assert_eq!((inc(6_000), inc(18_600)), (872, 2_703));
    let (tax_total, subtotal, grand): (i64, i64, i64) = f
        .ctx
        .conn
        .query_row(
            "SELECT tax_total_paisa, subtotal_paisa, grand_total_paisa FROM sales_invoices WHERE id = ?1",
            params![s1.invoice_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((tax_total, subtotal, grand), (0, 24_600, 24_600), "MRP already contains the tax");

    // Next sale: 20 EA -> last 7 paid SUP-A, then 13 FOC SUP-A (same expiry, paid first).
    let s2 = pos::post_sale(
        &f.ctx,
        &cashier,
        &SaleInput {
            lines: vec![sale_line(med, 20)],
            payments: pays(&[("CASH", 4_000)]),
            ..Default::default()
        },
        &now,
    )
    .unwrap();
    let r2: Vec<(String, i64, i64)> = rows_of(&f, s2.invoice_id).into_iter().map(|r| (r.0, r.1, r.2)).collect();
    assert_eq!(r2, vec![("SUP-A".into(), 0, 7), ("SUP-A".into(), 1, 13)]);
    // Then 10 EA by bank: the earlier-expiring FOC (03/27) sells before the later paid batch (12/28): FEFO first.
    let s3 = pos::post_sale(
        &f.ctx,
        &cashier,
        &SaleInput {
            lines: vec![sale_line(med, 10)],
            payments: pays(&[("BANK_ONLINE", 2_000)]),
            ..Default::default()
        },
        &now,
    )
    .unwrap();
    let r3: Vec<(String, i64, i64)> = rows_of(&f, s3.invoice_id).into_iter().map(|r| (r.0, r.1, r.2)).collect();
    assert_eq!(r3, vec![("SUP-A".into(), 1, 7), ("SUP-B".into(), 0, 3)]);
    assert_eq!(customers::get(&f.ctx.conn, customer).unwrap().current_balance_paisa, 10_000);

    // 6) Customer return (Owner PIN): 23 of 93 EA to Customer Credit = 18,600 * 23 / 93 = 4,600; 10 of 30 EA cash = 2,000.
    let ret = |batch: &str, n: i64, mode: &str| {
        crate::custret::post(
            &f.ctx,
            &cashier,
            &crate::custret::CustomerReturnInput {
                invoice_ref: s1.invoice_number.clone(),
                lines: vec![crate::custret::ReturnLine {
                    sales_item_id: sales_item(&f, s1.invoice_id, batch),
                    returned_ea: n,
                }],
                refund_mode: mode.into(),
                owner_pin: OWNER_PIN.into(),
            },
            &now,
        )
        .unwrap()
    };
    assert_eq!(ret("SUP-A", 23, "CREDIT_ADJUST").refund_amount_paisa, 4_600);
    assert_eq!(ret("OPN-1", 10, "CASH").refund_amount_paisa, 2_000);
    assert_eq!(customers::get(&f.ctx.conn, customer).unwrap().current_balance_paisa, 5_400);

    // Customer Credit recovery and a shift expense by the cashier; a supplier payment by the Owner (bank, outside the drawer).
    let v = |kind: &str, party: Option<i64>, ch: &str, amount: i64, cat: &str| VoucherInput {
        kind: kind.into(),
        party_id: party,
        expense_category: cat.into(),
        payment_channel: ch.into(),
        amount_paisa: amount,
        notes: "synthetic".into(),
        owner_pin: String::new(),
    };
    finance::post_voucher(&f.ctx, &cashier, &v("CRV", Some(customer), "CASH", 400, ""), &now).unwrap();
    // M1: a cashier's cash expense is approved with the Owner PIN.
    let tea = VoucherInput {
        owner_pin: OWNER_PIN.into(),
        ..v("EXPENSE", None, "CASH", 300, "TEST tea")
    };
    finance::post_voucher(&f.ctx, &cashier, &tea, &now).unwrap();
    let spv = finance::post_voucher(&f.ctx, &f.owner, &v("SPV", Some(supplier), "BANK_ONLINE", 4_000, ""), &now).unwrap();
    assert_eq!(
        spv.shift_id, None,
        "the Owner has no open shift; bank SPV stays out of the cashier's drawer"
    );

    // Stock = sum of batches = sum of movements.
    assert_eq!(
        (
            remaining(&f, "OPN-1", 0),
            remaining(&f, "SUP-A", 0),
            remaining(&f, "SUP-A", 1),
            remaining(&f, "SUP-B", 0)
        ),
        (10, 23, 0, 97)
    );
    let radar = inventory::stock_radar(&f.ctx, &f.owner, &StockFilter::default(), &now).unwrap();
    let row = radar.iter().find(|r| r.medicine_id == med).unwrap();
    assert_eq!((row.regular_ea, row.foc_ea, row.total_ea), (130, 0, 130));
    assert_eq!(
        row.total_ea,
        q(
            &f,
            &format!("SELECT SUM(remaining_ea) FROM stock_batches WHERE medicine_id = {med}")
        )
    );
    assert_eq!(
        row.total_ea,
        q(&f, &format!("SELECT SUM(qty_ea) FROM stock_movements WHERE medicine_id = {med}"))
    );

    // 7) Shift close (blind): expected cash = 1,000.00 float + 100.00 + 40.00 cash legs + 4.00 CRV - 20.00 refund
    // - 3.00 expense = 1,121.00; card 46.00; bank 20.00; credit 100.00 - 46.00 returned to Customer Credit = 54.00.
    let e = shift::expected_for(&f.ctx.conn, sh.id).unwrap();
    assert_eq!(
        (e.cash_paisa, e.card_paisa, e.bank_online_paisa, e.credit_paisa, e.expenses_paisa),
        (112_100, 4_600, 2_000, 5_400, 300)
    );
    let denominations: BTreeMap<String, i64> = [("1000", 1), ("100", 1), ("20", 1), ("1", 1)]
        .iter()
        .map(|(k, n)| ((*k).to_string(), *n))
        .collect();
    let closed = shift::close(
        &f.ctx,
        &cashier,
        &CloseInput {
            denominations,
            declared_credit_paisa: 5_400,
            declared_expenses_paisa: 300,
            declared_card_paisa: 4_600,
            declared_bank_online_paisa: 2_000,
        },
        &now,
    )
    .unwrap();
    assert_eq!(closed.declared_cash_paisa, 112_100);
    let rep = shift::report(&f.ctx, &f.owner, sh.id).unwrap();
    assert!(
        rep.channels.iter().all(|c| c.status == "BALANCED" && c.variance_paisa == 0),
        "{:?}",
        rep.channels
    );

    // Ledger balance: every party-ledger debit and credit is matched by its source document.
    let sum = |sql: &str| q(&f, sql);
    assert_eq!(
        sum(&format!(
            "SELECT SUM(debit_paisa) FROM party_ledger_entries WHERE party_type = 'CUSTOMER' AND party_id = {customer}"
        )),
        sum("SELECT SUM(amount_paisa) FROM invoice_payments WHERE channel = 'CREDIT'"),
        "customer debits = credit legs"
    );
    assert_eq!(
        sum(&format!(
            "SELECT SUM(credit_paisa) FROM party_ledger_entries WHERE party_type = 'CUSTOMER' AND party_id = {customer}"
        )),
        sum("SELECT SUM(refund_amount_paisa) FROM customer_returns WHERE refund_mode = 'CREDIT_ADJUST'")
            + sum("SELECT SUM(amount_paisa) FROM ledger_vouchers WHERE voucher_type = 'CRV_CUSTOMER_RECEIPT'"),
        "customer credits = Customer Credit refunds + recoveries"
    );
    assert_eq!(
        sum(&format!(
            "SELECT SUM(credit_paisa) FROM party_ledger_entries WHERE party_type = 'SUPPLIER' AND party_id = {supplier}"
        )),
        sum(&format!("SELECT SUM(total_cost_paisa) FROM grns WHERE supplier_id = {supplier}")),
        "supplier credits = GRN cost"
    );
    assert_eq!(
        sum(&format!(
            "SELECT SUM(debit_paisa) FROM party_ledger_entries WHERE party_type = 'SUPPLIER' AND party_id = {supplier}"
        )),
        sum("SELECT SUM(amount_paisa) FROM ledger_vouchers WHERE voucher_type = 'SPV_SUPPLIER_PAYMENT'"),
        "supplier debits = payments"
    );
    let cst = finance::party_statement(&f.ctx, &f.owner, "CUSTOMER", customer).unwrap();
    assert_eq!((cst.closing_balance_paisa, cst.cached_balance_paisa), (5_000, 5_000));
    assert_eq!(customers::balance_from_ledger(&f.ctx.conn, customer).unwrap(), 5_000);
    let sst = finance::party_statement(&f.ctx, &f.owner, "SUPPLIER", supplier).unwrap();
    assert_eq!((sst.closing_balance_paisa, sst.cached_balance_paisa), (20_000, 20_000));
    healthy(&f);
    Day {
        f,
        med,
        supplier,
        customer,
        shift_id: sh.id,
        invoices: vec![s1.invoice_id, s2.invoice_id, s3.invoice_id],
    }
}

#[test]
fn e2e_full_lifecycle_balances() {
    let d = run_day();
    assert!(chain::is_healthy(
        &chain::verify_all(&d.f.ctx.conn, &d.f.ctx.env.chain_key).unwrap()
    ));
    assert_eq!(d.invoices.len(), 3);
    assert!(d.med > 0 && d.supplier > 0 && d.customer > 0 && d.shift_id > 0);
}

#[test]
fn e2e_same_inputs_give_the_same_books() {
    // Deterministic: two isolated runs produce identical money and stock figures (hashes differ only because each
    // install has its own random chain key). The opening GRN posts no supplier ledger row (SYS-OPENING).
    let a = run_day();
    let b = run_day();
    let figures = |f: &Fx| {
        (
            q(f, "SELECT SUM(grand_total_paisa) FROM sales_invoices"),
            q(f, "SELECT SUM(refund_amount_paisa) FROM customer_returns"),
            q(f, "SELECT SUM(remaining_ea) FROM stock_batches"),
            q(f, "SELECT SUM(debit_paisa - credit_paisa) FROM party_ledger_entries"),
            q(f, "SELECT expected_cash_paisa FROM shifts"),
        )
    };
    assert_eq!(figures(&a.f), figures(&b.f));
    assert_eq!(figures(&a.f), (30_600, 6_600, 130, 5_000 - 20_000, 112_100));
}

// ------------------------------------------------------------------ tamper detection

/// Runs SQL that bypasses the app (the immutability trigger is dropped first, as an attacker with the DB key would).
fn tamper(f: &Fx, trigger: &str, sql: &str) {
    f.ctx.conn.execute_batch(&format!("DROP TRIGGER {trigger}; {sql}")).unwrap();
}

fn issues(f: &Fx, table: &str) -> Vec<ChainIssue> {
    chain::verify_chain(&f.ctx.conn, &f.ctx.env.chain_key, 1, "C1", table)
        .unwrap()
        .issues
}

#[test]
fn e2e_tamper_invoice_header_and_lines() {
    let d = run_day();
    let f = &d.f;
    // The triggers refuse a plain edit.
    assert!(f
        .ctx
        .conn
        .execute(
            "UPDATE sales_invoices SET grand_total_paisa = 1 WHERE id = ?1",
            params![d.invoices[0]]
        )
        .is_err());
    assert!(f.ctx.conn.execute("UPDATE sales_items SET line_total_paisa = 1", []).is_err());
    tamper(
        f,
        "imm_inv_upd",
        &format!(
            "UPDATE sales_invoices SET subtotal_paisa = subtotal_paisa - 100, grand_total_paisa = grand_total_paisa - 100 WHERE id = {}",
            d.invoices[1]
        ),
    );
    assert!(issues(f, "sales_invoices").contains(&ChainIssue::RowHashMismatch { seq: 2 }));
    tamper(
        f,
        "imm_si_upd",
        &format!("UPDATE sales_items SET sold_ea = sold_ea - 1, line_total_paisa = line_total_paisa - mrp_per_ea_paisa WHERE invoice_id = {} AND is_foc = 1", d.invoices[2]),
    );
    assert!(issues(f, "sales_invoices").contains(&ChainIssue::ItemsDigestMismatch { seq: 3 }));
    assert!(!chain::is_healthy(&chain::verify_all(&f.ctx.conn, &f.ctx.env.chain_key).unwrap()));
}

#[test]
fn e2e_tamper_ledger_voucher_and_shift() {
    let d = run_day();
    let f = &d.f;
    tamper(
        f,
        "imm_ple_upd",
        &format!("UPDATE party_ledger_entries SET debit_paisa = debit_paisa - 1000 WHERE party_type = 'CUSTOMER' AND party_id = {} AND debit_paisa > 0", d.customer),
    );
    assert!(issues(f, "party_ledger_entries")
        .iter()
        .any(|i| matches!(i, ChainIssue::RowHashMismatch { .. })));
    assert_ne!(
        customers::balance_from_ledger(&f.ctx.conn, d.customer).unwrap(),
        customers::get(&f.ctx.conn, d.customer).unwrap().current_balance_paisa,
        "balance cache no longer matches the ledger"
    );
    tamper(
        f,
        "imm_vch_upd",
        "UPDATE ledger_vouchers SET amount_paisa = 1 WHERE voucher_type = 'EXPENSE'",
    );
    assert!(issues(f, "ledger_vouchers")
        .iter()
        .any(|i| matches!(i, ChainIssue::RowHashMismatch { .. })));
    assert!(
        f.ctx.conn.execute("UPDATE shifts SET declared_cash_paisa = 0", []).is_err(),
        "locked shift"
    );
    tamper(
        f,
        "imm_shift_upd",
        &format!(
            "UPDATE shifts SET expected_cash_paisa = expected_cash_paisa - 5000 WHERE id = {}",
            d.shift_id
        ),
    );
    assert_eq!(issues(f, "shifts"), vec![ChainIssue::RowHashMismatch { seq: 1 }]);
}

#[test]
fn e2e_tamper_stock_movements_and_cache() {
    let d = run_day();
    let f = &d.f;
    // Deleting a movement breaks the chain and leaves the batch cache disagreeing with the movement sum.
    tamper(
        f,
        "imm_move_del",
        "DELETE FROM stock_movements WHERE chain_seq = (SELECT MAX(chain_seq) FROM stock_movements WHERE movement_type = 'SALE_OUT')",
    );
    let found = issues(f, "stock_movements");
    assert!(
        found
            .iter()
            .any(|i| matches!(i, ChainIssue::SeqGap { .. } | ChainIssue::PrevHashMismatch { .. })),
        "{found:?}"
    );
    assert_eq!(inventory::discrepancies(&f.ctx, &f.owner).unwrap().len(), 1);
    // Editing a movement's quantity is caught by its keyed row hash.
    tamper(
        f,
        "imm_move_upd",
        "UPDATE stock_movements SET qty_ea = qty_ea + 1 WHERE chain_seq = 1",
    );
    assert!(issues(f, "stock_movements").contains(&ChainIssue::RowHashMismatch { seq: 1 }));
    // Even a mutable cache column edited by hand shows up in the discrepancy list.
    f.ctx
        .conn
        .execute(
            "UPDATE stock_batches SET remaining_ea = remaining_ea + 5 WHERE batch_number = 'SUP-B'",
            [],
        )
        .unwrap();
    assert!(inventory::discrepancies(&f.ctx, &f.owner).unwrap().len() >= 2);
    let _ = d.med;
}
