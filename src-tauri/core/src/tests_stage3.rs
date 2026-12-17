//! Stage 3 mandatory tests (Blueprint section 6): PO cap/lock, separate FOC batch, new batch on cost change,
//! return <= remaining, movement sums equal cache. Plus: PO lifecycle and Owner PIN approval, permissions,
//! urgent PO, Auto-PO velocity rule, PDF/WhatsApp, settlements, write-off, recall, GRN rollback, cold chain.
use crate::auth::{self, AuthUser, Role};
use crate::chain;
use crate::grn::{self, GrnInput, LineInput, UrgentInput, UrgentLineInput};
use crate::ledger;
use crate::po::{self, PoInput, PoLineInput, Velocity};
use crate::returns::{self, RecallInput, ReturnLineInput, SettlementInput, WriteOffInput};
use crate::suppliers::{self, normalize_phone, SupplierInput};
use crate::td;
use crate::tests_stage2::{fx, med, Fx, OWNER_PIN};
use crate::CoreError;
use rusqlite::params;

fn q(f: &Fx, sql: &str) -> i64 {
    f.ctx.conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn staff(f: &Fx, name: &str, perms: &str) -> AuthUser {
    auth::create_user(&f.ctx.conn, 1, name, name, Role::Cashier, "5678", &f.now()).unwrap();
    f.ctx
        .conn
        .execute("UPDATE users SET permissions_json = ?1 WHERE username = ?2", params![perms, name])
        .unwrap();
    auth::login(&f.ctx.conn, &f.ctx.env, name, "5678", &f.now()).unwrap()
}

pub(crate) fn supplier(f: &Fx, name: &str) -> i64 {
    suppliers::create(
        &f.ctx,
        &f.owner,
        &SupplierInput {
            name: name.into(),
            whatsapp_phone: "0300-1234567".into(),
            address: String::new(),
            is_active: true,
        },
        &f.now(),
    )
    .unwrap()
    .id
}

pub(crate) fn medicine(f: &Fx, brand: &str, controlled: bool, storage: &str) -> i64 {
    let mut m = med(brand, brand, "TABLET");
    m.is_controlled_drug = controlled;
    m.storage_temp = storage.into();
    td::create(&f.ctx, &f.owner, &m, &[], &f.now()).unwrap().id
}

pub(crate) fn line(mid: i64, ordered: i64, foc: i64, cost: i64) -> PoLineInput {
    PoLineInput {
        medicine_id: mid,
        ordered_ea: ordered,
        expected_foc_ea: foc,
        expected_cost_per_ea_paisa: cost,
    }
}

pub(crate) fn approved_po(f: &Fx, sup: i64, lines: Vec<PoLineInput>) -> po::Po {
    let d = po::create_draft(
        &f.ctx,
        &f.owner,
        &PoInput {
            supplier_id: sup,
            items: lines,
        },
        &f.now(),
    )
    .unwrap();
    po::approve(&f.ctx, &f.owner, OWNER_PIN, d.id, &f.now()).unwrap()
}

fn rx(item: i64, batch: &str, paid: i64, foc: i64, cost: i64, mrp: i64) -> LineInput {
    LineInput {
        po_item_id: item,
        batch_number: batch.into(),
        expiry: "12/28".into(),
        drap_serial: String::new(),
        received_ea: paid,
        received_foc_ea: foc,
        cost_per_ea_paisa: cost,
        mrp_per_ea_paisa: mrp,
    }
}

fn receive(f: &Fx, po_id: i64, lines: Vec<LineInput>) -> crate::Result<grn::GrnResult> {
    // EA-10: a supplier invoice number is required and unique per supplier; each receive gets its own.
    let n: i64 = f.ctx.conn.query_row("SELECT count(*) FROM grns", [], |r| r.get(0))?;
    grn::post(
        &f.ctx,
        &f.owner,
        &GrnInput {
            po_id,
            supplier_invoice_no: format!("INV-9-{n}"),
            lines,
        },
        &f.now(),
    )
}

fn healthy(f: &Fx) {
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
    let sups: Vec<(i64, i64)> = {
        let mut st = f.ctx.conn.prepare("SELECT id, current_balance_paisa FROM suppliers").unwrap();
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        rows.map(|r| r.unwrap()).collect()
    };
    for (id, cached) in sups {
        assert_eq!(
            ledger::supplier_balance_from_ledger(&f.ctx.conn, id).unwrap(),
            cached,
            "supplier {id} balance cache"
        );
    }
}

// ------------------------------------------------------------------ PO lifecycle, cap and lock

#[test]
fn po_lifecycle_needs_owner_pin_and_locks_at_100_percent() {
    let f = fx();
    let sup = supplier(&f, "Ali Traders");
    let a = medicine(&f, "Panadol", false, "ROOM_15_25C");
    let b = medicine(&f, "Brufen", false, "ROOM_15_25C");
    // Permissions are re-checked in Rust.
    let input = PoInput {
        supplier_id: sup,
        items: vec![line(a, 100, 0, 150), line(b, 50, 0, 300)],
    };
    assert!(matches!(
        po::create_draft(&f.ctx, &f.cashier, &input, &f.now()),
        Err(CoreError::Forbidden(_))
    ));
    let buyer = staff(&f, "buyer", r#"{"pos_sale":true,"tp_create_po":true}"#);
    let d = po::create_draft(&f.ctx, &buyer, &input, &f.now()).unwrap();
    assert_eq!(
        (d.status.as_str(), d.po_number.as_str(), d.expected_total_paisa),
        ("DRAFT", "PO-001", 30_000)
    );
    assert!(matches!(
        po::approve(&f.ctx, &buyer, "5678", d.id, &f.now()),
        Err(CoreError::Forbidden(_))
    ));
    // Wrong Owner PIN: still DRAFT, failure counted and audited.
    assert!(po::approve(&f.ctx, &f.owner, "000000", d.id, &f.now()).is_err());
    assert_eq!(po::get(&f.ctx.conn, d.id).unwrap().status, "DRAFT");
    assert_eq!(q(&f, "SELECT failed_attempts FROM users WHERE username = 'owner'"), 1);
    // GRN before approval is refused.
    assert!(receive(&f, d.id, vec![rx(d.items[0].id, "B1", 10, 0, 150, 200)]).is_err());
    let p = po::approve(&f.ctx, &f.owner, OWNER_PIN, d.id, &f.now()).unwrap();
    assert_eq!(p.status, "APPROVED_SENT");
    assert_eq!(p.approved_by, Some(f.owner.id));
    assert!(std::fs::read(&p.pdf_path).unwrap().starts_with(b"%PDF-1.4"), "PO PDF written");
    assert_eq!(
        q(
            &f,
            "SELECT count(*) FROM offline_job_queue WHERE job_type = 'WHATSAPP_PO_PDF' AND status = 'PENDING'"
        ),
        1
    );
    assert_eq!(
        q(
            &f,
            "SELECT count(*) FROM audit_log WHERE event_type = 'OWNER_APPROVAL' AND details = 'PO_APPROVE'"
        ),
        1
    );
    assert!(
        po::update_draft(&f.ctx, &f.owner, d.id, &input, &f.now()).is_err(),
        "approved POs are not editable"
    );
    let (ia, ib) = (p.items[0].id, p.items[1].id);

    // Cap: more than ordered is refused and nothing is written.
    let e = receive(&f, p.id, vec![rx(ia, "B1", 101, 0, 150, 200)]).unwrap_err().to_string();
    assert!(e.contains("exceed the ordered 100"), "{e}");
    let e = receive(&f, p.id, vec![rx(ia, "B1", 60, 0, 150, 200), rx(ia, "B2", 41, 0, 150, 200)])
        .unwrap_err()
        .to_string();
    assert!(e.contains("exceed"), "two lines for the same item count together: {e}");
    assert_eq!(q(&f, "SELECT count(*) FROM grns"), 0);
    assert_eq!(q(&f, "SELECT count(*) FROM stock_movements"), 0);

    // Partial receipt.
    let g1 = receive(&f, p.id, vec![rx(ia, "B1", 60, 0, 150, 200)]).unwrap();
    assert_eq!(
        (g1.grn_number.as_str(), g1.po_status.as_str(), g1.total_cost_paisa),
        ("GRN-000001", "PARTIAL", 9_000)
    );
    assert!(
        po::cancel(&f.ctx, &f.owner, p.id, "no longer needed", &f.now()).is_err(),
        "partial POs cannot be cancelled"
    );
    assert!(receive(&f, p.id, vec![rx(ia, "B3", 41, 0, 150, 200)]).is_err(), "only 40 left");
    // Completes at 100 %.
    let g2 = receive(&f, p.id, vec![rx(ia, "B3", 40, 0, 150, 200), rx(ib, "C1", 50, 0, 300, 400)]).unwrap();
    assert_eq!(g2.po_status, "COMPLETED_LOCKED");
    let e = receive(&f, p.id, vec![rx(ib, "C2", 1, 0, 300, 400)]).unwrap_err().to_string();
    assert!(e.contains("COMPLETED_LOCKED"), "locked POs take no more receipts: {e}");
    // Supplier owes: 100*150 + 50*300.
    assert_eq!(suppliers::get(&f.ctx.conn, sup).unwrap().current_balance_paisa, 30_000);
    assert_eq!(q(&f, "SELECT count(*) FROM party_ledger_entries WHERE ref_type = 'GRN'"), 2);
    healthy(&f);
}

#[test]
fn po_cancel_rules_and_draft_validation() {
    let f = fx();
    let sup = supplier(&f, "Ali Traders");
    let a = medicine(&f, "Panadol", false, "ROOM_15_25C");
    let bad = |items: Vec<PoLineInput>| po::create_draft(&f.ctx, &f.owner, &PoInput { supplier_id: sup, items }, &f.now()).is_err();
    assert!(bad(vec![]), "empty");
    assert!(bad(vec![line(a, 0, 0, 1)]), "zero qty");
    assert!(bad(vec![line(a, 1, 0, 1), line(a, 2, 0, 1)]), "duplicate medicine");
    assert!(bad(vec![line(a, 1, 0, -1)]), "negative cost");
    assert!(bad(vec![line(9999, 1, 0, 1)]), "unknown medicine");
    let d = po::create_draft(
        &f.ctx,
        &f.owner,
        &PoInput {
            supplier_id: sup,
            items: vec![line(a, 10, 0, 1)],
        },
        &f.now(),
    )
    .unwrap();
    assert!(po::cancel(&f.ctx, &f.owner, d.id, "  ", &f.now()).is_err(), "reason required");
    let c = po::cancel(&f.ctx, &f.owner, d.id, "Supplier out of stock", &f.now()).unwrap();
    assert_eq!(
        (c.status.as_str(), c.cancel_reason.as_str()),
        ("CANCELLED", "Supplier out of stock")
    );
    assert!(
        po::approve(&f.ctx, &f.owner, OWNER_PIN, d.id, &f.now()).is_err(),
        "cancelled POs cannot be approved"
    );
    // An approved PO can only be cancelled by the Owner, and its share job is dropped.
    let buyer = staff(&f, "buyer", r#"{"tp_create_po":true}"#);
    let p = approved_po(&f, sup, vec![line(a, 10, 0, 1)]);
    assert!(matches!(
        po::cancel(&f.ctx, &buyer, p.id, "x", &f.now()),
        Err(CoreError::Forbidden(_))
    ));
    po::cancel(&f.ctx, &f.owner, p.id, "wrong supplier", &f.now()).unwrap();
    assert_eq!(q(&f, "SELECT count(*) FROM offline_job_queue WHERE status = 'PENDING'"), 0);
}

// ------------------------------------------------------------------ batches: FOC and cost changes

#[test]
fn foc_goes_to_a_separate_free_batch_and_is_capped() {
    let f = fx();
    let sup = supplier(&f, "Ali Traders");
    let a = medicine(&f, "Panadol", false, "ROOM_15_25C");
    let p = approved_po(&f, sup, vec![line(a, 100, 10, 150)]);
    let it = p.items[0].id;
    assert!(receive(&f, p.id, vec![rx(it, "B1", 100, 11, 150, 200)])
        .unwrap_err()
        .to_string()
        .contains("expected FOC 10"));
    let g = receive(&f, p.id, vec![rx(it, "B1", 100, 10, 150, 200)]).unwrap();
    assert_eq!(g.batch_ids.len(), 2);
    let rows: Vec<(i64, i64, i64, i64, String)> = {
        let mut st = f
            .ctx
            .conn
            .prepare("SELECT is_foc, initial_ea, remaining_ea, cost_per_ea_paisa, batch_number FROM stock_batches ORDER BY id")
            .unwrap();
        let r = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
            .unwrap();
        r.map(|x| x.unwrap()).collect()
    };
    assert_eq!(
        rows,
        vec![(0, 100, 100, 150, "B1".into()), (1, 10, 10, 0, "B1".into())],
        "paid and [FOC] batches, FOC free"
    );
    assert_eq!(g.total_cost_paisa, 15_000, "FOC adds nothing to the supplier bill");
    assert_eq!(q(&f, "SELECT count(*) FROM stock_movements WHERE movement_type = 'GRN_IN'"), 2);
    assert_eq!(g.po_status, "COMPLETED_LOCKED");
    healthy(&f);
}

#[test]
fn changed_cost_or_mrp_always_creates_a_new_batch() {
    let f = fx();
    let sup = supplier(&f, "Ali Traders");
    let a = medicine(&f, "Panadol", false, "ROOM_15_25C");
    let p = approved_po(&f, sup, vec![line(a, 300, 0, 150)]);
    let it = p.items[0].id;
    receive(&f, p.id, vec![rx(it, "SAME", 100, 0, 150, 200)]).unwrap();
    receive(&f, p.id, vec![rx(it, "SAME", 100, 0, 160, 200)]).unwrap();
    receive(&f, p.id, vec![rx(it, "SAME", 100, 0, 160, 220)]).unwrap();
    let rows: Vec<(i64, i64)> = {
        let mut st = f
            .ctx
            .conn
            .prepare("SELECT cost_per_ea_paisa, mrp_per_ea_paisa FROM stock_batches WHERE batch_number = 'SAME' ORDER BY id")
            .unwrap();
        let r = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        r.map(|x| x.unwrap()).collect()
    };
    assert_eq!(rows, vec![(150, 200), (160, 200), (160, 220)], "each cost/MRP keeps its own batch");
    // Batches stay immutable except remaining/status.
    assert!(f.ctx.conn.execute("UPDATE stock_batches SET cost_per_ea_paisa = 1", []).is_err());
    healthy(&f);
}

#[test]
fn grn_rejects_expired_stock_bad_prices_and_flags_cold_chain() {
    let f = fx();
    let sup = supplier(&f, "Ali Traders");
    let ins = medicine(&f, "Insulin", false, "FRIDGE_2_8C");
    let p = approved_po(&f, sup, vec![line(ins, 10, 0, 1000)]);
    let it = p.items[0].id;
    let mut l = rx(it, "I1", 10, 0, 1000, 1500);
    l.expiry = "11/26".into(); // ended 2026-11-30, clock is 2026-12-07
    assert!(receive(&f, p.id, vec![l.clone()]).unwrap_err().to_string().contains("expired"));
    l.expiry = "12/26".into();
    l.mrp_per_ea_paisa = 0;
    assert!(receive(&f, p.id, vec![l.clone()]).is_err());
    l.mrp_per_ea_paisa = 1500;
    l.batch_number = " ".into();
    assert!(receive(&f, p.id, vec![l.clone()]).is_err());
    l.batch_number = "I1".into();
    let g = receive(&f, p.id, vec![l]).unwrap();
    assert_eq!(g.cold_chain_items, vec!["Insulin".to_string()]);
    let exp: String = f
        .ctx
        .conn
        .query_row("SELECT expiry_date FROM stock_batches", [], |r| r.get(0))
        .unwrap();
    assert_eq!(exp, "2026-12-31", "MM/YY stored as last day of month");
}

#[test]
fn grn_rolls_back_completely_on_failure() {
    let f = fx();
    let sup = supplier(&f, "Ali Traders");
    let a = medicine(&f, "Panadol", true, "ROOM_15_25C");
    let p = approved_po(&f, sup, vec![line(a, 100, 5, 150)]);
    let seq_before = q(&f, "SELECT COALESCE(SUM(next_seq), 0) FROM doc_sequences");
    f.ctx
        .conn
        .execute_batch("CREATE TEMP TRIGGER boom BEFORE INSERT ON party_ledger_entries BEGIN SELECT RAISE(ABORT, 'injected failure'); END;")
        .unwrap();
    let e = receive(&f, p.id, vec![rx(p.items[0].id, "B1", 50, 5, 150, 200)]).unwrap_err();
    assert!(e.to_string().contains("injected failure"));
    for t in [
        "grns",
        "grn_items",
        "stock_batches",
        "stock_movements",
        "narcotics_register",
        "party_ledger_entries",
    ] {
        assert_eq!(q(&f, &format!("SELECT count(*) FROM {t}")), 0, "{t} rolled back");
    }
    assert_eq!(q(&f, "SELECT received_ea + received_foc_ea FROM po_items"), 0);
    assert_eq!(po::get(&f.ctx.conn, p.id).unwrap().status, "APPROVED_SENT");
    assert_eq!(q(&f, "SELECT COALESCE(SUM(next_seq), 0) FROM doc_sequences"), seq_before);
    assert_eq!(suppliers::get(&f.ctx.conn, sup).unwrap().current_balance_paisa, 0);
    f.ctx.conn.execute_batch("DROP TRIGGER boom;").unwrap();
    receive(&f, p.id, vec![rx(p.items[0].id, "B1", 50, 5, 150, 200)]).unwrap();
    assert_eq!(
        q(&f, "SELECT count(*) FROM narcotics_register WHERE entry_type = 'RECEIPT'"),
        2,
        "paid and FOC receipts"
    );
    healthy(&f);
}

#[test]
fn urgent_local_purchase_creates_a_po_approved_by_the_owner_pin() {
    let f = fx();
    let sup = supplier(&f, "Corner Wholesale");
    let a = medicine(&f, "Panadol", false, "ROOM_15_25C");
    let input = UrgentInput {
        supplier_id: sup,
        supplier_invoice_no: "CASH-1".into(),
        lines: vec![UrgentLineInput {
            medicine_id: a,
            batch_number: "U1".into(),
            expiry: "06/28".into(),
            drap_serial: String::new(),
            received_ea: 20,
            received_foc_ea: 2,
            cost_per_ea_paisa: 170,
            mrp_per_ea_paisa: 200,
        }],
        owner_pin: String::new(),
    };
    assert!(matches!(
        grn::post_urgent(&f.ctx, &f.cashier, &input, &f.now()),
        Err(CoreError::Forbidden(_))
    ));
    let rcv = staff(&f, "store", r#"{"tm_grn":true}"#);
    // F2: a receiver who is not the Owner can no longer approve their own urgent PO; the Owner PIN approves it.
    assert!(grn::post_urgent(&f.ctx, &rcv, &input, &f.now())
        .unwrap_err()
        .to_string()
        .contains("Owner PIN"));
    let input = UrgentInput {
        owner_pin: OWNER_PIN.into(),
        ..input
    };
    let g = grn::post_urgent(&f.ctx, &rcv, &input, &f.now()).unwrap();
    assert_eq!(g.po_status, "COMPLETED_LOCKED");
    let (ty, by): (String, i64) = f
        .ctx
        .conn
        .query_row(
            "SELECT po_type, approved_by FROM purchase_orders WHERE po_number = ?1",
            params![g.po_number],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((ty.as_str(), by), ("URGENT_AUTO", f.owner.id));
    assert_eq!(q(&f, "SELECT count(*) FROM audit_log WHERE event_type = 'URGENT_PO_CREATED'"), 1);
    // Cashier view hides cost.
    let v = grn::get_by_number(&f.ctx, &rcv, &g.grn_number).unwrap();
    assert!(v.batches.iter().all(|b| b.cost_per_ea_paisa == 0) && v.total_cost_paisa == 0);
    assert_eq!(grn::get_by_number(&f.ctx, &f.owner, &g.grn_number).unwrap().total_cost_paisa, 3_400);
    healthy(&f);
}

// ------------------------------------------------------------------ RET-GP, settlement

#[test]
fn supplier_return_never_exceeds_remaining_and_splits_paid_and_foc() {
    let f = fx();
    let sup = supplier(&f, "Ali Traders");
    let a = medicine(&f, "Rivotril", true, "ROOM_15_25C");
    let p = approved_po(&f, sup, vec![line(a, 100, 10, 150)]);
    let g = receive(&f, p.id, vec![rx(p.items[0].id, "R1", 100, 10, 150, 200)]).unwrap();
    let (paid_b, foc_b) = (g.batch_ids[0], g.batch_ids[1]);
    let ret = |lines: Vec<ReturnLineInput>| returns::post_supplier_return(&f.ctx, &f.owner, &g.grn_number, &lines, "", &f.now());
    let rl = |b: i64, n: i64| ReturnLineInput {
        batch_id: b,
        returned_ea: n,
    };
    assert!(ret(vec![rl(paid_b, 101)])
        .unwrap_err()
        .to_string()
        .contains("more than the 100 EA remaining"));
    assert!(ret(vec![rl(paid_b, 60), rl(paid_b, 41)]).is_err(), "lines for one batch add up");
    assert!(ret(vec![rl(paid_b, 0)]).is_err());
    assert!(matches!(
        returns::post_supplier_return(&f.ctx, &f.cashier, &g.grn_number, &[rl(paid_b, 1)], "", &f.now()),
        Err(CoreError::Forbidden(_))
    ));
    let r = ret(vec![rl(paid_b, 30), rl(foc_b, 4)]).unwrap();
    assert_eq!(
        (r.gate_pass_number.as_str(), r.paid_ea, r.foc_ea, r.total_paid_cost_paisa),
        ("RET-GP-000001", 30, 4, 4_500)
    );
    assert_eq!(q(&f, "SELECT remaining_ea FROM stock_batches ORDER BY id LIMIT 1"), 70);
    assert_eq!(
        q(&f, "SELECT count(*) FROM narcotics_register WHERE entry_type = 'SUPPLIER_RETURN'"),
        2
    );
    // Remaining is now 70 paid / 6 FOC.
    assert!(ret(vec![rl(foc_b, 7)]).is_err());
    ret(vec![rl(foc_b, 6)]).unwrap();
    // A batch from another GRN is refused.
    let g2 = receive(
        &f,
        approved_po(&f, sup, vec![line(a, 5, 0, 150)]).id,
        vec![rx(q(&f, "SELECT MAX(id) FROM po_items"), "R2", 5, 0, 150, 200)],
    )
    .unwrap();
    assert!(ret(vec![rl(g2.batch_ids[0], 1)]).unwrap_err().to_string().contains("is not from"));
    healthy(&f);
}

#[test]
fn claims_settle_once_with_credit_note_or_replacement() {
    let f = fx();
    let sup = supplier(&f, "Ali Traders");
    let other = supplier(&f, "Other Co");
    let a = medicine(&f, "Panadol", false, "ROOM_15_25C");
    let p = approved_po(&f, sup, vec![line(a, 100, 0, 150)]);
    let g = receive(&f, p.id, vec![rx(p.items[0].id, "B1", 100, 0, 150, 200)]).unwrap();
    let r = returns::post_supplier_return(
        &f.ctx,
        &f.owner,
        &g.grn_number,
        &[ReturnLineInput {
            batch_id: g.batch_ids[0],
            returned_ea: 20,
        }],
        "",
        &f.now(),
    )
    .unwrap();
    assert_eq!(returns::list_claims(&f.ctx, &f.owner, true).unwrap().len(), 1);
    let credit = |amt: i64| SettlementInput {
        return_id: r.return_id,
        settlement_type: "CREDIT_NOTE".into(),
        credit_amount_paisa: amt,
        replacement_grn_id: None,
        notes: "CN-55".into(),
    };
    assert!(
        returns::settle_claim(&f.ctx, &f.owner, &credit(3_001), &f.now()).is_err(),
        "above returned cost"
    );
    assert!(matches!(
        returns::settle_claim(&f.ctx, &f.cashier, &credit(100), &f.now()),
        Err(CoreError::Forbidden(_))
    ));
    let og = receive(
        &f,
        approved_po(&f, other, vec![line(a, 1, 0, 1)]).id,
        vec![rx(q(&f, "SELECT MAX(id) FROM po_items"), "X", 1, 0, 1, 2)],
    )
    .unwrap();
    let repl = SettlementInput {
        return_id: r.return_id,
        settlement_type: "REPLACEMENT".into(),
        credit_amount_paisa: 0,
        replacement_grn_id: Some(og.grn_id),
        notes: String::new(),
    };
    assert!(
        returns::settle_claim(&f.ctx, &f.owner, &repl, &f.now()).is_err(),
        "replacement GRN from another supplier"
    );
    returns::settle_claim(&f.ctx, &f.owner, &credit(3_000), &f.now()).unwrap();
    assert_eq!(suppliers::get(&f.ctx.conn, sup).unwrap().current_balance_paisa, 15_000 - 3_000);
    assert!(
        returns::settle_claim(&f.ctx, &f.owner, &credit(1), &f.now()).is_err(),
        "settled once"
    );
    let c = returns::list_claims(&f.ctx, &f.owner, false).unwrap();
    assert_eq!((c[0].claim_status.as_str(), c[0].settled_credit_paisa), ("SETTLED_CREDIT", 3_000));
    healthy(&f);
}

#[test]
fn opening_stock_cannot_be_returned_to_a_supplier() {
    let f = fx();
    let csv = "Brand_Name,Generic_Formula,Dosage_Form,Strips_Per_Box,EA_Per_Strip,Opening_Batch,Opening_Expiry,Opening_Qty_EA,Opening_Cost_PKR,Opening_MRP_PKR\nPanadol,Paracetamol,TABLET,1,10,OB1,12/28,10,1,2\n";
    let pv = td::import_preview(&f.ctx, &f.owner, "o.csv", csv.as_bytes(), &f.now()).unwrap();
    let mut ctx = f.ctx;
    td::import_commit(
        &mut ctx,
        &f.owner,
        OWNER_PIN,
        "o.csv",
        csv.as_bytes(),
        &pv.file_digest,
        "2026-12-07 10:00:00",
    )
    .unwrap();
    let bid: i64 = ctx.conn.query_row("SELECT id FROM stock_batches", [], |r| r.get(0)).unwrap();
    let e = returns::post_supplier_return(
        &ctx,
        &f.owner,
        "GRN-OPENING-000001",
        &[ReturnLineInput {
            batch_id: bid,
            returned_ea: 1,
        }],
        "",
        "2026-12-07 10:00:00",
    );
    assert!(e.unwrap_err().to_string().contains("write-off"));
}

// ------------------------------------------------------------------ write-off and recall

#[test]
fn write_off_needs_owner_pin_reason_and_stock() {
    let f = fx();
    let sup = supplier(&f, "Ali Traders");
    let a = medicine(&f, "Rivotril", true, "ROOM_15_25C");
    let p = approved_po(&f, sup, vec![line(a, 50, 0, 150)]);
    let g = receive(&f, p.id, vec![rx(p.items[0].id, "R1", 50, 0, 150, 200)]).unwrap();
    let w = |qty: i64, reason: &str| WriteOffInput {
        batch_id: g.batch_ids[0],
        qty_ea: qty,
        reason: reason.into(),
    };
    assert!(matches!(
        returns::write_off(&f.ctx, &f.cashier, "4321", &w(1, "broken"), &f.now()),
        Err(CoreError::Forbidden(_))
    ));
    assert!(
        returns::write_off(&f.ctx, &f.owner, OWNER_PIN, &w(1, "  "), &f.now()).is_err(),
        "reason is mandatory"
    );
    assert!(
        returns::write_off(&f.ctx, &f.owner, OWNER_PIN, &w(51, "broken"), &f.now()).is_err(),
        "not more than remaining"
    );
    assert!(returns::write_off(&f.ctx, &f.owner, "111111", &w(5, "broken"), &f.now()).is_err());
    assert_eq!(q(&f, "SELECT count(*) FROM stock_writeoffs"), 0);
    let r = returns::write_off(&f.ctx, &f.owner, OWNER_PIN, &w(5, "Strip crushed in delivery"), &f.now()).unwrap();
    assert_eq!((r.writeoff_number.as_str(), r.cost_value_paisa), ("WO-000001", 750));
    assert_eq!(q(&f, "SELECT remaining_ea FROM stock_batches"), 45);
    assert_eq!(
        q(
            &f,
            "SELECT count(*) FROM narcotics_register WHERE entry_type = 'WRITEOFF' AND qty_out_ea = 5"
        ),
        1
    );
    assert_eq!(
        q(&f, "SELECT SUM(qty_in_ea - qty_out_ea) FROM narcotics_register"),
        45,
        "narcotics balance equals stock"
    );
    assert!(
        q(
            &f,
            "SELECT count(*) FROM audit_log WHERE event_type = 'OWNER_APPROVAL' AND details = 'STOCK_WRITEOFF'"
        ) >= 1
    );
    healthy(&f);
}

#[test]
fn drap_recall_blocks_existing_and_future_batches() {
    let f = fx();
    let sup = supplier(&f, "Ali Traders");
    let a = medicine(&f, "Panadol", false, "ROOM_15_25C");
    let p = approved_po(&f, sup, vec![line(a, 100, 10, 150)]);
    let it = p.items[0].id;
    receive(&f, p.id, vec![rx(it, "BAD1", 40, 10, 150, 200), rx(it, "GOOD", 20, 0, 150, 200)]).unwrap();
    let input = RecallInput {
        recall_ref: "DRAP-2026-77".into(),
        medicine_id: a,
        batch_number: "BAD1".into(),
        reason: "Dissolution failure".into(),
    };
    assert!(matches!(
        returns::record_recall(&f.ctx, &f.cashier, &input, &f.now()),
        Err(CoreError::Forbidden(_))
    ));
    let radar = returns::record_recall(&f.ctx, &f.owner, &input, &f.now()).unwrap();
    assert_eq!(radar.len(), 2, "paid and FOC batches of BAD1");
    assert!(radar.iter().all(|b| b.batch_number == "BAD1" && b.recall_ref == "DRAP-2026-77"));
    assert_eq!(q(&f, "SELECT count(*) FROM stock_batches WHERE batch_status = 'RECALLED'"), 2);
    assert_eq!(
        q(
            &f,
            "SELECT count(*) FROM stock_batches WHERE batch_number = 'GOOD' AND batch_status = 'ACTIVE'"
        ),
        1
    );
    assert!(
        returns::record_recall(&f.ctx, &f.owner, &input, &f.now()).is_err(),
        "same recall twice"
    );
    // The same batch arriving later is recalled on arrival.
    receive(&f, p.id, vec![rx(it, "BAD1", 10, 0, 150, 200)]).unwrap();
    assert_eq!(q(&f, "SELECT count(*) FROM stock_batches WHERE batch_status = 'RECALLED'"), 3);
    assert_eq!(q(&f, "SELECT count(*) FROM audit_log WHERE event_type = 'DRAP_RECALL'"), 1);
    healthy(&f);
}

// ------------------------------------------------------------------ Auto-PO, PDF, WhatsApp

#[test]
fn velocity_rule_is_integer_and_explicit() {
    let v = |a, b, c| Velocity {
        sold_7: a,
        sold_15: b,
        sold_30: c,
    };
    // Peak window: 7 days at 70 beats 30 days at 90.
    assert_eq!(po::peak_rate(&v(70, 80, 90)), (70, 7));
    assert_eq!(po::peak_rate(&v(0, 0, 90)), (90, 30));
    // 100 EA at 10/day = 10 days cover: no order (min stock 20).
    assert_eq!(po::recommend(100, 20, &v(70, 150, 300), 10).unwrap(), None);
    // 60 EA at 10/day = 6 days < 7: order to 30 days (300) -> 240, already whole boxes of 10.
    assert_eq!(po::recommend(60, 20, &v(70, 150, 300), 10).unwrap().unwrap().0, 240);
    // Rounded up to whole boxes of 30.
    assert_eq!(po::recommend(60, 20, &v(70, 150, 300), 30).unwrap().unwrap().0, 240);
    assert_eq!(po::recommend(61, 20, &v(70, 150, 300), 30).unwrap().unwrap().0, 240);
    assert_eq!(po::recommend(59, 20, &v(70, 150, 300), 100).unwrap().unwrap().0, 300);
    // No sales, at minimum: order up to 2 x min.
    assert_eq!(po::recommend(20, 20, &v(0, 0, 0), 1).unwrap().unwrap().0, 20);
    assert_eq!(po::recommend(21, 20, &v(0, 0, 0), 1).unwrap(), None);
    // Huge values do not overflow silently.
    assert!(po::recommend(0, 0, &v(i64::MAX, 0, 0), 1).is_err());
}

#[test]
fn auto_po_drafts_grouped_by_supplier_without_duplicates() {
    let f = fx();
    let s1 = supplier(&f, "Ali Traders");
    let s2 = supplier(&f, "Bilal Pharma");
    let mut ids = Vec::new();
    for (name, sup) in [("A", Some(s1)), ("B", Some(s1)), ("C", Some(s2)), ("D", None)] {
        let mut m = med(name, name, "TABLET");
        m.default_supplier_id = sup;
        m.min_stock_ea = 20;
        ids.push(td::create(&f.ctx, &f.owner, &m, &[], &f.now()).unwrap().id);
    }
    let r = po::generate_auto_pos(&f.ctx, &f.owner, &f.now()).unwrap();
    assert_eq!(r.created.len(), 2, "one AUTO_DRAFT per supplier");
    assert!(r.created.iter().all(|p| p.status == "AUTO_DRAFT" && p.po_type == "AUTO_VELOCITY"));
    assert_eq!(r.created.iter().map(|p| p.items.len()).sum::<usize>(), 3);
    assert_eq!(r.created[0].items[0].ordered_ea, 100, "40 EA rounded up to a whole box of 100");
    assert_eq!(r.skipped_no_supplier, vec!["MED-0004".to_string()]);
    let again = po::generate_auto_pos(&f.ctx, &f.owner, &f.now()).unwrap();
    assert!(again.created.is_empty(), "items with an open PO are not drafted again");
    // Owner reviews quantities, then approves with PIN.
    let p = &r.created[0];
    let edited = po::update_draft(
        &f.ctx,
        &f.owner,
        p.id,
        &PoInput {
            supplier_id: p.supplier_id,
            items: vec![line(p.items[0].medicine_id, 50, 0, 10)],
        },
        &f.now(),
    )
    .unwrap();
    assert_eq!(edited.items.len(), 1);
    assert_eq!(
        po::approve(&f.ctx, &f.owner, OWNER_PIN, p.id, &f.now()).unwrap().status,
        "APPROVED_SENT"
    );
    let _ = ids;
}

#[test]
fn pdf_whatsapp_and_phone_rules() {
    let bytes = crate::pdf::build(
        &(0..130)
            .map(|i| crate::pdf::Line::plain(format!("Line {i} (x) \\ é")))
            .collect::<Vec<_>>(),
    );
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.starts_with("%PDF-1.4") && text.trim_end().ends_with("%%EOF"));
    assert!(text.contains("/Count 3"), "130 lines span 3 pages");
    assert!(text.contains("Line 1 \\(x\\) \\\\ ?"), "escaped, non-ASCII replaced");
    // xref offsets point at the objects.
    let xref_at: usize = text.rsplit("startxref\n").next().unwrap().lines().next().unwrap().parse().unwrap();
    assert!(bytes[xref_at..].starts_with(b"xref"), "startxref is a byte offset");
    assert_eq!(normalize_phone("0300-1234567").unwrap(), "923001234567");
    assert_eq!(normalize_phone("+92 300 1234567").unwrap(), "923001234567");
    assert_eq!(normalize_phone("0092 300 1234567").unwrap(), "923001234567");
    assert_eq!(normalize_phone("").unwrap(), "");
    assert!(normalize_phone("12345").is_err());
    let url = po::whatsapp_link("923001234567", "PO-104", "Shifa & Sons").unwrap();
    assert!(url.starts_with("https://wa.me/923001234567?text=Assalam-o-Alaikum."));
    assert!(url.contains("PO-104") && url.contains("Shifa%20%26%20Sons") && !url.contains(' '));
    assert!(po::whatsapp_link("", "PO-1", "x").is_err());

    let f = fx();
    let sup = supplier(&f, "Ali Traders");
    let a = medicine(&f, "Panadol", false, "ROOM_15_25C");
    let p = approved_po(&f, sup, vec![line(a, 10, 0, 150)]);
    std::fs::remove_file(&p.pdf_path).unwrap();
    let s = po::share(&f.ctx, &f.owner, p.id, &f.now()).unwrap();
    assert!(std::path::Path::new(&s.pdf_path).exists(), "missing PDF is regenerated");
    assert_eq!(po::pending_shares(&f.ctx, &f.owner).unwrap().len(), 0);
    po::requeue_share(&f.ctx, &f.owner, p.id, "offline", &f.now()).unwrap();
    assert_eq!(po::pending_shares(&f.ctx, &f.owner).unwrap()[0].po_number, "PO-001");
    let start = std::time::Instant::now();
    po::render_pdf(&f.ctx.conn, &p).unwrap();
    assert!(start.elapsed().as_millis() < 200, "PO PDF under 200 ms");
}

#[test]
fn supplier_master_is_owner_only_and_unique() {
    let f = fx();
    let input = SupplierInput {
        name: "Ali  Traders".into(),
        whatsapp_phone: "0300-1234567".into(),
        address: String::new(),
        is_active: true,
    };
    assert!(matches!(
        suppliers::create(&f.ctx, &f.cashier, &input, &f.now()),
        Err(CoreError::Forbidden(_))
    ));
    let s = suppliers::create(&f.ctx, &f.owner, &input, &f.now()).unwrap();
    assert_eq!(
        (s.supplier_code.as_str(), s.name.as_str(), s.whatsapp_phone.as_str()),
        ("SUP-0001", "Ali Traders", "923001234567")
    );
    let mut dup = input.clone();
    dup.name = "ali traders".into();
    assert!(suppliers::create(&f.ctx, &f.owner, &dup, &f.now()).is_err());
    assert_eq!(
        suppliers::list(&f.ctx, &f.cashier, false).unwrap().len(),
        1,
        "system opening supplier is hidden"
    );
    let opening: i64 = f
        .ctx
        .conn
        .query_row("SELECT id FROM suppliers WHERE supplier_code = 'SYS-OPENING'", [], |r| r.get(0))
        .unwrap();
    assert!(suppliers::update(&f.ctx, &f.owner, opening, 1, &input, &f.now()).is_err());
}
