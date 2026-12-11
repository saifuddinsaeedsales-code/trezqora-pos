//! F8 (PRINCIPLES_GAP_REPORT section c, P4): database guards (additive migration 5.2.7) for documents that were
//! protected in Rust only: an approved (non-draft) purchase order and its lines, a completed cycle count and its lines,
//! and a recall record. Normal flows keep working (they are exercised by the whole suite); here the raw SQL that Rust
//! would never send is refused, and an existing database is upgraded.
use crate::inventory::{self, CountEntry};
use crate::po::{self, PoInput, PoLineInput};
use crate::returns::{self, RecallInput};
use crate::tests_stage2::{fx, Fx, OWNER_PIN};
use crate::tests_stage4::{medicine, q, stock};

const GUARDS: &[&str] = &[
    "imm_po_upd",
    "imm_po_del",
    "imm_po_items_upd",
    "imm_po_items_del",
    "imm_count_upd",
    "imm_count_del",
    "imm_count_items_upd",
    "imm_count_items_del",
    "imm_recall_upd",
    "imm_recall_del",
];

fn refused(f: &Fx, sql: &str) {
    let e = f.ctx.conn.execute(sql, []).expect_err(sql);
    assert!(e.to_string().contains("immutable"), "{sql}: {e}");
}

fn allowed(f: &Fx, sql: &str) {
    f.ctx.conn.execute(sql, []).unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// A shop holding a completed PO (via a GRN), an approved open PO, a draft PO, a completed and an open cycle count,
/// and a recall. Returns (completed PO id, approved PO id, draft PO id, completed count id, open count id).
fn shop(f: &Fx) -> (i64, i64, i64, i64, i64) {
    let m = medicine(f, "Guardol", "TABLET", 0, false);
    let n = medicine(f, "Guardex", "TABLET", 0, false);
    stock(f, m, &[("GD-1", "12/28", 10, 0, 100, 200)]);
    stock(f, n, &[("GX-1", "12/28", 10, 0, 100, 200)]);
    let completed = q(
        f,
        "SELECT id FROM purchase_orders WHERE status = 'COMPLETED_LOCKED' ORDER BY id LIMIT 1",
    );
    let sup = q(f, "SELECT id FROM suppliers WHERE name = 'Dist'");
    let draft = |mid: i64| {
        po::create_draft(
            &f.ctx,
            &f.owner,
            &PoInput {
                supplier_id: sup,
                items: vec![PoLineInput {
                    medicine_id: mid,
                    ordered_ea: 5,
                    expected_foc_ea: 0,
                    expected_cost_per_ea_paisa: 100,
                }],
            },
            &f.now(),
        )
        .unwrap()
        .id
    };
    let approved = draft(m);
    po::approve(&f.ctx, &f.owner, OWNER_PIN, approved, &f.now()).unwrap();
    let open_draft = draft(n);
    let cc = inventory::start_count(&f.ctx, &f.owner, &[m], &f.now()).unwrap();
    let entries: Vec<CountEntry> = cc
        .lines
        .iter()
        .map(|l| CountEntry {
            item_id: l.item_id,
            physical_ea: 10,
        })
        .collect();
    inventory::record_counts(&f.ctx, &f.owner, cc.id, &entries, &f.now()).unwrap();
    inventory::approve_count(&f.ctx, &f.owner, OWNER_PIN, cc.id, &f.now()).unwrap();
    let open_count = inventory::start_count(&f.ctx, &f.owner, &[n], &f.now()).unwrap().id;
    returns::record_recall(
        &f.ctx,
        &f.owner,
        &RecallInput {
            recall_ref: "DRAP-F8-1".into(),
            medicine_id: n,
            batch_number: "GX-1".into(),
            reason: "test recall".into(),
        },
        &f.now(),
    )
    .unwrap();
    (completed, approved, open_draft, cc.id, open_count)
}

fn check_guards(f: &Fx, (completed, approved, draft, done_count, open_count): (i64, i64, i64, i64, i64)) {
    // Approved / completed purchase orders: the document is frozen; only the forward status flow is open.
    refused(
        f,
        &format!("UPDATE purchase_orders SET po_number = po_number || 'X' WHERE id = {approved}"),
    );
    refused(
        f,
        &format!("UPDATE purchase_orders SET approved_by = NULL, status = 'DRAFT' WHERE id = {approved}"),
    );
    refused(f, &format!("UPDATE purchase_orders SET status = 'DRAFT' WHERE id = {approved}"));
    refused(
        f,
        &format!("UPDATE purchase_orders SET created_at = '2020-01-01 00:00:00' WHERE id = {approved}"),
    );
    refused(
        f,
        &format!("UPDATE purchase_orders SET status = 'APPROVED_SENT' WHERE id = {completed}"),
    );
    refused(
        f,
        &format!("UPDATE purchase_orders SET status = 'CANCELLED', cancel_reason = 'x' WHERE id = {completed}"),
    );
    refused(f, &format!("UPDATE purchase_orders SET cancel_reason = 'x' WHERE id = {approved}"));
    refused(f, &format!("DELETE FROM purchase_orders WHERE id = {completed}"));
    refused(
        f,
        &format!("UPDATE po_items SET ordered_ea = ordered_ea + 1 WHERE po_id = {approved}"),
    );
    refused(
        f,
        &format!("UPDATE po_items SET expected_cost_per_ea_paisa = 1 WHERE po_id = {completed}"),
    );
    refused(f, &format!("DELETE FROM po_items WHERE po_id = {approved}"));
    // Unchanged values (a LAN sync re-applying the same row) and the PDF path stay allowed.
    allowed(
        f,
        &format!("UPDATE purchase_orders SET status = status, supplier_id = supplier_id WHERE id = {completed}"),
    );
    allowed(f, &format!("UPDATE purchase_orders SET pdf_path = 'x.pdf' WHERE id = {completed}"));
    allowed(f, &format!("UPDATE po_items SET ordered_ea = ordered_ea WHERE po_id = {completed}"));
    // A draft is still editable and deletable (its lines too).
    allowed(f, &format!("UPDATE po_items SET ordered_ea = 6 WHERE po_id = {draft}"));
    allowed(
        f,
        &format!("UPDATE purchase_orders SET supplier_id = supplier_id WHERE id = {draft}"),
    );
    allowed(f, &format!("DELETE FROM po_items WHERE po_id = {draft}"));

    // Completed cycle count and its lines.
    refused(
        f,
        &format!("UPDATE cycle_counts SET status = 'IN_PROGRESS' WHERE id = {done_count}"),
    );
    refused(
        f,
        &format!("UPDATE cycle_counts SET approved_by_owner_id = NULL WHERE id = {done_count}"),
    );
    refused(f, &format!("DELETE FROM cycle_counts WHERE id = {done_count}"));
    refused(
        f,
        &format!("UPDATE cycle_count_items SET physical_counted_ea = 99 WHERE cycle_count_id = {done_count}"),
    );
    refused(
        f,
        &format!("UPDATE cycle_count_items SET system_ea = 0 WHERE cycle_count_id = {done_count}"),
    );
    refused(f, &format!("DELETE FROM cycle_count_items WHERE cycle_count_id = {done_count}"));
    allowed(f, &format!("UPDATE cycle_counts SET status = status WHERE id = {done_count}"));
    // An open count is still worked on.
    allowed(
        f,
        &format!("UPDATE cycle_count_items SET physical_counted_ea = 3 WHERE cycle_count_id = {open_count}"),
    );

    // Recalls: never deleted or changed.
    refused(f, "DELETE FROM batch_recalls WHERE recall_ref = 'DRAP-F8-1'");
    refused(f, "UPDATE batch_recalls SET batch_number = 'OTHER' WHERE recall_ref = 'DRAP-F8-1'");
    refused(f, "UPDATE batch_recalls SET reason = 'oops' WHERE recall_ref = 'DRAP-F8-1'");
    allowed(f, "UPDATE batch_recalls SET reason = reason WHERE recall_ref = 'DRAP-F8-1'");
}

#[test]
fn f8_approved_pos_completed_counts_and_recalls_are_guarded_by_the_database() {
    let f = fx();
    let ids = shop(&f);
    check_guards(&f, ids);
}

#[test]
fn f8_an_existing_database_without_the_guards_is_upgraded_and_then_guarded() {
    let f = fx();
    let ids = shop(&f);
    // Make it the database of an older install: no 5.2.7 row and none of its triggers, but all of its documents.
    for g in GUARDS {
        f.ctx.conn.execute_batch(&format!("DROP TRIGGER IF EXISTS {g};")).unwrap();
    }
    f.ctx
        .conn
        .execute("DELETE FROM schema_migrations WHERE version = '5.2.7'", [])
        .unwrap();
    // Before the upgrade the raw edit goes through (this is the gap).
    allowed(
        &f,
        &format!("UPDATE po_items SET ordered_ea = ordered_ea + 1 WHERE po_id = {}", ids.1),
    );
    allowed(
        &f,
        &format!("UPDATE po_items SET ordered_ea = ordered_ea - 1 WHERE po_id = {}", ids.1),
    );
    let path = f.ctx.paths.db_path();
    let key = *f.ctx.db_key;
    drop(f.ctx.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);"));
    // Upgrade through the normal start-up path: a verified safety copy first, then 5.2.7 only.
    let mut conn = crate::db::open(&path, &key).unwrap();
    let copied = std::cell::Cell::new(false);
    let done = crate::migrations::run(&mut conn, &|| {
        copied.set(true);
        crate::app::conn_checkpoint_copy(&path, &key, "2026-12-11 10:00:00")
    })
    .unwrap();
    drop(conn);
    assert!(copied.get(), "a verified safety copy is taken before the upgrade");
    assert_eq!(done, vec!["5.2.7"]);
    for g in GUARDS {
        assert_eq!(
            q(
                &f,
                &format!("SELECT count(*) FROM sqlite_master WHERE type = 'trigger' AND name = '{g}'")
            ),
            1,
            "{g}"
        );
    }
    // Old rows untouched and now guarded.
    assert_eq!(q(&f, "SELECT count(*) FROM batch_recalls"), 1);
    assert_eq!(
        q(
            &f,
            &format!("SELECT status = 'COMPLETED_LOCKED' FROM cycle_counts WHERE id = {}", ids.3)
        ),
        1
    );
    check_guards(&f, ids);
    // The normal flows still work on the upgraded database.
    let m = medicine(&f, "Afterol", "TABLET", 0, false);
    stock(&f, m, &[("AF-1", "12/28", 4, 0, 100, 200)]);
    assert_eq!(q(&f, "SELECT count(*) FROM purchase_orders WHERE status = 'COMPLETED_LOCKED'"), 3);
}
