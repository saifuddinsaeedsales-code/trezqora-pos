//! EA-24 (enterprise audit): an optional, Owner-only, audited setting that also blocks the sale of stock that is at the
//! screen's near-expiry warning level (30 days or less left, the TX01 "Near expiry (30 days)" line and the TI02 red
//! band). Default OFF. FEFO order and the hard block of expired, recalled or blocked batches are unchanged.
//! All data is synthetic. The fixture date is 2026-12-07 (shop timezone Asia/Karachi).
use crate::settings;
use crate::tests_stage2::{fx, Fx, OWNER_PIN};
use crate::tests_stage4::{line, medicine, open, q, sale, sell, staff, stock};
use crate::CoreError;

fn sold_batches(f: &Fx, invoice_id: i64) -> Vec<(i64, i64)> {
    let mut st = f
        .ctx
        .conn
        .prepare("SELECT batch_id, sold_ea FROM sales_items WHERE invoice_id = ?1 ORDER BY id")
        .unwrap();
    let r = st.query_map([invoice_id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    r.map(|x| x.unwrap()).collect()
}

fn set(f: &Fx, on: bool) {
    settings::set_near_expiry_block(&f.ctx, &f.owner, OWNER_PIN, on, &f.now()).unwrap();
}

#[test]
fn the_warning_level_is_the_existing_30_days_and_the_setting_is_off_by_default() {
    let f = fx();
    assert_eq!(crate::expiry::NEAR_EXPIRY_WARN_DAYS, 30);
    assert!(!settings::get(&f.ctx, &f.owner).unwrap().block_near_expiry_sale);
    // Default OFF: a pack with 10 days left is sold first (FEFO), exactly as before.
    let m = medicine(&f, "Nearol", "TABLET", 0, false);
    let ids = stock(
        &f,
        m,
        &[
            ("NR-NEAR", "2026-12-17", 10, 0, 100, 200),
            ("NR-FAR", "2027-06-30", 10, 0, 100, 200),
        ],
    );
    open(&f, &f.owner);
    let inv = sell(&f, &f.owner, sale(vec![line(m, 3)])).unwrap();
    assert_eq!(sold_batches(&f, inv.invoice_id), vec![(ids[0], 3)]);
}

#[test]
fn only_the_owner_with_the_pin_changes_it_and_each_change_is_audited() {
    let f = fx();
    let cashier = staff(&f, "cash1", r#"{"pos_sale":true}"#);
    assert!(matches!(
        settings::set_near_expiry_block(&f.ctx, &cashier, OWNER_PIN, true, &f.now()),
        Err(CoreError::Forbidden(_))
    ));
    assert!(matches!(
        settings::set_near_expiry_block(&f.ctx, &f.owner, "000000", true, &f.now()),
        Err(CoreError::Auth(_))
    ));
    assert!(!settings::get(&f.ctx, &f.owner).unwrap().block_near_expiry_sale);
    assert_eq!(
        q(
            &f,
            "SELECT count(*) FROM audit_log WHERE event_type = 'SETTINGS_NEAR_EXPIRY_BLOCK_SET'"
        ),
        0
    );

    set(&f, true);
    assert!(settings::get(&f.ctx, &f.owner).unwrap().block_near_expiry_sale);
    set(&f, false);
    let details: Vec<String> = {
        let mut st = f
            .ctx
            .conn
            .prepare("SELECT details FROM audit_log WHERE event_type = 'SETTINGS_NEAR_EXPIRY_BLOCK_SET' ORDER BY id")
            .unwrap();
        let r = st.query_map([], |r| r.get(0)).unwrap();
        r.map(|x| x.unwrap()).collect()
    };
    assert_eq!(details, vec!["OFF -> ON".to_string(), "ON -> OFF".to_string()]);
    assert_eq!(
        q(
            &f,
            "SELECT count(*) FROM audit_log WHERE event_type = 'OWNER_APPROVAL' AND details = 'SETTINGS_NEAR_EXPIRY_BLOCK_SET'"
        ),
        2
    );
}

#[test]
fn when_on_stock_with_30_days_or_less_is_not_sold_and_fefo_order_is_kept() {
    let f = fx();
    let m = medicine(&f, "Edgeol", "TABLET", 0, false);
    // 10 days, exactly 30 days (still at the warning level), 31 days, and a later paid + FOC pair on equal expiry.
    let ids = stock(
        &f,
        m,
        &[
            ("ED-10", "2026-12-17", 5, 0, 100, 200),
            ("ED-30", "2027-01-06", 5, 0, 100, 200),
            ("ED-31", "2027-01-07", 5, 0, 100, 200),
            ("ED-FAR", "2027-06-30", 5, 5, 100, 200),
        ],
    );
    let far_foc = q(&f, "SELECT id FROM stock_batches WHERE batch_number = 'ED-FAR' AND is_foc = 1");
    open(&f, &f.owner);
    set(&f, true);
    let cashier = staff(&f, "cash2", r#"{"pos_sale":true}"#);
    crate::tests_stage4::hand_over(&f, &f.owner);
    open(&f, &cashier);

    // FEFO among what may still be sold: 31 days first, then the far paid batch, then its FOC twin.
    let inv = sell(&f, &cashier, sale(vec![line(m, 12)])).unwrap();
    assert_eq!(sold_batches(&f, inv.invoice_id), vec![(ids[2], 5), (ids[3], 5), (far_foc, 2)]);

    // Only 3 sellable EA remain (FOC); the 10 near-expiry EA do not count, and the message says why.
    let e = sell(&f, &cashier, sale(vec![line(m, 4)])).unwrap_err().to_string();
    assert!(e.contains("only 3 EA"), "{e}");
    assert!(e.contains("near-expiry"), "{e}");

    // Switched OFF again: the near-expiry stock sells first again (FEFO unchanged).
    set(&f, false);
    let inv = sell(&f, &cashier, sale(vec![line(m, 6)])).unwrap();
    assert_eq!(sold_batches(&f, inv.invoice_id), vec![(ids[0], 5), (ids[1], 1)]);
}

#[test]
fn expired_stock_stays_blocked_in_both_modes() {
    let f = fx();
    let m = medicine(&f, "Pastol", "TABLET", 0, false);
    stock(&f, m, &[("PS-OLD", "2026-12-08", 5, 0, 100, 200)]);
    f.clock.advance(3 * 86_400); // the batch is now past expiry
    open(&f, &f.owner);
    for on in [false, true] {
        set(&f, on);
        let e = sell(&f, &f.owner, sale(vec![line(m, 1)])).unwrap_err().to_string();
        assert!(e.contains("only 0 EA"), "on={on}: {e}");
    }
}
