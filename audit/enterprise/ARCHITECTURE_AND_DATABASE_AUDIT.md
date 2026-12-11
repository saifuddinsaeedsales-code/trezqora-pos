# Architecture and Database Audit

Audit base: `main` at `cfb0e2f`. Read-only. Rating and status words as in `SECURITY_AND_ACCESS_CONTROL_AUDIT.md`.

## 1. Summary

| Area | Rating | Severity of worst gap |
|---|---|---|
| A. Modular architecture, separation of concerns | PASS | LOW |
| A. Single source of truth, data ownership | PASS | LOW |
| A. Scalability and maintainability | PARTIAL | MEDIUM |
| A. Offline-first | PASS | - |
| A. Multi-user / multi-branch readiness | PARTIAL (multi-user) / OUT OF SCOPE (multi-branch) | MEDIUM |
| A. Dependency management | PARTIAL | MEDIUM |
| A. Error handling and recovery | PARTIAL | LOW |
| B. Transaction safety, atomic operations | PASS | LOW |
| B. SQLite / SQLCipher implementation | PASS | LOW |
| B. Foreign keys and constraints | PASS | LOW |
| B. Migration safety and rollback | PARTIAL | LOW |
| B. Concurrent access | PASS (one PC) / UNVERIFIED (two PCs) | LOW |
| B. Corruption prevention | PARTIAL | MEDIUM |
| B. Backup/restore integrity, DR readiness | see `BACKUP_AND_DISASTER_RECOVERY_AUDIT.md` | MEDIUM |
| Speed at 100,000 medicines | PASS for counter actions; PARTIAL overall | MEDIUM |

## 2. Shape of the system (facts)

- **Two Rust crates** (`src-tauri/Cargo.toml` workspace):
  - `trezqora-core` (`src-tauri/core`): all business rules, database, crypto, licensing, sync. No Tauri dependency. `#![forbid(unsafe_code)]`. About 19,700 non-test lines.
  - `trezqora-app` (`src-tauri/src`): thin Tauri v2 shell; 134 commands that check the session and call the core; workers for backup and LAN.
- **Frontend** (`src/`): React 19, TypeScript strict, Vite, Tailwind, Zustand. About 5,100 lines of screens. It calls Rust through `invoke` only (`src/lib/invoke.ts`); in a plain browser it uses a DEMO mock that is not in the desktop bundle (DECISIONS line 88).
- **Data:** one SQLCipher database per PC (`trezqora.db`), keyring file beside it, external anchors in ProgramData and HKCU (Blueprint 1.6).
- **Multi-counter:** star topology over the shop LAN; each PC has its own full database; secondaries push their outbox to the primary and pull (DECISIONS line 79).

## 3. Enterprise architecture

### 3.1 Modularity and separation of concerns (PASS)
- One core module per business area (`pos.rs`, `custret.rs`, `grn.rs`, `po.rs`, `returns.rs`, `finance.rs`, `shift.rs`, `inventory.rs`, `reports.rs`, `verifier.rs`, `sync.rs`, ...). Shared services: `db::posting` gate, `chain`, `stock::append_movement`, `ledger::append`, `audit::log`, `perms`.
- The UI never decides money, stock or rights (10 Dec gap report P1 table; re-checked for `pos.rs` quote/post).
- **Limit:** the core is one crate with one `CoreContext` that owns the single connection; modules call each other directly. Fine at this size.

### 3.2 Single source of truth and data ownership (PASS)
- `schema.sql` (v5.2.0) + numbered migrations are the data model; `schema_migrations` records versions (`core/src/migrations.rs:23-76`).
- Master data is authored on the primary counter only; a secondary's master rows are ignored and logged `LAN_SYNC_IGNORED` (DECISIONS line 79). Transactions are owned by the counter that posted them (per-counter id ranges and chains, Blueprint 1.2, 1.4).
- Caches (`remaining_ea`, party balances, `returned_ea`) are always written in the same transaction as their source rows and reconciled by the verifier.

