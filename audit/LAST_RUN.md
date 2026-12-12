# LAST RUN: enterprise-audit fixes (no-decision findings), 12 Dec 2026

Branch `claude/modest-tesla-m8o6n8`, created from `origin/main` cfb0e2f599c40ceb3cc3a281098ca1e79f6c292f (clean tree). Draft PR, not merged. `claude/enterprise-audit` was only read (`audit/enterprise/FINDINGS_REGISTER.md`). Patch and SHA-256: see the end of this file.
Every finding was re-checked on main before the change. RED = the new test run on the unfixed code; GREEN = the same test after the fix. "Compile error" means the API the test needs did not exist on main (the defect was the missing behaviour).

## Findings

| ID | Status | BEFORE (main) | AFTER (branch) | Test(s) | RED (expected reason) | GREEN | Commit |
|---|---|---|---|---|---|---|---|
| EA-05 | fixed | core/src/keyring.rs:170, core/src/backup.rs:109 (write + rename, no fsync, no .bak) | core/src/util.rs:36 `write_durable`, core/src/keyring.rs:30 `bak_path` | tests_ea05_durable (4) | 4 failed: fsync list empty for anchor, keyring, backup; damaged keyring.json gave a JSON EOF error (no .bak fallback) | 4 passed | eb87cbb |
| EA-03 | fixed | src/commands.rs:280 (chain_health under the app lock) | src/commands.rs:279, core/src/verifier.rs:332 `VerifyJob::chain_health` | tests_ea03_chain_health (2) | compile error E0599: no off-lock chain check | 2 passed (runs while a writer holds BEGIN IMMEDIATE) | 4605042 |
| EA-04 | fixed | src/commands.rs:40 (poisoned lock = permanent "state is unavailable") | src/state.rs:43 `AppState::lock`, core/src/db.rs:90 `recover_after_panic` | tests_ea04_poison; app state `a_poisoned_state_lock_is_recovered_by_the_next_caller` | compile errors E0425/E0599: no recovery existed | passed | 59a50d4 |
| EA-19 | fixed | core/src/migrations.rs:90 (`run` ignored unknown versions) | core/src/migrations.rs:109 `check_not_newer`, core/src/restore.rs:156 schema check | tests_ea19_newer_db (2) | `run` returned Ok([]) for schema 9.9.9; backup check passed with no schema check | 2 passed | 2119d13 |
| EA-36 | fixed | src/state.rs:15 (missing keyring = NotSetup = Wizard) | core/src/app.rs:53 `interrupted_restore`, src/state.rs:110 | tests_ea36_interrupted_restore (2); app `an_interrupted_restore_is_not_shown_as_a_new_computer` | app test got NotSetup; core compile error E0425 | passed | c1291af |
| EA-07 | fixed | core/src/pos.rs:622 (no idempotency) | core/src/pos.rs:637, migration 0010 (5.2.9) `sale_post_requests` | tests_ea07_idempotency (3, incl. upgrade of a database with data) | second post with the same id created INV-000002 | 3 passed | b1bfc32 |
| EA-22 | fixed | src/screens/Ts01.tsx:217 (`.catch(() => undefined)`, line removed anyway) | src/lib/ts.ts:92 `cancelLogged`, src/screens/Ts01.tsx | src/lib/lineCancel.test.ts (2) | TypeError: cancelLogged is not a function | 2 passed | 04b5540 |
| EA-30 | fixed | core/src/restore.rs:637, src/screens/Recovery.tsx:123 | core/src/restore.rs:644 WARNING text, src/screens/Recovery.tsx:130 tick | tests_ea30_prelogin_restore; restoreWarning.build.test.ts (2) | plain note without WARNING; vitest 2 failed (no warning, no tick) | passed | 8793efe |
| EA-35 | fixed | core/src/grn.rs:418 (no MRP sanity check) | core/src/grn.rs:431 `mrp_check`, src/screens/Tm01.tsx:92 `MrpWarnings` | tests_ea35_mrp_warning (2) | compile errors E0432/E0425 | 2 passed | 1f734fa |
| EA-29, EA-39 | fixed | core/src/verifier.rs:14 (only CHAIN, STOCK, PARTY_BALANCE) | core/src/verifier.rs:168 `control_totals` (TOTALS A2, MOVEMENTS A4, SHIFT A6, GRN A7, LINKS) | tests_reconcile ea29_* (5), ea39_* (1) | 5 tamper tests failed (no new kinds); clean-data test passed | 6 passed; first fix false-positived a full return with rounding (tests_seed), rule corrected | 4765512 |
| EA-18 | fixed | core/src/anchor.rs:87, core/src/receipt.rs:34 (MACs compared with !=) | core/src/crypto.rs:11 `ct_eq`, also core/src/chain.rs:580 | tests_ea18_ct_eq (2) | compile error E0432 | 2 passed | a2c553a |
| EA-06 | fixed | core/src/backup.rs:39 (container built in memory) | core/src/backup.rs:65 `copy_chunked`, :169 `write_verified` | tests_ea06_stream | largest buffer 4,341,921 bytes = whole 4,341,760-byte database (seam added first, no behaviour change) | peak under 1 MiB, two identical verified files | 502540b |
| EA-20 | fixed | migration headers only had rollback notes in comments | core/src/migrations.rs:170 `rollback_last`, core/migrations/down/0005..0010 | tests_ea20_rollback (2) | compile error E0425 | 2 passed (shape equals reference, data kept, re-apply works; refused with an open draft) | 8a90b36 |
| EA-17 | fixed (coverage) | src/commands.rs:433 `td_ctx` untested; no check that each command is guarded | src/tests_ea17_perm.rs (6) | same | no ungated command exists on main, so the tests passed first run; mutation RED: a temporary unguarded, unregistered command failed 2 tests ("no session check", "not registered"), then removed | 6 passed | b8a4fc6 |
| EA-37 | fixed | src/lib/mock.ts:28 (rounding gave -0), mock postSale had no request-id check | src/lib/mock.ts:188 `requestIdError`, :942 `PARITY`; core/testdata/mock_parity.json | tests_ea37_parity (4, Rust); mock.parity.build.test.ts (4) | vitest 2 failed: `expected -0 to be +0`; `"short": expected null to be 'the bill request id is not valid…'` | Rust 4 passed, vitest 4 passed | df1e274 |

