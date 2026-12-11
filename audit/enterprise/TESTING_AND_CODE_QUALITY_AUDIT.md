# Testing and Code Quality Audit

Audit base: `main` at `cfb0e2f`. Read-only. Every command below was run by me in this Linux container on 11 Dec 2026 unless marked otherwise. Logs stayed in my scratch folder; only exit codes and counts are copied here.

## 1. Gate results

| # | Command | Exit | Result |
|---|---|---|---|
| 1 | `cargo fmt --all -- --check` (src-tauri) | **0** | clean |
| 2 | `cargo clippy --all-targets -- -D warnings` (whole workspace) | **101** | **build failure, not a lint failure**: `gdk-sys` needs the GTK `gdk-3.0` system library for the Tauri app crate on Linux. Installing system packages is outside the audit rules. |
| 3 | `cargo test --no-fail-fast` (whole workspace) | **101** | same build failure of the app crate |
| 4 | `cargo clippy -p trezqora-core --all-targets -- -D warnings` | **0** | no warnings in the core crate and its tests |
| 5 | `cargo test -p trezqora-core --no-fail-fast` | **0** | lib: 300 passed, 0 failed, 8 ignored; `tests/r2b0_pkr_baseline.rs`: 9 passed, 0 failed, 3 ignored; doc-tests 0 |
| 6 | `npm ci --ignore-scripts` | **0** | locked dependencies only |
| 7 | `npm run lint` (`tsc --noEmit`) | **0** | |
| 8 | `npm test` (vitest) | **0** | 44 files, 186 tests passed |
| 9 | `npm run build` | **0** | `tsc` + Vite; main chunk 473 kB (136 kB gzip) |
| 10 | `npm audit --omit=dev --audit-level=high` | **0** | 0 vulnerabilities |
| 11 | `TZ_PERF_FULL=1 cargo test --release -p trezqora-core --lib perf_scale -- --nocapture --test-threads=1` | **0** | 2 passed; 100,000 medicines / 200,000 batches / 100,000 invoices; timings in `ARCHITECTURE_AND_DATABASE_AUDIT.md` section 9 |
| 12 | `cargo test --release -p trezqora-core --lib -- --ignored perf_section0_targets perf_fts_prefix_search_50k_skus perf_index_lookup_under_half_millisecond` | **0** | 3 passed; Blueprint section 0 benchmarks; numbers in the Architecture file section 9 |

**External evidence (not run by me).** GitHub check runs for `cfb0e2f` (read through the GitHub API): "Verify (lint, test, frontend build)" on `windows-latest` = **success**; "Dependency audit" = **success**; "Build Windows installer (NSIS)", which includes the install-run-uninstall smoke check, = **success** (read again after my runs). Previous main commits show success.

**Not run:** the 14 tests inside the Tauri app crate (`src-tauri/src/lan_net.rs` 6, `single_instance.rs` 4, `state.rs` 3, `tv_cmd.rs` 1) because the crate does not build here; `cargo audit`; coverage; mutation testing; any Windows, printer, USB or two-PC test.

`pkr_golden.txt`: not modified; the golden test inside `r2b0_pkr_baseline` passed.

## 2. Test inventory

- **Rust:** 335 `#[test]` functions (321 in the core crate incl. `tests/`, 14 in the app crate). About 17,000 lines of test code against about 19,700 lines of non-test core code (rough line counts).
- **Kinds of Rust tests:**
  - Unit tests of pure rules (money, dose calculator, GS1 parsing, normalisation, retention plan).
  - Integration tests through the real core functions on a real encrypted SQLite database (`tests_stage2` ... `tests_stage6`, `tests_e2e`, `tests_reconcile`).
  - Red-team style tests: tamper detection (edit, delete, reorder, wrong key), trigger refusals (`tests_f8_triggers`), clock rollback (`tests_m2_clock`), restore rollback (`tests_m3_restore`), new-PC restore, LAN replay and wrong-code pairing.
  - A source-scan test that fails if a posting path bypasses the guard (`b1_no_posting_path_bypasses_the_guard`).
  - A deterministic concurrency test (Auto-PO frozen mid-read while 20 sales post; DECISIONS line 148).
  - Golden-file test for PKR receipts (`pkr_golden.txt`).
- **Ignored (11), with reasons printed:** 7 performance benchmarks "run on a reference machine, not on shared CI"; 1 Auto-PO concurrency benchmark; 3 R2-B / R2-C target tests that are "red today by design" because those features are on hold.
- **TypeScript:** 44 vitest files, 186 tests. 21 of the 44 files are `*.build.test.ts`, which read source files as text and check their shape (for example "this screen calls this API", "these two lists are equal"). The rest test pure helpers (`table.ts`, `omnibar.ts`, `draft.ts`, `idle.ts`, `reports.ts`, the DEMO mock).

## 3. Assessment by audit item