### 3.3 Scalability and maintainability (PARTIAL, MEDIUM)
- Scale proven for one shop: 100,000 medicines, 200,000 batches, 100,000 invoices (section 9).
- **Design limit:** every command, including LAN requests from the second counter, goes through one `Mutex<Inner>` and one SQLite connection (`src-tauri/src/state.rs:21-35`). Heavy work was moved off the lock in R0 (backup, verifier, Auto-PO), but `chain_health` still runs on it (**EA-03**).
- Maintainability is helped by short focused modules, typed errors and DECISIONS cross-references; hurt by very large screen files (`Ts01.tsx` 744 lines) and the duplicated DEMO mock (**EA-37**).

### 3.4 Offline-first (PASS)
- No HTTP client crate in the dependency list (`src-tauri/core/Cargo.toml`, `src-tauri/Cargo.toml`); axum/tokio serve only the shop LAN. Licence check is offline Ed25519 (`core/src/license.rs`). FBR transport is `NotConfigured` and never blocks a sale (DECISIONS line 74). Printing runs after commit on a background thread (`src-tauri/src/commands.rs:825-837`).
- A secondary sells from its own database when the primary is down (Blueprint 1.7).

### 3.5 Multi-user and multi-branch (PARTIAL / OUT OF SCOPE)
- Multi-user on one PC: sign-in per user, per-user shifts, Lock Shield. **EA-08**: several users can have open shifts on the same PC at once.
- Two counters: built and tested in code (pairing, sync, quarantine); **two real PCs UNVERIFIED**. Customer-credit limits are best-effort across counters until sync (Blueprint 1.7).
- Multi-branch / cloud sync: **OUT OF SCOPE BY DECISION** (Blueprint section 8 non-goal). Business impact: a pharmacy chain cannot use one TREZQORA installation across branches; each branch is a separate shop with no consolidated reporting.

### 3.6 Dependency management (PARTIAL, MEDIUM)
- 495 crates in `src-tauri/Cargo.lock`; 113 npm packages in `package-lock.json`. Exact pins for sensitive crates (`icu_normalizer =2.4.0`, `printers =2.3.0`, `winreg =0.56.0`, `spake2 =0.5.0-pre.0`). Toolchain pinned (`rust-toolchain.toml`, 1.97.0).
- Every new crate has a DECISIONS line (Blueprint 1.10 rule) except the CI `cargo audit` exception **RUSTSEC-2026-0543** (**EA-15**).
- Blueprint stack names `@tanstack/react-virtual`, Radix and `genpdf`; they are not used (lists are capped instead, a built-in PDF writer is used). Not a defect; the Blueprint text is out of date on this point.

### 3.7 Error handling and recovery (PARTIAL, LOW)
- One `CoreError` enum (`core/src/error.rs:5`); commands turn it into a message; the UI maps known messages to the field to fix (`errorTarget` in `Ts01.tsx`).
- Posting failures roll back the whole SAVEPOINT (`core/src/db.rs:88-125`).
- **EA-04** mutex poisoning (LOW); **EA-36** interrupted restore (LOW).

## 4. Database transaction safety and atomic operations (PASS)

- `db::atomic` opens `SAVEPOINT tz_atomic`, runs the work, and either releases or rolls back (`core/src/db.rs:88-103`). `db::posting` adds the posting guard before and `clock::record_tx` after, inside the same savepoint (`db.rs:109-125`).
- A sale writes invoice, lines, payments, movements, batch cache, narcotics rows, ledger row, refill rows, FBR queue row, audit row and draft deletion in that one savepoint (`core/src/pos.rs:630-915`), then re-computes the line digest from the stored rows and rolls back on any difference (`pos.rs:888-893`).
- PIN checks that must survive a rollback run in their own step (`keep_on_err`, DECISIONS line 18).
- Tested: atomic rollback on failure (`tests_stage4`), refusal paths roll back with no partial rows (`tests_audit`).

## 5. SQLite / SQLCipher implementation (PASS)

- `PRAGMA key` with a raw 32-byte hex key, then a read of `sqlite_master` to detect a wrong key (`core/src/db.rs:11-19`).
- `journal_mode = WAL`, `synchronous = FULL`, `foreign_keys = ON`, `temp_store = MEMORY`, `mmap_size = 268435456`, `cache_size = -64000`, `busy_timeout = 5000` (`db.rs:21-33`). `synchronous = FULL` is the right choice for "a printed receipt must never refer to a lost sale" (DECISIONS line 2).
- Read-only second connections for backup/verifier/Auto-PO use `SQLITE_OPEN_READ_ONLY` and `query_only` (`db.rs:59-86`).
- `rusqlite 0.43` with `bundled-sqlcipher-vendored-openssl`: SQLCipher and OpenSSL are compiled in, so the shop PC needs no system library.
- Note: with `mmap_size` 256 MB on each connection, a backup or verifier connection maps the file again. Combined with EA-06 this raises memory use on a 4 GB PC (section 9).

