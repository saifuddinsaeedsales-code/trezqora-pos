//! EA-06 (enterprise audit): the backup is streamed to its destination in small chunks. It never holds the whole
//! database in memory (at 100k bills the file was 256 MB; the counter PC has 4 GB). The written file is unchanged in
//! format: it still parses, verifies and restores. All data is synthetic.
use crate::backup::{self, BackupDirs};
use crate::test_seams::take_backup_buffer_peak;
use crate::tests_stage2::fx;
use crate::util::Clock;

const LIMIT: usize = 1024 * 1024; // no backup buffer may reach 1 MiB

#[test]
fn backup_never_holds_the_whole_database_in_memory() {
    let f = fx();
    // Grow the database well past the limit (a synthetic padding table in the same encrypted file).
    let filler = "x".repeat(60_000);
    f.ctx.conn.execute_batch("CREATE TABLE ea06_pad(x TEXT)").unwrap();
    for i in 0..60i64 {
        f.ctx
            .conn
            .execute("INSERT INTO ea06_pad(x) VALUES (?1)", [format!("{i}{filler}")])
            .unwrap();
    }
    f.ctx.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
    let db_size = std::fs::metadata(f.ctx.paths.db_path()).unwrap().len() as usize;
    assert!(db_size > 2 * LIMIT, "test database must be larger than the limit: {db_size}");

    let now = f.clock.now_utc();
    let job = backup::prepare_job(
        "MANUAL",
        &f.ctx.conn,
        &f.ctx.env,
        &f.ctx.paths.db_path(),
        &f.ctx.db_key,
        &f.ctx.keyring,
        BackupDirs {
            local_dir: None,
            fallback_dir: f._dir.path().join("fallback"),
            usb_dir: Some(f._dir.path().join("usb")),
            sync_dir: None,
        },
        &f.ctx.paths.tmp_dir(),
        &now,
    )
    .unwrap();
    std::fs::create_dir_all(f._dir.path().join("usb")).unwrap();
    let _ = take_backup_buffer_peak();
    let out = job.execute();
    let peak = take_backup_buffer_peak();
    assert!(out.len() == 2 && out.iter().all(|o| o.ok), "{out:?}");
    assert!(peak < LIMIT, "largest backup buffer {peak} bytes (database {db_size} bytes)");

    // Same format as before: parses, the SHA-256 recorded is the file's, and both copies are identical.
    let a = std::fs::read(&out[0].path).unwrap();
    let b = std::fs::read(&out[1].path).unwrap();
    assert_eq!(a, b);
    assert_eq!(out[0].size, a.len());
    assert_eq!(out[0].sha, crate::util::hex_encode(&<sha2::Sha256 as sha2::Digest>::digest(&a)));
    let (_kr, dbb) = backup::parse_container(&a).unwrap();
    assert!(dbb.len() > 2 * LIMIT);
    job.finish(&f.ctx.conn, &f.ctx.env, &out, &now).unwrap();
}
