//! EA-19 (enterprise audit): a database written by a NEWER TREZQORA (it has a migration this app does not know) is
//! refused with a clear message, at boot and when a backup is checked or restored, instead of being opened by an
//! older app that does not know its rules. All data is synthetic.
use crate::db;
use crate::migrations;
use crate::restore;
use crate::tests_stage6::shop;

#[test]
fn migration_runner_refuses_a_database_from_a_newer_app() {
    let mut c = db::open_in_memory(&[3u8; 32]).unwrap();
    migrations::run(&mut c, &|| Ok(())).unwrap();
    c.execute(
        "INSERT INTO schema_migrations(version, description) VALUES ('9.9.9', 'from a newer TREZQORA')",
        [],
    )
    .unwrap();
    let e = migrations::run(&mut c, &|| Ok(())).expect_err("a newer database must be refused");
    let msg = e.to_string();
    assert!(msg.contains("newer version of TREZQORA") && msg.contains("9.9.9"), "{msg}");
}

#[test]
fn a_backup_from_a_newer_app_is_refused_by_the_backup_check() {
    let s = shop(1);
    s.f.ctx
        .conn
        .execute(
            "INSERT INTO schema_migrations(version, description) VALUES ('9.9.9', 'from a newer TREZQORA')",
            [],
        )
        .unwrap();
    s.f.clock.advance(60);
    let out = s.f.ctx.run_backup(&s.f.clock).unwrap();
    let path = std::path::PathBuf::from(&out.iter().find(|o| o.ok).unwrap().path);
    let rep = restore::check_backup(&s.paths, &path, &s.recovery_code, None, &s.probe).unwrap();
    assert!(!rep.ok, "a newer backup must not pass the check: {:?}", rep.checks);
    let c = rep.checks.iter().find(|c| c.name == "schema").expect("a schema check is reported");
    assert!(!c.ok && c.detail.contains("9.9.9"), "{}", c.detail);
}
