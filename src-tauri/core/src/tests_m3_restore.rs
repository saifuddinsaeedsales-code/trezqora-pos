//! M3 (PRINCIPLES_GAP_REPORT): restoring a backup must never silently remove posted records. Every chain head of
//! the live database must be present (same chain_seq and row_hash) in the backup, or the restore is refused unless
//! the Owner accepts the rollback with the flag and the Owner PIN. All data is synthetic.
use crate::app::{self, CoreContext};
use crate::audit;
use crate::auth::{self, AuthUser};
use crate::db;
use crate::keyring::Keyring;
use crate::restore::{self, RestoreReport, RollbackApproval};
use crate::tests_stage2::{Fx, OWNER_PIN};
use crate::tests_stage4::{line, medicine, open, sale, sell, stock};
use crate::tests_stage6::{shop, Shop};
use crate::util::{Clock, FixedClock};
use crate::verifier;
use crate::Result;
use ed25519_dalek::VerifyingKey;
use std::path::{Path, PathBuf};

struct Rig {
    f: Option<Fx>,
    parked: Option<(tempfile::TempDir, FixedClock)>,
    paths: app::AppPaths,
    pk: VerifyingKey,
    probe: crate::machine::FixedProbe,
    code: String,
    med: i64,
}

impl Rig {
    /// One shop, one medicine in stock, the Owner's shift open and one bill posted.
    fn new() -> Rig {
        let s = shop(1);
        let med = medicine(&s.f, "Demorest", "TABLET", 0, false);
        stock(&s.f, med, &[("DR-1", "12/28", 400, 0, 1_000, 2_000)]);
        open(&s.f, &s.f.owner);
        sell(&s.f, &s.f.owner, sale(vec![line(med, 2)])).unwrap();
        let Shop {
            f,
            paths,
            pk,
            probe,
            recovery_code,
            ..
        } = s;
        Rig {
            f: Some(f),
            parked: None,
            paths,
            pk,
            probe,
            code: recovery_code,
            med,
        }
    }

    fn fx(&self) -> &Fx {
        self.f.as_ref().unwrap()
    }

    fn owner(&self) -> AuthUser {
        self.fx().owner.clone()
    }

    fn sell_one(&self) {
        let f = self.fx();
        f.clock.advance(60);
        sell(f, &f.owner, sale(vec![line(self.med, 1)])).unwrap();
    }

    fn backup(&self) -> PathBuf {
        let f = self.fx();
        f.clock.advance(60);
        let out = f.ctx.run_backup(&f.clock).unwrap();
        PathBuf::from(&out.iter().find(|o| o.ok).unwrap().path)
    }

    fn count(&self, sql: &str) -> i64 {
        self.fx().ctx.conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    /// Closes the app's connection, as the Tauri command does before a restore.
    fn close(&mut self) {
        if let Some(Fx { _dir, ctx, clock, .. }) = self.f.take() {
            drop(ctx);
            self.parked = Some((_dir, clock));
        }
    }

    fn reopen(&mut self) {
        let (dir, clock) = self.parked.take().unwrap();
        clock.advance(60);
        let ctx: CoreContext = app::open_app(&self.paths, &self.probe, &self.pk, &clock).unwrap();
        let owner = auth::login(&ctx.conn, &ctx.env, "owner", OWNER_PIN, &clock.now_utc()).unwrap();
        let cashier = auth::login(&ctx.conn, &ctx.env, "cash", "4321", &clock.now_utc()).unwrap();
        self.f = Some(Fx {
            _dir: dir,
            ctx,
            clock,
            owner,
            cashier,
        });
    }

    fn restore(&mut self, path: &Path, approval: Option<&RollbackApproval>) -> Result<RestoreReport> {
        self.close();
        let clock = &self.parked.as_ref().unwrap().1;
        clock.advance(60);
        restore::restore(&self.paths, path, &self.code, None, &self.probe, clock, approval)
    }

    fn restore_from_backup(&mut self, path: &Path) -> Result<RestoreReport> {
        self.close();
        let clock = &self.parked.as_ref().unwrap().1;
        clock.advance(60);
        restore::restore_from_backup(&self.paths, path, &self.code, &self.probe, clock)
    }

    fn check(&self, path: &Path) -> RestoreReport {
        restore::check_backup(&self.paths, path, &self.code, None, &self.probe).unwrap()
    }
}

fn pin(owner_id: i64, owner_pin: &str) -> RollbackApproval<'_> {
    RollbackApproval { owner_id, owner_pin }
}

