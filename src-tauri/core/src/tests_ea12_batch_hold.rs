//! EA-12 (enterprise audit): the Owner can put a batch on HOLD (`QUARANTINE`, never sold) and RELEASE it, and can
//! release a DRAP recall when the recall is withdrawn. Each step needs the Owner PIN and a reason and is in the chained
//! audit log. The existing `batch_status` values are used; no enum is renamed. All data is synthetic.
use crate::returns::{self, RecallInput};
use crate::tests_stage2::{fx, Fx, OWNER_PIN};
use crate::tests_stage4::{line, medicine, open, q, sale, sell, staff, stock};
use crate::CoreError;

fn status(f: &Fx, id: i64) -> String {
    f.ctx
        .conn
        .query_row("SELECT batch_status FROM stock_batches WHERE id = ?1", [id], |r| r.get(0))
        .unwrap()
}

fn sold_from(f: &Fx, invoice_id: i64) -> Vec<i64> {
    let mut st = f
        .ctx
        .conn
        .prepare("SELECT batch_id FROM sales_items WHERE invoice_id = ?1 ORDER BY id")
        .unwrap();
    let r = st.query_map([invoice_id], |r| r.get(0)).unwrap();
    r.map(|x| x.unwrap()).collect()
}

fn audit(f: &Fx, event: &str, reference: &str) -> i64 {
    q(
        f,
        &format!("SELECT count(*) FROM audit_log WHERE event_type = '{event}' AND reference_code = '{reference}'"),
    )
}

fn recall(f: &Fx, rref: &str, med: i64, batch: &str) {
    returns::record_recall(
        &f.ctx,
        &f.owner,
        &RecallInput {
            recall_ref: rref.into(),
            medicine_id: med,
            batch_number: batch.into(),
            reason: "DRAP notice".into(),
        },
        &f.now(),
    )
    .unwrap();
}

