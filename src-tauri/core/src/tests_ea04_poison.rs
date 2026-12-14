//! EA-04 (enterprise audit): after a panic in a command that held the database connection, any transaction or
//! SAVEPOINT it left open is rolled back before the next command runs, so no half-done work is kept or silently
//! nested under the next command's work. All data is synthetic.
use crate::db;
use crate::tests_stage2::fx;

#[test]
fn recovery_rolls_back_a_savepoint_left_open_by_a_panic() {
    let f = fx();
    let c = &f.ctx.conn;
    c.execute_batch("CREATE TEMP TABLE ea04(x INTEGER)").unwrap();
    // A command opened its SAVEPOINT, wrote, then panicked before RELEASE / ROLLBACK.
    c.execute_batch("SAVEPOINT tz_atomic; INSERT INTO ea04 VALUES (1);").unwrap();
    assert!(!c.is_autocommit());
    db::recover_after_panic(c).unwrap();
    assert!(c.is_autocommit(), "no transaction is left open");
    let n: i64 = c.query_row("SELECT count(*) FROM ea04", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0, "the half-done write is rolled back");
    // With nothing open it is a no-op.
    db::recover_after_panic(c).unwrap();
}