#[test]
fn m3_older_backup_is_refused_and_nothing_is_switched() {
    let mut r = Rig::new();
    let old = r.backup();
    r.sell_one();
    assert_eq!(r.count("SELECT count(*) FROM sales_invoices"), 2);

    // The dry run already says so, with counts only (no amounts).
    let dry = r.check(&old);
    assert!(!dry.ok && dry.rollback_needed, "{:?}", dry.checks);
    let c = dry.checks.iter().find(|c| c.name == "rollback").expect("rollback check");
    assert!(!c.ok && c.detail.contains("sales_invoices 1"), "{}", c.detail);
    assert!(!c.detail.contains("Rs") && !c.detail.contains("paisa"), "{}", c.detail);
    assert!(
        dry.dropped.iter().any(|d| d.table == "sales_invoices" && d.rows == 1),
        "{:?}",
        dry.dropped
    );

    let rep = r.restore(&old, None).unwrap();
    assert!(!rep.ok && !rep.restored && rep.rollback_needed, "{:?}", rep.checks);
    r.reopen();
    assert_eq!(r.count("SELECT count(*) FROM sales_invoices"), 2, "live data untouched");
    assert_eq!(r.count("SELECT count(*) FROM audit_log WHERE event_type = 'RESTORE'"), 0);
}

#[test]
fn m3_rollback_is_refused_without_the_owner_pin() {
    let mut r = Rig::new();
    let old = r.backup();
    r.sell_one();
    let owner = r.owner();
    let cashier_id = r.fx().cashier.id;
    // Wrong Owner PIN.
    assert!(r.restore(&old, Some(&pin(owner.id, "000000"))).is_err());
    // A cashier with their own correct PIN is not the Owner.
    assert!(r.restore(&old, Some(&pin(cashier_id, "4321"))).is_err());
    r.reopen();
    assert_eq!(r.count("SELECT count(*) FROM sales_invoices"), 2, "live data untouched");
    assert_eq!(r.count("SELECT count(*) FROM audit_log WHERE event_type = 'RESTORE'"), 0);
}

#[test]
fn m3_accepted_rollback_writes_restore_rollback_and_keeps_the_pre_restore_copy() {
    let mut r = Rig::new();
    let old = r.backup();
    r.sell_one();
    let owner = r.owner();
    let rep = r.restore(&old, Some(&pin(owner.id, OWNER_PIN))).unwrap();
    assert!(rep.ok && rep.restored, "{:?}", rep.checks);
    assert!(rep.rollback_needed);
    let prev = PathBuf::from(&rep.previous_db);
    assert!(prev.exists(), "pre-restore copy kept");

    r.reopen();
    assert_eq!(r.count("SELECT count(*) FROM sales_invoices"), 1);
    assert_eq!(r.count("SELECT count(*) FROM audit_log WHERE event_type = 'RESTORE_ROLLBACK'"), 1);
    let details: String = r
        .fx()
        .ctx
        .conn
        .query_row("SELECT details FROM audit_log WHERE event_type = 'RESTORE_ROLLBACK'", [], |x| {
            x.get(0)
        })
        .unwrap();
    let file = old.file_name().unwrap().to_string_lossy().to_string();
    assert!(details.contains("owner"), "{details}");
    assert!(details.contains(&file), "{details}");
    assert!(details.contains("sales_invoices 1"), "{details}");
    let v = verifier::verify(&r.fx().ctx.conn, &r.fx().ctx.env.chain_key).unwrap();
    assert!(v.ok, "{:?}", v.issues);

    // The pre-restore copy opens and still holds the dropped bill.
    let master = Keyring::load(&r.paths.keyring_path()).unwrap().unwrap_recovery(&r.code).unwrap();
    let conn = db::open(&prev, &master).unwrap();
    let n: i64 = conn.query_row("SELECT count(*) FROM sales_invoices", [], |x| x.get(0)).unwrap();
    assert_eq!(n, 2);
}