#[test]
fn a_held_batch_is_never_sold_and_a_release_makes_it_sellable_again() {
    let f = fx();
    let m = medicine(&f, "Holdol", "TABLET", 0, false);
    let ids = stock(
        &f,
        m,
        &[
            ("HD-EARLY", "2027-03-31", 5, 0, 100, 200),
            ("HD-LATE", "2027-09-30", 5, 0, 100, 200),
        ],
    );
    let (early, late) = (ids[0], ids[1]);
    let reason = "broken seals on the shelf";

    // Owner only; a reason and the right Owner PIN are needed; a wrong PIN is counted and changes nothing.
    let cashier = staff(&f, "holder", r#"{"pos_sale":true,"ti_view_stock":true}"#);
    let e = returns::hold_batch(&f.ctx, &cashier, OWNER_PIN, early, reason, &f.now()).unwrap_err();
    assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    let e = returns::hold_batch(&f.ctx, &f.owner, OWNER_PIN, early, "  ", &f.now()).unwrap_err();
    assert!(e.to_string().contains("reason"), "{e}");
    let e = returns::hold_batch(&f.ctx, &f.owner, "000000", early, reason, &f.now()).unwrap_err();
    assert!(matches!(e, CoreError::Auth(_)), "{e:?}");
    assert_eq!(q(&f, "SELECT failed_attempts FROM users WHERE id = 1"), 1);
    assert_eq!(status(&f, early), "ACTIVE");

    // On hold: QUARANTINE, audit-logged, and FEFO skips it.
    returns::hold_batch(&f.ctx, &f.owner, OWNER_PIN, early, reason, &f.now()).unwrap();
    assert_eq!(status(&f, early), "QUARANTINE");
    let r = format!("BATCH-{early}");
    assert_eq!(audit(&f, "OWNER_APPROVAL", &r), 1);
    let details: String = f
        .ctx
        .conn
        .query_row("SELECT details FROM audit_log WHERE event_type = 'BATCH_HELD'", [], |r| r.get(0))
        .unwrap();
    assert!(details.contains("HD-EARLY") && details.contains(reason), "{details}");
    assert!(returns::hold_batch(&f.ctx, &f.owner, OWNER_PIN, early, reason, &f.now())
        .unwrap_err()
        .to_string()
        .contains("already on hold"));
    open(&f, &f.owner);
    let inv = sell(&f, &f.owner, sale(vec![line(m, 3)])).unwrap();
    assert_eq!(sold_from(&f, inv.invoice_id), vec![late]);
    let e = sell(&f, &f.owner, sale(vec![line(m, 3)])).unwrap_err();
    assert!(e.to_string().contains("only 2 EA"), "{e}");

    // Release: back to ACTIVE, audit-logged, sold first again (FEFO unchanged).
    let e = returns::release_batch(&f.ctx, &f.owner, OWNER_PIN, late, "not held", &f.now()).unwrap_err();
    assert!(e.to_string().contains("not on hold"), "{e}");
    returns::release_batch(&f.ctx, &f.owner, OWNER_PIN, early, "seals checked, stock is fine", &f.now()).unwrap();
    assert_eq!(status(&f, early), "ACTIVE");
    assert_eq!(audit(&f, "BATCH_RELEASED", &r), 1);
    let inv = sell(&f, &f.owner, sale(vec![line(m, 1)])).unwrap();
    assert_eq!(sold_from(&f, inv.invoice_id), vec![early]);
}

#[test]
fn a_recalled_batch_is_not_held_or_released_as_a_hold() {
    let f = fx();
    let m = medicine(&f, "Recalon", "TABLET", 0, false);
    let ids = stock(&f, m, &[("RC-1", "2027-03-31", 5, 0, 100, 200)]);
    recall(&f, "DRAP-R1", m, "RC-1");
    let e = returns::hold_batch(&f.ctx, &f.owner, OWNER_PIN, ids[0], "check", &f.now()).unwrap_err();
    assert!(e.to_string().contains("recalled"), "{e}");
    let e = returns::release_batch(&f.ctx, &f.owner, OWNER_PIN, ids[0], "check", &f.now()).unwrap_err();
    assert!(e.to_string().contains("not on hold"), "{e}");
    assert_eq!(status(&f, ids[0]), "RECALLED");
    assert_eq!(
        q(
            &f,
            "SELECT count(*) FROM audit_log WHERE event_type = 'OWNER_APPROVAL' AND details IN ('BATCH_HOLD', 'BATCH_RELEASE')"
        ),
        0,
        "refused before the PIN step"
    );
}

#[test]
fn a_withdrawn_recall_is_released_with_the_owner_pin() {
    let f = fx();
    let m = medicine(&f, "Recalon", "TABLET", 0, false);
    let ids = stock(
        &f,
        m,
        &[("RC-1", "2027-03-31", 5, 0, 100, 200), ("RC-2", "2027-03-31", 5, 0, 100, 200)],
    );
    let (b1, held) = (ids[0], ids[1]);
    // RC-2 was on hold before the recall: after the recall is released it goes back on hold, not on sale.
    returns::hold_batch(&f.ctx, &f.owner, OWNER_PIN, held, "seal check", &f.now()).unwrap();
    recall(&f, "DRAP-1", m, "RC-1");
    recall(&f, "DRAP-2", m, "RC-2");
    // While the recall stands, a new GRN of that batch arrives recalled (unchanged rule).
    let again = stock(&f, m, &[("RC-1", "2027-03-31", 2, 0, 100, 200)])[0];
    assert_eq!(status(&f, again), "RECALLED");

    let cashier = staff(&f, "rel", r#"{"pos_sale":true,"ti_view_stock":true}"#);
    let release = |u, pin: &str, rref: &str, why: &str| returns::release_recall(&f.ctx, u, pin, rref, why, &f.now());
    assert!(matches!(
        release(&cashier, OWNER_PIN, "DRAP-1", "withdrawn"),
        Err(CoreError::Forbidden(_))
    ));
    assert!(release(&f.owner, OWNER_PIN, "DRAP-404", "withdrawn")
        .unwrap_err()
        .to_string()
        .contains("not found"));
    assert!(release(&f.owner, OWNER_PIN, "DRAP-1", " ")
        .unwrap_err()
        .to_string()
        .contains("reason"));
    assert!(matches!(
        release(&f.owner, "000000", "DRAP-1", "withdrawn"),
        Err(CoreError::Auth(_))
    ));
    assert_eq!(status(&f, b1), "RECALLED");

    release(&f.owner, OWNER_PIN, "DRAP-1", "DRAP withdrew the recall").unwrap();
    assert_eq!((status(&f, b1), status(&f, again)), ("ACTIVE".into(), "ACTIVE".into()));
    assert_eq!(audit(&f, "OWNER_APPROVAL", "DRAP-1"), 1);
    assert_eq!(audit(&f, "DRAP_RECALL_RELEASED", "DRAP-1"), 1);
    assert!(release(&f.owner, OWNER_PIN, "DRAP-1", "again")
        .unwrap_err()
        .to_string()
        .contains("already released"));
    // Later GRNs of that batch arrive ACTIVE; the other recall still stands.
    let later = stock(&f, m, &[("RC-1", "2027-03-31", 2, 0, 100, 200)])[0];
    assert_eq!(status(&f, later), "ACTIVE");
    assert_eq!(status(&f, held), "RECALLED");
    release(&f.owner, OWNER_PIN, "DRAP-2", "withdrawn").unwrap();
    assert_eq!(status(&f, held), "QUARANTINE", "the earlier hold is kept");

    // The recall records themselves never change.
    assert_eq!(q(&f, "SELECT count(*) FROM batch_recalls"), 2);
    open(&f, &f.owner);
    let inv = sell(&f, &f.owner, sale(vec![line(m, 1)])).unwrap();
    assert_eq!(sold_from(&f, inv.invoice_id), vec![b1]);
}

#[test]
fn holds_and_recall_releases_reach_the_other_counter() {
    let s = crate::tests_stage6::shop(2);
    let f = &s.f;
    let m = medicine(f, "Lanol", "TABLET", 0, false);
    let ids = stock(
        f,
        m,
        &[("LN-R", "2027-03-31", 5, 0, 100, 200), ("LN-H", "2027-03-31", 5, 0, 100, 200)],
    );
    let mut c = crate::tests_stage6::secondary(&s, "SEC2");
    recall(f, "DRAP-L1", m, "LN-R");
    returns::hold_batch(&f.ctx, &f.owner, OWNER_PIN, ids[1], "seal check", &f.now()).unwrap();
    crate::tests_stage6::round(&s, &mut c);
    assert_eq!((status(&c, ids[0]), status(&c, ids[1])), ("RECALLED".into(), "QUARANTINE".into()));

    // Releases on the main counter reach the secondary: the released recall no longer keeps its batch RECALLED.
    returns::release_recall(&f.ctx, &f.owner, OWNER_PIN, "DRAP-L1", "withdrawn", &f.now()).unwrap();
    returns::release_batch(&f.ctx, &f.owner, OWNER_PIN, ids[1], "checked", &f.now()).unwrap();
    crate::tests_stage6::round(&s, &mut c);
    assert_eq!((status(&c, ids[0]), status(&c, ids[1])), ("ACTIVE".into(), "ACTIVE".into()));
    assert_eq!(q(&c, "SELECT count(*) FROM audit_log WHERE event_type = 'DRAP_RECALL_RELEASED'"), 1);
}