| Item | Rating | Severity | Notes |
|---|---|---|---|
| Rust code quality | PASS | LOW | Clippy clean with `-D warnings`; `#![forbid(unsafe_code)]` in core; only two `expect` calls in non-test code (`core/src/crypto.rs:19` HKDF length, `src-tauri/src/lib.rs:174` app start); no `unwrap` in non-test code; no floats; checked money arithmetic; one `CoreError` type. |
| React/TypeScript quality | PARTIAL | LOW | `strict: true`; no `any` in non-test code (grep); error boundary per module. Large screen files (`Ts01.tsx` 744 lines, `Tv01.tsx` 524). No component tests. |
| Frontend/backend boundary | PASS | - | UI sends intent, Rust decides; prices, permissions, FEFO, totals never computed in production UI except display-only helpers (10 Dec report P1 table, still true). |
| SQL quality | PASS | LOW | Parameterised queries everywhere I read (`params![]`); two `format!` SQL builders use constants, not user input (`inventory.rs:167` `LIMIT {MAX_ROWS}`; sync table names come from a fixed list). FTS5 prefix index; partial FEFO index. |
| Automated test coverage | PARTIAL | MEDIUM | Strong in the core; weak at the UI and IPC layer (EA-17). No coverage number (no coverage tool installed; adding one is a new dependency): UNVERIFIED. |
| Integration testing | PASS (core) / PARTIAL (app) | MEDIUM | End-to-end lifecycle tests exist in the core. The Tauri command layer (134 commands) has 14 tests and none of the permission checks in `commands.rs` are tested through IPC. |
| Mutation testing | UNVERIFIED | - | No mutation tool in the project; adding one (e.g. `cargo-mutants`) needs approval. |
| Regression protection | PASS | LOW | Golden file, red-first tests recorded per round, CI on Windows for every PR. Perf benchmarks are not in CI (Blueprint section 0 asks for a separate non-blocking job; DECISIONS line 63 "not added yet"). |
| Performance and responsiveness | PARTIAL | MEDIUM | See Architecture file section 9. |
| Memory and resource management | PARTIAL | MEDIUM | Backup holds the DB in memory ~3x (EA-06); `mmap_size` 256 MB per connection; `Zeroizing` for keys and PINs. |
| Error and edge-case handling | PARTIAL | LOW | Errors are typed and returned as text; posting failures roll back fully. A panic while the state mutex is held would poison it (EA-04); no panic path was found. |

## 4. Findings

### EA-17 Thin test layer above the core (MEDIUM, Confirmed)

- **Fact.** No React component or screen is rendered in any test (no testing library in `package.json`; 21 of 44 vitest files are text/shape checks of source files).
- **Fact.** The Tauri command layer, which does the session check for 134 commands (`src-tauri/src/commands.rs`, `tv_cmd.rs`, `settings_cmd.rs`), has no test that calls a command as a cashier and expects a refusal. The core functions underneath do check permissions and are tested; the command layer's own `require_owner` checks (for example `chain_health`, `run_backup_now`, `lan_status`) are not.
- **Business impact.** A future edit that drops a `require_owner` line in a command would pass every test. A screen that sends the wrong field name would pass every test and fail only in the shop.
- **Correction.** (a) A Rust test module in the app crate that builds `Inner` with a cashier session and calls each command function directly (no Tauri runtime needed for most). (b) A small set of rendered-screen tests for TS01 post, TS02 return and TF01 close. (b) needs a test library (new dev dependency: Owner approval).

### EA-04 State mutex poisoning would stop the app until restart (LOW, Partially verified)

- **Fact.** All commands share `AppState(Mutex<Inner>)` (`src-tauri/src/state.rs:35`). If any code panics while holding the guard, every later `lock()` returns "internal error: state is unavailable" (`src-tauri/src/commands.rs:39-41`) until the app restarts. A SAVEPOINT opened by `db::atomic` would also stay open on the shared connection (`core/src/db.rs:88-103`).
- **Likelihood.** Low: there is no `unwrap` in non-test code and arithmetic is checked. Third-party crates can still panic.
- **Correction.** Recover from a poisoned lock (`into_inner`) after rolling back any open SAVEPOINT, or wrap command bodies in `catch_unwind`. Small change.

### EA-03 "Verify hash chain" runs on the counter's lock (MEDIUM, Confirmed in code)

- **Fact.** `chain_health` calls `chain::verify_all` while holding the application mutex (`src-tauri/src/commands.rs:280-300`; `core/src/chain.rs:648-661`). It is reached from the Owner's "Verify hash chain" button on the front page and the Owner panel (`src/screens/Tx01.tsx:283`, `src/screens/Owner.tsx:32`).
- **Why it matters.** R0 moved the full verifier off the lock because it takes seconds on a large database (DECISIONS line 135; LAST_RUN: verifier 22.5 s at 100k scale). This second path was not moved. While it runs, every counter command on that PC waits, and so does the LAN server that serves the second counter.
- **Correction.** Run `chain_health` through the same prepare / off-lock / finish pattern as `tv_verify`, or remove it in favour of `tv_verify`.

## 5. Code-quality notes (no finding)

- Consistent module per business area in `core/src` (pos, custret, grn, returns, finance, shift, inventory, po, sync, verifier ...). One shared posting gate. Clear comments that cite Blueprint and DECISIONS lines.
- Hand-written ESC/POS and PDF writers avoid extra crates; non-ASCII prints as `?` in PDFs (DECISIONS line 34), acceptable for English-only output.
- `rusqlite` with bundled SQLCipher and vendored OpenSSL: one native build, no system SQLite surprises.

## 6. What the Owner should know

- The core is unusually well tested for a product of this size, and I could reproduce the project's own claims (309 core tests pass, clippy clean).
- The parts that are *not* covered by tests are the parts closest to the user: screens and the Tauri command wrapper. They are the most likely place for a pilot bug.
- Windows-only behaviour (printing, registry, machine ID, installer, two PCs) is covered only by the GitHub Windows CI build and the installer smoke check, not by functional tests.
