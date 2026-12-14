//! EA-07 (enterprise audit): `post_sale` is idempotent per bill on the server side. The screen sends one request id
//! per bill; a second post with the same id (double Ctrl+S, a retry after a lost reply) is refused with the invoice
//! number already posted, and nothing is posted twice. All data is synthetic.
use crate::pos::SaleInput;
use crate::tests_stage2::fx;
use crate::tests_stage4::{line, medicine, open, sale, sell, stock};

fn with_request_id(input: SaleInput, id: &str) -> SaleInput {
    let mut v = serde_json::to_value(input).unwrap();
    v["requestId"] = serde_json::Value::String(id.into());
    serde_json::from_value(v).unwrap()
}

fn count(f: &crate::tests_stage2::Fx, sql: &str) -> i64 {
    f.ctx.conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn the_same_request_id_posts_only_once() {
    let f = fx();
    let med = medicine(&f, "Idemprofen", "TABLET", 0, false);
    stock(&f, med, &[("ID-1", "12/28", 100, 0, 1_000, 2_000)]);
    open(&f, &f.owner);
    let input = with_request_id(sale(vec![line(med, 2)]), "8d2f6c1e-ea07-4a51-9c3e-000000000001");
    let first = sell(&f, &f.owner, input.clone()).unwrap();
    let again = sell(&f, &f.owner, input).expect_err("a repeated request id must be refused");
    let msg = again.to_string();
    assert!(msg.contains("already posted") && msg.contains(&first.invoice_number), "{msg}");
    assert_eq!(count(&f, "SELECT count(*) FROM sales_invoices"), 1, "only one invoice exists");
    assert_eq!(
        count(&f, "SELECT COALESCE(SUM(remaining_ea), 0) FROM stock_batches"),
        98,
        "stock left once"
    );

    // Another bill (new id) and a caller that sends no id still post as before.
    sell(
        &f,
        &f.owner,
        with_request_id(sale(vec![line(med, 1)]), "8d2f6c1e-ea07-4a51-9c3e-000000000002"),
    )
    .unwrap();
    sell(&f, &f.owner, sale(vec![line(med, 1)])).unwrap();
    assert_eq!(count(&f, "SELECT count(*) FROM sales_invoices"), 3);
}

#[test]
fn a_refused_post_does_not_use_up_its_request_id() {
    let f = fx();
    let med = medicine(&f, "Retryzole", "TABLET", 0, false);
    stock(&f, med, &[("RT-1", "12/28", 100, 0, 1_000, 2_000)]);
    let input = with_request_id(sale(vec![line(med, 1)]), "8d2f6c1e-ea07-4a51-9c3e-000000000003");
    // No shift open yet: refused and rolled back, so the same bill can post once the shift is open.
    assert!(sell(&f, &f.owner, input.clone()).is_err());
    open(&f, &f.owner);
    sell(&f, &f.owner, input).unwrap();
}

#[test]
fn migration_529_upgrades_a_database_with_data() {
    let f = fx();
    let med = medicine(&f, "Upgradol", "TABLET", 0, false);
    stock(&f, med, &[("UP-1", "12/28", 100, 0, 1_000, 2_000)]);
    open(&f, &f.owner);
    sell(&f, &f.owner, sale(vec![line(med, 3)])).unwrap();
    // Make it an older install's database: no 5.2.9 row and no table.
    f.ctx
        .conn
        .execute_batch("DROP TABLE sale_post_requests; DELETE FROM schema_migrations WHERE version = '5.2.9';")
        .unwrap();
    let before = count(&f, "SELECT count(*) FROM sales_invoices") * 1000 + count(&f, "SELECT count(*) FROM audit_log");
    let path = f.ctx.paths.db_path();
    let key = *f.ctx.db_key;
    let mut conn = crate::db::open(&path, &key).unwrap();
    let done = crate::migrations::run(&mut conn, &|| crate::app::conn_checkpoint_copy(&path, &key, "2026-12-12 10:00:00")).unwrap();
    drop(conn);
    assert_eq!(done, vec!["5.2.9"]);
    let after = count(&f, "SELECT count(*) FROM sales_invoices") * 1000 + count(&f, "SELECT count(*) FROM audit_log");
    assert_eq!(before, after, "existing data is untouched");
    assert_eq!(
        count(&f, "SELECT count(*) FROM sale_post_requests"),
        0,
        "the new table starts empty"
    );
    let input = with_request_id(sale(vec![line(med, 1)]), "8d2f6c1e-ea07-4a51-9c3e-000000000004");
    sell(&f, &f.owner, input.clone()).unwrap();
    assert!(sell(&f, &f.owner, input).is_err());
}
