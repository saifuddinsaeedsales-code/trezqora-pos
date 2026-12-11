//! F4 (PRINCIPLES_GAP_REPORT section c; Owner decision 11 Dec 2026): a supplier return whose paid value is above a
//! limit the Owner sets needs the Owner PIN when the user is not the Owner. The check is in Rust, the approval is its
//! own audit-logged step, and the limit (default Rs 5,000 = 500,000 paisa, integer paisa) can be changed only by the
//! Owner with the Owner PIN, audit-logged with the old and new value. An existing database is upgraded.
use crate::returns::{self, ReturnLineInput};
use crate::settings;
use crate::tests_stage2::{fx, Fx, OWNER_PIN};
use crate::tests_stage4::{medicine, q, staff, stock};
use crate::CoreError;

/// 700 paid EA at Rs 10.00 (1,000 paisa) and 50 FOC EA, one GRN. Returns (paid batch, foc batch, GRN number).
fn shop(f: &Fx) -> (i64, i64, String) {
    let m = medicine(f, "Returnol", "TABLET", 0, false);
    let b = stock(f, m, &[("RT-1", "12/28", 700, 50, 1_000, 2_000)]);
    let grn: String = f
        .ctx
        .conn
        .query_row("SELECT grn_number FROM grns ORDER BY id DESC LIMIT 1", [], |r| r.get(0))
        .unwrap();
    let foc = q(f, "SELECT id FROM stock_batches WHERE batch_number = 'RT-1' AND is_foc = 1");
    let paid = q(f, "SELECT id FROM stock_batches WHERE batch_number = 'RT-1' AND is_foc = 0");
    assert!(b.contains(&paid) && b.contains(&foc));
    (paid, foc, grn)
}

fn rl(batch_id: i64, returned_ea: i64) -> ReturnLineInput {
    ReturnLineInput { batch_id, returned_ea }
}

fn returns_count(f: &Fx) -> i64 {
    q(f, "SELECT count(*) FROM supplier_returns")
}

fn approvals(f: &Fx) -> i64 {
    q(
        f,
        "SELECT count(*) FROM audit_log WHERE event_type = 'OWNER_APPROVAL' AND details = 'SUPPLIER_RETURN'",
    )
}

#[test]
fn f4_the_default_limit_is_rs_5000_in_paisa() {
    let f = fx();
    assert_eq!(settings::get(&f.ctx, &f.owner).unwrap().supplier_return_pin_above_paisa, 500_000);
    assert_eq!(
        q(&f, "SELECT supplier_return_pin_above_paisa FROM app_settings WHERE id = 1"),
        500_000
    );
}

