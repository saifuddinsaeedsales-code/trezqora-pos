//! EA-03 (enterprise audit): "Verify hash chain" (`chain_health`) must not hold the application lock while it walks
//! every chain. Like the full verifier, it runs on its own read-only connection prepared under the lock, so the
//! counter keeps posting meanwhile. Owner-only. All data is synthetic.
use crate::tests_stage2::fx;
use crate::verifier;

#[test]
fn chain_health_runs_on_its_own_read_connection_while_the_writer_is_busy() {
    let f = fx();
    let job = verifier::prepare(&f.ctx, &f.owner).unwrap();
    // The writer connection holds an open write transaction (a bill being posted) while the check runs.
    f.ctx.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    let reports = std::thread::spawn(move || job.chain_health()).join().unwrap().unwrap();
    f.ctx.conn.execute_batch("ROLLBACK").unwrap();
    assert!(!reports.is_empty(), "every chain of every counter is reported");
    assert!(crate::chain::is_healthy(&reports), "a fresh shop is healthy");
}

#[test]
fn chain_health_job_is_owner_only() {
    let f = fx();
    assert!(
        verifier::prepare(&f.ctx, &f.cashier).is_err(),
        "a cashier cannot prepare the chain check"
    );
}