Decision lines: DECISIONS.md (commit 0a866f7). Existing migration-list tests were extended with "5.2.9" (no assertion removed). pkr_golden.txt SHA-256 955e6ece0746b8deaa5f669be60c943376b7b7e1511c021555145a40f28768f0, unchanged.

## Gates on 0a866f7 (code), rerun after this file
cargo fmt --all -- --check 0; cargo clippy --workspace --all-targets -- -D warnings 0; cargo test --workspace 0 (core 332 passed, 8 ignored pre-existing; app 22 passed; r2b0_pkr_baseline 9 passed, 3 ignored pre-existing); npm run lint 0; npm test 0 (47 files, 194 tests); npm run build 0.

## NOT run or NOT testable here (Linux container)
- Windows: fsync/rename durability (Windows rename has no write-through flag without unsafe code), Windows build and installer, the desktop UI walk-through (F8 error, restore tick, MRP warning bar).
- Full-scale perf run (`TZ_PERF_FULL=1`): verifier with the new control totals not re-timed at 100k bills.
- GitHub CI result: pending at write time.

## Limits and risks
- EA-06 covers writing the backup; restore still reads the whole backup into memory.
- EA-20 `rollback_last` is a tested core function only; no screen or command calls it; migrations 5.2.0 to 5.2.3 are refused (would destroy data).
- EA-17 guard check is a source-text check (td_ctx / require_user / require_owner), not a type-level proof; 13 pre-login commands are listed with reasons.
- EA-35 threshold 20 % is a new constant (DECISIONS); EA-07 request id length is bytes in Rust and UTF-16 units in the mock (same for the UUIDs the screen sends).

## Patch
`audit/enterprise-fixes.patch` = commits eb87cbb..11ee29d (17 commits on cfb0e2f), SHA-256 `eb2a0daa2379229f4957cdb8dc1578c801189cac9c1139cf1d7fe89e7187f2ec`. The commit that adds the patch and this section is not inside the patch.
