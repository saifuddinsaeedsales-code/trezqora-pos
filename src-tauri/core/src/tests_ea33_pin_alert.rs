//! EA-33 (enterprise audit): a 4-digit cashier PIN with a 60-minute lockout cap allows slow guessing, and nothing
//! told the Owner. A cashier lockout now raises an Owner alert (read from the audit trail) until the Owner marks it
//! seen (its own audit row). PIN length rules are unchanged. Failed PIN attempts and their audit rows must survive
//! when the surrounding action is refused and rolled back. All users and PINs are synthetic.
use crate::auth::{self, AuthError, Role};
use crate::tests::{fx, setup};
use crate::util::Clock;
use crate::CoreError;

const T0: &str = "2026-12-07 10:00:00";

fn count(c: &rusqlite::Connection, sql: &str) -> i64 {
    c.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn fail_five(ctx: &crate::app::CoreContext, user: &str, now: &str) -> CoreError {
    let mut last = None;
    for _ in 0..5 {
        last = auth::login(&ctx.conn, &ctx.env, user, "0000", now).err();
    }
    last.unwrap()
}

#[test]
fn cashier_lockout_alerts_the_owner_until_marked_seen() {
    let f = fx();
    let (ctx, _) = setup(&f);
    auth::create_user(&ctx.conn, 1, "cash1", "Cashier One", Role::Cashier, "1234", T0).unwrap();
    let owner = auth::login(&ctx.conn, &ctx.env, "owner", "123456", T0).unwrap();
    let cashier = auth::login(&ctx.conn, &ctx.env, "cash1", "1234", T0).unwrap();
    assert!(auth::pin_lock_alerts(&ctx.conn).unwrap().is_empty());

    // The Owner locking themself out is not a cashier alert.
    f.clock.advance(10);
    assert!(matches!(
        fail_five(&ctx, "owner", &f.clock.now_utc()),
        CoreError::Auth(AuthError::Locked { .. })
    ));
    assert!(auth::pin_lock_alerts(&ctx.conn).unwrap().is_empty());

    // Five wrong cashier PINs: the lock (and its audit row) is kept although login returned an error.
    f.clock.advance(10);
    assert!(matches!(
        fail_five(&ctx, "cash1", &f.clock.now_utc()),
        CoreError::Auth(AuthError::Locked { .. })
    ));
    let alerts = auth::pin_lock_alerts(&ctx.conn).unwrap();
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert_eq!(alerts[0].username, "cash1");
    assert_eq!(alerts[0].at, f.clock.now_utc());
    assert!(alerts[0].details.contains("level 1"), "{}", alerts[0].details);

    // Only the Owner can mark it seen; the refusal changes nothing.
    assert!(matches!(
        auth::ack_pin_lock_alerts(&ctx.conn, &ctx.env, &cashier, &f.clock.now_utc()),
        Err(CoreError::Forbidden(_))
    ));
    assert_eq!(auth::pin_lock_alerts(&ctx.conn).unwrap().len(), 1);

    f.clock.advance(10);
    assert_eq!(
        auth::ack_pin_lock_alerts(&ctx.conn, &ctx.env, &owner, &f.clock.now_utc()).unwrap(),
        1
    );
    assert!(auth::pin_lock_alerts(&ctx.conn).unwrap().is_empty());
    assert_eq!(
        count(
            &ctx.conn,
            "SELECT count(*) FROM audit_log WHERE event_type = 'PIN_LOCK_ALERT_SEEN' AND user_id = 1"
        ),
        1
    );

    // A later lockout (here through the Lock Shield PIN check) raises a new alert.
    f.clock.advance(3601);
    for _ in 0..5 {
        let _ = auth::verify_user_pin(&ctx.conn, &ctx.env, cashier.id, "9999", &f.clock.now_utc());
    }
    let alerts = auth::pin_lock_alerts(&ctx.conn).unwrap();
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert!(alerts[0].details.contains("level 2"), "{}", alerts[0].details);
}

#[test]
fn pin_length_rules_are_unchanged() {
    assert!(auth::validate_pin(Role::Cashier, "1234").is_ok());
    assert!(auth::validate_pin(Role::Cashier, "123456").is_ok());
    assert!(auth::validate_pin(Role::Cashier, "123").is_err());
    assert!(auth::validate_pin(Role::Owner, "12345").is_err());
    assert!(auth::validate_pin(Role::Owner, "123456").is_ok());
}

#[test]
fn a_wrong_owner_pin_on_clock_unlock_is_counted_and_logged() {
    let f = fx();
    let (mut ctx, _) = setup(&f);
    // The vendor token is never reached: the Owner PIN is checked first and is wrong.
    assert!(ctx.unlock_clock(1, "000000", "not-a-token", &f.pk, &f.clock).is_err());
    assert_eq!(count(&ctx.conn, "SELECT failed_attempts FROM users WHERE id = 1"), 1);
    assert_eq!(
        count(
            &ctx.conn,
            "SELECT count(*) FROM audit_log WHERE event_type = 'PIN_CHECK_FAILED' AND user_id = 1"
        ),
        1
    );
}