## 6. Foreign keys and constraints (PASS)

- 94 `REFERENCES` clauses in `schema.sql`; `foreign_keys = ON` on every connection that writes.
- 134 `CHECK` constraints, including invoice arithmetic, non-negative money, allowed enums, `returned_ea <= sold_ea`, GLOB date formats, one OPEN shift per cashier/counter (`schema.sql:692`).
- Immutability triggers on every posted table (see Financial audit A.3) plus migration 0008 guards.
- **EA-39 (LOW).** `stock_movements.ref_number`, `party_ledger_entries.ref_number` and `narcotics_register.ref_number` are text references; `party_ledger_entries.party_id` and `ledger_vouchers.party_id` have no FK (polymorphic customer/supplier). Rust is the only writer. A DB-level FK is not possible for polymorphic ids without schema change; the A4 reconciliation test covers documents vs movements.

## 7. Migration safety and rollback (PARTIAL, LOW)

- **Good.** Baseline + 8 additive migrations (`core/src/migrations.rs:23-76`). Before upgrading an existing DB: WAL checkpoint, file copy, open with the key, `PRAGMA quick_check`, size compare; any failure stops the upgrade (`migrations.rs:103-107`; `app.rs:611-624`). Each migration is one transaction (`migrations.rs:109-117`). Upgrades were tested on fresh and upgraded databases (DECISIONS lines 80, 94, 175).
- **EA-20 (LOW).** No automated "down" migration. Rollback is a manual SQL recipe in each migration header and `docs/R0-R1-RUNBOOK.md`, or putting back the `premigrate-<stamp>` copy by hand.
- **EA-19 (LOW).** The runner applies what is missing but never refuses a database that has versions it does not know (`migrations.rs:92-101`). An older app installed over a newer database, or a backup made by a newer version restored with an older one, would open and run against a schema it does not expect.
- Several pending migrations commit one by one; a crash between them leaves a valid intermediate version, which the next start continues. Acceptable.

## 8. Concurrency and corruption prevention

- **One PC (PASS).** One writer connection behind one mutex; read-only connections in WAL never block it. Test `r0_auto_po_frozen_mid_read_never_blocks_billing` proves a frozen Auto-PO read does not block 20 sales (DECISIONS line 148; passed).
- **Two PCs (UNVERIFIED on hardware).** Per-counter id ranges and chains avoid write conflicts; rows that break a constraint are held in quarantine rather than lost (DECISIONS lines 92-93, 175). Convergence tests passed in code.
- **Corruption prevention (PARTIAL, MEDIUM).** SQLite with WAL and FULL sync is robust. The weak points are outside SQLite: keyring, backup and anchor files are written without a flush (**EA-05**), and an interrupted restore is not detected (**EA-36**). No `PRAGMA integrity_check` runs on a schedule on the live database; it runs on backups and before restore (`backup.rs:562`, `restore.rs:150`). The verifier checks business consistency, not page-level integrity.

## 9. Speed at 100,000 medicines (measured)

**How measured.** `TZ_PERF_FULL=1 cargo test --release -p trezqora-core --lib perf_scale -- --nocapture --test-threads=1` (exit 0) and the ignored Blueprint section 0 benchmarks (exit 0). Machine: this Linux container, 4 vCPU Intel Xeon 2.3 GHz, 15 GB RAM, SSD-backed storage. **Not** the Owner's Windows PC and not a 4 GB machine, so these numbers are a best case.

