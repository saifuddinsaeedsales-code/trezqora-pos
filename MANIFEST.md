# TREZQORA Stage 5 patch MANIFEST

Base: repo commit d0e38e8 (Stage 4, CI green). Unzip over the repo root; paths are repo paths.
Stage 5 per Blueprint §6: TI01 Inventory & Batch Radar, TF01 Finance (5-channel blind closing, CRV, SPV, expenses,
party statements). Approved extra: end-to-end lifecycle tests in core (tests and test helpers only).

## Added
- src-tauri/core/src/finance.rs: TF01 CRV / SPV / EXPENSE vouchers (chained) + party statements (v_party_statement)
- src-tauri/core/src/inventory.rs: TI01 stock radar, expiry radar, blocked list, dead stock, discrepancies, blind cycle count
- src-tauri/core/src/tests_stage5.rs: Stage 5 mandatory tests (variance per channel, closing lock, running balances, cycle-count adjustments) + radar tests
- src-tauri/core/src/tests_e2e.rs: approved extra, end-to-end lifecycle + tamper detection tests
- src/lib/ti.ts, src/lib/ti.test.ts: TI01 client calls + helpers + tests
- src/lib/tf.ts, src/lib/tf.test.ts: TF01 client calls + helpers + tests
- src/screens/Ti01.tsx: TI01 screen
- src/screens/Tf01.tsx: TF01 screen

## Modified
- src-tauri/core/src/shift.rs: blind closing (expected per channel, chained close, anchors, audit), Owner-only report/list, closing slip
- src-tauri/core/src/lib.rs: registers finance, inventory and the two new test modules
- src-tauri/core/src/tests_stage4.rs: test helpers made pub(crate) for reuse (no test logic changed)
- src-tauri/src/commands.rs: Stage 5 Tauri commands (each re-checks the session and permissions in core)
- src-tauri/src/lib.rs: registers the Stage 5 commands
- src/screens/Shell.tsx: TI01 and TF01 in the module bar
- src/lib/mock.ts: browser-preview fake data for TI01/TF01 (Tauri path unchanged)
- DECISIONS.md: Stage 5 gap decisions
- CLAUDE.md: status line
- MANIFEST.md: this file

## Deleted
- (none)

Not changed: Cargo.toml, Cargo.lock, package.json, package-lock.json, schema.sql (no new dependency, no schema change).
