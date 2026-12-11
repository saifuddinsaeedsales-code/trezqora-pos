//! F5 (C2, PRINCIPLES_GAP_REPORT section c): the stored `app_settings.tax_inclusive` must agree with the licence
//! `tax_mode`. When it does not (found at start-up or after a LAN sync round), quoting and posting a sale are refused
//! and one `PRICING_REFUSED_TAX_MODE_MISMATCH` audit row is written; the setting itself is never changed.
//! The public-API target test is `tests/r2b0_pkr_baseline.rs::target_tax_mode_mismatch_…`.
use crate::app::{self, CoreContext, TAX_MODE_MISMATCH_EVENT};
use crate::auth;
use crate::pos::{self, SaleInput};
use crate::tests_stage4::{line, medicine, q, sale};
use crate::tests_stage6::{round, secondary, shop};
use crate::util::Clock;
use crate::CoreError;

fn boot(f: &crate::tests::Fx) -> CoreContext {
    app::open_app(&f.paths, &crate::tests::probe_a(), &f.pk, &f.clock).unwrap()
}

fn audits(ctx: &CoreContext) -> i64 {
    ctx.conn
        .query_row(
            "SELECT count(*) FROM audit_log WHERE event_type = ?1",
            [TAX_MODE_MISMATCH_EVENT],
            |r| r.get(0),
        )
        .unwrap()
}

fn stored(ctx: &CoreContext) -> i64 {
    ctx.conn
        .query_row("SELECT tax_inclusive FROM app_settings WHERE id = 1", [], |r| r.get(0))
        .unwrap()
}

fn is_tax_mode_refusal<T: std::fmt::Debug>(r: crate::Result<T>) -> bool {
    matches!(r, Err(CoreError::PostingBlocked(ref m)) if m.contains("tax mode"))
}

fn nothing() -> SaleInput {
    // The check runs before pricing, so even an unknown medicine shows which refusal comes first.
    sale(vec![line(999_999, 1)])
}

#[test]
fn f5_a_consistent_install_boots_with_no_mismatch_and_no_audit_row() {
    let f = crate::tests::fx();
    let (ctx, _) = crate::tests::setup(&f);
    drop(ctx);
    let ctx = boot(&f);
    assert!(!ctx.tax_mode_mismatch.get());
    assert_eq!(audits(&ctx), 0);
    assert!(ctx.ensure_tax_mode_consistent().is_ok());
    let owner = auth::login(&ctx.conn, &ctx.env, "owner", "123456", &f.clock.now_utc()).unwrap();
    assert!(!is_tax_mode_refusal(pos::quote(&ctx, &owner, &nothing(), &f.clock.now_utc())));
}

#[test]
fn f5_mismatch_at_boot_refuses_quote_and_post_audits_once_per_boot_and_never_changes_the_setting() {
    let f = crate::tests::fx();
    let (ctx, _) = crate::tests::setup(&f);
    ctx.conn
        .execute("UPDATE app_settings SET tax_inclusive = 0 WHERE id = 1", [])
        .unwrap();
    drop(ctx);
    let ctx = boot(&f);
    let now = f.clock.now_utc();
    let owner = auth::login(&ctx.conn, &ctx.env, "owner", "123456", &now).unwrap();
    assert!(is_tax_mode_refusal(pos::quote(&ctx, &owner, &nothing(), &now)));
    assert!(is_tax_mode_refusal(pos::quote(&ctx, &owner, &nothing(), &now)));
    assert!(is_tax_mode_refusal(pos::post_sale(&ctx, &owner, &nothing(), &now)));
    assert_eq!(audits(&ctx), 1, "one row when the mismatch is found, not one per keystroke");
    assert_eq!(stored(&ctx), 0, "the setting is never changed by the check");
    drop(ctx);
    let ctx = boot(&f);
    assert_eq!(audits(&ctx), 2, "each start-up that finds the mismatch records it");
    assert!(ctx.ensure_tax_mode_consistent().is_err());
    // Put right by hand (outside the app): the next start-up prices again and writes no new row.
    ctx.conn
        .execute("UPDATE app_settings SET tax_inclusive = 1 WHERE id = 1", [])
        .unwrap();
    drop(ctx);
    let ctx = boot(&f);
    assert!(ctx.ensure_tax_mode_consistent().is_ok());
    assert_eq!(audits(&ctx), 2);
    let detail: String = ctx
        .conn
        .query_row(
            "SELECT details FROM audit_log WHERE event_type = ?1 ORDER BY id LIMIT 1",
            [TAX_MODE_MISMATCH_EVENT],
            |r| r.get(0),
        )
        .unwrap();
    assert!(detail.contains("tax_inclusive = 0") && detail.contains("INCLUSIVE"), "{detail}");
}

#[test]
fn f5_a_mismatched_setting_pulled_by_lan_sync_is_refused_on_the_secondary_at_once() {
    let s = shop(2);
    let m = medicine(&s.f, "Taxfen", "TABLET", 1700, false);
    let mut c = secondary(&s, "F5SEC");
    let now = s.f.now();
    assert!(!is_tax_mode_refusal(pos::quote(&c.ctx, &c.owner, &sale(vec![line(m, 1)]), &now)));
    // The primary's setting is flipped (a bug, or SQL with the key); the change is captured for sync.
    s.f.ctx
        .conn
        .execute("UPDATE app_settings SET tax_inclusive = 0 WHERE id = 1", [])
        .unwrap();
    round(&s, &mut c);
    assert_eq!(stored(&c.ctx), 0, "sync applied the shop-wide setting as before");
    assert!(is_tax_mode_refusal(pos::quote(&c.ctx, &c.owner, &sale(vec![line(m, 1)]), &now)));
    assert_eq!(audits(&c.ctx), 1);
    round(&s, &mut c);
    assert_eq!(audits(&c.ctx), 1, "a later round with the same mismatch adds no row");
    assert_eq!(q(&c, "SELECT count(*) FROM sales_invoices"), 0);
}
