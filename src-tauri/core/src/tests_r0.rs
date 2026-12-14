//! R0 (safety and speed): additive indexes (migration 5.2.5), grouped Auto-PO inputs, off-lock backup/verifier jobs,
//! backup scheduler decisions, safe retention, backup failure handling, and POS-write concurrency with a running backup.
use crate::backup::{self, BackupDirs};
use crate::backup_sched::{self, Due};
use crate::db;
use crate::po;
use crate::tests_seed::seed;
use crate::tests_stage2::fx;
use crate::util::{add_secs, Clock};
use rusqlite::{params, Connection};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn plan(conn: &Connection, sql: &str, binds: &[&dyn rusqlite::ToSql]) -> String {
    let mut st = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
    let rows = st.query_map(binds, |r| r.get::<_, String>(3)).unwrap();
    rows.map(|r| r.unwrap()).collect::<Vec<_>>().join(" | ")
}

fn index_names(conn: &Connection) -> Vec<String> {
    let mut st = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'index' ORDER BY name")
        .unwrap();
    let r = st.query_map([], |r| r.get::<_, String>(0)).unwrap();
    r.map(|x| x.unwrap()).collect()
}

const NEW_INDEXES: [&str; 4] = [
    "idx_movements_med_type_time",
    "idx_invoices_created",
    "idx_batches_medicine",
    "idx_po_items_medicine",
];

// ------------------------------------------------------------------ F-01 / F-02

