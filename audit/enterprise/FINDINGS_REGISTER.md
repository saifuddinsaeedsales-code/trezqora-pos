# Findings Register

Audit base: `main` at `cfb0e2f` (11 Dec 2026). Independent, read-only. No source code changed.
**Status:** Confirmed = read in code and/or proven by a command I ran. Partially verified = read in code, effect not reproduced. Unverified = needs Windows, hardware, two PCs or a regulator.
**OOS** = OUT OF SCOPE BY DECISION: explained, not counted in the defect score.
No CRITICAL finding was found: nothing lets a cashier change money or posted records without a trace, and no posted record can be silently lost through the app.

## 1. Register

| ID | Sev | Status | Area | Finding (short) | Evidence | Practical correction | Owner decision? |
|---|---|---|---|---|---|---|---|
| EA-01 | HIGH | Confirmed | Security | Daily DB key is derived from hardware IDs any local user can read; key file sits beside the DB; method is public (repo public). A stolen PC exposes patient CNIC/phone (narcotics) and business data. | `core/src/keyring.rs:64-68`, `:168-176`; `core/src/app.rs:493-498`; DECISIONS line 141 | Wrap with Windows DPAPI (approved `windows` crate) or require BitLocker | Yes (locked decision 1.9) |
| EA-02 | HIGH | Confirmed | Finance / principles | No day or period close; past days can change (late LAN sync, timezone re-cut); no frozen daily figure. | grep (no day close); `docs/F9_DAY_CLOSE_PLAN.md`; DECISIONS lines 145, 178 | Approve and build F9 | Yes (plan waits) |
| EA-03 | MEDIUM | Confirmed (code) | Performance | "Verify hash chain" (`chain_health`) walks every chain while holding the app lock; counter and LAN wait. Full verifier took 15.6 s at 100k scale. | `src-tauri/src/commands.rs:280-300`; `core/src/chain.rs:648-661`; `src/screens/Tx01.tsx:283` | Run it off the lock like `tv_verify`, or remove it | No |
| EA-04 | LOW | Partially verified | Resilience | A panic while holding the state mutex poisons it; every later command fails until restart; open SAVEPOINT left. | `src-tauri/src/state.rs:35`; `commands.rs:39-41`; `core/src/db.rs:88-103` | Recover poisoned lock after rollback, or `catch_unwind` | No |
| EA-05 | MEDIUM | Partially verified | Backup / DB | Backup, keyring and anchor files written without `fsync`; read-back can come from cache; keyring loss after a power cut needs a restore (possible data loss up to 2 h). | `core/src/backup.rs:105-120`; `core/src/keyring.rs:168-172`; `core/src/anchor.rs:46-51` | `sync_all` before rename; keep `keyring.json.bak` | No |
| EA-05b | LOW | Confirmed | Backup | Backup container has no own MAC; relies on SQLCipher page HMAC + integrity check + verifier. | `backup.rs:44-69` | None needed; note only | No |
| EA-06 | MEDIUM | Partially verified | Resources | Backup holds the DB in memory about 3 times; DB was 256 MB at 100k scale; target PC has 4 GB. | `backup.rs:79-102`, `:44-53`, `:111`; measured DB size | Stream the container in chunks | No |
| EA-07 | LOW | Partially verified | Finance | No server-side idempotency on `post_sale`; double post prevented only by a UI flag. | `core/src/pos.rs:622-628`; `src/screens/Ts01.tsx:259-264` | Client request id stored with the invoice; refuse repeats | No |
| EA-08 | MEDIUM | Confirmed | Cash control / SoD | Several users can have OPEN shifts on the same PC (shared drawer); blind closing cannot reconcile a shared drawer. | `schema.sql:692` | One OPEN shift per counter, or a hand-over close | Yes (Stage 4 rule) |
| EA-09 | MEDIUM | Confirmed | Exception mgmt | No Owner force-close of an abandoned shift; stale shift blocks timezone change and leaves cash unreconciled. | `core/src/shift.rs:46-48`; DECISIONS line 145 | Owner "close on behalf" with PIN + audit | Yes (new feature) |
| EA-10 | MEDIUM | Confirmed | Purchasing | Supplier invoice number optional and not checked for duplicates; same bill can be received twice; no amount match. | `core/src/grn.rs:347`; `schema.sql` `grns` | Require number on paid GRNs; refuse repeats per supplier (Owner override) | Yes (changes GRN rule) |
| EA-11 | MEDIUM | Confirmed | AP | `supplier_payment_allocations` never written: payments not matched to bills, no supplier ageing. | grep; DECISIONS lines 69, 184 | Allocate SPV to GRNs (FIFO default) | Yes (new feature) |
| EA-12 | MEDIUM | Confirmed | Inventory | No batch hold/release: `QUARANTINE`/`EXPIRED_BLOCKED` never set; recall cannot be reversed. | `schema.sql` `stock_batches` CHECK; `core/src/returns.rs:632`; `migrations/0008...:56-60` | Chained hold/release and recall-release documents | Yes (new feature) |
| EA-13 | LOW | Confirmed / regulatory Unverified | Tax | No input tax, discount or invoice total on purchases; tax reports are output-only. | `schema.sql` `grn_items`, `grns` | Confirm need with tax adviser; add columns if needed | Yes |
| EA-14 | MEDIUM | Confirmed | Continuity | After restore on a new PC, selling waits for a vendor rehost licence; no grace. | `src-tauri/src/state.rs:103-108`; Blueprint 1.6 | Signed one-time emergency grace, or pre-issued backup licence | Yes (licensing decision) |
| EA-15 | MEDIUM | Confirmed | Supply chain / change mgmt | CI ignores `RUSTSEC-2026-0543` with no DECISIONS entry, and a stale ignore for fixed `RUSTSEC-2026-0620`. | `.github/workflows/ci.yml:82`; DECISIONS line 33; `Cargo.lock` | Remove stale ignore; record or remove 0543 | Yes (security exception) |
| EA-16 | MEDIUM | Confirmed | Backup | No cloud backup (Blueprint 1.9 layer 4) and no Google Drive / OneDrive integration; only a synced-folder path. | `schema.sql:50` unused; DECISIONS line 136 | Document/test synced-folder method now; connector later | Yes (cost/dependency) |
| EA-17 | MEDIUM | Confirmed | Testing | No rendered UI tests; 21/44 vitest files are source-shape checks; command-layer permission checks untested via IPC. | `package.json`; `src/lib/*.build.test.ts`; `src-tauri/src/commands.rs` | Command-layer tests in Rust; a few screen tests (needs dev dependency) | Partly (dev dependency) |
| EA-18 | LOW | Confirmed | Security | Anchor HMAC key is a program constant (forgeable, repo public); some MAC compares are not constant-time (local only). Documented as deterrence. | `core/src/anchor.rs:39-44`, `:87`; `core/src/receipt.rs:39` | Constant-time compare; accept documented limit | No |
| EA-19 | LOW | Confirmed | Migrations | No refusal of a database newer than the app (downgrade). | `core/src/migrations.rs:90-101` | Refuse unknown versions with a clear message | No |
| EA-20 | LOW | Confirmed | Migrations | Rollback is manual (SQL in headers, runbook, premigrate copy). | migration headers; `docs/R0-R1-RUNBOOK.md` | Scripted, tested rollback for each migration | No |
| EA-21 | MEDIUM | Confirmed | SoD | Only OWNER and CASHIER; the Owner self-approves write-off, restore-with-rollback, credit limit; approvals are same-screen PIN only. | `schema.sql:76`; `core/src/perms.rs:7-52` | Manager role / second approver before multi-staff customers | Yes (new scope) |
| EA-22 | LOW | Confirmed | Audit trail | F8 line-cancel audit call errors are ignored by the screen. | `src/screens/Ts01.tsx:286`, `:301` | Show an error and keep the line if logging fails | No |
| EA-23 | MEDIUM | Confirmed / Unverified on PC | Performance | Speed targets differ between Blueprint section 0 and this audit; the repo's scale test asserts 200 ms only; cold start and shift close at scale not measured; no perf CI job. | `tests_perf_scale.rs:26-30`; Blueprint line 11; DECISIONS line 63 | Run the scale test on the pilot PC; add a non-blocking perf job | Yes (which targets apply) |
| EA-24 | LOW | Confirmed / regulatory Unverified | Pharmacy | A pack can be sold on its expiry date; no minimum remaining shelf life. | `core/src/pos.rs:205`; DECISIONS line 51 | Optional "do not sell within N days of expiry" setting | Yes |
| EA-25 | (OOS) | Confirmed | Accounting | No double-entry general ledger. Impact: no trial balance / P&L / balance sheet in-app. | `docs/BLUEPRINT.md:160`; DECISIONS line 104 | Accountant exports; integration later if wanted | Decision stands |
| EA-26 | (OOS) | Confirmed | Regulatory | No FBR connector; switch-on refused. Impact: Tier-1 retailers cannot use FBR integration. | DECISIONS line 162; `core/src/test_seams.rs:15-19` | Separate approved project | Decision stands |
| EA-27 | LOW | Confirmed | Security governance | Repository is public (GitHub API `private: false`). | GitHub API, 11 Dec 2026 | Make private (Owner) | Yes |
| EA-28 | LOW | Confirmed | Supply chain | Pre-release crypto crate `spake2 =0.5.0-pre.0`. | `src-tauri/core/Cargo.toml`; DECISIONS line 76 | Move to stable when released | No (documented) |
| EA-29 | LOW | Confirmed | Reconciliation | A2, A4, A6, A7 control totals exist only as tests on seeded data, not in the runtime verifier. | `core/src/tests_reconcile.rs`; `core/src/verifier.rs` | Add them to the verifier (read-only) | No |
| EA-30 | LOW | Confirmed | Security | Pre-login `restore_from_backup` works in any non-Ready state; protected by the recovery code; M3 comparison skipped when the live DB cannot open. | `src-tauri/src/tv_cmd.rs:304-316`; DECISIONS line 157 | Accept; show a stronger warning | No |
| EA-31 | LOW | Confirmed | Credit | Customer credit limit is best-effort across two counters until sync. | Blueprint 1.7 | Accept for two counters | No (documented) |
| EA-32 | LOW | Confirmed | Documentation | `audit/R0_R1_LD4_MIGRATION_PLAN.md` is named in CLAUDE.md/DECISIONS but missing; vendor console compatibility unchecked; R3 undefined. | `CLAUDE.md`; DECISIONS line 145 | Add the plan or correct the references | Yes |
| EA-33 | LOW | Confirmed | Authentication | 4-digit cashier PINs with a 60-minute lockout cap allow slow, endless guessing; no Owner alert. | `core/src/auth.rs:115-127`, `:143` | 6-digit minimum or lockout alert on TX01 | Yes (PIN rule) |
| EA-34 | LOW | Unverified | Regulatory | Only controlled drugs capture prescription details; no record of pharmacist on duty or prescription-only medicines. | `core/src/pos.rs:643-652` | Ask a DRAP / provincial reviewer | Yes |
| EA-35 | LOW | Confirmed | Master data | MRP typed on GRN has no sanity check against the last batch. | `core/src/grn.rs`; DECISIONS line 40 | Warn on large MRP change | No |
| EA-36 | LOW | Partially verified | DR | Power cut mid-restore shows the First-Time Wizard; leftovers not detected. | `core/src/restore.rs:361-378`; `core/src/app.rs:45-47` | Detect `.pre-restore-*` at boot | No |
| EA-37 | LOW | Confirmed | Maintainability | DEMO mock re-implements business rules (preview only). | `src/lib/mock.ts`; DECISIONS line 88 | Keep parity tests; or call a WASM build of the core later | No |
| EA-38 | LOW | Confirmed | UX consistency | Shared `DataTable` in 3 screens; about 30 tables hand-built; old amber `bg-warn` on the shell banner. | `src/screens/*.tsx`; `src/screens/Shell.tsx:95`; DECISIONS lines 145, 185 | Move lists to `DataTable` over time | Partly (amber token) |
| EA-39 | LOW | Confirmed | Traceability | Movements, party ledger and narcotics rows link to documents by text; polymorphic `party_id` has no FK. | `schema.sql` (those tables); 10 Dec report P2 | Keep A4 test; add runtime check (EA-29) | No |
| EA-40 | LOW | Confirmed | Configuration | Many business thresholds are constants (backup interval, radar days, Auto-PO windows, list caps). Some are locked on purpose. | `core/src/backup_sched.rs:13-17`; `inventory.rs`; `po.rs` | Decide which become Owner settings | Yes |
| EA-41 | MEDIUM | Unverified | UX | Professional UX, keyboard flow, validation messages and printing were not walked through in the real desktop app on Windows. | Tauri app not buildable here | Owner's Windows checklist (roadmap item 7) | No |

