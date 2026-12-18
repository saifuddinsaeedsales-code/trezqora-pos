//! EA-08 + EA-09 (enterprise audit): one OPEN shift per counter (one drawer, one shift), and the Owner can close an
//! abandoned shift for the cashier with the Owner PIN and a reason. The Owner's close is still blind (the result
//! carries no expected totals), keeps the cashier on the chained row and is audit-logged. All data is synthetic.
use crate::shift::{self, CloseInput};
use crate::tests_stage2::{fx, Fx, OWNER_PIN};
use crate::tests_stage4::{q, staff};
use crate::CoreError;
use std::collections::BTreeMap;

fn count(rupees: &str, n: i64) -> CloseInput {
    let mut d = BTreeMap::new();
    d.insert(rupees.to_string(), n);
    CloseInput {
        denominations: d,
        ..Default::default()
    }
}

fn status(f: &Fx, id: i64) -> String {
    f.ctx
        .conn
        .query_row("SELECT status FROM shifts WHERE id = ?1", [id], |r| r.get(0))
        .unwrap()
}

#[test]
fn only_one_shift_can_be_open_on_a_counter() {
    let f = fx();
    let ali = staff(&f, "ali", r#"{"pos_sale":true}"#);
    let sara = staff(&f, "sara", r#"{"pos_sale":true}"#);
    let s = shift::open(&f.ctx, &ali, 50_000, &f.now()).unwrap();

    // A second cashier (or the Owner) cannot open a shift on the same drawer; the open shift is named.
    let e = shift::open(&f.ctx, &sara, 30_000, &f.now()).unwrap_err();
    assert!(matches!(e, CoreError::Invalid(_)), "{e:?}");
    assert!(e.to_string().contains(&format!("SHIFT-{}", s.id)), "{e}");
    assert!(e.to_string().contains("still open on this counter"), "{e}");
    assert!(shift::open(&f.ctx, &f.owner, 0, &f.now()).is_err());
    assert_eq!(q(&f, "SELECT count(*) FROM shifts WHERE status = 'OPEN'"), 1);
    // The cashier's own repeat is still "already open".
    assert!(shift::open(&f.ctx, &ali, 0, &f.now())
        .unwrap_err()
        .to_string()
        .contains("already open"));

    // After the blind closing the next cashier can open.
    shift::close(&f.ctx, &ali, &count("500", 1), &f.now()).unwrap();
    shift::open(&f.ctx, &sara, 30_000, &f.now()).unwrap();
}

#[test]
fn the_owner_closes_an_abandoned_shift_with_pin_and_reason() {
    let f = fx();
    let ali = staff(&f, "ali", r#"{"pos_sale":true}"#);
    let sara = staff(&f, "sara", r#"{"pos_sale":true}"#);
    let s = shift::open(&f.ctx, &ali, 50_000, &f.now()).unwrap();
    let reason = "cashier went home without closing";

    // Only the Owner.
    let e = shift::force_close(&f.ctx, &sara, s.id, &count("500", 1), reason, OWNER_PIN, &f.now()).unwrap_err();
    assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    // A reason is required.
    let e = shift::force_close(&f.ctx, &f.owner, s.id, &count("500", 1), "  ", OWNER_PIN, &f.now()).unwrap_err();
    assert!(e.to_string().contains("reason"), "{e}");
    // A wrong PIN is refused and the failed attempt is kept; the shift stays open.
    let e = shift::force_close(&f.ctx, &f.owner, s.id, &count("500", 1), reason, "000000", &f.now()).unwrap_err();
    assert!(matches!(e, CoreError::Auth(_)), "{e:?}");
    assert_eq!(q(&f, "SELECT failed_attempts FROM users WHERE id = 1"), 1);
    assert_eq!(status(&f, s.id), "OPEN");

    // The Owner counts the drawer and closes it; blind result, the cashier stays on the locked row.
    let r = shift::force_close(&f.ctx, &f.owner, s.id, &count("500", 1), reason, OWNER_PIN, &f.now()).unwrap();
    assert_eq!(r.shift_id, s.id);
    assert_eq!(r.declared_cash_paisa, 50_000);
    assert_eq!(status(&f, s.id), "CLOSED_LOCKED");
    assert_eq!(q(&f, &format!("SELECT cashier_id FROM shifts WHERE id = {}", s.id)), ali.id);
    let rep = shift::report(&f.ctx, &f.owner, s.id).unwrap();
    assert_eq!(rep.channels[0].status, "BALANCED");

    // Audit: the PIN approval and the close on behalf (Owner as actor, cashier and reason in the details).
    assert_eq!(
        q(
            &f,
            &format!(
                "SELECT count(*) FROM audit_log WHERE event_type = 'OWNER_APPROVAL' AND details = 'SHIFT_FORCE_CLOSE'
                 AND reference_code = 'SHIFT-{}'",
                s.id
            )
        ),
        1
    );
    let (user, details): (i64, String) = f
        .ctx
        .conn
        .query_row(
            "SELECT user_id, details FROM audit_log WHERE event_type = 'SHIFT_FORCE_CLOSED'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(user, f.owner.id);
    assert!(details.contains(reason) && details.contains("ali"), "{details}");
    let chain = crate::chain::verify_chain(&f.ctx.conn, &f.ctx.env.chain_key, 1, "C1", "shifts").unwrap();
    assert!(chain.issues.is_empty(), "{:?}", chain.issues);

    // Closed once only; the cashier has no open shift now and the next cashier can open.
    assert!(shift::force_close(&f.ctx, &f.owner, s.id, &count("500", 1), reason, OWNER_PIN, &f.now()).is_err());
    assert!(shift::current(&f.ctx.conn, 1, ali.id).unwrap().is_none());
    shift::open(&f.ctx, &sara, 0, &f.now()).unwrap();
}

#[test]
fn the_owner_closes_their_own_shift_in_blind_closing() {
    let f = fx();
    let s = shift::open(&f.ctx, &f.owner, 0, &f.now()).unwrap();
    let e = shift::force_close(&f.ctx, &f.owner, s.id, &CloseInput::default(), "test", OWNER_PIN, &f.now()).unwrap_err();
    assert!(e.to_string().contains("your own shift"), "{e}");
    assert_eq!(status(&f, s.id), "OPEN");
    assert_eq!(q(&f, "SELECT count(*) FROM audit_log WHERE event_type = 'OWNER_APPROVAL'"), 0);
}

#[test]
fn older_installs_with_two_open_shifts_on_one_counter_can_close_both() {
    let f = fx();
    let ali = staff(&f, "ali", r#"{"pos_sale":true}"#);
    let sara = staff(&f, "sara", r#"{"pos_sale":true}"#);
    shift::open(&f.ctx, &ali, 50_000, &f.now()).unwrap();
    // A second OPEN shift written the way older versions allowed.
    let id = crate::ids::next_id(&f.ctx.conn, "shifts", 1).unwrap();
    f.ctx
        .conn
        .execute(
            "INSERT INTO shifts(id, counter_id, cashier_id, opened_at, status, opening_float_paisa) VALUES (?1, 1, ?2, ?3, 'OPEN', 0)",
            rusqlite::params![id, sara.id, f.now()],
        )
        .unwrap();
    shift::close(&f.ctx, &ali, &count("500", 1), &f.now()).unwrap();
    assert!(shift::open(&f.ctx, &ali, 0, &f.now()).is_err(), "sara's shift is still open");
    shift::force_close(
        &f.ctx,
        &f.owner,
        id,
        &CloseInput::default(),
        "old shared drawer",
        OWNER_PIN,
        &f.now(),
    )
    .unwrap();
    shift::open(&f.ctx, &ali, 0, &f.now()).unwrap();
}
