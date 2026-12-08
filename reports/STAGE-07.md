# STAGE 07: Seed data and live testing

## Done
- `src-tauri/core/src/tests_seed.rs` (tests only): realistic DEMO seed through the real core functions (150 medicines, 8 suppliers, 25 Customer Credit customers, Owner + 2 Cashiers, 14 trading days, 168 bills, 28 closings) and 10 tests: seed agreement, workflows e-q, edge cases. Each ends with a cross-module agreement check.
- `tests_stage6::Shop` fields made `pub(crate)` (tests only) so the seed can back up and restore.
- Layer 3 preview walk (13 checks) at 1366 and 1920: all PASS, no console errors.
- Fixed CP-28, CP-29 (LOW, frontend). Found CP-30 (MEDIUM gap): open bill not kept across a crash; needs Owner decision (outside the Blueprint).

## Evidence
- `reports/TRANSACTION-TESTS.md`: one row per workflow and edge case with layer, evidence and result.
- Gate: fmt PASS, clippy -D warnings PASS, core 158 passed / 3 ignored, app 7 passed. Frontend lint PASS after the Tf01 edits.

## Not run
- Layer 2 (real desktop app): needs a vendor-signed licence (keygen stays outside the repo) and Windows for print/installer. Owner walkthrough required.

**Checkpoint:** `stage-7-done`.