## 2. Counts (defect findings only, OOS excluded)

| Severity | Count | IDs |
|---|---|---|
| CRITICAL | 0 | - |
| HIGH | 2 | EA-01, EA-02 |
| MEDIUM | 15 | EA-03, 05, 06, 08, 09, 10, 11, 12, 14, 15, 16, 17, 21, 23, 41 |
| LOW | 23 | EA-04, 05b, 07, 13, 18, 19, 20, 22, 24, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40 |
| OOS | 2 | EA-25, EA-26 |


## 3. Earlier findings re-checked against current code

| Earlier finding (10 Dec gap report) | Today | Evidence |
|---|---|---|
| M1 cashier cash expense, no cap | **Fixed** | `tests_m1_expense.rs` passed; DECISIONS line 155 |
| M2 in-session back-dating < 24 h | **Fixed** (WARNING + one audit row; no posting before shift open) | `tests_m2_clock.rs` passed; `core/src/shift.rs:52-60` |
| M3 restore drops posted records silently | **Fixed** | `tests_m3_restore.rs` passed; `core/src/restore.rs:644-674` |
| M4 no before/after in master logs | **Fixed** | `tests_m4_audit.rs` passed |
| P1 tax mode in two places | **Fixed** (C2 check) | `r2b0_pkr_baseline` target test passes; DECISIONS line 168 |
| F1-F4 self-approval paths | **Fixed** | `tests_f1_*`, `tests_f2_*`, `tests_f3_*`, `tests_f4_*` passed |
| F6/F7 duplicate lists, false comment | **Fixed** | vitest `denominations.build.test.ts`, `shopday.comment.build.test.ts` passed |
| F8 no DB guard on POs, counts, recalls | **Fixed** | migration 0008; `tests_f8_triggers.rs` passed |
| F9 day close | **Open** (plan only) | EA-02 |
| A1 returned_ea reconciliation | **Fixed** (runtime verifier) | `verifier.rs` `RETURNS` |
| A2-A7 control totals | **Tests only** | EA-29 |
| A5 vouchers outside closing | **Fixed** (report) | DECISIONS line 170 |
| SAP-grade item 7 new-PC restore | **Confirmed working in a simulated machine ID** | `tests_new_pc_restore.rs` passed; EA-14 remains |
