//! EA-30 (enterprise audit): the pre-login "Restore from backup" (recovery code only) cannot compare the backup with
//! this computer's data when that data does not open. The restore is still allowed (it is the disaster path), but
//! the report must carry a clear WARNING that records posted after the backup cannot be checked and may be lost, and
//! where the old files are kept. All data is synthetic.
use crate::restore;
use crate::tests_stage4::{line, medicine, open, sale, sell, stock};
use crate::tests_stage6::shop;
use crate::util::FixedClock;

#[test]
fn prelogin_restore_over_unreadable_data_reports_a_strong_warning() {
    let s = shop(1);
    let med = medicine(&s.f, "Warnacet", "TABLET", 0, false);
    stock(&s.f, med, &[("WN-1", "12/28", 100, 0, 1_000, 2_000)]);
    open(&s.f, &s.f.owner);
    s.f.clock.advance(60);
    let out = s.f.ctx.run_backup(&s.f.clock).unwrap();
    let path = std::path::PathBuf::from(&out.iter().find(|o| o.ok).unwrap().path);
    sell(&s.f, &s.f.owner, sale(vec![line(med, 1)])).unwrap(); // posted after the backup
    let now = {
        use crate::util::Clock;
        s.f.clock.now_utc()
    };
    let crate::tests_stage6::Shop {
        f,
        paths,
        probe,
        recovery_code,
        ..
    } = s;
    let crate::tests_stage2::Fx { _dir, ctx, .. } = f;
    drop(ctx);
    // This computer's data no longer opens (keyring damaged, no .bak copy).
    std::fs::write(paths.keyring_path(), b"{damaged").unwrap();
    let _ = std::fs::remove_file(crate::keyring::bak_path(&paths.keyring_path()));
    let clock = FixedClock::new(&now);
    clock.advance(60);
    let rep = restore::restore_from_backup(&paths, &path, &recovery_code, &probe, &clock).unwrap();
    assert!(rep.ok && rep.restored, "{:?}", rep.checks);
    let c = rep.checks.iter().find(|c| c.name == "rollback").unwrap();
    assert!(c.detail.starts_with("WARNING"), "{}", c.detail);
    assert!(c.detail.contains("may be lost") && c.detail.contains("kept"), "{}", c.detail);
}
