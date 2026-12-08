# STAGE 06: Database and transaction verification

## Done
- `src-tauri/core/src/tests_dbverify.rs` (new, tests only): a reusable SQL invariant checker (13 queries + chain verify), run after the full e2e lifecycle; a tamper test proving it is not vacuous; an injected-failure rollback test for 8 posting entry points at both their first and their last write; a no-op migration test on a 5.2.3 DB; a FEFO tie-break + quarantine test; rejected postings change nothing.
- `tests_e2e.rs`: `run_day` and `Day` made `pub(crate)` so the checker can reuse the lifecycle (tests only).
- No production code, schema or dependency change in this stage. No defect found; one by-design behaviour documented (Owner-PIN audit row survives a rollback).

## Evidence
- `reports/DB-VERIFICATION.md`: each invariant with test names, all PASS.
- Gate: cargo fmt PASS, clippy -D warnings PASS, core tests 148 passed / 3 ignored, app 7 passed (Stage 5 run; app crate unchanged).

**Checkpoint:** `stage-6-done`.
