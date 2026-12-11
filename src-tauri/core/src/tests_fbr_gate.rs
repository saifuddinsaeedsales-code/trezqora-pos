//! FBR as an optional module, safety gates only (Owner decision 11 Dec 2026; changes the 7 Dec behaviour).
//! Turning FBR from OFF to ON needs BOTH the FBR licence module AND a real FBR connector. No connector exists, so
//! a normal build always refuses. Turning FBR OFF, and saving the DRAP/SRB switches, is never blocked.
//! Connector availability can be injected only through the `cfg(test)` seam in `test_seams`. All data is synthetic.
use crate::entitlement::Module;
use crate::tests_stage2::OWNER_PIN;
use crate::tests_stage4::q;
use crate::tests_stage6::shop;
use crate::tv::{self, Compliance};
use crate::CoreError;

fn sw(drap: bool, fbr: bool, srb: bool) -> Compliance {
    Compliance {
        drap_2d_enabled: drap,
        fbr_pos_enabled: fbr,
        srb_tax_enabled: srb,
    }
}

fn fbr_on_in_db(f: &crate::tests_stage2::Fx) -> i64 {
    q(f, "SELECT fbr_pos_enabled FROM app_settings WHERE id = 1")
}

fn compliance_audits(f: &crate::tests_stage2::Fx) -> i64 {
    q(f, "SELECT count(*) FROM audit_log WHERE event_type = 'COMPLIANCE_SET'")
}

/// Simulates a database saved by an older build with the switch already ON.
fn force_fbr_on(f: &crate::tests_stage2::Fx) {
    f.ctx
        .conn
        .execute("UPDATE app_settings SET fbr_pos_enabled = 1 WHERE id = 1", [])
        .unwrap();
}

#[test]
fn default_build_refuses_turning_fbr_on_even_with_the_fbr_module() {
    let s = shop(1);
    let f = &s.f;
    assert!(f.ctx.license.ent.allows(Module::Fbr), "legacy test licence includes FBR");
    let now = f.now();
    let r = tv::set_compliance(&f.ctx, &f.owner, OWNER_PIN, &sw(true, true, true), &now);
    match r {
        Err(CoreError::Invalid(m)) => assert!(m.contains("FBR"), "{m}"),
        other => panic!("expected Invalid, got {other:?}"),
    }
    // Nothing changed: not FBR, not the other switches, no audit row.
    assert_eq!(fbr_on_in_db(f), 0);
    assert_eq!(q(f, "SELECT drap_2d_enabled + srb_tax_enabled FROM app_settings WHERE id = 1"), 0);
    assert_eq!(compliance_audits(f), 0);
}

#[test]
fn the_view_says_fbr_cannot_be_turned_on_and_why() {
    let s = shop(1);
    let f = &s.f;
    let v = tv::get_compliance(&f.ctx, &f.owner).unwrap();
    assert!(!v.fbr_can_enable);
    assert!(!v.fbr_unavailable_reason.is_empty());
    assert!(v.fbr_unavailable_reason.is_ascii(), "English only");
}

#[test]
fn connector_alone_is_not_enough_without_the_fbr_module() {
    let mut s = shop(1);
    s.f.ctx.license.ent.modules.remove(&Module::Fbr);
    let f = &s.f;
    crate::test_seams::set_fbr_connector_for_test(true);
    let now = f.now();
    let r = tv::set_compliance(&f.ctx, &f.owner, OWNER_PIN, &sw(false, true, false), &now);
    crate::test_seams::set_fbr_connector_for_test(false);
    match r {
        Err(CoreError::Invalid(m)) => assert!(m.contains("licence"), "{m}"),
        other => panic!("expected Invalid, got {other:?}"),
    }
    assert_eq!(fbr_on_in_db(f), 0);
    assert_eq!(compliance_audits(f), 0);
}

#[test]
fn module_and_connector_together_allow_turning_fbr_on() {
    let s = shop(1);
    let f = &s.f;
    crate::test_seams::set_fbr_connector_for_test(true);
    let now = f.now();
    let v = tv::get_compliance(&f.ctx, &f.owner).unwrap();
    assert!(v.fbr_can_enable && v.fbr_unavailable_reason.is_empty());
    let r = tv::set_compliance(&f.ctx, &f.owner, OWNER_PIN, &sw(false, true, false), &now);
    crate::test_seams::set_fbr_connector_for_test(false);
    assert!(r.unwrap().switches.fbr_pos_enabled);
    assert_eq!(fbr_on_in_db(f), 1);
    assert_eq!(compliance_audits(f), 1);
}

#[test]
fn turning_fbr_off_is_always_allowed_and_drap_srb_saves_are_never_blocked() {
    let mut s = shop(1);
    // Worst case: no FBR module and no connector.
    s.f.ctx.license.ent.modules.remove(&Module::Fbr);
    let f = &s.f;
    let now = f.now();

    // FBR OFF: DRAP/SRB can be switched on and off freely.
    tv::set_compliance(&f.ctx, &f.owner, OWNER_PIN, &sw(true, false, true), &now).unwrap();
    tv::set_compliance(&f.ctx, &f.owner, OWNER_PIN, &sw(false, false, false), &now).unwrap();

    // A database that already has FBR ON (older build): saving DRAP/SRB keeps it ON and is not blocked.
    force_fbr_on(f);
    let v = tv::set_compliance(&f.ctx, &f.owner, OWNER_PIN, &sw(true, true, false), &now).unwrap();
    assert!(v.switches.fbr_pos_enabled && v.switches.drap_2d_enabled);
    // Turning it OFF is allowed.
    let v = tv::set_compliance(&f.ctx, &f.owner, OWNER_PIN, &sw(true, false, false), &now).unwrap();
    assert!(!v.switches.fbr_pos_enabled);
    assert_eq!(fbr_on_in_db(f), 0);
    // Once OFF, it cannot be turned back ON.
    assert!(matches!(
        tv::set_compliance(&f.ctx, &f.owner, OWNER_PIN, &sw(true, true, false), &now),
        Err(CoreError::Invalid(_))
    ));
    assert_eq!(fbr_on_in_db(f), 0);
    assert_eq!(compliance_audits(f), 4);
}

#[test]
fn production_seam_reports_no_connector() {
    // Not armed on this thread: the same answer as a normal build, where the function is a constant `false`.
    assert!(!crate::test_seams::fbr_connector_available());
}