#[test]
fn m3_backup_then_sign_in_again_then_restore_is_allowed() {
    let mut r = Rig::new();
    let old = r.backup();
    {
        let f = r.fx();
        let now = f.now();
        auth::login(&f.ctx.conn, &f.ctx.env, "owner", OWNER_PIN, &now).unwrap();
        assert!(auth::login(&f.ctx.conn, &f.ctx.env, "cash", "9999", &now).is_err());
        assert!(auth::verify_user_pin(&f.ctx.conn, &f.ctx.env, f.owner.id, "000000", &now).is_err());
        auth::verify_user_pin(&f.ctx.conn, &f.ctx.env, f.owner.id, OWNER_PIN, &now).unwrap();
        auth::approve_with_owner_pin(
            &f.ctx.conn,
            &f.ctx.env,
            f.owner.id,
            OWNER_PIN,
            "RESTORE_REQUESTED",
            &old.display().to_string(),
            &now,
        )
        .unwrap();
    }
    let dry = r.check(&old);
    assert!(dry.ok && !dry.rollback_needed, "{:?}", dry.checks);
    let rep = r.restore(&old, None).unwrap();
    assert!(rep.ok && rep.restored && !rep.rollback_needed, "{:?}", rep.checks);
    r.reopen();
    assert_eq!(r.count("SELECT count(*) FROM audit_log WHERE event_type = 'RESTORE_ROLLBACK'"), 0);
}

#[test]
fn m3_any_other_missing_audit_row_counts_as_loss() {
    let mut r = Rig::new();
    let old = r.backup();
    {
        let f = r.fx();
        let now = f.now();
        // An Owner approval for something other than the restore itself.
        auth::approve_with_owner_pin(&f.ctx.conn, &f.ctx.env, f.owner.id, OWNER_PIN, "DISCOUNT_MATRIX_EDIT", "", &now).unwrap();
        audit::log(&f.ctx.conn, &f.ctx.env, "LOGIN_OK_NOT_REALLY", None, "", "", &now).unwrap();
    }
    let rep = r.restore(&old, None).unwrap();
    assert!(!rep.ok && !rep.restored && rep.rollback_needed, "{:?}", rep.checks);
    assert!(
        rep.dropped.iter().any(|d| d.table == "audit_log" && d.rows == 2),
        "{:?}",
        rep.dropped
    );
}

#[test]
fn m3_forked_branch_with_a_higher_chain_seq_is_refused() {
    let mut r = Rig::new();
    let owner = r.owner();
    let base = r.backup(); // S
    r.sell_one(); // X on branch 1
    let branch1 = r.backup(); // S + X
    r.restore(&base, Some(&pin(owner.id, OWNER_PIN))).unwrap();
    r.reopen();
    r.sell_one(); // Y on branch 2
    r.sell_one(); // Z on branch 2
    let branch2 = r.backup(); // S + Y + Z: invoice chain_seq is higher than branch 1's
    let owner = r.owner();
    let back = r.restore(&branch1, Some(&pin(owner.id, OWNER_PIN))).unwrap();
    assert!(back.restored, "{:?}", back.checks);
    r.reopen();
    assert_eq!(r.count("SELECT count(*) FROM sales_invoices"), 2);
    let live_seq = r.count("SELECT MAX(chain_seq) FROM sales_invoices");

    let dry = r.check(&branch2);
    assert!(!dry.ok && dry.rollback_needed, "{:?}", dry.checks);
    let rep = r.restore(&branch2, None).unwrap();
    assert!(
        !rep.ok && !rep.restored && rep.rollback_needed,
        "higher chain_seq on another branch: {:?}",
        rep.checks
    );
    assert!(
        rep.dropped.iter().any(|d| d.table == "sales_invoices" && d.rows == 1),
        "{:?}",
        rep.dropped
    );
    r.reopen();
    assert_eq!(r.count("SELECT MAX(chain_seq) FROM sales_invoices"), live_seq);
}

#[test]
fn m3_restore_from_backup_refuses_when_the_live_database_is_newer() {
    let mut r = Rig::new();
    let old = r.backup();
    r.sell_one();
    let rep = r.restore_from_backup(&old).unwrap();
    assert!(!rep.ok && !rep.restored && rep.rollback_needed, "{:?}", rep.checks);
    r.reopen();
    assert_eq!(r.count("SELECT count(*) FROM sales_invoices"), 2, "live data untouched");
}

#[test]
fn m3_restore_from_backup_still_works_when_the_live_database_cannot_be_opened() {
    let mut r = Rig::new();
    let old = r.backup();
    r.sell_one();
    r.close();
    let db_path = r.paths.db_path();
    for ext in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", db_path.display()));
    }
    std::fs::write(&db_path, b"not a database").unwrap();
    let rep = r.restore_from_backup(&old).unwrap();
    assert!(rep.ok && rep.restored, "{:?}", rep.checks);
    let prev = PathBuf::from(&rep.previous_db);
    assert_eq!(std::fs::read(&prev).unwrap(), b"not a database", "old files kept");
    r.reopen();
    assert_eq!(r.count("SELECT count(*) FROM sales_invoices"), 1);
}