#[test]
fn r0_grouped_auto_po_inputs_equal_the_old_per_medicine_rules() {
    let sd = seed();
    let conn = &sd.s.f.ctx.conn;
    let now = sd.s.f.now();
    let vel = po::velocity_map(conn, &now).unwrap();
    let today = crate::expiry::local_today(conn, &now).unwrap();
    let stock = po::sellable_map(conn, &today).unwrap();
    let ids: Vec<i64> = conn
        .prepare("SELECT id FROM medicines ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert!(ids.len() >= 100, "the two-week seed has the full medicine list");
    let mut with_sales = 0;
    for id in ids {
        let want = po::Velocity {
            sold_7: po::sold_since(conn, id, &add_secs(&now, -7 * 86_400).unwrap()).unwrap(),
            sold_15: po::sold_since(conn, id, &add_secs(&now, -15 * 86_400).unwrap()).unwrap(),
            sold_30: po::sold_since(conn, id, &add_secs(&now, -30 * 86_400).unwrap()).unwrap(),
        };
        let got = vel.get(&id).cloned().unwrap_or(po::Velocity {
            sold_7: 0,
            sold_15: 0,
            sold_30: 0,
        });
        assert_eq!(got, want, "velocity of medicine {id}");
        if want.sold_30 > 0 {
            with_sales += 1;
        }
        assert_eq!(
            stock.get(&id).copied().unwrap_or(0),
            po::sellable_stock(conn, id, &today).unwrap(),
            "sellable stock of medicine {id}"
        );
    }
    assert!(with_sales > 10, "the comparison covered real sales, not only zeros");
}

#[test]
fn r0_query_plans_use_the_new_indexes_and_old_scans_are_gone() {
    let f = fx();
    let conn = &f.ctx.conn;
    let names = index_names(conn);
    for i in NEW_INDEXES {
        assert!(names.iter().any(|n| n == i), "missing index {i}");
    }
    let dead = plan(
        conn,
        crate::inventory::DEAD_STOCK_SQL,
        params!["2026-01-01 00:00:00", 5000]
            .iter()
            .map(|p| p as &dyn rusqlite::ToSql)
            .collect::<Vec<_>>()
            .as_slice(),
    );
    assert!(
        dead.contains("idx_movements_med_type_time"),
        "dead stock must use the movement index: {dead}"
    );
    let vel = plan(
        conn,
        po::VELOCITY_SQL,
        &[&"2026-12-01 00:00:00", &"2026-12-01 00:00:00", &"2026-12-01 00:00:00"],
    );
    assert!(
        vel.contains("idx_invoices_created"),
        "velocity must start from the invoice date index: {vel}"
    );
    assert!(
        !vel.contains("SCAN si"),
        "the sale lines are reached through the invoice index, never by scanning the whole history: {vel}"
    );
    let cands = plan(conn, po::AUTO_PO_CANDIDATES_SQL, &[]);
    assert!(
        cands.contains("idx_po_items_medicine"),
        "the open-PO probe must use its index: {cands}"
    );
    let cost = plan(conn, po::LAST_COST_SQL, &[&1i64]);
    assert!(
        cost.contains("idx_batches_medicine"),
        "latest batch cost must use its index: {cost}"
    );
}

// ------------------------------------------------------------------ migration 5.2.5 on an existing database

fn db_524(path: &Path, key: &[u8; 32]) -> Connection {
    let conn = db::open(path, key).unwrap();
    for m in crate::migrations::all().into_iter().take(5) {
        conn.execute_batch(&m.sql).unwrap();
        conn.execute(
            "INSERT OR IGNORE INTO schema_migrations(version, description) VALUES (?1, ?2)",
            params![m.version, m.description],
        )
        .unwrap();
    }
    conn.execute_batch(
        "INSERT INTO counters(id, counter_code, machine_id, counter_name, is_primary) VALUES (1, 'C1', 'demo-1', 'Main', 1);
         INSERT INTO medicines(id, product_code, brand_name, generic_formula, dedup_signature) VALUES (1, 'MED-1', 'Brufen', 'ibuprofen', 's1');
         INSERT INTO audit_log(id, counter_id, chain_seq, event_type, details, prev_hash, row_hash, created_at) VALUES
            (1, 1, 1, 'DEMO', 'a', 'g', 'h1', '2026-12-07 10:00:00');",
    )
    .unwrap();
    conn
}

#[test]
fn r0_migration_525_upgrades_with_a_verified_backup_keeps_data_and_rolls_back() {
    let key = [21u8; 32];
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("trezqora.db");
    let mut old = db_524(&p, &key);
    assert!(NEW_INDEXES.iter().all(|i| !index_names(&old).iter().any(|n| n == i)));
    let called = std::cell::Cell::new(false);
    let applied = crate::migrations::run(&mut old, &|| {
        called.set(true);
        crate::app::conn_checkpoint_copy(&p, &key, "2026-12-07 10:00:00")
    })
    .unwrap();
    assert!(called.get(), "a verified safety copy is taken before the upgrade");
    assert_eq!(applied, vec!["5.2.5", "5.2.6", "5.2.7", "5.2.8", "5.2.9", "5.2.10"]); // 5.2.6 = R2-A entitlement state, 5.2.7 = F8 guards, 5.2.8 = F4 limit, 5.2.9 = EA-07 request ids, 5.2.10 = EA-24 setting, applied in the same run
    assert!(NEW_INDEXES.iter().all(|i| index_names(&old).iter().any(|n| n == i)));
    // Data untouched.
    let n: i64 = old.query_row("SELECT count(*) FROM medicines", [], |r| r.get(0)).unwrap();
    let a: i64 = old
        .query_row("SELECT count(*) FROM audit_log WHERE row_hash = 'h1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!((n, a), (1, 1));
    // The safety copy is the pre-upgrade database (no new indexes) and opens with the same key.
    let copy = db::open(&p.with_extension("premigrate-20261207100000"), &key).unwrap();
    assert!(!index_names(&copy).iter().any(|i| i == "idx_invoices_created"));
    // Idempotent: nothing pending, no backup.
    assert!(crate::migrations::run(&mut old, &|| panic!("nothing pending")).unwrap().is_empty());
    // A failing upgrade leaves the 5.2.4 schema exactly as it was (one transaction).
    let p2 = dir.path().join("broken.db");
    let mut broken = db_524(&p2, &key);
    broken.execute_batch("CREATE TABLE idx_po_items_medicine(x INTEGER);").unwrap(); // last statement of 0006 will fail
    assert!(crate::migrations::run(&mut broken, &|| Ok(())).is_err());
    assert!(
        !index_names(&broken).iter().any(|n| n == "idx_movements_med_type_time"),
        "partial work was rolled back"
    );
    let v: i64 = broken
        .query_row("SELECT count(*) FROM schema_migrations WHERE version = '5.2.5'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v, 0);
    // Documented rollback: dropping the indexes and the version row restores the 5.2.4 state without losing data.
    for i in NEW_INDEXES {
        old.execute_batch(&format!("DROP INDEX IF EXISTS {i};")).unwrap();
    }
    old.execute("DELETE FROM schema_migrations WHERE version = '5.2.5'", []).unwrap();
    assert_eq!(
        old.query_row("SELECT count(*) FROM medicines", [], |r| r.get::<_, i64>(0)).unwrap(),
        1
    );
    assert_eq!(
        crate::migrations::run(&mut old, &|| Ok(())).unwrap(),
        vec!["5.2.5"],
        "and it can be re-applied"
    );
}

// ------------------------------------------------------------------ backup job

fn dirs_of(f: &crate::tests_stage2::Fx, usb: Option<PathBuf>, sync: Option<PathBuf>, local: Option<PathBuf>) -> BackupDirs {
    BackupDirs {
        local_dir: local,
        fallback_dir: f._dir.path().join("fallback"),
        usb_dir: usb,
        sync_dir: sync,
    }
}

fn run_job(f: &crate::tests_stage2::Fx, dirs: BackupDirs, trigger: &'static str) -> (Vec<backup::BackupOutcome>, backup::JobSummary) {
    let now = f.clock.now_utc();
    let job = backup::prepare_job(
        trigger,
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
    let outcomes = job.execute();
    let sum = job.finish(&f.ctx.conn, &f.ctx.env, &outcomes, &now).unwrap();
    (outcomes, sum)
}

#[test]
fn r0_backup_job_writes_verified_copies_logs_them_and_restores() {
    let f = fx();
    let usb = f._dir.path().join("usb");
    std::fs::create_dir_all(&usb).unwrap();
    let (out, sum) = run_job(&f, dirs_of(&f, Some(usb.clone()), None, None), "MANUAL");
    assert_eq!(out.len(), 2, "local (fallback) and USB");
    assert!(out.iter().all(|o| o.ok && o.size > 0 && o.sha.len() == 64), "{out:?}");
    assert!(sum.ok);
    for o in &out {
        let p = Path::new(&o.path);
        assert!(p.exists());
        let scratch = f._dir.path().join("scratch.db");
        backup::verify_backup(p, &f.ctx.db_key, &scratch).expect("the copy opens with the master key and passes integrity_check");
    }
    let ok_rows: i64 = f
        .ctx
        .conn
        .query_row("SELECT count(*) FROM backup_logs WHERE status = 'SUCCESS'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(ok_rows, 2);
    assert!(!f.ctx.paths.tmp_dir().join("snapshot.tmp").exists());
    let leftovers = std::fs::read_dir(f.ctx.paths.tmp_dir()).unwrap().count();
    assert_eq!(leftovers, 0, "no temporary snapshot is left behind");
}

#[test]
fn r0_failed_destination_is_logged_and_audited_and_other_copies_survive() {
    let f = fx();
    let (good, _) = run_job(&f, dirs_of(&f, None, None, None), "SCHEDULED");
    assert!(good[0].ok);
    let good_path = PathBuf::from(&good[0].path);
    // A sync "folder" that is really a file cannot be written to; the local copy must still succeed.
    f.clock.advance(60);
    let blocked = f._dir.path().join("not_a_folder");
    std::fs::write(&blocked, b"x").unwrap();
    let (out, sum) = run_job(&f, dirs_of(&f, None, Some(blocked), None), "SCHEDULED");
    assert_eq!(out.len(), 2);
    assert!(out[0].ok && !out[1].ok && !out[1].error.is_empty(), "{out:?}");
    assert!(sum.ok, "one good copy is still a good backup");
    let failed_rows: i64 = f
        .ctx
        .conn
        .query_row("SELECT count(*) FROM backup_logs WHERE status = 'FAILED'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(failed_rows, 1);
    let audit: i64 = f
        .ctx
        .conn
        .query_row("SELECT count(*) FROM audit_log WHERE event_type = 'BACKUP_FAILED'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(audit, 1, "the failure is recorded in the tamper-evident log");
    assert!(
        good_path.exists(),
        "the earlier good backup is untouched (it is inside the 48-hour hot window)"
    );
    assert!(
        crate::tests_dbverify::violations(&f).is_empty(),
        "chain, stock and ledger invariants still hold"
    );
}

#[test]
fn r0_snapshot_failure_is_reported_for_every_destination_not_panicked() {
    let f = fx();
    let now = f.clock.now_utc();
    let job = backup::prepare_job(
        "MANUAL",
        &f.ctx.conn,
        &f.ctx.env,
        &f.ctx.paths.db_path(),
        &[9u8; 32], // wrong key: the read-only snapshot connection cannot open the database
        &f.ctx.keyring,
        dirs_of(&f, None, None, None),
        &f.ctx.paths.tmp_dir(),
        &now,
    )
    .unwrap();
    let out = job.execute();
    assert!(!out.is_empty() && out.iter().all(|o| !o.ok && !o.error.is_empty()), "{out:?}");
    let sum = job.finish(&f.ctx.conn, &f.ctx.env, &out, &now).unwrap();
    assert!(!sum.ok);
    assert_eq!(sum.pruned, 0);
}

#[test]
fn r0_only_one_backup_runs_at_a_time() {
    let f = fx();
    let now = f.clock.now_utc();
    let mk = || {
        backup::prepare_job(
            "MANUAL",
            &f.ctx.conn,
            &f.ctx.env,
            &f.ctx.paths.db_path(),
            &f.ctx.db_key,
            &f.ctx.keyring,
            dirs_of(&f, None, None, None),
            &f.ctx.paths.tmp_dir(),
            &now,
        )
    };
    let first = mk().unwrap();
    let second = mk();
    assert!(second.is_err(), "a second backup is refused while the first is alive");
    drop(first);
    assert!(mk().is_ok(), "the guard is released when the job ends");
}

// ------------------------------------------------------------------ retention never removes the last good backup

fn touch_backup(dir: &Path, stamp: &str) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let name = format!("trezqora_{}_{}_abcd.trezbackup", &stamp[..8], &stamp[8..]);
    std::fs::write(dir.join(&name), b"placeholder").unwrap();
    name
}

#[test]
fn r0_retention_keeps_newest_and_just_written_and_other_files() {
    let f = fx();
    let usb = f._dir.path().join("usb");
    std::fs::create_dir_all(&usb).unwrap();
    // 40 old daily files (placeholders) + an unrelated user file.
    for d in 1..=40u32 {
        let stamp = format!("2026{:02}{:02}100000", 1 + (d - 1) / 28, 1 + (d - 1) % 28);
        touch_backup(&usb, &stamp);
    }
    std::fs::write(usb.join("holiday-photos.zip"), b"mine").unwrap();
    let (out, sum) = run_job(&f, dirs_of(&f, Some(usb.clone()), None, None), "SCHEDULED");
    assert!(out.iter().all(|o| o.ok));
    assert!(sum.pruned > 0, "old files beyond the daily/monthly rule are thinned out");
    assert!(
        usb.join("holiday-photos.zip").exists(),
        "files that are not our backups are never touched"
    );
    let just = Path::new(&out[1].path).file_name().unwrap().to_string_lossy().to_string();
    assert!(usb.join(&just).exists());
    let left: Vec<String> = std::fs::read_dir(&usb)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    let backups = left.iter().filter(|n| backup::parse_backup_name(n).is_some()).count();
    assert!((1..=42).contains(&backups), "{backups}");
}

#[test]
fn r0_prune_refuses_to_delete_anything_when_the_new_file_is_unreadable() {
    let dir = tempfile::tempdir().unwrap();
    let old = touch_backup(dir.path(), "20260101100000");
    let newer = touch_backup(dir.path(), "20260102100000"); // "just written" but only a placeholder: does not parse
    let r = backup::prune_dir_safe(dir.path(), &newer, 1, 1);
    assert!(r.is_err(), "an unverifiable newest file stops retention");
    assert!(dir.path().join(&old).exists() && dir.path().join(&newer).exists());
}

#[test]
fn r0_prune_never_deletes_the_newest_even_with_tiny_limits_and_skips_stale_tmp_only() {
    let f = fx();
    let dir = f._dir.path().join("vault");
    let (out, _) = run_job(&f, dirs_of(&f, None, None, Some(dir.clone())), "MANUAL");
    let just = Path::new(&out[0].path).file_name().unwrap().to_string_lossy().to_string();
    for i in 1..=5u32 {
        touch_backup(&dir, &format!("2025{:02}01100000", i));
    }
    let stale = dir.join("trezqora_20250101_100000_x.trezbackup.tmp");
    let fresh = dir.join("trezqora_20261207_100000_y.trezbackup.tmp");
    std::fs::write(&stale, b"half").unwrap();
    std::fs::write(&fresh, b"half").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&stale)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - Duration::from_secs(7200))
        .unwrap();
    backup::prune_dir_safe(&dir, &just, 0, 0).unwrap(); // 0 is raised to 1
    assert!(dir.join(&just).exists(), "the newest verified backup always survives");
    assert!(!stale.exists(), "a stale temporary file from an interrupted run is removed");
    assert!(
        fresh.exists(),
        "a recent temporary file may belong to a running backup and is left alone"
    );
}

// ------------------------------------------------------------------ scheduler decisions (restart, missed slot, failure)

fn log(conn: &Connection, layer: &str, status: &str, at: &str, err: &str) {
    conn.execute(
        "INSERT INTO backup_logs(id, layer, destination_path, file_size_bytes, sha256_hex, status, error_msg, created_at)
         VALUES ((SELECT COALESCE(MAX(id), 0) + 1 FROM backup_logs), ?1, 'p', 1, 'h', ?2, ?3, ?4)",
        params![layer, status, err, at],
    )
    .unwrap();
}

fn set_activity(conn: &Connection, at: &str) {
    conn.execute("UPDATE license_state SET highest_tx_timestamp = ?1 WHERE id = 1", [at])
        .unwrap();
}

#[test]
fn r0_scheduler_decisions_survive_restarts_missed_slots_and_failures() {
    let f = fx();
    let c = &f.ctx.conn;
    let t = "2026-12-07 10:00:00";
    let at = |secs: i64| add_secs(t, secs).unwrap();
    set_activity(c, t);
    // Never backed up: due at once.
    assert!(matches!(backup_sched::decide(c, t).unwrap(), Due::Run(_)));
    // Backed up now: wait; still waiting just under 2 h.
    log(c, "L2_LOCAL", "SUCCESS", t, "");
    assert!(matches!(backup_sched::decide(c, &at(60)).unwrap(), Due::Wait(_)));
    assert!(matches!(backup_sched::decide(c, &at(7199)).unwrap(), Due::Wait(_)));
    // 2 h later with nothing posted: skip (idle PC); with a posting: due.
    assert!(matches!(backup_sched::decide(c, &at(7200)).unwrap(), Due::Wait(_)));
    set_activity(c, &at(3000));
    assert!(matches!(backup_sched::decide(c, &at(7200)).unwrap(), Due::Run(_)));
    // The same answer after a "restart" (state lives in the database, not in memory).
    assert!(matches!(backup_sched::decide(c, &at(7200)).unwrap(), Due::Run(_)));
    // Missed slots (PC off for two days): exactly one backup is due, not a catch-up series.
    assert!(matches!(backup_sched::decide(c, &at(2 * 86_400)).unwrap(), Due::Run(_)));
    // Daily floor even with no posting at all.
    set_activity(c, t);
    assert!(matches!(backup_sched::decide(c, &at(7200)).unwrap(), Due::Wait(_)));
    assert!(matches!(backup_sched::decide(c, &at(86_400)).unwrap(), Due::Run(_)));
    // A failed attempt backs off 15 minutes, then retries.
    log(c, "L2_LOCAL", "FAILED", &at(86_400), "disk full");
    assert!(matches!(backup_sched::decide(c, &at(86_400 + 600)).unwrap(), Due::Wait(_)));
    assert!(matches!(backup_sched::decide(c, &at(86_400 + 900)).unwrap(), Due::Run(_)));
    // A success after the failure clears the back-off.
    log(c, "L2_LOCAL", "SUCCESS", &at(86_400 + 1000), "");
    assert!(matches!(backup_sched::decide(c, &at(86_400 + 1100)).unwrap(), Due::Wait(_)));
    // Clock behind the last backup (tamper or bad clock): never run on a nonsense interval.
    assert!(matches!(backup_sched::decide(c, &at(100)).unwrap(), Due::Wait(_)));
    // RESTORE rows are not backups.
    let g = fx();
    log(&g.ctx.conn, "RESTORE", "SUCCESS", t, "");
    assert!(matches!(backup_sched::decide(&g.ctx.conn, t).unwrap(), Due::Run(_)));
}

#[test]
fn r0_backup_status_reports_age_failure_and_single_disk_risk() {
    let f = fx();
    let c = &f.ctx.conn;
    let t = "2026-12-07 10:00:00";
    let none = dirs_of(&f, None, None, None);
    let s0 = backup_sched::status(c, &none, &f.ctx.paths.data_dir, t).unwrap();
    assert!(s0.last_success_at.is_none() && s0.age_minutes.is_none() && !s0.failing && s0.only_on_data_disk);
    log(c, "L2_LOCAL", "SUCCESS", t, "");
    log(c, "L2_USB", "FAILED", &add_secs(t, 10).unwrap(), "drive missing");
    let usb = Some(f._dir.path().join("usb"));
    let s1 = backup_sched::status(c, &dirs_of(&f, usb, None, None), &f.ctx.paths.data_dir, &add_secs(t, 3600).unwrap()).unwrap();
    assert_eq!(s1.age_minutes, Some(60));
    assert!(s1.failing, "the latest attempt failed");
    assert_eq!(s1.last_failure_error, "drive missing");
    assert!(!s1.only_on_data_disk, "a USB folder is configured");
    assert_eq!(s1.next_slot_at.as_deref(), Some("2026-12-07 12:00:00"));
}

#[test]
fn r0_probe_dirs_checks_each_destination_without_creating_a_backup() {
    let f = fx();
    let ok = f._dir.path().join("ok");
    let file = f._dir.path().join("afile");
    std::fs::write(&file, b"x").unwrap();
    std::fs::create_dir_all(&ok).unwrap();
    let r = backup::probe_dirs(&dirs_of(&f, Some(ok.clone()), Some(file), None), &f.clock.now_utc());
    assert_eq!(r.len(), 3);
    assert!(r[0].ok && r[1].ok && !r[2].ok && !r[2].error.is_empty(), "{r:?}");
    assert_eq!(std::fs::read_dir(&ok).unwrap().count(), 0, "the probe file is removed");
    assert_eq!(
        f.ctx
            .conn
            .query_row("SELECT count(*) FROM backup_logs", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
}

// ------------------------------------------------------------------ SQLite concurrency (safeguard 2)

#[test]
fn r0_pos_writes_continue_while_a_backup_and_the_verifier_run_off_the_lock() {
    let f = fx();
    let db_path = f.ctx.paths.db_path();
    let key = *f.ctx.db_key;
    // Make the database big enough that the snapshot takes a visible time.
    f.ctx
        .conn
        .execute_batch(
            "CREATE TABLE r0_load(id INTEGER PRIMARY KEY, pad TEXT);
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 60000)
             INSERT INTO r0_load(id, pad) SELECT i, hex(randomblob(64)) FROM n;
             CREATE TABLE r0_ticks(id INTEGER PRIMARY KEY, at INTEGER);",
        )
        .unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let commits = Arc::new(AtomicI64::new(0));
    let errors = Arc::new(AtomicI64::new(0));
    let worst_us = Arc::new(AtomicI64::new(0));
    // The "POS": its own writer connection (the real app's writer is ctx.conn), committing small transactions.
    let writer = {
        let (stop, commits, errors, worst_us, path) = (stop.clone(), commits.clone(), errors.clone(), worst_us.clone(), db_path.clone());
        std::thread::spawn(move || {
            let w = db::open(&path, &key).unwrap();
            while !stop.load(Ordering::Relaxed) {
                let t = Instant::now();
                let r = w.execute_batch("BEGIN IMMEDIATE; INSERT INTO r0_ticks(at) VALUES (1); COMMIT;");
                let us = t.elapsed().as_micros() as i64;
                worst_us.fetch_max(us, Ordering::Relaxed);
                match r {
                    Ok(()) => commits.fetch_add(1, Ordering::Relaxed),
                    Err(_) => errors.fetch_add(1, Ordering::Relaxed),
                };
                std::thread::sleep(Duration::from_millis(2));
            }
        })
    };
    std::thread::sleep(Duration::from_millis(100));
    let before = commits.load(Ordering::Relaxed);
    let now = f.clock.now_utc();
    let job = backup::prepare_job(
        "SCHEDULED",
        &f.ctx.conn,
        &f.ctx.env,
        &db_path,
        &f.ctx.db_key,
        &f.ctx.keyring,
        dirs_of(&f, None, None, None),
        &f.ctx.paths.tmp_dir(),
        &now,
    )
    .unwrap();
    let verify = crate::verifier::prepare(&f.ctx, &f.owner).unwrap();
    let t = Instant::now();
    let outcomes = job.execute(); // off the writer: snapshot + write + read-back
    let vrep = verify.execute().unwrap(); // pure read on its own connection
    let took = t.elapsed();
    let during = commits.load(Ordering::Relaxed) - before;
    stop.store(true, Ordering::Relaxed);
    writer.join().unwrap();
    assert!(outcomes.iter().all(|o| o.ok), "{outcomes:?}");
    assert!(vrep.ok, "{:?}", vrep.issues);
    assert_eq!(
        errors.load(Ordering::Relaxed),
        0,
        "no write was ever refused (no SQLITE_BUSY) while the backup and verifier ran"
    );
    assert!(
        during >= 3,
        "the writer kept committing during the {took:?} backup+verify ({during} commits)"
    );
    // The copy is an internally consistent snapshot of the database with the load table intact.
    let backup_file = PathBuf::from(&outcomes[0].path);
    let scratch = f._dir.path().join("check.db");
    backup::verify_backup(&backup_file, &f.ctx.db_key, &scratch).unwrap();
    let (_, bytes) = (0, std::fs::read(&backup_file).unwrap());
    let (_, dbb) = backup::parse_container(&bytes).unwrap();
    let out = f._dir.path().join("extracted.db");
    std::fs::write(&out, dbb).unwrap();
    let c = db::open_readonly_check(&out, &f.ctx.db_key).unwrap();
    assert_eq!(
        c.query_row("SELECT count(*) FROM r0_load", [], |r| r.get::<_, i64>(0)).unwrap(),
        60_000
    );
    assert_eq!(c.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok");
    eprintln!(
        "R0 concurrency: backup+verify {:?}; writer commits during: {during}; worst single commit {} ms",
        took,
        worst_us.load(Ordering::Relaxed) / 1000
    );
    job.finish(&f.ctx.conn, &f.ctx.env, &outcomes, &now).unwrap();
}

// ------------------------------------------------------------------ F-05 follow-up: Auto-PO off the lock

/// BENCHMARK ONLY (not a CI gate since CI fix 4). The CI proof is the deterministic
/// `r0_auto_po_frozen_mid_read_never_blocks_billing` below. These factors are only printed as reference points; they
/// were the old pass criteria and stay unchanged so benchmark results remain comparable with earlier evidence.
const AP_P95_FACTOR: u128 = 4;
const AP_RATE_FACTOR: f64 = 3.0;
const AP_HOLD_FACTOR: u128 = 4;
const AP_MEANINGFUL: u128 = 5;

struct ApRun {
    exec_ms: u128,
    hold_prepare_ms: u128,
    hold_finish_ms: u128,
    total_ms: u128,
    lat_ms: Vec<u128>,
    lat_us: Vec<u128>,
    hold_us: u128,
    window_us: u128,
    per_thread_sales: Vec<usize>,
    errors: i64,
    drafts: usize,
    hold_prepare_us: u128,
    hold_finish_us: u128,
    wal_bytes_before_finish: u64,
}

fn pct(v: &[u128], p: f64) -> u128 {
    let mut s = v.to_vec();
    s.sort_unstable();
    if s.is_empty() {
        return 0;
    }
    s[(((s.len() as f64) * p).ceil() as usize).clamp(1, s.len()) - 1]
}

/// One Auto-PO run beside two billing threads. `off_lock = false` is the control (old behaviour: all under the lock).
fn ap_run(m: &std::sync::Mutex<crate::tests_stage2::Fx>, mids: [i64; 2], off_lock: bool) -> ApRun {
    use crate::tests_stage4::{line, sale, sell};
    let stop = AtomicBool::new(false);
    let errors = AtomicI64::new(0);
    let t0 = Instant::now();
    let window = std::sync::Mutex::new((None::<u128>, None::<u128>)); // Auto-PO start/end, micros since t0
    let samples = std::sync::Mutex::new(Vec::<(usize, u128, u128)>::new()); // (thread, start_us, latency_us)
    let mut out = ApRun {
        exec_ms: 0,
        hold_prepare_ms: 0,
        hold_finish_ms: 0,
        total_ms: 0,
        lat_ms: vec![],
        lat_us: vec![],
        hold_us: 0,
        window_us: 0,
        per_thread_sales: vec![],
        errors: 0,
        drafts: 0,
        hold_prepare_us: 0,
        hold_finish_us: 0,
        wal_bytes_before_finish: 0,
    };
    std::thread::scope(|sc| {
        for (ti, mid) in mids.iter().copied().enumerate() {
            let (stop, errors, samples) = (&stop, &errors, &samples);
            sc.spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let s = t0.elapsed().as_micros();
                    let t = Instant::now();
                    let r = {
                        let g = m.lock().unwrap();
                        sell(&g, &g.owner, sale(vec![line(mid, 3)]))
                    };
                    let lat = t.elapsed().as_micros();
                    if r.is_err() {
                        errors.fetch_add(1, Ordering::Relaxed);
                    }
                    samples.lock().unwrap().push((ti, s, lat));
                    std::thread::sleep(Duration::from_millis(1));
                }
            });
        }
        std::thread::sleep(Duration::from_millis(300)); // billing is running before Auto-PO starts
        let a0 = t0.elapsed().as_micros();
        let t = Instant::now();
        if off_lock {
            let (job, u) = {
                let g = m.lock().unwrap();
                let h = Instant::now();
                let j = po::prepare_auto_pos(&g.ctx, &g.owner, &g.now()).unwrap();
                let hu = h.elapsed();
                out.hold_prepare_ms = hu.as_millis();
                out.hold_prepare_us = hu.as_micros();
                out.hold_us += hu.as_micros();
                (j, g.owner.clone())
            };
            let e = Instant::now();
            let plan = job.execute().unwrap();
            out.exec_ms = e.elapsed().as_millis();
            let g = m.lock().unwrap();
            let mut wal = g.ctx.paths.db_path().into_os_string();
            wal.push("-wal");
            out.wal_bytes_before_finish = std::fs::metadata(&wal).map(|x| x.len()).unwrap_or(0);
            let h = Instant::now();
            out.drafts = po::finish_auto_pos(&g.ctx, &u, plan, &g.now()).unwrap().created.len();
            let hu = h.elapsed();
            out.hold_finish_ms = hu.as_millis();
            out.hold_finish_us = hu.as_micros();
            out.hold_us += hu.as_micros();
        } else {
            let g = m.lock().unwrap();
            let h = Instant::now();
            out.drafts = po::generate_auto_pos(&g.ctx, &g.owner, &g.now()).unwrap().created.len();
            out.exec_ms = h.elapsed().as_millis();
            out.hold_us = h.elapsed().as_micros();
            out.hold_prepare_ms = out.exec_ms;
            out.hold_finish_ms = 0;
        }
        out.total_ms = t.elapsed().as_millis();
        let a1 = t0.elapsed().as_micros();
        *window.lock().unwrap() = (Some(a0), Some(a1));
        std::thread::sleep(Duration::from_millis(200));
        stop.store(true, Ordering::Relaxed);
    });
    let (a0, a1) = {
        let w = window.lock().unwrap();
        (w.0.unwrap(), w.1.unwrap())
    };
    let samples = samples.into_inner().unwrap();
    // Billing calls that were in flight at any moment of the Auto-PO window.
    let inside: Vec<&(usize, u128, u128)> = samples.iter().filter(|(_, s, l)| s + l >= a0 && *s <= a1).collect();
    out.lat_ms = inside.iter().map(|(_, _, l)| l / 1000).collect();
    out.lat_us = inside.iter().map(|(_, _, l)| *l).collect();
    out.window_us = a1 - a0;
    out.per_thread_sales = (0..2).map(|t| inside.iter().filter(|x| x.0 == t).count()).collect();
    out.errors = errors.load(Ordering::Relaxed);
    out
}

const UNITS: i64 = 600_000;

/// Two real billing medicines (their own batches, chain and stock rows), an open shift, then background data.
fn ap_fixture(meds: i64, moves: i64, invoices: i64) -> (crate::tests_stage2::Fx, i64, i64) {
    use crate::tests_stage4::{medicine, open, stock};
    let f = fx();
    let (m1, m2) = (
        medicine(&f, "BillOne", "TABLET", 0, false),
        medicine(&f, "BillTwo", "TABLET", 0, false),
    );
    stock(&f, m1, &[("B1", "12/30", UNITS, 0, 100, 150)]);
    stock(&f, m2, &[("B2", "12/30", UNITS, 0, 100, 150)]);
    open(&f, &f.owner);
    build_fixture_sized(&f, meds, moves, invoices, 10_000_000);
    (f, m1, m2)
}

fn sold_of(f: &crate::tests_stage2::Fx, m1: i64, m2: i64) -> i64 {
    f.ctx
        .conn
        .query_row(
            "SELECT COALESCE(SUM(sold_ea), 0) FROM sales_items WHERE medicine_id IN (?1, ?2)",
            params![m1, m2],
            |r| r.get(0),
        )
        .unwrap()
}

/// Consistency after concurrent billing: stock, ledger, totals and numbering for the billed medicines.
fn ap_consistency(f: &crate::tests_stage2::Fx, m1: i64, m2: i64, sold_before: i64) {
    let c = &f.ctx.conn;
    let q = |sql: &str, mid: i64| -> i64 { c.query_row(sql, params![mid], |r| r.get(0)).unwrap() };
    let mut sold_total = 0;
    for mid in [m1, m2] {
        let remaining = q(
            "SELECT COALESCE(SUM(remaining_ea), 0) FROM stock_batches WHERE medicine_id = ?1",
            mid,
        );
        let sold = q("SELECT COALESCE(SUM(sold_ea), 0) FROM sales_items WHERE medicine_id = ?1", mid);
        let moved = q(
            "SELECT COALESCE(SUM(qty_ea), 0) FROM stock_movements WHERE medicine_id = ?1 AND movement_type = 'SALE_OUT'",
            mid,
        );
        assert_eq!(remaining, UNITS - sold, "batch stock equals received minus sold for medicine {mid}");
        assert_eq!(moved, -sold, "movement ledger equals sold units for medicine {mid}");
        assert!(remaining >= 0);
        assert_eq!(sold % 3, 0, "every sale is whole 3-unit lines");
        sold_total += sold;
    }
    assert!(sold_total > sold_before, "billing really ran");
    let sales_n = sold_total / 3;
    let (inv_n, inv_sum): (i64, i64) = c
        .query_row(
            "SELECT count(*), COALESCE(SUM(subtotal_paisa), 0) FROM sales_invoices
             WHERE id IN (SELECT invoice_id FROM sales_items WHERE medicine_id IN (?1, ?2))",
            params![m1, m2],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(inv_n, sales_n, "one invoice per successful sale, none lost or doubled");
    assert_eq!(inv_sum, sales_n * 3 * 150, "invoice subtotals equal quantity x MRP");
    let (grand, diff): (i64, i64) = c
        .query_row(
            "SELECT COALESCE(SUM(grand_total_paisa), 0), COALESCE(SUM(rounding_diff_paisa), 0) FROM sales_invoices
             WHERE id IN (SELECT invoice_id FROM sales_items WHERE medicine_id IN (?1, ?2))",
            params![m1, m2],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        grand,
        inv_sum + diff,
        "grand totals equal subtotals plus the recorded rupee rounding"
    );
    let dup: i64 = c
        .query_row(
            "SELECT count(*) FROM (SELECT invoice_number FROM sales_invoices GROUP BY invoice_number HAVING count(*) > 1)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(dup, 0, "invoice numbers are unique");
    assert_eq!(c.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok");
}

fn median_f(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if v.is_empty() {
        return 0.0;
    }
    v[(v.len() - 1) / 2]
}

/// BENCHMARK (`#[ignore]`, not a CI gate). One fixture, then `rounds` pairs of (off-lock run, control run). Prints every
/// round (lock holds, latencies, calls, WAL size before `finish`) and the MEDIAN of each ratio over all rounds.
/// Only errors, real drafts and consistency are asserted; timing is reported, never asserted.
/// `R0_AP_CHECKPOINT=0` turns off SQLite's automatic WAL checkpoint for the run (finish-phase investigation).
fn ap_bench(meds: i64, moves: i64, invoices: i64, rounds: usize) {
    let t_build = Instant::now();
    let (f, m1, m2) = ap_fixture(meds, moves, invoices);
    let build_ms = t_build.elapsed().as_millis();
    // Some fixture medicines are low on stock and have a supplier, so Auto-PO really writes drafts in `finish`.
    let sup: i64 = f
        .ctx
        .conn
        .query_row("SELECT id FROM suppliers WHERE name = 'Dist'", [], |r| r.get(0))
        .unwrap();
    f.ctx
        .conn
        .execute_batch(&format!(
            "UPDATE medicines SET default_supplier_id = {sup} WHERE id > 10000000 AND (id - 10000000) % 500 = 0;
             UPDATE stock_batches SET remaining_ea = 2 WHERE id > 10000000 AND (id - 10000000) % 500 = 0;"
        ))
        .unwrap();
    let ckpt = env_n("R0_AP_CHECKPOINT", 1) != 0;
    if !ckpt {
        f.ctx.conn.execute_batch("PRAGMA wal_autocheckpoint = 0;").unwrap();
    }
    let mut base_us = Vec::new();
    for i in 0..30 {
        let t = Instant::now();
        crate::tests_stage4::sell(
            &f,
            &f.owner,
            crate::tests_stage4::sale(vec![crate::tests_stage4::line(if i % 2 == 0 { m1 } else { m2 }, 3)]),
        )
        .unwrap();
        base_us.push(t.elapsed().as_micros());
    }
    let base_p50 = pct(&base_us, 0.5);
    let sold_before = sold_of(&f, m1, m2);
    eprintln!(
        "AUTO-PO BENCHMARK: fixture {meds} meds, {moves} movements, {invoices} invoices; build {build_ms} ms; \
         baseline billing call (no Auto-PO) p50 {base_p50} us; {rounds} rounds; auto-checkpoint {}",
        if ckpt { "on" } else { "OFF" }
    );
    let m = std::sync::Mutex::new(f);
    let clear = |m: &std::sync::Mutex<crate::tests_stage2::Fx>| {
        m.lock()
            .unwrap()
            .ctx
            .conn
            .execute_batch("DELETE FROM po_items; DELETE FROM purchase_orders;")
            .unwrap();
    };
    let (mut r_p95, mut r_rate, mut r_hold, mut r_mean) = (vec![], vec![], vec![], vec![]);
    let (mut all_new, mut all_old) = (vec![], vec![]);
    let mut finish_us = vec![];
    for r in 1..=rounds {
        let new = ap_run(&m, [m1, m2], true);
        clear(&m);
        let old = ap_run(&m, [m1, m2], false);
        clear(&m);
        assert!(new.drafts > 0 && old.drafts > 0, "Auto-PO wrote real drafts");
        assert_eq!(new.errors + old.errors, 0, "no billing call failed");
        let rate = |calls: usize, w: u128| calls as f64 / (w.max(1) as f64 / 1_000_000.0);
        let (n_p95, o_p95) = (pct(&new.lat_us, 0.95), pct(&old.lat_us, 0.95));
        let (n_rate, o_rate) = (rate(new.lat_us.len(), new.window_us), rate(old.lat_us.len(), old.window_us));
        r_p95.push(o_p95 as f64 / n_p95.max(1) as f64);
        r_rate.push(n_rate / o_rate.max(1e-9));
        r_hold.push(old.hold_us as f64 / new.hold_us.max(1) as f64);
        r_mean.push(old.hold_us as f64 / base_p50.max(1) as f64);
        finish_us.push(new.hold_finish_us);
        eprintln!(
            "  round {r}: OFF-LOCK hold prepare {} us + finish {} us (WAL before finish {} KiB), read pass {} ms, \
             billing calls {:?} p50 {} us p95 {n_p95} us | CONTROL hold {} us, billing calls {:?} p50 {} us p95 {o_p95} us",
            new.hold_prepare_us,
            new.hold_finish_us,
            new.wal_bytes_before_finish / 1024,
            new.exec_ms,
            new.per_thread_sales,
            pct(&new.lat_us, 0.5),
            old.hold_us,
            old.per_thread_sales,
            pct(&old.lat_us, 0.5),
        );
        all_new.extend(new.lat_us);
        all_old.extend(old.lat_us);
    }
    finish_us.sort_unstable();
    eprintln!(
        "  MEDIANS over {rounds} rounds (reference factors in brackets, informational only): p95 control/off-lock {:.1}x [{AP_P95_FACTOR}]; \
         calls/s off-lock/control {:.1}x [{AP_RATE_FACTOR}]; lock hold control/off-lock {:.1}x [{AP_HOLD_FACTOR}]; \
         control hold / baseline call {:.1}x [{AP_MEANINGFUL}]\n  POOLED billing samples: off-lock n={} p50 {} us p95 {} us | control n={} p50 {} us p95 {} us; \
         off-lock finish hold min/median/max {}/{}/{} us",
        median_f(r_p95),
        median_f(r_rate),
        median_f(r_hold),
        median_f(r_mean),
        all_new.len(),
        pct(&all_new, 0.5),
        pct(&all_new, 0.95),
        all_old.len(),
        pct(&all_old, 0.5),
        pct(&all_old, 0.95),
        finish_us.first().copied().unwrap_or(0),
        finish_us[(finish_us.len() - 1) / 2],
        finish_us.last().copied().unwrap_or(0),
    );
    let f = m.into_inner().unwrap();
    ap_consistency(&f, m1, m2, sold_before);
}

/// Benchmark, not a CI gate (timing on a shared runner is not reliable with few samples):
/// `cargo test -p trezqora-core --lib -- --ignored --nocapture perf_r0_auto_po_concurrency_benchmark`
/// (`R0_AP_ROUNDS` sets the rounds, default 10).
#[test]
#[ignore]
fn perf_r0_auto_po_concurrency_benchmark() {
    ap_bench(8_000, 80_000, 24_000, env_n("R0_AP_ROUNDS", 10) as usize);
}

/// Large run for the evidence file: `cargo test -p trezqora-core --lib -- --ignored --nocapture perf_r0_auto_po_concurrency_at_scale`.
#[test]
#[ignore]
fn perf_r0_auto_po_concurrency_at_scale() {
    ap_bench(50_000, 1_000_000, 300_000, env_n("R0_AP_ROUNDS", 3) as usize);
}

/// Generous upper bound for each step of the deterministic proof. Correct code finishes each step in milliseconds;
/// the bound only turns a hang (billing stuck behind Auto-PO) into a clear failure instead of a stuck CI job.
const FREEZE_TIMEOUT: Duration = Duration::from_secs(30);
const BILLS_PER_THREAD: usize = 10;

/// Mirrors the shell command `po_auto_generate` (src-tauri/src/commands.rs): role check and `prepare` under the
/// application lock, the heavy read (`execute`) with NO lock held, then re-validation and the write under the lock.
fn auto_po_like_the_shell(m: &std::sync::Mutex<crate::tests_stage2::Fx>, gate: Arc<crate::test_seams::Gate>) -> po::AutoPoResult {
    let (job, u) = {
        let g = m.lock().unwrap();
        (po::prepare_auto_pos(&g.ctx, &g.owner, &g.now()).unwrap(), g.owner.clone())
    };
    crate::test_seams::arm_auto_po_read_pause(gate);
    let plan = job.execute().unwrap();
    let g = m.lock().unwrap();
    po::finish_auto_pos(&g.ctx, &u, plan, &g.now()).unwrap()
}

struct ReleaseOnDrop(Arc<crate::test_seams::Gate>);
impl Drop for ReleaseOnDrop {
    fn drop(&mut self) {
        self.0.release(); // also on a failed assertion, so the frozen Auto-PO thread ends and the test cannot hang
    }
}

/// CI PROOF (deterministic, no timing ratios): Auto-PO is frozen in the middle of its heavy read through the
/// cfg(test)-only seam `test_seams::auto_po_read_pause`. While it is frozen: the application lock must be acquirable,
/// real TS01 billing calls (`pos::post_sale`) must all complete, and the data may change (GRN, another PO, a sale).
/// Then Auto-PO is released and must re-validate against the live data. Finally stock, ledger, totals, numbering and
/// integrity are checked. Fails if Auto-PO's read holds the application lock (see the mutation in the CI fix 4 report).
#[test]
fn r0_auto_po_frozen_mid_read_never_blocks_billing() {
    use crate::tests_stage4::{line, medicine, sale, sell, stock};
    use std::sync::{mpsc, TryLockError};
    let (f, m1, m2) = ap_fixture(1_000, 10_000, 3_000);
    let sup_id: i64 = f
        .ctx
        .conn
        .query_row("SELECT id FROM suppliers WHERE name = 'Dist'", [], |r| r.get(0))
        .unwrap();
    let mk = |brand: &str| -> i64 {
        let m = medicine(&f, brand, "TABLET", 0, false);
        stock(&f, m, &[("X1", "12/30", 10, 0, 100, 150)]);
        f.ctx
            .conn
            .execute(
                "UPDATE medicines SET default_supplier_id = ?1, min_stock_ea = 50, strips_per_box = 1, ea_per_strip = 10 WHERE id = ?2",
                params![sup_id, m],
            )
            .unwrap();
        m
    };
    let low = mk("FrozenLowA"); // candidate; a sale during the freeze lowers its stock 10 -> 6
    let refilled = mk("FrozenLowB"); // candidate; a GRN during the freeze refills it
    let covered = mk("FrozenLowC"); // candidate; another PO is opened for it during the freeze
    let sold_before = sold_of(&f, m1, m2);
    let m = std::sync::Mutex::new(f);
    let gate = crate::test_seams::Gate::new();
    let created = std::thread::scope(|sc| {
        let _release = ReleaseOnDrop(gate.clone());
        let ap = {
            let (m, g) = (&m, gate.clone());
            sc.spawn(move || auto_po_like_the_shell(m, g))
        };
        assert!(
            gate.wait_reached(FREEZE_TIMEOUT),
            "Auto-PO did not reach the pause point inside its read within {FREEZE_TIMEOUT:?}"
        );

        // 1. The application lock is free while Auto-PO is frozen mid-read.
        let t = Instant::now();
        let lock_free = loop {
            match m.try_lock() {
                Ok(g) => {
                    drop(g);
                    break true;
                }
                Err(TryLockError::WouldBlock) if t.elapsed() < FREEZE_TIMEOUT => std::thread::sleep(Duration::from_millis(5)),
                Err(_) => break false,
            }
        };
        assert!(
            lock_free,
            "the application lock was NOT acquirable within {FREEZE_TIMEOUT:?} while Auto-PO was frozen mid-read"
        );

        // 2. Real billing (TS01) on two threads, each call taking the application lock like the shell does.
        let (tx, rx) = mpsc::channel();
        for (ti, mid) in [m1, m2].into_iter().enumerate() {
            let (tx, m) = (tx.clone(), &m);
            sc.spawn(move || {
                for _ in 0..BILLS_PER_THREAD {
                    let r = {
                        let g = m.lock().unwrap();
                        sell(&g, &g.owner, sale(vec![line(mid, 3)])).map(|_| ()).map_err(|e| e.to_string())
                    };
                    if tx.send((ti, r)).is_err() {
                        return;
                    }
                }
            });
        }
        drop(tx);
        for k in 0..2 * BILLS_PER_THREAD {
            let (ti, r) = rx.recv_timeout(FREEZE_TIMEOUT).unwrap_or_else(|_| {
                panic!("billing call {k} did not complete within {FREEZE_TIMEOUT:?} while Auto-PO was frozen mid-read")
            });
            assert!(r.is_ok(), "billing thread {ti} call failed while Auto-PO was frozen: {r:?}");
        }
        assert!(!ap.is_finished(), "Auto-PO is still frozen: billing really ran during its read");

        // 3. The data moves on while Auto-PO is frozen (under the lock, like the shell).
        {
            let g = m.lock().unwrap();
            stock(&g, refilled, &[("X2", "12/30", 500, 0, 100, 150)]);
            po::create_draft(
                &g.ctx,
                &g.owner,
                &po::PoInput {
                    supplier_id: sup_id,
                    items: vec![po::PoLineInput {
                        medicine_id: covered,
                        ordered_ea: 100,
                        expected_foc_ea: 0,
                        expected_cost_per_ea_paisa: 100,
                    }],
                },
                &g.now(),
            )
            .unwrap();
            sell(&g, &g.owner, sale(vec![line(low, 4)])).unwrap();
        }

        // 4. Release Auto-PO: it must finish and re-validate against the live data.
        gate.release();
        let r = ap.join().expect("Auto-PO thread completes after release");
        r.created
            .iter()
            .flat_map(|p| p.items.iter().map(|i| (i.medicine_id, i.ordered_ea)))
            .collect::<Vec<(i64, i64)>>()
    });
    let f = m.into_inner().unwrap();
    assert!(
        created.iter().all(|(x, _)| *x != refilled),
        "medicine refilled during the freeze is dropped at write time: {created:?}"
    );
    assert!(
        created.iter().all(|(x, _)| *x != covered),
        "medicine put on another PO during the freeze is dropped at write time: {created:?}"
    );
    let today = crate::expiry::local_today(&f.ctx.conn, &f.now()).unwrap();
    let live = po::sellable_stock(&f.ctx.conn, low, &today).unwrap();
    assert_eq!(live, 6, "the sale during the freeze is in the live stock");
    let zero = po::Velocity {
        sold_7: 0,
        sold_15: 0,
        sold_30: 0,
    };
    let want = po::recommend(live, 50, &zero, 10).unwrap().unwrap().0;
    assert_ne!(want, po::recommend(10, 50, &zero, 10).unwrap().unwrap().0);
    let qty = created
        .iter()
        .find(|(x, _)| *x == low)
        .map(|x| x.1)
        .expect("the still-low medicine is ordered");
    assert_eq!(
        qty, want,
        "order quantity comes from stock at write time, not from the frozen snapshot"
    );
    // Orders still open (the GRN helper `stock` also leaves COMPLETED_LOCKED orders behind; those are not counted).
    let open_for = |mid: i64| -> i64 {
        f.ctx
            .conn
            .query_row(
                "SELECT count(*) FROM po_items i JOIN purchase_orders p ON p.id = i.po_id
                 WHERE i.medicine_id = ?1 AND p.status IN ('DRAFT', 'AUTO_DRAFT', 'APPROVED_SENT', 'PARTIAL')",
                params![mid],
                |r| r.get(0),
            )
            .unwrap()
    };
    assert_eq!(open_for(covered), 1, "no duplicate order for the covered medicine");
    assert_eq!(open_for(low), 1, "exactly one order for the low medicine");
    assert_eq!(
        sold_of(&f, m1, m2) - sold_before,
        (2 * BILLS_PER_THREAD * 3) as i64,
        "every billing call during the freeze was posted"
    );
    ap_consistency(&f, m1, m2, sold_before);
}

/// Stock moves between the read pass and the write: `finish` re-validates every line against live data.
#[test]
fn r0_auto_po_finish_revalidates_against_live_stock() {
    use crate::tests_stage4::{line, medicine, open, sale, sell, stock};
    let f = fx();
    let sup = {
        let m = medicine(&f, "Needed", "TABLET", 0, false);
        stock(&f, m, &[("N1", "12/30", 20, 0, 100, 150)]);
        m
    };
    let _ = sup;
    let sup_id: i64 = f
        .ctx
        .conn
        .query_row("SELECT id FROM suppliers WHERE name = 'Dist'", [], |r| r.get(0))
        .unwrap();
    open(&f, &f.owner);
    let mk = |brand: &str, units: i64| -> i64 {
        let m = medicine(&f, brand, "TABLET", 0, false);
        stock(&f, m, &[("X1", "12/30", units, 0, 100, 150)]);
        f.ctx
            .conn
            .execute(
                "UPDATE medicines SET default_supplier_id = ?1, min_stock_ea = 50, strips_per_box = 1, ea_per_strip = 10 WHERE id = ?2",
                params![sup_id, m],
            )
            .unwrap();
        m
    };
    let low = mk("LowA", 10); // below minimum: a candidate
    let refilled = mk("LowB", 10); // candidate, but stock arrives before the write
    let covered = mk("LowC", 10); // candidate, but another PO is opened before the write
                                  // Needed (stock 20, min default) is not under a PO either; only assert on the three above.
    let now = f.now();
    let plan = po::prepare_auto_pos(&f.ctx, &f.owner, &now).unwrap().execute().unwrap();
    assert!(plan.line_count() >= 3);

    // --- the world moves on after the snapshot ---
    stock(&f, refilled, &[("X2", "12/30", 500, 0, 100, 150)]); // GRN: plenty of stock now
    let d = po::create_draft(
        &f.ctx,
        &f.owner,
        &po::PoInput {
            supplier_id: sup_id,
            items: vec![po::PoLineInput {
                medicine_id: covered,
                ordered_ea: 100,
                expected_foc_ea: 0,
                expected_cost_per_ea_paisa: 100,
            }],
        },
        &now,
    )
    .unwrap();
    let _ = d;
    sell(&f, &f.owner, sale(vec![line(low, 4)])).unwrap(); // stock of `low` drops 10 -> 6 before the write

    let r = po::finish_auto_pos(&f.ctx, &f.owner, plan, &now).unwrap();
    let lines: Vec<(i64, i64)> = r
        .created
        .iter()
        .flat_map(|p| p.items.iter().map(|i| (i.medicine_id, i.ordered_ea)))
        .collect();
    assert!(
        lines.iter().all(|(m, _)| *m != refilled),
        "refilled medicine dropped at write time: {lines:?}"
    );
    assert!(
        lines.iter().all(|(m, _)| *m != covered),
        "medicine already on an open PO dropped: {lines:?}"
    );
    let live_stock = po::sellable_stock(&f.ctx.conn, low, &crate::expiry::local_today(&f.ctx.conn, &now).unwrap()).unwrap();
    assert_eq!(live_stock, 6);
    let (_, qty) = lines
        .iter()
        .find(|(m, _)| *m == low)
        .copied()
        .expect("the low medicine is still ordered");
    // The shortlist carried velocity 0 (no sales when it was read); the quantity is recomputed from LIVE stock.
    let zero = po::Velocity {
        sold_7: 0,
        sold_15: 0,
        sold_30: 0,
    };
    let want = po::recommend(live_stock, 50, &zero, 10).unwrap().unwrap().0;
    let snapshot_qty = po::recommend(10, 50, &zero, 10).unwrap().unwrap().0;
    assert_ne!(
        want, snapshot_qty,
        "the test only means something if live data changes the quantity"
    );
    assert_eq!(qty, want, "order quantity comes from stock at write time, not from the snapshot");

    // Running the same plan twice can never create a second order for the same medicine.
    let again = po::generate_auto_pos(&f.ctx, &f.owner, &now).unwrap();
    assert!(
        again.created.iter().all(|p| p.items.iter().all(|i| i.medicine_id != low)),
        "no duplicate PO for `low`"
    );
}

// ------------------------------------------------------------------ F-03 follow-up: Owner-controlled timezone

#[test]
fn r1_timezone_is_owner_pin_audited_validated_and_never_rewrites_history() {
    use crate::settings;
    use crate::shift::{self, CloseInput};
    use crate::tests_stage2::OWNER_PIN;
    use crate::tests_stage4::{line, medicine, open, sale, sell, stock};
    let f = fx();
    let audit_rows = |e: &str| -> Vec<(Option<i64>, String, String)> {
        let mut st = f
            .ctx
            .conn
            .prepare("SELECT user_id, details, created_at FROM audit_log WHERE event_type = ?1 ORDER BY id")
            .unwrap();
        st.query_map([e], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(|x| x.unwrap())
            .collect()
    };
    let tz_now = || settings::get(&f.ctx, &f.owner).unwrap().timezone;
    assert_eq!(tz_now(), "Asia/Karachi");
    // 20:00 UTC is already the next calendar day in Karachi (+05:00) but not in Riyadh (+03:00).
    f.clock.set("2026-12-07 20:00:00");
    let now = f.clock.now_utc();

    // Cashier and invalid names: refused, nothing changes, nothing audited as a change.
    assert!(settings::set_timezone(&f.ctx, &f.cashier, OWNER_PIN, "UTC", &now).is_err());
    for bad in [
        "",
        " UTC",
        "UTC ",
        "utc",
        "asia/karachi",
        "Asia/*",
        "Europe/London",
        "America/New_York",
        "Asia/Karachi\n",
        "PKT",
        "+05:00",
        "Asia/Karachi/../UTC",
    ] {
        assert!(
            settings::set_timezone(&f.ctx, &f.owner, OWNER_PIN, bad, &now).is_err(),
            "{bad:?} must be refused"
        );
    }
    assert_eq!(tz_now(), "Asia/Karachi");
    assert!(audit_rows("SETTINGS_TIMEZONE_SET").is_empty());

    // Wrong Owner PIN: refused, audited with old + attempted value, lockout counter advanced, value unchanged.
    let e = settings::set_timezone(&f.ctx, &f.owner, "000000", "UTC", &now).unwrap_err();
    assert!(matches!(e, crate::CoreError::Auth(_)), "{e:?}");
    assert_eq!(tz_now(), "Asia/Karachi");
    let failed = audit_rows("SETTINGS_TIMEZONE_PIN_FAILED");
    assert_eq!(failed.len(), 1);
    assert_eq!((failed[0].0, failed[0].2.as_str()), (Some(f.owner.id), now.as_str()));
    let d: serde_json::Value = serde_json::from_str(&failed[0].1).unwrap();
    assert_eq!((d["old"].as_str(), d["attempted"].as_str()), (Some("Asia/Karachi"), Some("UTC")));
    let attempts: i64 = f
        .ctx
        .conn
        .query_row("SELECT failed_attempts FROM users WHERE id = ?1", [f.owner.id], |r| r.get(0))
        .unwrap();
    assert!(attempts >= 1, "the failed-PIN counter persists");
    assert!(audit_rows("SETTINGS_TIMEZONE_SET").is_empty());

    // A real sale, then an open shift blocks the change.
    let m = medicine(&f, "TzMed", "TABLET", 0, false);
    stock(&f, m, &[("T1", "12/30", 100, 0, 100, 150)]);
    open(&f, &f.owner);
    let inv = sell(&f, &f.owner, sale(vec![line(m, 2)])).unwrap();
    let e = settings::set_timezone(&f.ctx, &f.owner, OWNER_PIN, "Asia/Riyadh", &now).unwrap_err();
    assert!(e.to_string().contains("open shift"), "{e}");
    assert_eq!(tz_now(), "Asia/Karachi");
    shift::close(&f.ctx, &f.owner, &CloseInput::default(), &now).unwrap();

    // Every stored timestamp (and the hash that covers it) before the change.
    let audit_cut: i64 = f.ctx.conn.query_row("SELECT max(id) FROM audit_log", [], |r| r.get(0)).unwrap();
    let stamps = |f: &crate::tests_stage2::Fx| -> String {
        let mut out = String::new();
        for sql in [
            "SELECT group_concat(created_at || row_hash, ',') FROM (SELECT * FROM sales_invoices ORDER BY id)",
            "SELECT group_concat(created_at || row_hash, ',') FROM (SELECT * FROM stock_movements ORDER BY id)",
            &format!("SELECT group_concat(created_at || row_hash, ',') FROM (SELECT * FROM audit_log WHERE id <= {audit_cut} ORDER BY id)"),
            "SELECT group_concat(opened_at || coalesce(closed_at, ''), ',') FROM shifts",
        ]
        .map(|x: &str| x.to_string())
        {
            out += &f
                .ctx
                .conn
                .query_row(&sql, [], |r| r.get::<_, Option<String>>(0))
                .unwrap()
                .unwrap_or_default();
            out.push('|');
        }
        out
    };
    let day_of_sale = |f: &crate::tests_stage2::Fx| {
        let at: String = f
            .ctx
            .conn
            .query_row("SELECT created_at FROM sales_invoices WHERE id = ?1", [inv.invoice_id], |r| {
                r.get(0)
            })
            .unwrap();
        crate::expiry::local_today(&f.ctx.conn, &at).unwrap()
    };
    let before = stamps(&f);
    assert_eq!(day_of_sale(&f), "2026-12-08", "Karachi: a 20:00 UTC sale belongs to 8 Dec");

    // The change itself.
    let v = settings::set_timezone(&f.ctx, &f.owner, OWNER_PIN, "Asia/Riyadh", &now).unwrap();
    assert_eq!(v.timezone, "Asia/Riyadh");
    assert!(v.supported_timezones.iter().all(|z| crate::expiry::tz_offset_secs(z).is_ok()));
    let set = audit_rows("SETTINGS_TIMEZONE_SET");
    assert_eq!(set.len(), 1, "one audit row per change");
    assert_eq!((set[0].0, set[0].2.as_str()), (Some(f.owner.id), now.as_str()));
    let d: serde_json::Value = serde_json::from_str(&set[0].1).unwrap();
    assert_eq!(
        (d["old"].as_str(), d["new"].as_str(), d["actor"].as_i64(), d["at_utc"].as_str()),
        (Some("Asia/Karachi"), Some("Asia/Riyadh"), Some(f.owner.id), Some(now.as_str()))
    );
    // History is untouched; only the day cut moves (the same instant is now 7 Dec locally).
    assert_eq!(stamps(&f), before, "no stored timestamp or hash changed");
    assert_eq!(day_of_sale(&f), "2026-12-07", "Riyadh: the same stored instant is 7 Dec");
    crate::tests_stage4::healthy(&f);
    // Setting the same value again changes nothing and writes no second change row.
    settings::set_timezone(&f.ctx, &f.owner, OWNER_PIN, "Asia/Riyadh", &now).unwrap();
    assert_eq!(audit_rows("SETTINGS_TIMEZONE_SET").len(), 1);
    // The value is shop-wide (it syncs); the per-counter settings stay local.
    assert!(crate::sync::SETTINGS.contains(&"timezone"));
    // Every supported zone is a whole number of quarter hours inside the real-world range.
    for (n, off) in crate::expiry::FIXED_ZONES {
        assert!(off % 900 == 0 && (-12 * 3600..=14 * 3600).contains(off), "{n}");
    }
}

// ------------------------------------------------------------------ LD-4 (R1): English-only receipts by default

#[test]
fn r1_new_installs_default_to_english_only_receipts_without_vendor_branding() {
    let input: crate::app::SetupInput = serde_json::from_str(
        r#"{"license_key":"k","pharmacy_name":"Green Pharmacy","owner_username":"o","owner_full_name":"O","owner_pin":"123456"}"#,
    )
    .unwrap();
    assert_eq!(input.receipt_language, "EN", "LD-4: the default is English only");

    use crate::tests_stage4::{line, medicine, open, sale, sell, stock};
    let f = fx();
    let lang: String = f
        .ctx
        .conn
        .query_row("SELECT receipt_language FROM app_settings WHERE id = 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(lang, "EN");
    let m = medicine(&f, "Amoxil", "CAPSULE", 0, false);
    stock(&f, m, &[("AX1", "12/28", 30, 0, 100, 1250)]);
    open(&f, &f.owner);
    let mut l = line(m, 21);
    l.dose_pattern = "1-1-1".into();
    l.duration_code = "1W".into();
    let r = sell(&f, &f.owner, sale(vec![l])).unwrap();
    let rc = crate::receipt::build(&f.ctx.conn, r.invoice_id, false).unwrap();
    let all: String = rc.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n");
    assert!(all.contains("Morning 1, Noon 1, Night 1"), "{all}");
    for word in ["Subah", "Dopahar", "Raat", " din "] {
        assert!(!all.contains(word), "no Roman Urdu on an English-only receipt: {word}");
    }
    // The customer-facing receipt carries the Pharmacy Profile and never the software vendor's name.
    assert!(all.to_lowercase().contains("test pharmacy"));
    assert!(
        !all.to_lowercase().contains("trezqora"),
        "zero vendor branding on customer receipts"
    );
    let bytes = crate::receipt::escpos(&rc);
    assert!(!bytes.windows(8).any(|w| w.eq_ignore_ascii_case(b"trezqora")));
}

// ------------------------------------------------------------------ large-data fixture (F-19 part): ignored by default
// Run: cargo test -p trezqora-core --lib -- --ignored --nocapture perf_r0
// Sizes can be changed with R0_MEDS / R0_MOVES / R0_INVOICES. Debug build + SQLCipher: numbers show growth, not shop speed.

fn env_n(name: &str, default: i64) -> i64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn build_fixture(f: &crate::tests_stage2::Fx) -> i64 {
    build_fixture_sized(
        f,
        env_n("R0_MEDS", 50_000),
        env_n("R0_MOVES", 600_000),
        env_n("R0_INVOICES", 150_000),
        env_n("R0_ID_BASE", 0),
    )
}

/// Same fixture with explicit sizes (no environment variables, so tests running in parallel cannot interfere).
fn build_fixture_sized(f: &crate::tests_stage2::Fx, meds: i64, moves: i64, invoices: i64, base: i64) -> i64 {
    let c = &f.ctx.conn;
    c.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
    let t = Instant::now();
    c.execute_batch(&format!(
        "BEGIN;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {meds})
         INSERT INTO medicines(id, product_code, brand_name, generic_formula, dedup_signature, min_stock_ea)
            SELECT {base} + i, 'P' || i, 'Brand' || i, 'generic', 'sig' || i, 20 FROM n;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {meds})
         INSERT INTO stock_batches(id, medicine_id, grn_id, batch_number, expiry_date, cost_per_ea_paisa, mrp_per_ea_paisa, initial_ea, remaining_ea)
            SELECT {base} + i, {base} + i, 1, 'B' || i, '2030-01-01', 100, 150, 1000, 500 FROM n;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {moves})
         INSERT INTO stock_movements(id, counter_id, chain_seq, batch_id, medicine_id, movement_type, qty_ea, ref_type, ref_number, user_id, prev_hash, row_hash, created_at)
            SELECT 100000000 + i, 1, 100000000 + i, {base} + 1 + (i % {meds}), {base} + 1 + (i % {meds}), CASE WHEN i % 5 < 3 THEN 'SALE_OUT' ELSE 'GRN_IN' END,
                   -1, 'X', 'R', 1, 'p', 'h', datetime('2025-01-01', '+' || (i % 700) || ' days') FROM n;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {invoices})
         INSERT INTO sales_invoices(id, invoice_number, counter_id, shift_id, cashier_id, payment_mode, subtotal_paisa, grand_total_paisa, offline_qr_payload, items_digest, chain_seq, prev_hash, row_hash, created_at)
            SELECT 100000000 + i, 'INV' || i, 1, 1, 1, 'CASH', 100, 100, '', '', 100000000 + i, 'p', 'h', datetime('2026-12-07 10:00:00', '-' || ((i * 7) % 700) || ' days') FROM n;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {invoices} * 3)
         INSERT INTO sales_items(invoice_id, medicine_id, batch_id, sold_ea, cost_per_ea_paisa, mrp_per_ea_paisa, line_total_paisa)
            SELECT 100000000 + 1 + (i % {invoices}), {base} + 1 + (i % {meds}), {base} + 1 + (i % {meds}), 1, 100, 100, 100 FROM n;
         COMMIT;"
    ))
    .unwrap();
    eprintln!(
        "fixture: {meds} medicines, {moves} movements, {invoices} invoices ({} lines) built in {:?}",
        invoices * 3,
        t.elapsed()
    );
    meds
}

/// Cost of the migration itself on a populated database: drop the four indexes, then run the real 0006 file.
#[test]
#[ignore]
fn perf_r0_migration_time_on_a_large_database() {
    let f = fx();
    build_fixture(&f);
    let c = &f.ctx.conn;
    for i in NEW_INDEXES {
        c.execute_batch(&format!("DROP INDEX IF EXISTS {i};")).unwrap();
    }
    let sql = crate::migrations::all().into_iter().find(|m| m.version == "5.2.5").unwrap().sql;
    let t = Instant::now();
    c.execute_batch(&format!("BEGIN; {sql} COMMIT;")).unwrap();
    eprintln!("MIGRATION 5.2.5 (4 indexes) on the large fixture: {:?}", t.elapsed());
    // Rollback rehearsal on a COPY of the migrated database file (the live file is never touched).
    c.execute(
        "INSERT OR IGNORE INTO schema_migrations(version, description) VALUES ('5.2.5', 'perf indexes')",
        [],
    )
    .unwrap();
    c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
    let copy_path = f._dir.path().join("rollback_copy.db");
    std::fs::copy(f.ctx.paths.db_path(), &copy_path).unwrap();
    let copy = db::open(&copy_path, &f.ctx.db_key).unwrap();
    let counts = |c: &Connection| -> Vec<i64> {
        [
            "medicines",
            "stock_batches",
            "stock_movements",
            "sales_invoices",
            "sales_items",
            "audit_log",
            "users",
        ]
        .iter()
        .map(|t| c.query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r.get(0)).unwrap())
        .collect()
    };
    let integrity = |c: &Connection| c.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap();
    let (n0, live) = (counts(&copy), counts(c));
    assert_eq!(n0, live, "the copy holds the same data as the live database");
    assert_eq!(integrity(&copy), "ok");
    assert!(NEW_INDEXES.iter().all(|i| index_names(&copy).iter().any(|n| n == i)));
    let t = Instant::now();
    for i in NEW_INDEXES {
        copy.execute_batch(&format!("DROP INDEX IF EXISTS {i};")).unwrap();
    }
    copy.execute("DELETE FROM schema_migrations WHERE version = '5.2.5'", []).unwrap();
    eprintln!("ROLLBACK of 5.2.5 on the copy (drop 4 indexes + version row): {:?}", t.elapsed());
    assert!(NEW_INDEXES.iter().all(|i| !index_names(&copy).iter().any(|n| n == i)));
    assert_eq!(counts(&copy), n0, "rollback removes no customer data");
    assert_eq!(integrity(&copy), "ok");
    let t = Instant::now();
    copy.execute_batch(&format!("BEGIN; {sql} COMMIT;")).unwrap();
    eprintln!("RE-APPLY of 5.2.5 on the rolled-back copy: {:?}", t.elapsed());
    assert_eq!(counts(&copy), n0);
    assert_eq!(integrity(&copy), "ok");
    eprintln!("MIGRATION UP / ROLLBACK / RE-APPLY on a copy: row counts {n0:?} identical at every step; integrity_check ok");
}

#[test]
#[ignore]
fn perf_r0_dead_stock_and_auto_po_at_scale() {
    let f = fx();
    let meds = build_fixture(&f);
    let c = &f.ctx.conn;
    let now = f.clock.now_utc();
    let t = Instant::now();
    let dead = crate::inventory::dead_stock(&f.ctx, &f.owner, 90, &now).unwrap();
    let dead_t = t.elapsed();
    let t = Instant::now();
    let auto = po::generate_auto_pos(&f.ctx, &f.owner, &now).unwrap();
    let auto_t = t.elapsed();
    eprintln!(
        "dead stock: {} rows in {:?}; Auto-PO: {} drafts, {} without supplier in {:?}",
        dead.len(),
        dead_t,
        auto.created.len(),
        auto.skipped_no_supplier.len(),
        auto_t
    );
    if std::env::var("R0_BASELINE").ok().as_deref() != Some("1") {
        assert!(dead_t < Duration::from_secs(5), "dead stock {dead_t:?}");
        assert!(auto_t < Duration::from_secs(10), "auto-PO {auto_t:?}");
        return;
    }
    // "Before" on the same data: drop the new indexes, time dead stock, and time the old per-medicine velocity rule on a sample.
    for i in NEW_INDEXES {
        c.execute_batch(&format!("DROP INDEX IF EXISTS {i};")).unwrap();
    }
    let t = Instant::now();
    let dead_old = crate::inventory::dead_stock(&f.ctx, &f.owner, 90, &now).unwrap();
    let dead_old_t = t.elapsed();
    assert_eq!(dead_old, dead, "same rows with and without the index");
    let sample = 100i64;
    let t = Instant::now();
    for id in 1..=sample {
        for days in [7, 15, 30] {
            po::sold_since(c, id, &add_secs(&now, -days * 86_400).unwrap()).unwrap();
        }
    }
    let per_med = t.elapsed() / sample as u32;
    eprintln!(
        "BEFORE (no new indexes, old rule): dead stock {:?}; old Auto-PO velocity {:?} per medicine -> about {:?} for {meds} medicines",
        dead_old_t,
        per_med,
        per_med * meds as u32
    );
    assert!(dead_t < Duration::from_secs(5), "dead stock {dead_t:?}");
    assert!(auto_t < Duration::from_secs(10), "auto-PO {auto_t:?}");
}

// ------------------------------------------------------------------ R1: settings module (F-03), FBR POS ID (F-11)

use crate::settings::{self, BackupSettings, HardwareSettings};
use crate::tests_stage2::OWNER_PIN;

fn hw(name: &str, conn: &str, addr: &str, w: i64) -> HardwareSettings {
    HardwareSettings {
        printer_name: name.into(),
        printer_connection: conn.into(),
        printer_address: addr.into(),
        paper_width_mm: w,
    }
}

#[test]
fn r1_hardware_validation_table() {
    let ok = |h: HardwareSettings| settings::validate_hardware(&h).unwrap();
    assert_eq!(
        ok(hw(" EPSON TM-T82 ", "usb", "ignored", 80)).printer_address,
        "",
        "USB has no address"
    );
    assert_eq!(ok(hw("", "USB", "", 58)).printer_name, "", "empty = Windows default printer");
    assert_eq!(ok(hw("", "COM", "com3", 80)).printer_address, "COM3");
    assert_eq!(ok(hw("", "NETWORK", "192.168.1.50", 80)).printer_address, "192.168.1.50");
    assert_eq!(
        ok(hw("", "NETWORK", "printer-1.lan:9100", 80)).printer_address,
        "printer-1.lan:9100"
    );
    for (what, h) in [
        ("paper 72", hw("", "USB", "", 72)),
        ("unknown connection", hw("", "BLUETOOTH", "", 80)),
        ("network without address", hw("", "NETWORK", "", 80)),
        ("network port 0", hw("", "NETWORK", "10.0.0.5:0", 80)),
        ("network port too large", hw("", "NETWORK", "10.0.0.5:70000", 80)),
        ("network with spaces", hw("", "NETWORK", "10.0.0.5 evil", 80)),
        ("COM without number", hw("", "COM", "COM", 80)),
        ("COM with path", hw("", "COM", "\\\\.\\COM3", 80)),
        ("control character in name", hw("A\nB", "USB", "", 80)),
        ("name too long", hw(&"x".repeat(121), "USB", "", 80)),
    ] {
        assert!(settings::validate_hardware(&h).is_err(), "{what} must be refused");
    }
}

/// Folder paths per platform: `Path::is_absolute` means different things on Unix and Windows, so each platform is
/// tested with the paths that are valid / invalid THERE. The Windows set is plain strings and is only executed on a
/// Windows build (`cfg!(windows)`); on Linux the Unix set runs and the Windows rules are covered by
/// `r1_windows_path_rule_is_tested_on_every_platform`.
struct Paths {
    data: &'static str,
    ok_a: &'static str,
    ok_b: &'static str,
    relative: &'static str,
    parent: &'static str,
    inside: &'static str,
}

fn paths() -> Paths {
    if cfg!(windows) {
        Paths {
            data: r"C:\ProgramData\TREZQORA\data",
            ok_a: r"E:\TrezqoraBackups",
            ok_b: r"\\nas01\backups\Trez", // UNC share
            relative: r"relative\dir",
            parent: r"E:\x\..\y",
            inside: r"C:\ProgramData\TREZQORA\data\backups",
        }
    } else {
        Paths {
            data: "/var/app/data",
            ok_a: "/mnt/usb/backups",
            ok_b: "/mnt/cloud/Trez",
            relative: "relative/dir",
            parent: "/mnt/usb/../etc",
            inside: "/var/app/data/backups",
        }
    }
}

#[test]
fn r1_backup_folder_validation() {
    let pa = paths();
    let data = Path::new(pa.data);
    let b = |l: &str, u: &str, s: &str| BackupSettings {
        local_dir: l.into(),
        usb_drive: u.into(),
        sync_folder: s.into(),
    };
    let ok = |l: &str, u: &str, s: &str| settings::validate_backup(&b(l, u, s), data).is_ok();
    assert!(ok("", "", ""), "all empty = defaults");
    assert!(ok(pa.ok_a, pa.ok_b, ""), "full local/UNC paths are accepted");
    assert!(!ok(pa.relative, "", ""), "full path required");
    assert!(!ok(pa.parent, "", ""), "no parent segments");
    assert!(!ok("", pa.inside, ""), "not inside the data folder");
    assert!(!ok("", "", "/x\u{7}y"), "no control characters");
    // Windows-only cases (executed by the Windows CI runner): drive letter, UNC share, and every form that is NOT a
    // full path on Windows. These strings are meaningless on Linux, so they are guarded by `cfg!(windows)`.
    if cfg!(windows) {
        assert!(ok(r"D:\Backups", "", ""), "drive-letter path");
        assert!(ok(r"\\server\share\Backups", "", ""), "UNC share path");
        assert!(ok(r"D:/Backups", "", ""), "drive letter with forward slashes");
        assert!(!ok(r"relative\dir", "", ""), "relative path rejected");
        assert!(!ok(r"E:backups", "", ""), "drive-relative path rejected");
        assert!(!ok(r"\Backups", "", ""), "rooted path without a drive rejected");
        assert!(!ok(r"D:\a\..\b", "", ""), "parent segment rejected");
        assert!(
            !ok("", r"c:\programdata\trezqora\DATA\backups", ""),
            "data folder check ignores letter case"
        );
        assert!(
            !ok("", "C:/ProgramData/TREZQORA/data/backups", ""),
            "data folder check accepts either separator"
        );
        assert!(
            ok("", r"C:\ProgramData\TREZQORA\data-backups", ""),
            "a sibling folder with a similar name is allowed"
        );
    }
    assert!(settings::validate_fbr_pos_id("POS-001_a").is_ok());
    assert!(settings::validate_fbr_pos_id("").is_ok());
    assert!(settings::validate_fbr_pos_id("has space").is_err());
    assert!(settings::validate_fbr_pos_id(&"1".repeat(41)).is_err());
}

/// The Windows "inside the data folder" rule, tested on every platform (pure string function).
#[test]
fn r1_windows_path_rule_is_tested_on_every_platform() {
    let d = r"C:\ProgramData\TREZQORA\data";
    for inside in [
        d,
        r"C:\ProgramData\TREZQORA\data\backups",
        r"c:\programdata\trezqora\DATA\backups\2026",
        "C:/ProgramData/TREZQORA/data/backups",
        r"C:\ProgramData\TREZQORA\data\",
        r"\\?\C:\ProgramData\TREZQORA\data\x",
    ] {
        assert!(settings::windows_inside(inside, d), "{inside} is inside {d}");
    }
    for outside in [
        r"C:\ProgramData\TREZQORA\data-backups",
        r"C:\ProgramData\TREZQORA",
        r"E:\ProgramData\TREZQORA\data",
        r"\\nas01\ProgramData\TREZQORA\data",
        r"C:\ProgramData\TREZQORA\database",
    ] {
        assert!(!settings::windows_inside(outside, d), "{outside} is outside {d}");
    }
    assert!(!settings::windows_inside(r"C:\x", ""), "an empty data folder matches nothing");
}

#[test]
fn r1_owner_pin_changes_settings_with_audit_rows_and_refusals_change_nothing() {
    let f = fx();
    let now = f.clock.now_utc();
    let before = settings::get(&f.ctx, &f.owner).unwrap();
    assert!(!before.fbr_connected, "FBR is never reported as connected in this build");
    assert_eq!(before.counter_code, "C1");
    let audit_n = |e: &str| -> i64 {
        f.ctx
            .conn
            .query_row("SELECT count(*) FROM audit_log WHERE event_type = ?1", [e], |r| r.get(0))
            .unwrap()
    };
    // Cashier: refused outright.
    assert!(settings::get(&f.ctx, &f.cashier).is_err());
    assert!(settings::set_hardware(&f.ctx, &f.cashier, OWNER_PIN, &hw("X", "USB", "", 80), &now).is_err());
    // Wrong PIN: refused, nothing written.
    let e = settings::set_hardware(&f.ctx, &f.owner, "000000", &hw("X", "USB", "", 80), &now).unwrap_err();
    assert!(matches!(e, crate::CoreError::Auth(_)), "{e:?}");
    assert_eq!(settings::get(&f.ctx, &f.owner).unwrap(), before);
    assert_eq!(audit_n("SETTINGS_HARDWARE_SET"), 0);
    // Invalid input: refused before the PIN is even tried.
    assert!(settings::set_hardware(&f.ctx, &f.owner, OWNER_PIN, &hw("X", "NETWORK", "", 80), &now).is_err());
    assert_eq!(settings::get(&f.ctx, &f.owner).unwrap(), before);
    // Good changes.
    let v = settings::set_hardware(
        &f.ctx,
        &f.owner,
        OWNER_PIN,
        &hw("EPSON TM-T20", "NETWORK", "192.168.1.60", 58),
        &now,
    )
    .unwrap();
    assert_eq!(v.hardware, hw("EPSON TM-T20", "NETWORK", "192.168.1.60", 58));
    let usb = f._dir.path().join("usbdrive");
    let v = settings::set_backup(
        &f.ctx,
        &f.owner,
        OWNER_PIN,
        &BackupSettings {
            local_dir: String::new(),
            usb_drive: usb.display().to_string(),
            sync_folder: String::new(),
        },
        &now,
    )
    .unwrap();
    assert_eq!(v.backup.usb_drive, usb.display().to_string());
    let v = settings::set_fbr_pos_id(&f.ctx, &f.owner, OWNER_PIN, "POS-77", &now).unwrap();
    assert_eq!(v.fbr_pos_id, "POS-77");
    assert!(!v.fbr_connected, "storing an ID does not connect FBR");
    for e in ["SETTINGS_HARDWARE_SET", "SETTINGS_BACKUP_SET", "SETTINGS_FBR_POS_ID_SET"] {
        assert_eq!(audit_n(e), 1, "{e} is audit-logged exactly once");
    }
    // The saved printer and folders are what the print and backup paths read.
    let setup = crate::print::setup(&f.ctx.conn).unwrap();
    assert_eq!(
        (setup.connection.as_str(), setup.address.as_str(), setup.name.as_str()),
        ("NETWORK", "192.168.1.60", "EPSON TM-T20")
    );
    assert_eq!(f.ctx.backup_dirs().unwrap().usb_dir, Some(usb));
    // None of these columns is shared with other counters.
    for col in [
        "printer_name",
        "printer_connection",
        "printer_address",
        "paper_width_mm",
        "backup_local_dir",
        "backup_usb_drive",
        "backup_sync_folder",
        "fbr_pos_id",
    ] {
        assert!(!crate::sync::SETTINGS.contains(&col), "{col} must stay per counter");
    }
    assert!(crate::tests_dbverify::violations(&f).is_empty());
}

#[test]
fn r1_test_print_page_is_neutral_and_test_backup_is_owner_only() {
    let f = fx();
    let now = f.clock.now_utc();
    assert!(settings::test_print_bytes(&f.ctx, &f.cashier, &now).is_err());
    assert!(settings::test_backup_folders(&f.ctx, &f.cashier, &now).is_err());
    let (setup, bytes) = settings::test_print_bytes(&f.ctx, &f.owner, &now).unwrap();
    assert_eq!(setup.connection, "USB");
    assert_eq!(&bytes[..2], &[0x1b, b'@']);
    let text = String::from_utf8_lossy(&bytes).to_string();
    assert!(
        text.contains("Test Pharmacy") && text.contains("PRINTER TEST") && text.contains("48 characters per line"),
        "{text}"
    );
    assert!(
        !text.to_lowercase().contains("trezqora"),
        "no vendor name on anything a customer could see"
    );
    assert_eq!(&bytes[bytes.len() - 4..], &[0x1d, b'V', 66, 0]);
    let probes = settings::test_backup_folders(&f.ctx, &f.owner, &now).unwrap();
    assert!(!probes.is_empty() && probes[0].layer == "L2_LOCAL");
}