#[test]
fn f4_a_non_owner_return_above_the_limit_needs_the_owner_pin() {
    let f = fx();
    let (paid, _, grn) = shop(&f);
    let clerk = staff(&f, "retclerk", r#"{"tm_supplier_return":true}"#);
    // 501 EA x Rs 10 = Rs 5,010 > Rs 5,000: no PIN -> refused, nothing posted.
    let e = returns::post_supplier_return(&f.ctx, &clerk, &grn, &[rl(paid, 501)], "", &f.now()).unwrap_err();
    assert!(e.to_string().contains("Owner PIN"), "{e}");
    assert_eq!(returns_count(&f), 0);
    // Wrong PIN -> refused, the failed attempt is kept, nothing posted.
    let e = returns::post_supplier_return(&f.ctx, &clerk, &grn, &[rl(paid, 501)], "999999", &f.now()).unwrap_err();
    assert!(matches!(e, CoreError::Auth(_)), "{e:?}");
    assert_eq!(q(&f, "SELECT failed_attempts FROM users WHERE role = 'OWNER'"), 1);
    assert_eq!(returns_count(&f), 0);
    // Right PIN -> posted, and the approval is audit-logged.
    let r = returns::post_supplier_return(&f.ctx, &clerk, &grn, &[rl(paid, 501)], OWNER_PIN, &f.now()).unwrap();
    assert_eq!(r.total_paid_cost_paisa, 501_000);
    assert_eq!(returns_count(&f), 1);
    assert_eq!(approvals(&f), 1);
}

#[test]
fn f4_at_the_limit_free_goods_only_and_the_owner_need_no_pin() {
    let f = fx();
    let (paid, foc, grn) = shop(&f);
    let clerk = staff(&f, "retclerk", r#"{"tm_supplier_return":true}"#);
    // Exactly Rs 5,000 is not above the limit; FOC lines carry no paid value.
    returns::post_supplier_return(&f.ctx, &clerk, &grn, &[rl(paid, 500), rl(foc, 50)], "", &f.now()).unwrap();
    // The Owner never needs the PIN, whatever the value.
    returns::post_supplier_return(&f.ctx, &f.owner, &grn, &[rl(paid, 200)], "", &f.now()).unwrap();
    assert_eq!(returns_count(&f), 2);
    assert_eq!(approvals(&f), 0);
}

#[test]
fn f4_only_the_owner_with_the_pin_changes_the_limit_and_it_is_audited() {
    let f = fx();
    let (paid, _, grn) = shop(&f);
    let clerk = staff(&f, "retclerk", r#"{"tm_supplier_return":true}"#);
    let now = f.now();
    assert!(matches!(
        settings::set_supplier_return_pin_limit(&f.ctx, &clerk, OWNER_PIN, 100_000, &now),
        Err(CoreError::Forbidden(_))
    ));
    assert!(matches!(
        settings::set_supplier_return_pin_limit(&f.ctx, &f.owner, "999999", 100_000, &now),
        Err(CoreError::Auth(_))
    ));
    assert!(settings::set_supplier_return_pin_limit(&f.ctx, &f.owner, OWNER_PIN, -1, &now).is_err());
    assert_eq!(
        q(&f, "SELECT supplier_return_pin_above_paisa FROM app_settings WHERE id = 1"),
        500_000
    );
    let v = settings::set_supplier_return_pin_limit(&f.ctx, &f.owner, OWNER_PIN, 100_000, &now).unwrap();
    assert_eq!(v.supplier_return_pin_above_paisa, 100_000);
    let detail: String = f
        .ctx
        .conn
        .query_row(
            "SELECT details FROM audit_log WHERE event_type = 'SETTINGS_SUPPLIER_RETURN_PIN_LIMIT_SET'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(detail, "500000 -> 100000 paisa");
    // The new limit is used: Rs 1,010 is now above it.
    let e = returns::post_supplier_return(&f.ctx, &clerk, &grn, &[rl(paid, 101)], "", &now).unwrap_err();
    assert!(e.to_string().contains("Owner PIN"), "{e}");
    returns::post_supplier_return(&f.ctx, &clerk, &grn, &[rl(paid, 100)], "", &now).unwrap();
}

#[test]
fn f4_an_existing_database_gets_the_default_limit_on_upgrade() {
    let f = fx();
    let (paid, _, grn) = shop(&f);
    // Make it an older install's database: no 5.2.8 row and no column.
    f.ctx
        .conn
        .execute_batch(
            "ALTER TABLE app_settings DROP COLUMN supplier_return_pin_above_paisa;
             DELETE FROM schema_migrations WHERE version = '5.2.8';",
        )
        .unwrap();
    let path = f.ctx.paths.db_path();
    let key = *f.ctx.db_key;
    drop(f.ctx.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);"));
    let mut conn = crate::db::open(&path, &key).unwrap();
    let done = crate::migrations::run(&mut conn, &|| crate::app::conn_checkpoint_copy(&path, &key, "2026-12-11 10:00:00")).unwrap();
    drop(conn);
    assert_eq!(done, vec!["5.2.8"]);
    assert_eq!(
        q(&f, "SELECT supplier_return_pin_above_paisa FROM app_settings WHERE id = 1"),
        500_000
    );
    let clerk = staff(&f, "retclerk", r#"{"tm_supplier_return":true}"#);
    let e = returns::post_supplier_return(&f.ctx, &clerk, &grn, &[rl(paid, 501)], "", &f.now()).unwrap_err();
    assert!(e.to_string().contains("Owner PIN"), "{e}");
}