**Data:** 100,000 medicines (1.0 s to load), 200,000 batches through real GRNs (39 s), 100,000 invoices through real `post_sale` (213 s). The database file was 256 MB (`trezqora.db`, observed while the test ran); the backup file was the same size. Peak resident memory of the test process was about 0.87 GB (includes the 256 MB memory map and the test's own data).

| Action | p95 ms | Audit target | Blueprint section 0 target | Verdict |
|---|---|---|---|---|
| Add line: quote of a 5-line bill | 0.64 | < 100 | - | PASS |
| Scan to priced line (benchmark) | 0.069 | < 100 | <= 5 | PASS |
| Barcode lookup (in-memory index) | 0.001 | - | < 0.5 | PASS |
| Search: TD01 text, 20 hits | 50.9 | < 150 | <= 50 (at 50,000 SKUs) | PASS vs audit; at the Blueprint limit (with 2x the SKUs) |
| Search: generic name picker | 14.7 | < 150 | <= 50 | PASS |
| FTS prefix search, 50,000 SKUs (benchmark) | 2.66 | < 150 | <= 50 | PASS |
| Post a 3-line cash bill (quote + post) | 3.4 | < 1,000 | - | PASS |
| Ctrl+S (10 lines) to print job (benchmark) | 4.3 | < 1,000 | <= 300 | PASS |
| GRN, 20 lines | 69 | - | - | PASS |
| Start: `open_app` (keyring, licence, clock, migrations check, index) | 273 | < 5,000 | <= 3,000 cold start | PARTIAL: excludes the Windows PowerShell hardware probe and WebView start-up; full cold start **UNVERIFIED** |
| TS04 invoice list (today / all dates) | 2.8 / 2.0 | < 3,000 | - | PASS |
| TF04 sales report, 365 days | 611 | < 3,000 | - | PASS (slowest report) |
| Dashboard | 33 | < 3,000 | - | PASS |
| TI01 stock radar, all | 212 | < 3,000 | - | PASS |
| TI01 expiry radar 90 days / dead stock 90 days | 13 / 142 | < 3,000 | - | PASS |
| Shift close | not measured at scale | < 3,000 | - | UNVERIFIED (functional tests pass; not timed with 100k invoices) |
| Backup: under the lock (prepare + finish) | 2 + 119 | - | - | PASS (counter is blocked about 0.12 s) |
| Backup: snapshot + write (off the lock) | 2,761 | - | - | PASS (does not block selling) |
| Full verifier (off the lock) | 15,636 | (Owner check) | - | Acceptable off the lock; the same chain walk **on** the lock is EA-03 |

**Conclusions.**
- Every counter action is far inside both the audit targets and the Blueprint targets on this machine.
- The one Blueprint target at its limit is TD01 text search (50.9 ms p95), measured with twice the Blueprint's 50,000 SKUs.
- Cold start on Windows and shift close at scale were not measured: UNVERIFIED.
- A 4 GB Windows PC with a hard disk (not SSD) can be several times slower; the Owner must re-run the same test on the pilot PC (the command is in `tests_perf_scale.rs:5-6`).

## 10. Half-built or unused parts

| Item | Evidence | Impact |
|---|---|---|
| `supplier_payment_allocations` table never written | grep, DECISIONS lines 69, 184 | No supplier ageing (EA-11) |
| `cloud_credentials_enc` column never used; cloud layer 4 not built | `schema.sql:50`; DECISIONS line 136 | EA-16 |
| `QUARANTINE`, `EXPIRED_BLOCKED` batch statuses never set | grep in non-test code | EA-12 |
| FBR connector | compile-time `false` (`core/src/test_seams.rs:15-19`); DECISIONS line 162 | OUT OF SCOPE BY DECISION for launch; a Tier-1 retailer cannot use the product for FBR integration |
| `vendor` feature for `tools/trezqora-keygen` | `core/Cargo.toml` `[features] vendor`; `.gitignore` names `tools/trezqora-keygen`; the folder does not exist | Superseded by the offline console (DECISIONS line 163); dead configuration |
| LAN quarantine resolution | view-only (DECISIONS line 92) | Held rows need a later feature |
| LD-4 migration plan file | named in `CLAUDE.md` and DECISIONS line 145; `audit/R0_R1_LD4_MIGRATION_PLAN.md` is not in the repository | EA-32 (documentation gap) |
| Performance CI job | DECISIONS line 63 "not added yet" | Speed regressions are not caught automatically |
| F9 day close | plan only (`docs/F9_DAY_CLOSE_PLAN.md`) | EA-02 |
| R3 | "not defined anywhere in this repo" (CLAUDE.md) | Roadmap item without a definition |