#[test]
fn m3_normal_restore_is_unchanged_and_the_verifier_passes() {
    let mut r = Rig::new();
    let path = r.backup();
    let invoices = r.count("SELECT count(*) FROM sales_invoices");
    let rep = r.restore(&path, None).unwrap();
    assert!(rep.ok && rep.restored && !rep.rollback_needed, "{:?}", rep.checks);
    assert!(rep.checks.iter().all(|c| c.ok), "{:?}", rep.checks);
    assert!(rep.dropped.is_empty());
    r.reopen();
    assert_eq!(r.count("SELECT count(*) FROM sales_invoices"), invoices);
    assert_eq!(r.count("SELECT count(*) FROM audit_log WHERE event_type = 'RESTORE'"), 1);
    assert_eq!(r.count("SELECT count(*) FROM audit_log WHERE event_type = 'RESTORE_ROLLBACK'"), 0);
    let v = verifier::verify(&r.fx().ctx.conn, &r.fx().ctx.env.chain_key).unwrap();
    assert!(v.ok, "{:?}", v.issues);
}

/// One backup job with two destinations: the local fallback copy succeeds, the sync "folder" (really a file) fails.
/// `finish` writes the chained BACKUP_FAILED audit row after the snapshot was taken. Returns the good copy.
fn backup_with_one_failed_destination(r: &Rig) -> PathBuf {
    let f = r.fx();
    f.clock.advance(60);
    let now = f.now();
    let blocked = f._dir.path().join("not_a_folder");
    std::fs::write(&blocked, b"x").unwrap();
    let mut dirs = f.ctx.backup_dirs().unwrap();
    dirs.sync_dir = Some(blocked);
    let job = crate::backup::prepare_job(
        "MANUAL",
        &f.ctx.conn,
        &f.ctx.env,
        &f.ctx.paths.db_path(),
        &f.ctx.db_key,
        &f.ctx.keyring,
        dirs,
        &f.ctx.paths.tmp_dir(),
        &now,
    )
    .unwrap();
    let out = job.execute();
    job.finish(&f.ctx.conn, &f.ctx.env, &out, &now).unwrap();
    assert!(out.iter().any(|o| o.ok) && out.iter().any(|o| !o.ok), "{out:?}");
    assert_eq!(r.count("SELECT count(*) FROM audit_log WHERE event_type = 'BACKUP_FAILED'"), 1);
    PathBuf::from(&out.iter().find(|o| o.ok).unwrap().path)
}

#[test]
fn m3_newest_backup_with_one_failed_destination_restores_without_the_flag() {
    let mut r = Rig::new();
    let path = backup_with_one_failed_destination(&r);
    let dry = r.check(&path);
    assert!(dry.ok && !dry.rollback_needed, "{:?}", dry.checks);
    let rep = r.restore(&path, None).unwrap();
    assert!(rep.ok && rep.restored && !rep.rollback_needed, "{:?}", rep.checks);
    r.reopen();
    assert_eq!(r.count("SELECT count(*) FROM audit_log WHERE event_type = 'RESTORE_ROLLBACK'"), 0);
}

#[test]
fn m3_backup_failed_is_ignored_but_other_audit_rows_and_documents_still_count() {
    // Another audit row after the BACKUP_FAILED row is still a loss.
    let mut r = Rig::new();
    let path = backup_with_one_failed_destination(&r);
    {
        let f = r.fx();
        auth::approve_with_owner_pin(&f.ctx.conn, &f.ctx.env, f.owner.id, OWNER_PIN, "DISCOUNT_MATRIX_EDIT", "", &f.now()).unwrap();
    }
    let rep = r.restore(&path, None).unwrap();
    assert!(!rep.ok && !rep.restored && rep.rollback_needed, "{:?}", rep.checks);
    assert!(
        rep.dropped.iter().any(|d| d.table == "audit_log" && d.rows == 1),
        "{:?}",
        rep.dropped
    );

    // A bill posted after it is still a loss.
    let mut r = Rig::new();
    let path = backup_with_one_failed_destination(&r);
    r.sell_one();
    let rep = r.restore(&path, None).unwrap();
    assert!(!rep.ok && !rep.restored && rep.rollback_needed, "{:?}", rep.checks);
    assert!(
        rep.dropped.iter().any(|d| d.table == "sales_invoices" && d.rows == 1),
        "{:?}",
        rep.dropped
    );
}
