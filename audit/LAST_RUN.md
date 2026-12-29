# LAST RUN: Batch B item 11, EA-02 (F9 day close), PLAN ONLY, 29 Dec 2026

Branch `claude/ea02-day-close-plan` from main `1656c4e`. Plan commit `cb508df0e9d643822976b1aff3ded3e02012e036` (re-checks the code citations in `docs/F9_DAY_CLOSE_PLAN.md`, written 11 Dec 2026). Draft PR, not merged. **No code, table, migration or screen is added.**
Patch `audit/ea02-day-close-plan.patch` = origin/main..cb508df (1 commit, 1 file, +8 -7), SHA-256 `1585de702b28ed6f7e9b6340d74d6e7e5205d38799cb6cd3b8c303cb98e62a60` (`git apply --check` on main: ok).
Source: `claude/enterprise-audit` (PR #36, read only) EA-02 HIGH: "No day or period close; past days can change (late LAN sync, timezone re-cut); no frozen daily figure."
`pkr_golden.txt` SHA-256 `955e6ece0746b8deaa5f669be60c943376b7b7e1511c021555145a40f28768f0` (unchanged).
Note: EA-01 (PR #50) is not merged yet, so this branch does not contain it. The two branches change different files.

## What the code does today (checked 29 Dec 2026)

| Fact | file:line |
|---|---|
| A shift is the only close (open, blind close, expected cash) | `shift.rs:63`, `shift.rs:280`, `shift.rs:182` |
| EA-08: one OPEN shift per counter (any cashier) | `shift.rs:107`; schema index per cashier `schema.sql` `uq_one_open_shift` |
| Every posting goes through one savepoint with the guard | `db.rs:118` `posting` calls `guard::on_posting` (`guard.rs:49`); `tests_audit.rs:198` `b1_no_posting_path_bypasses_the_guard` |
| Shop day = shop-local date of a UTC time | `expiry.rs:96` `local_date`; reports `reports.rs:44` `utc_window`, `:53` `local_day` |
| Day totals the Owner already sees | `reports.rs:263` `sales_report`, `reports.rs:418` `vouchers_outside_closing` |
| Shop-wide Owner writes only on the primary counter | `perms.rs:49` `owner_write`; `app.rs:272` (`is_primary`) |
| LAN pull cursor per remote counter (time of last pull) | `schema.sql:687` `lan_sync_cursor`; `sync.rs:854`, `:864` |
| Late or bad sync rows are held, not lost | `sync.rs:631` (quarantine), `sync.rs:793` `quarantine_list` |
| Timezone change refused while a shift is open | `settings.rs:427` |
| Immutability triggers for chained tables | `migrations/0008_immutability_guards.sql` |
| No day-level record exists | `grep -rn day_close src-tauri` finds nothing |

## Design (for approval; nothing built)

1. **Two new chained, append-only tables** (additive migration `0012_day_close.sql` with a `down` file; no existing table or enum changes):
   - `day_closes`: `shop_date`, `timezone` used to cut it, counter, Owner id, frozen totals in paisa (sales, returns, net cash, card/other, tax, Customer Credit given and received, vouchers inside and outside shift closings, variance sum), shift count, `shifts_digest` (SHA-256 of the covered shift ids and their closing rows), `created_at` from Rust, hash-chain fields.
   - `day_reopens`: `shop_date`, Owner id, reason (at least 10 characters), `created_at`, hash-chain fields.
   - BEFORE UPDATE / DELETE triggers like `0008_immutability_guards.sql`. A day is closed when its latest `day_closes` row is newer than its latest `day_reopens` row.
2. **Close day** (new core `dayclose::close`, one Tauri command that re-checks the Owner role and Owner PIN in Rust, audit-logged, primary counter only). Refused when:
   - the date is today or later in the shop timezone;
   - any shift that has a posting on that date is still OPEN on any counter;
   - any paired counter's `lan_sync_cursor.updated_at` is earlier than the end of that date (question 4);
   - the previous day is open, unless the Owner closes the earlier days in the same action (no gaps).
   Totals come from the same report functions (`sales_report`, `vouchers_outside_closing`, `shift::expected_for`), so the frozen figure equals what TF04 showed.
3. **Refuse postings into a closed day**: one check inside `guard::on_posting` (`guard.rs:49`), so every posting kind gets it through `db::posting` and the B1 test keeps proving no path skips it. The posting date is `local_date(now)`. With a correct clock this is today and never closed, so selling, printing and returns of today are never blocked; it stops only a PC whose clock is set back into a closed day (adds to the M2 checks). One indexed lookup by `shop_date`.
4. **LAN**: the two tables sync like other chained tables, so every counter refuses back-dated postings. A row from another counter whose shop date is closed is put in quarantine (`sync.rs:631`) with the reason "closed day" and listed for the Owner (reopen and accept, or post a correction today).
5. **Reopen day** (Owner PIN, reason, audit-logged, primary only): writes `day_reopens`; the day accepts postings dated into it again; the Owner closes it again and the new `day_closes` row counts. Reports show every close and reopen in order. Nothing is edited or deleted.
6. **Reports**: a closed day shows "Closed by the Owner at <time>" and its frozen totals. If the live totals for that date differ (only possible after a reopen, or a timezone change), the report shows both figures and the difference.
7. **Timezone**: today's rule stays (refused while a shift is open). Proposed addition: each `day_closes` row stores its timezone, so the frozen figure never re-cuts; after a change the report says "closed in <old zone>".
8. **Reminder, not a block** (question 3): a banner for the Owner when yesterday is not closed; selling is never stopped by a missing close.
9. **UI**: one TF screen tab "Day close" (Capsule theme, no icons, no amber, English), the user-facing term "Customer Credit".

## Tests to write first (after approval)

1. Close is refused: date today/future; an OPEN shift on that date (any counter); a counter not synced past the date; a gap; non-Owner; wrong Owner PIN (audit row each time).
2. Frozen totals equal `sales_report` + `vouchers_outside_closing` for the same date, including a shift that crosses midnight (question 2).
3. Every posting kind (sale, return, GRN, supplier return, CRV/SPV, expense, write-off, cycle count) is refused on a clock set back into a closed day, and allowed today; B1 guard test still passes.
4. Update/delete on both tables is refused by the triggers; the verifier checks their chains.
5. Reopen then close again: both rows kept, the latest close counts; postings into the reopened day are allowed.
6. LAN: the close reaches a secondary, which then refuses back-dated postings; a late row into a closed day goes to quarantine, nothing is lost.
7. Timezone change after a close: frozen totals unchanged, report shows the old zone.
8. `pkr_golden.txt` byte-identical (the golden flow never closes a day).

## Open questions for the Owner (four)

1. **Design**: approve the design above (two chained tables, Owner + Owner PIN, primary counter only, check inside the posting guard, timezone stored with each close)?
2. **Shift across midnight**: a shift opened 22:00 and closed 02:00 holds bills of two dates. Each bill counts on its own date (as reports do now). May the earlier day be closed only after that shift is closed (proposed), or should the shift block neither day?
3. **Required or optional**: optional with an Owner reminder (proposed, selling never stops), or required (block the first sale of the day until yesterday is closed)?
4. **Unsynced counter**: may the Owner (Owner PIN, reason, audit-logged) mark a counter that was off as "not used that day" so the close can go ahead (late rows then go to quarantine), or must the close always wait for that counter to sync?

## Gates (final commit)

| Gate | Exit |
|---|---|
| `cargo fmt --all --check` | 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | 0 |
| `cargo test --workspace` | 0 (390 passed, 11 ignored; same as main) |
| `npm run lint` | 0 |
| `npm test` | 0 (57 files, 252 tests) |
| `npm run build` | 0 |

## NOT RUN

- No failing test was written: this item is a plan only (no behaviour changes), as the Batch B prompt says.
- The Tauri desktop app was not started.

# LAST RUN: Batch B item 9, EA-11 + reports (supplier payment matching, ageing, stock value, purchases, refills due), 18 Dec 2026

Branch `claude/ea11-reports` from main `19e5d2f` (PR #47 merged by the Owner). Code commit `4d3de1d79b55c45af9bf0457222d5636d8fa2e85`. Draft PR, not merged.
Patch `audit/ea11-reports.patch` = origin/main..4d3de1d (1 commit, 17 files, +1550 -19), SHA-256 `25b06472960090034cac0797349bae466043426f874e76a30fbbf7cfc01192ff` (`git apply --check` on main: ok).
Source: `claude/enterprise-audit` (PR #36, read only) EA-11 MEDIUM: `supplier_payment_allocations` (`schema.sql:659-665`) never written, so payments are not matched to bills and there is no supplier ageing (`DECISIONS.md` Stage 5 line "aging is not used yet"; `docflow.rs:225` "a payment has no linked documents"). Batch B adds: stock value, purchase report, Customer Credit ageing, refills due (`patient_refill_schedules`, `schema.sql:554`, written at `pos.rs:925` and never read).

## Design (no migration, no new dependency, no enum renamed)
- SPV matching: `finance.rs:260` calls `ageing::allocate_spv` inside the SPV posting transaction, before the voucher's own ledger row; it writes `supplier_payment_allocations` to the oldest open GRNs (FIFO default). LAN sync already carries that append-only table (`sync.rs:51,72`).
- One ageing rule (`ageing.rs:71` `fifo`, `match_party`): the party's ledger rows that raise its balance are the bills; GRN bills first take their allocations (an excess, e.g. two counters paying one GRN before a sync, moves on to the next bill); every other lowering row (credit notes, Customer Credit receipts, returns, any unallocated part) settles the oldest bills first; the rest is "Not matched". By construction each row total = ledger balance = cached balance.
- Reports (read-only, Rust re-checks the right): TF08 Supplier ageing (Owner), TF09 Customer Credit ageing (`tf_khata_recovery`), TI08 Stock value (Owner; sellable vs blocked, at cost and MRP), TP05 Purchases (Owner; GRNs except the opening import, plus credit notes), TS05 Refills due (`pos_sale`; within 0-60 days or up to 30 days late; dropped once the same phone buys the same medicine again). New tabs on the existing Reports screen, each with its own T-code; DataTable gives filter, totals and CSV.

## Evidence

| Finding | File:line | Test | RED (before the fix) | GREEN |
|---|---|---|---|---|
| EA-11 FIFO rule | `ageing.rs:71` | `tests_ea11_reports::fifo_matches_oldest_first_and_moves_over_allocation_to_the_next_bill` | `left: ([], 0) right: ([0, 20], 0)` (stub) | passed |
| EA-11 SPV matching + supplier ageing | `finance.rs:260`, `ageing.rs:215,292,327` | `supplier_payments_are_matched_to_the_oldest_open_grns_and_ageing_reconciles_to_the_ledger` | `left: [] right: [(1, 50000), (2, 10000)]` (no allocation rows) | passed |
| Customer Credit ageing | `ageing.rs:215` | `customer_credit_ageing_applies_receipts_and_returns_to_the_oldest_bills` | `Invalid("not built")` | passed |
| Stock value | `bookreports.rs:94` | `stock_value_reconciles_to_the_stock_movement_ledger` | `Invalid("not built")` | passed |
| Purchases | `bookreports.rs:141` | `purchase_report_lists_the_days_grns_and_reconciles_to_the_supplier_ledger` | `Invalid("not built")` | passed |
| Refills due | `bookreports.rs:232` | `refills_due_lists_courses_that_are_due_and_not_yet_refilled` | `Invalid("not built")` | passed |
| UI, mock, T-codes | `src/screens/Reports.tsx`, `src/lib/reports.ts`, `src/lib/ageing.ts`, `src/lib/mock.ts`, `src/lib/tcodes.ts` | `src/lib/ageing.build.test.ts` (6, incl. LF and CRLF source checks) | 6 failed (`ageFifo is not a function`; unknown DEMO command; strings and T-codes missing) | 6 passed |

Reconciliation checks in the tests: every ageing row = buckets + not matched = `SUM` of its party ledger rows = cached balance, and the report total = sum of all cached balances; stock value EA and cost = `SUM(stock_movements.qty_ea)` and `SUM(qty_ea * batch cost)`; purchases = supplier ledger GRN credits and `RET_GP_CREDIT` debits.
Two expectations of my own were wrong before GREEN and were corrected: the refill label includes the strength ("Refilfen 500mg"), and the document flow walks on from GRN 2 to the first payment and GRN 1.

Existing tests updated to the new behaviour (no test deleted, skipped or weakened):
- `tests_docflow.rs` `docflow_links_po_grn_return_invoice_and_return_for_the_owner`: the payment is now linked to its GRN (it asserted "with no allocation it stands alone"); it now also asserts the `GRN -> PAYMENT` link.
- `src/lib/nav.test.ts`: 43 -> 48 T-codes; `pos_sale` also sees TS05, `tf_khata_recovery` also sees TF09; the Reports screen's five new tabs are listed.
pkr_golden.txt SHA-256 `955e6ece0746b8deaa5f669be60c943376b7b7e1511c021555145a40f28768f0`, unchanged vs main.

## Self-review (hostile)
- Every new command uses the session guard (`td_ctx`) and the core re-checks the right; cost data (supplier ageing, stock value, purchases) is Owner-only.
- Allocation is FIFO only; there is no screen to choose which GRN a payment pays. Old SPVs (before this change) have no allocation rows; ageing treats them as unallocated and applies them FIFO, so totals still reconcile.
- Customer Credit ageing applies a return to the oldest bill, not to the returned invoice (FIFO rule, documented).
- Refills due shows patient names and phones to `pos_sale` users (the invoice search already shows customer phones), and the list has "Save CSV". The Owner should confirm that.
- Performance: the reports run on the app lock and read all party ledger rows of one type; the refills query has no index on phone. Not measured at scale (perf tests are ignored by design).
- Opening-import GRNs are left out of purchases because they post no supplier ledger row.

## Gates on 4d3de1d (Linux container)
npm run lint 0; npm test 0 (57 files, 252 passed); npm run build 0; cargo fmt --all -- --check 0; cargo clippy --workspace --all-targets -- -D warnings 0; cargo test --workspace 0 (390 passed, 0 failed, 11 ignored, pre-existing).
NOT run: GitHub CI on this PR (pending at write time), screenshots, Windows build, a real two-PC LAN, ignored perf tests.

## Needs the Owner
Confirm: FIFO-only payment matching (no manual choice), the five new T-codes and who sees them, and patient phones in the refills list (with CSV) for `pos_sale` users. Merge only when CI is green.

# LAST RUN: Batch B item 8, EA-12 (batch hold / release, DRAP recall release), 18 Dec 2026

Branch `claude/ea12-batch-hold` from main `86f3d9b` (PR #46 merged by the Owner). Code commit `c5a7370bfaabcbc146bc6624e1afc7d094666ff1`. Draft PR, not merged.
Patch `audit/ea12-batch-hold.patch` = origin/main..c5a7370 (1 commit, 12 files, +537 -11), SHA-256 `31c66c38b1648ec3b47923a47a5045110dac1b1fda611b2c0df939614f5f1a09` (`git apply --check` on main: ok).
Source: `claude/enterprise-audit` (PR #36, read only) EA-12: no batch hold/release; `QUARANTINE` / `EXPIRED_BLOCKED` never set; a recall cannot be reversed (`schema.sql:332` `stock_batches.batch_status` CHECK; `core/src/returns.rs:594-648` `record_recall`; `migrations/0008_immutability_guards.sql:56-61` recall rows immutable).

## Design (no migration, no enum renamed)
- Hold: Owner + reason (1-300) + Owner PIN (`OWNER_APPROVAL` `BATCH_HOLD`, in its own step so a wrong PIN counts); `ACTIVE` -> `QUARANTINE`; `BATCH_HELD` row (reference `BATCH-<id>`) in the chained audit log = the hold document. Release: same rules, `QUARANTINE` -> `ACTIVE`, `BATCH_RELEASED`. FEFO (`pos.rs`, `batch_status = 'ACTIVE'`) is unchanged, so a held batch is never sold.
- Recall release: Owner + reason + Owner PIN (`DRAP_RECALL_RELEASE`); `DRAP_RECALL_RELEASED` row with the recall ref. The `batch_recalls` row never changes (0008 trigger untouched). New `returns::recall_stands` = a recall of that medicine + batch number without a release; used by GRN posting (`grn.rs:145` before) and by the release itself (another standing recall of the same batch keeps it RECALLED). A batch held before the recall goes back to `QUARANTINE`.
- LAN: `sync.rs` kept a local `RECALLED` status forever (`sync.rs:514-517` before); now only while a recall of that batch still stands locally. The release audit row is written before the batch update in the same transaction, so it reaches the other counter first.
- UI: TM01 Write-off (TI04, Owner): "Hold batch (never sold)" / "Release hold" for the chosen batch, using the reason and Owner PIN fields. TM01 Recall (Owner): "Release a withdrawn recall" (ref, reason, Owner PIN). No new T-code; no amber.

## Evidence

| Finding | File:line before | After | Test | RED | GREEN |
|---|---|---|---|---|---|
| EA-12 hold / release | none (no code set `QUARANTINE`) | `returns::hold_batch`, `release_batch` (`set_hold`) | `tests_ea12_batch_hold::a_held_batch_is_never_sold_and_a_release_makes_it_sellable_again`, `a_recalled_batch_is_not_held_or_released_as_a_hold` | seams returned `Invalid("not built")` | passed |
| EA-12 recall release | `returns.rs:594-648`, `grn.rs:143-150` | `returns::release_recall`, `recall_stands`; GRN uses it | `a_withdrawn_recall_is_released_with_the_owner_pin` | `Invalid("not built")` | passed |
| EA-12 LAN | `sync.rs:514-517` | RECALLED kept only while a recall stands | `holds_and_recall_releases_reach_the_other_counter` (two counters) | `left: ("RECALLED", "ACTIVE") right: ("ACTIVE", "ACTIVE")` | passed |
| UI + mock | `src/screens/Tm01.tsx` WriteOff / Recall, `src/lib/tp.ts:90-93`, `src/lib/mock.ts:603` | buttons and form; `tm.holdBatch`, `tm.releaseRecall`; mock commands | `src/lib/batchHold.build.test.ts` (1 mock + 1 source x LF/CRLF = 3) | 3 failed (unknown DEMO command; source strings missing) | 3 passed |

One test of my own was corrected before GREEN: it counted every `OWNER_APPROVAL` row, but the fixture's PO approval also writes one; it now counts only `BATCH_HOLD` / `BATCH_RELEASE` approvals. The DEMO test first checked the quote text for a batch number, which the DEMO quote never shows; it now checks the quantity limit (130 EA refused while the 30 EA batch is held, accepted after release).
pkr_golden.txt SHA-256 `955e6ece0746b8deaa5f669be60c943376b7b7e1511c021555145a40f28768f0`, unchanged vs main.

## Self-review (hostile)
- Every new command re-checks Owner role, module, posting lock and the Owner PIN in Rust; the batch state is re-checked inside the transaction.
- State lives in the chained audit log (`DRAP_RECALL_RELEASED`, `BATCH_HELD`): business logic now reads the audit log for these events (as EA-33 does for PIN alerts). `audit_log` has no index on `reference_code`; the read runs only when a recall matches a GRN line or a release runs.
- The sync rule change loosens one guard: a remote status may now replace a local `RECALLED` once the recall is released locally. A recall that still stands keeps blocking remote changes as before.
- `EXPIRED_BLOCKED` stays unused (expired stock is already blocked by date).
- Stage 3 line "later GRNs of that batch arrive RECALLED" now holds for recalls that are not released (DECISIONS line added).

## Gates on c5a7370 (Linux container)
npm run lint 0; npm test 0 (56 files, 246 passed); npm run build 0; cargo fmt --all -- --check 0; cargo clippy --workspace --all-targets -- -D warnings 0; cargo test --workspace 0 (384 passed, 0 failed, 11 ignored, pre-existing).
NOT run: GitHub CI on this PR (pending at write time), screenshots of TM01, Windows build, a real two-PC LAN, ignored perf tests.

## Needs the Owner
Confirm: hold/release and recall release are Owner-only (with the Owner PIN), they sit in TM01 Write-off and Recall (no new T-code), and the LAN sync change. Merge only when CI is green.

# LAST RUN: Batch B item 7, EA-16 (synced-folder backup: stale warning, interrupted copy), 18 Dec 2026

Branch `claude/ea16-sync-folder-backup` from main `be72804` (PR #45 merged by the Owner). Code commit `a3c7d84d1f60c6f7d7016303503d2626c48cd0ad`. Draft PR, not merged.
Patch `audit/ea16-sync-folder-backup.patch` = origin/main..a3c7d84 (1 commit, 10 files, +263 -6), SHA-256 `4082527e0e4ffe68e9eadb92c8e87ccbb55b1b466d03230a49eb688dbfdbf23d` (`git apply --check` on main: ok).
Source: `claude/enterprise-audit` (PR #36, read only) EA-16: no cloud backup (Blueprint 1.9 layer 4), only a synced-folder path (`schema.sql:50` `cloud_backup_enabled` unused; DECISIONS line 136). Owner decision: keep the synced folder, verify and harden it, no paid service, no new network code.

## What was checked in the existing code
- `core/src/backup.rs:221-235` (`backup_targets`): the synced folder is written only when it exists (never created); a missing one is listed (`missing_dirs`, `tests_backup_missing.rs`).
- `core/src/backup.rs:169-199` (`write_verified`): write to `name.tmp`, flush, rename, re-read and hash. Gap: on an error after the `.tmp` was created (failed rename, write error) the partial `.tmp` stayed in the folder until retention (1 hour later), so a cloud app could upload it.
- `core/src/backup_sched.rs:121-160` (`status`): one overall last success / last failure across all folders. Gap: if the local copy succeeds and the synced copy fails in the same run, `failing` is false, and a synced folder that stops getting copies is never mentioned (the off-site copy can silently go stale).
- Retention (`prune_dir_safe`, `backup.rs:539`) runs per folder after a verified write and already removes `.tmp` leftovers older than 1 hour (`tests_r0::r0_prune_never_deletes_the_newest_even_with_tiny_limits_and_skips_stale_tmp_only`).

## Evidence

| Finding | File:line before | After | Test | RED | GREEN |
|---|---|---|---|---|---|
| EA-16 stale / failing synced folder | `core/src/backup_sched.rs:121-160` | `BackupStatus.stale_folders` from `sync_folder_problem`: "no good copy yet", "the last copy failed (...)", "last good copy N h ago" after `SYNC_STALE_SECS` = 26 h; rows matched by folder prefix plus separator | `tests_ea16_sync_folder::a_synced_folder_without_a_recent_good_copy_is_reported` | `assertion left == right failed: [] left: 0 right: 1` (nothing reported at 27 h) | passed |
| EA-16 interrupted copy | `core/src/backup.rs:169-199` | `write_verified` removes its `.tmp` on any error (body moved to `write_tmp_then_rename`) | `an_interrupted_copy_leaves_no_partial_file` (final name taken by a folder, so the rename fails) | `partial copy left for the cloud app to upload: ["trezqora_20261207_100000_abcd.trezbackup.tmp"]` | passed |
| UI, mock, Owner note | `src/lib/settings.ts:79-89` (`backupSummary`), `src/lib/mock.ts:833`; no Owner note | warning line in Settings and the top banner (existing Deep Navy reminder style, no amber); mock field; `docs/BACKUP_SYNC_FOLDER.md`; one line in `docs/R0-R1-RUNBOOK.md` section 4 | `src/lib/syncFolderBackup.build.test.ts` (2 + note x LF/CRLF = 4) | first run: ENOENT for the note (no tests ran); with an empty note: 4 failed (`expected 'ok' to be 'warn'`, mock field missing, note text missing) | 4 passed |

pkr_golden.txt SHA-256 `955e6ece0746b8deaa5f669be60c943376b7b7e1511c021555145a40f28768f0`, unchanged vs main. No migration, no new dependency, no network code.

## Self-review (hostile)
- Status reads only `backup_logs` (no file-system call under the application lock); the missing-folder check stays off the lock as before.
- Folder matching is a text prefix of the stored destination path plus the path separator; a folder typed differently later (other letter case on Windows) counts as a new folder and shows "no good copy yet" until the next backup (safe side).
- The app cannot see whether the cloud app actually uploaded the file; the note tells the Owner to check the cloud website once after set-up.
- A configured but missing synced folder shows the existing "Not found" message first; the stale line appears only once the folder is back or other messages are gone.
- USB folders are not included in the stale check (a USB drive is expected to be unplugged most of the time).

## Gates on a3c7d84 (Linux container)
npm run lint 0; npm test 0 (55 files, 243 passed); npm run build 0; cargo fmt --all -- --check 0; cargo clippy --workspace --all-targets -- -D warnings 0; cargo test --workspace 0 (380 passed, 0 failed, 11 ignored, pre-existing).
NOT run: GitHub CI on this PR (pending at write time), a real OneDrive / Google Drive client, a Windows build, a screenshot of the banner, ignored perf tests.

## Needs the Owner
Confirm the 26-hour limit for the synced-folder warning and that USB stays out of it. Merge only when CI is green.

# LAST RUN: Batch B item 6, EA-08 + EA-09 (one open shift per counter; Owner closes an abandoned shift), 17 Dec 2026

Branch `claude/ea08-09-shift-control` from main `99d7b8e` (PR #44 merged by the Owner). Code commit `e37fb2b858c7affed52f4b735dcc91c9c9e7740a`. Draft PR, not merged.
Patch `audit/ea08-09-shift-control.patch` = origin/main..e37fb2b (1 commit, 18 files, +525 -64), SHA-256 `dcc39b0472fd04b3f1e5034efcb7cf75f94b3b903d8a6f34d236e30d44564be6` (`git apply --check` on main: ok).
Source: `claude/enterprise-audit` (PR #36, read only) EA-08: several users can have OPEN shifts on the same PC (shared drawer) (`schema.sql:692` index is per cashier per counter; `core/src/shift.rs:61-79` `open` checked only the caller's own shift). EA-09: no Owner force-close of an abandoned shift (`core/src/shift.rs:46-48` `require_open` = own shift only; `close` at `shift.rs:263` closes only the caller's shift).

## Reading of the request
- "One open shift per counter" applies to everyone, the Owner included (one drawer). Enforced in Rust; the schema index is unchanged and no migration is added, so an older install with two open shifts on one counter can still close both (test).
- "Force-close on behalf": Owner role + reason (1-200 characters) + Owner PIN; only a cashier's shift on this counter (not the Owner's own, not another counter's: that counter's chain lives on that PC).
- "Blind closing kept": the Owner counts the drawer and declares it in the same form; expected totals are not shown and the result has none; the variance is in the Owner's shift report as before.

## Evidence

| Finding | File:line before | After | Test | RED | GREEN |
|---|---|---|---|---|---|
| EA-08 | `core/src/shift.rs:61-79` (`open`, own shift only) | `open` refuses while any shift is OPEN on this counter, naming it (`open_on_counter`) | `tests_ea08_09_shift_control::only_one_shift_can_be_open_on_a_counter`, `older_installs_with_two_open_shifts_on_one_counter_can_close_both` | `unwrap_err()` on Ok (second cashier opened SHIFT 2); "sara's shift is still open" assertion failed | passed |
| EA-09 | `core/src/shift.rs:263` (`close`, own shift only) | `shift::force_close` (Owner, reason, Owner PIN before the close, `SHIFT_CLOSED` + `SHIFT_FORCE_CLOSED`); `close` and `force_close` share `lock_shift` (same chained row and anchors); command `shift_force_close` with the same slip and backup as `shift_close` | `the_owner_closes_an_abandoned_shift_with_pin_and_reason` (cashier refused, blank reason, wrong PIN counted and shift still OPEN, close balanced, cashier kept on the row, audit rows, chain verifies, no second close), `the_owner_closes_their_own_shift_in_blind_closing` | seam returned `Invalid("not built")` | 4 passed |
| UI + mock | `src/screens/Tf01.tsx` Shift reports (open shift = text only), `src/lib/mock.ts:598` | "Close for cashier" on an open shift opens the blind-closing form with Reason and Owner PIN; `tf.forceClose`; mock follows both rules | `src/lib/shiftControl.build.test.ts` (1 mock + 1 source x LF/CRLF = 3) | 3 failed: mock let the Owner open a second shift; source strings missing | 3 passed |

The command check guard (`tests_ea17_perm`) failed once on a first version where the session check moved into a helper; the commands were rewritten so each body calls `td_ctx` itself, then it passed.

Test fixtures changed (scenario set-up only, no assertion changed or removed): where two users had open shifts on one counter at the same time, the first now closes (blind, zero declarations, helper `tests_stage4::hand_over`) before the next opens: `tests_stage4.rs` (double return), `tests_capsule.rs` (cp07), `tests_docflow.rs`, `tests_ea24_near_expiry.rs`, `tests_f1_self_return.rs`, `tests_f3_reprint.rs` (cashier B's bill is made first). The two-week seed (`tests_seed.rs` `history`) now has a morning shift (cashier A) and an evening shift (cashier B); bills are drawn in the same order with the same random numbers, each posted in its cashier's shift; still 2 closed shifts per day. `src/lib/mock.expense.test.ts`: the previous user closes their shift before the other signs in and opens.
pkr_golden.txt SHA-256 `955e6ece0746b8deaa5f669be60c943376b7b7e1511c021555145a40f28768f0`, unchanged vs main.

## Self-review (hostile)
- Rust re-checks Owner role, posting lock, reason, counter, shift state and the Owner PIN; the PIN step runs in its own transaction before the close, so a wrong PIN counts toward the lockout even though the close is refused.
- The chained row's fields and hash are unchanged (cashier stays the shift's cashier); who closed it is only in the audit log (no new column, no migration).
- The "Close for cashier" button hides on rows whose cashier name equals the signed-in Owner's name; two users with the same full name would only get Rust's refusal message.
- With the Owner's shift open, a cashier cannot open a shift on that counter: the Owner must close first (by design, one drawer).
- Another counter's shift cannot be closed from this PC; the Owner must go to that PC.

## Gates on e37fb2b (Linux container)
npm run lint 0; npm test 0 (54 files, 239 passed); npm run build 0; cargo fmt --all -- --check 0; cargo clippy --workspace --all-targets -- -D warnings 0; cargo test --workspace 0 (378 passed, 0 failed, 11 ignored, pre-existing).
Ignored perf tests run in release: `perf_section0_targets`, `perf_reports_on_the_two_week_seed`, `perf_r0_dead_stock_and_auto_po_at_scale` passed; `perf_r0_auto_po_concurrency_at_scale` failed at `tests_r0.rs:890` ("immutable record" on its own clean-up `DELETE FROM purchase_orders`) and fails the same way on main `99d7b8e`, so it is pre-existing and not caused by this change (not fixed here).
NOT run: GitHub CI on this PR (pending at write time), a screenshot of TF01, Windows build, two-counter LAN check, an upgrade of a real installed database.

## Needs the Owner
Confirm: the rule also stops the Owner from opening a shift while a cashier's shift is open on that counter; the Owner closes on behalf only on the same PC. Separate note: the ignored perf test above is broken on main too. Merge only when CI is green.

# LAST RUN: Batch B item 5, EA-10 (supplier invoice number required; repeat needs the Owner PIN), 17 Dec 2026

Branch `claude/ea10-supplier-invoice` from main `a2fe3f8` (PR #43 merged by the Owner). Code commit `cc86e68eea8d67c641c21de54fd288df34aa2f76`. Draft PR, not merged.
Patch `audit/ea10-supplier-invoice.patch` = origin/main..cc86e68 (1 commit, 13 files, +456 -29), SHA-256 `63582bad9c30fbdc025bdb4c3ac42e545dfca5c09d6a2c3ad12306312158483c` (`git apply --check` on main: ok).
Source: `claude/enterprise-audit` (PR #36, read only) EA-10: supplier invoice number optional and never checked for repeats (`core/src/grn.rs:347` before: `clean_text(&input.supplier_invoice_no, 60, ...)`, blank allowed; `schema.sql:295` `supplier_invoice_no TEXT NOT NULL DEFAULT ''`).

## Reading of the request
- Required on every GRN posted from TM01: PO receive and urgent receive (the register spoke of paid GRNs; the Batch B prompt says GRN). Opening-stock GRNs written by the importer are not touched.
- Repeat = same supplier + same number, spaces around it and letter case ignored; blank numbers on older GRNs never match. The same number from another supplier is fine.
- The Owner PIN is asked for a repeat even when the Owner is posting (one rule for everyone).
- No migration and no unique index: older GRNs with blank or repeated numbers stay valid (test proves the chain still verifies).

## Evidence

| Finding | File:line before | After | Test | RED | GREEN |
|---|---|---|---|---|---|
| EA-10 core | `core/src/grn.rs:335-347` (`post_inner`, optional invoice), `grn.rs:~499` (`post_urgent`) | `grn.rs` `required_invoice`, `duplicate_invoice`, `approve_repeat` (Owner PIN in its own step, `OWNER_APPROVAL` `GRN_DUPLICATE_INVOICE`), `post_with_invoice_override`, `post_urgent_with_invoice_override`; `post_inner` refuses the repeat and logs `GRN_DUPLICATE_INVOICE_ACCEPTED`; urgent checks before its own Owner PIN step and leaves no URGENT PO behind | `tests_ea10_supplier_invoice` (4): blank refused; repeat refused for a cashier with the earlier GRN named; empty PIN = same refusal; wrong PIN = `Auth` and failed attempt kept; Owner PIN accepts, both audit rows; urgent receive refused and override works; older blank GRNs stay valid | 3 failed: blank invoice posted (`unwrap_err` on Ok), repeat posted, `post_urgent(..).is_err()` false; later step: 2 failed because an empty PIN gave "enter the Owner PIN..." instead of the refusal naming the earlier GRN | 4 passed |
| EA-10 command | `src-tauri/src/commands.rs:716` `grn_post`, `:731` `grn_post_urgent` | optional `invoice_override_pin`; always goes through the override functions (perms re-checked in Rust first) | covered by the core tests above | - | - |
| EA-10 UI + mock | `src/screens/Tm01.tsx` Receive/Urgent (invoice optional), `src/lib/tp.ts:76-77`, `src/lib/mock.ts:364` | Post blocked until the number is typed; after a repeat refusal an "Owner PIN to accept this repeated invoice" box appears; changing the number or supplier clears it; `isRepeatInvoiceError`; mock follows the rule | `src/lib/supplierInvoice.build.test.ts` (1 mock + 2 source x LF/CRLF = 5) | 5 failed: mock posted a blank invoice; source matches 0 | 5 passed |

Fixtures changed (test data only, no assertion changed): GRNs in `tests_stage4.rs` (`TEST-SI-<id>`), `tests_perf_scale.rs` (`PERF-SI-<id>`), `tests_stage3.rs` receive helper (`INV-9-<n>`), `core/tests/r2b0_pkr_baseline.rs` (`PKR-SI-<id>`) now give a unique supplier invoice number.
pkr_golden.txt SHA-256 `955e6ece0746b8deaa5f669be60c943376b7b7e1511c021555145a40f28768f0`, unchanged vs main.

## Self-review (hostile)
- Every path still checks `tm_grn` in Rust before anything else; the Owner PIN goes through `approve_with_owner_pin` (lockout counting, audit) before the posting transaction, so a wrong PIN survives the rollback.
- If the Owner PIN is right but the GRN is then refused for another reason (bad line), the `OWNER_APPROVAL` row stays and no GRN is written; same pattern as urgent PO approval.
- Letter-case match uses SQLite `upper()`, ASCII only; Urdu text in invoice numbers is compared exactly.
- Existing duplicates on old GRNs: a new GRN that repeats one of them also needs the Owner PIN (intended).
- The DEMO mock has no urgent-receive command (unchanged).

## Gates on cc86e68 (Linux container)
npm run lint 0; npm test 0 (53 files, 236 passed); npm run build 0; cargo fmt --all -- --check 0 (after one `cargo fmt` run on the new code); cargo clippy --workspace --all-targets -- -D warnings 0; cargo test --workspace 0 (374 passed, 0 failed, 11 ignored, pre-existing).
NOT run: GitHub CI on this PR (pending at write time), a screenshot of TM01, Windows build, an upgrade of a real installed database.

## Needs the Owner
Confirm: required on urgent receives too, and the Owner PIN even when the Owner posts. Merge only when CI is green.

# LAST RUN: Batch B item 4, EA-24 (optional near-expiry sale block), 14 Dec 2026

Branch `claude/ea24-near-expiry-block` from main `7f6812b` (PR #42 merged by the Owner). Code commit `a3537a486bbe49ec3793c2e6336e65f9ee3d7b3e`. Draft PR, not merged.
Patch `audit/ea24-near-expiry-block.patch` = origin/main..a3537a4 (1 commit, 22 files, +319 -34), SHA-256 `ccb19dfd131adee6cc763bfff8e221da83b720c5055c3c63143716ac628331c4` (`git apply --check` on main: ok).
Source: `claude/enterprise-audit` (PR #36, read only) EA-24: "A pack can be sold on its expiry date; no minimum remaining shelf life" (`core/src/pos.rs:205`, DECISIONS line 51).

## Reading of the request
"Screen warning level" = the existing near-expiry warning on screen: 30 days or less left (TX01 "Near expiry (30 days)" `src/screens/Tx01.tsx`, `tx01_summary` `+30 days` `src-tauri/src/commands.rs:222`, TI02 red band `src/lib/ti.ts:53`). Fixed constant `expiry::NEAR_EXPIRY_WARN_DAYS = 30`, not a setting (configurable thresholds are deferred, decision 12).

## Evidence

| Finding | File:line before | After | Test | RED | GREEN |
|---|---|---|---|---|---|
| EA-24 core | `core/src/pos.rs:205-210` (FEFO `expiry_date >= today`), `pos.rs:431-437` (settings) | `pos.rs` `sell_from` + `settings` (3 flags), FEFO takes `min_expiry`; `core/src/settings.rs` `set_near_expiry_block` + view field; `core/src/expiry.rs` constant; migration `0011_near_expiry_block.sql` (5.2.10) + down | `tests_ea24_near_expiry` (4): default OFF and level 30; Owner + PIN only, audited "OFF -> ON" / "ON -> OFF"; ON: 10 and 30 days not sold, 31 days and later sold in FEFO order (paid before FOC), shortage message names near-expiry; expired blocked in both modes | compile errors E0425 `set_near_expiry_block`, `NEAR_EXPIRY_WARN_DAYS`; E0609 `block_near_expiry_sale` (feature missing) | 4 passed |
| EA-24 UI + mock | `src/screens/Settings.tsx` (no switch), `src/lib/mock.ts:108-110` | Settings "Near-expiry sales" section (Owner PIN), `settingsApi.setNearExpiryBlock`, command `settings_set_near_expiry_block`, mock follows the rule | `src/lib/nearExpiry.build.test.ts` (1 mock + 1 source x LF/CRLF = 3) | 3 failed: `expected undefined to be false`; `expected -1 to be greater than 0` | 3 passed |

Migration tests extended (nothing removed): every list of applied versions gets "5.2.10"; EA-20 rollback steps get ("5.2.10", "5.2.9"). Two test helpers (`tests_audit.rs` `versions`, `tests_stage6.rs` `versions`) now sort by `rowid` (application order) instead of text, because a text sort puts "5.2.10" between "5.2.1" and "5.2.2"; the expected lists are unchanged apart from the new entry. Production code does not depend on version text order (`migrations.rs` uses the `all()` list order).
pkr_golden.txt SHA-256 `955e6ece0746b8deaa5f669be60c943376b7b7e1511c021555145a40f28768f0`, unchanged vs main (all of `core/testdata` unchanged).

## Self-review (hostile)
- Default OFF: with the column at 0, `sell_from` returns `today`, the exact value FEFO used before; all existing sale tests pass unchanged.
- Only the minimum expiry changes; the FEFO `ORDER BY expiry_date, is_foc, id` and the `batch_status = 'ACTIVE'` filter are untouched.
- This counter only (not synced by LAN): with two counters the Owner must switch it on each counter. Making it shop-wide needs a sync trigger change (not done).
- Stock-on-hand and Auto-PO figures still count near-expiry stock as sellable when the block is ON (unchanged screens).
- The Settings text test cannot prove the screen renders; no screenshot taken.

## Gates on a3537a4 (Linux container)
npm run lint 0; npm test 0 (52 files, 231 passed); npm run build 0; cargo fmt --all -- --check 0; cargo clippy --workspace --all-targets -- -D warnings 0; cargo test --workspace 0 (370 passed, 0 failed, 11 ignored, pre-existing).
Intermediate run (before extending the migration lists): cargo test 101 with 8 migration-list tests failing only because 5.2.10 was new; fixed as above and rerun.
NOT run: GitHub CI on this PR (pending at write time), a screenshot of TV09, Windows build, two-counter LAN check, an upgrade of a real installed database.

## Needs the Owner
Confirm the reading (30-day screen warning level), whether it should be shop-wide instead of per counter, and merge only when CI is green.

# LAST RUN: Batch B item 3, EA-33 (cashier PIN lockout alert), 14 Dec 2026

Branch `claude/ea33-pin-lockout-alert` from main `21822e8` (PR #41 merged by the Owner). Code commit `1f4d4fa4acaea671917419251d4bc1a7034487e6`. Draft PR, not merged.
Patch `audit/ea33-pin-lockout-alert.patch` = origin/main..1f4d4fa (1 commit, 13 files, +327 -4), SHA-256 `83aea05825744d4af17f27480f4a68d9ae7a9060ebdf0c7fba8e956f54aa992a` (`git apply --check` on main: ok).
Source: `claude/enterprise-audit` (PR #36, read only) EA-33: "4-digit cashier PINs with a 60-minute lockout cap allow slow, endless guessing; no Owner alert" (`core/src/auth.rs:115-127`, `:143`).

## What was found (main 21822e8)
- `core/src/auth.rs:215-263` `check_pin`: 5 wrong PINs lock the user and write `LOGIN_USER_LOCKED` / `PIN_CHECK_USER_LOCKED`; `db::atomic(.., keep_auth_effects, ..)` (`auth.rs:266-268`, `db.rs:105`) keeps the counter and audit rows when the PIN is wrong. Nothing showed the Owner.
- Rollback hole: `core/src/app.rs:971-972` `unlock_clock` opened `self.conn.transaction()` and then checked the Owner PIN inside it; a wrong PIN returned early, the transaction was dropped and rolled back, so the failed-attempt count, lockout and `PIN_CHECK_FAILED` audit row were lost (endless guessing on that path). Every other Owner-PIN caller was checked: they call `approve_with_owner_pin` before `db::posting`, or inside a `posting` that keeps `CoreError::Auth` (`lan.rs:465,786`, `sync.rs:226`, `tv.rs:16`, `settings.rs:58`), or at top level (`tv_cmd.rs:264`, `restore.rs:720`, `session.rs:43`).

## Evidence

| Finding | File:line after | Test | RED (before the fix) | GREEN |
|---|---|---|---|---|
| EA-33 alert | `core/src/auth.rs:337-398` (`pin_lock_alerts`, `ack_pin_lock_alerts`), `src/commands.rs` (`tx01_summary` owner `pin_lock_alerts`, new `pin_lock_alerts_ack`), `src/lib.rs` (registered) | `tests_ea33_pin_alert::cashier_lockout_alerts_the_owner_until_marked_seen` | compile error E0425 `cannot find function pin_lock_alerts in module auth` (the feature did not exist) | passed |
| EA-33 rollback | `core/src/app.rs:971-974` (PIN check before the transaction) | `tests_ea33_pin_alert::a_wrong_owner_pin_on_clock_unlock_is_counted_and_logged` | `assertion left == right failed, left: 0, right: 1` (failed_attempts rolled back to 0) | passed |
| PIN length unchanged | `core/src/auth.rs:113-128` (not edited) | `tests_ea33_pin_alert::pin_length_rules_are_unchanged` | passed (guard; nothing to fix) | passed |
| UI alert | `src/lib/pinAlerts.ts`, `src/screens/Tx01.tsx:42`, `:318-345`, `src/lib/api.ts`, `src/lib/mock.ts` | `src/lib/pinAlerts.build.test.ts` (4 + source check x LF and CRLF = 6) | `Cannot find module './pinAlerts'` | 6 passed |

Behaviour: TX01 (front page and dashboard) shows the Owner a red Capsule `AlertBar` "PIN lockout · N cashier lockout(s) after 5 wrong PINs: username (name) at shop time …" with "Mark as seen". The alert reads the existing lock audit rows of CASHIER users newer than the last `PIN_LOCK_ALERT_SEEN` row (max 20 listed). "Mark as seen" is Owner only (session `require_owner` in the command and `perms::owner` in core) and writes one chained audit row `PIN_LOCK_ALERT_SEEN` with the count. No migration, no new dependency, no amber, no icon.
Reviewed test allowlist change: `tests_audit.rs` `ALLOWED_ATOMIC` gets `("auth.rs", "ack_pin_lock_alerts")` (audit-only row, must work while posting is blocked); `NEVER_ALLOWLISTED` untouched. This is the project's existing review mechanism, not a removed check.
pkr_golden.txt SHA-256 `955e6ece0746b8deaa5f669be60c943376b7b7e1511c021555145a40f28768f0`, unchanged vs main.

## Self-review (hostile)
- "Seen" is time-based (`created_at` > last seen row). A lock written on another counter with a clock behind the primary's can be hidden by an earlier "seen"; a lock in the same second as the "seen" counts as seen. "Seen" also clears a lockout that arrived after the screen was loaded (the audit row records the true count).
- Owner lockouts are not alerted (request named cashiers); a cashier guessing the Owner PIN at an Owner-PIN prompt locks the Owner account, which is not in this alert.
- `unlock_clock` now commits the `OWNER_APPROVAL` row even when the vendor token is then refused, same as the other Owner-PIN callers.
- Guessing is still possible at 5 tries/hour after level 4 (PIN length unchanged by instruction); the alert makes it visible, it does not stop it.
- UI test is source-shape + pure function (no DOM test library allowed).

## Gates on 1f4d4fa (Linux container)
npm run lint 0; npm test 0 (51 files, 228 passed); npm run build 0; cargo fmt --all -- --check 0; cargo clippy --workspace --all-targets -- -D warnings 0; cargo test --workspace 0 (366 passed, 0 failed, 11 ignored, pre-existing).
First full run on the work tree: lint and build 2 (`node:fs` types in a `.test.ts`; renamed to `.build.test.ts` like the other source tests), fmt 1 (formatting), cargo test 101 (`b1_no_posting_path_bypasses_the_guard` flagged the new `db::atomic`; allowlisted as above). All rerun after the fixes; results above.
NOT run: GitHub CI on this PR (pending at write time), the alert on a real screen or screenshot, Windows build, LAN two-counter check.

## Needs the Owner
Decide whether Owner lockouts should also be alerted, approve the allowlist line, and merge only when CI is green.

# LAST RUN: Batch B item 2, EA-38 (amber shell banner), 14 Dec 2026

Branch `claude/ea38-shell-banner` from main `1c2d842` (PR #40 merged by the Owner). Code commit `01b787a42f44fa1246233c9793fcf7771b149bdd`. Draft PR, not merged.
Patch `audit/ea38-shell-banner.patch` = origin/main..01b787a (1 commit, 4 files), SHA-256 `87c157b4633241603f442b99ca3da6b120aa354abf19f928320307cd51ec6f5a` (`git apply --check` on main: ok).
Source: `claude/enterprise-audit` (PR #36, read only) `FINDINGS_REGISTER.md` EA-38 ("old amber `bg-warn` on the shell banner", `src/screens/Shell.tsx:95`).

## Evidence

| Finding | File:line before | File:line after | Test | RED | GREEN |
|---|---|---|---|---|---|
| EA-38 | `src/screens/Shell.tsx:71-78` (banner text), `:95` (`bg-warn ... text-warn-ink`) | `src/screens/Shell.tsx:72`, `:89`; `src/lib/shellBanner.ts` | `src/lib/shellBanner.build.test.ts` (4 behaviour checks + 2 source checks x LF and CRLF = 8) | First run: `Cannot find module './shellBanner'`. With the helper added and Shell.tsx still as on main: 4 failed, 4 passed: `expected 'import { useEffect, useState } from "…' not to match /\b(bg|text|border)-warn/` and `... to contain 'shellBanner(status)'` (LF and CRLF). | 8 passed |

Colours after: posting blocked = `bg-danger text-white` (Capsule red #a3121f); clock warning or licence expiring = `border-b-2 border-primary bg-nav text-on-nav` (Deep Navy #0b1f3a, Mint #3ddc97 rule), the same classes `BackupBanner.tsx:29` already uses. No new token, no icon.
Unchanged: banner text (tested word for word), the "Warning:" label, `role="alert"`, when the banner shows.
Not changed (outside this item, noted for the Owner): the amber `warn` token still used on base screens: `Ti01.tsx:55,75` (low-stock and 60-day bands), `Tv01.tsx:173`, `Tp01.tsx:34`, `.tz-pill-warn`, `.tz-alert-warn` (`index.css:105,115`). Moving lists to `DataTable` (other half of EA-38) not done.
pkr_golden.txt SHA-256 `955e6ece0746b8deaa5f669be60c943376b7b7e1511c021555145a40f28768f0`, unchanged vs main.

## Self-review (hostile)
- The source check is text-based; there is no rendered DOM test (a DOM test library would be a new dev dependency). The behaviour of the text and tone is tested through the pure `shellBanner` function the Shell now calls.
- Contrast: white on #a3121f and white on #0b1f3a are both well above 4.5:1. Tailwind classes already exist in the build (used by BackupBanner).
- When the shell reminder and the backup reminder show together, two Navy bars stack; each starts with its own label word.

## Gates on 01b787a (Linux container)
npm run lint 0; npm test 0 (50 files, 222 passed); npm run build 0; cargo fmt --all -- --check 0; cargo clippy --workspace --all-targets -- -D warnings 0; cargo test --workspace 0 (363 passed, 0 failed, 11 ignored, pre-existing).
NOT run: GitHub CI on this PR (pending at write time), a screenshot of the running app, Windows build.

## Needs the Owner
Look at the colours (red for blocked posting, Navy + Mint for reminders), decide later whether the remaining amber on base screens should also go, and merge only when CI is green.

# LAST RUN: Batch B item 1, EA-15 (CI cargo audit exceptions), 14 Dec 2026

Branch `claude/ea15-cargo-audit` from main `63a06bfdeb02fa36f30f7c4dfe4192072f3e8e30`. Code commit `eb9399fb3c6539807f34968716896bab5fafeed3`. Draft PR, not merged.
Patch `audit/ea15-cargo-audit.patch` = origin/main..eb9399f (1 commit, 3 files), SHA-256 `82f04e1876f87b14355b3af1c68a0939df0e9b0311cc760c6a451688afd2e852` (`git apply --check` on main: ok).
Source: `claude/enterprise-audit` (PR #36, read only) `FINDINGS_REGISTER.md` EA-15, roadmap row 3.

## Evidence

| Finding | File:line | Test | RED (main) | GREEN (branch) |
|---|---|---|---|---|
| EA-15 | `.github/workflows/ci.yml:86` | `src/lib/cargoAudit.build.test.ts` (4 checks x LF and CRLF = 8) | 6 failed, 2 passed: `expected [ 'RUSTSEC-2026-0620', …(1) ] to not include 'RUSTSEC-2026-0620'`; `expected [ 'RUSTSEC-2026-0620', …(1) ] to deeply equal []`; DECISIONS check `expected false to be true` (no EA-15 line). The 2 passes were "still runs cargo audit on Cargo.lock" (already true). | 8 passed |

Exception list, before (`ci.yml:86`): `--ignore RUSTSEC-2026-0620 --ignore RUSTSEC-2026-0543`. After: none (`cargo audit --file src-tauri/Cargo.lock`).
Why safe: cargo-audit 0.23.0 (installed in a scratch folder, the same `cargo install cargo-audit --locked` CI uses), advisory DB 1641 advisories, 14 Dec 2026, 495 crates:
- with both ignores: exit 0, 0 vulnerabilities, 3 allowed warnings;
- with no ignore: exit 0, 0 vulnerabilities, 4 allowed warnings. RUSTSEC-2026-0620 does not appear (only `curve25519-dalek 5.1.0` in `Cargo.lock`). RUSTSEC-2026-0543 = `chrono 0.4.45` unmaintained, "No fixed upgrade is available", warning only.
- Other warnings seen (not changed, no bump allowed): `serde`, `serde_core`, `serde_derive` 1.0.229 marked yanked.
Files: `.github/workflows/ci.yml` (1 line), `DECISIONS.md` (1 line appended), `src/lib/cargoAudit.build.test.ts` (new). No dependency added or bumped; `Cargo.lock`, `package-lock.json` unchanged.
pkr_golden.txt SHA-256 `955e6ece0746b8deaa5f669be60c943376b7b7e1511c021555145a40f28768f0`, unchanged vs main.

## Self-review (hostile)
- The audit step still fails on any real vulnerability (default cargo audit behaviour); only the hiding of advisories was removed.
- The test reads the files as text; it cannot prove the GitHub job result. The "no exception" check fails if anyone adds an `--ignore`, so a new exception needs a deliberate test + DECISIONS change.
- Not done (outside this item): pinning actions to SHAs (open item, needs the Owner); `--deny warnings` not added (would fail CI on the unfixable chrono warning).

## Gates on eb9399f (Linux container)
cargo fmt --all -- --check 0; cargo clippy --workspace --all-targets -- -D warnings 0; cargo test --workspace 0 (363 passed, 0 failed, 11 ignored, pre-existing); npm run lint 0; npm test 0 (49 files, 214 passed); npm run build 0.
Note: the first clippy/test run failed (exit 101) only because this container lacked the GTK/WebKit system libraries; they were installed with apt (system packages, not project dependencies) and every gate was rerun.
NOT run: GitHub CI on this PR (pending at write time), the CI "Dependency audit" job itself, Windows build, installer smoke.

## Needs the Owner
Approve EA-15 (no security exception; chrono warning stays visible), review the draft PR, and merge only when CI is green.

# LAST RUN: CI installer smoke check audit (Option A), 14 Dec 2026

Branch `claude/hopeful-volta-uuw20c` from main `cfb0e2f`. Code commit `9d3bdc46f353d60007b5e7817bd4ebc92affe21e`.
Patch `audit/ci-smoke-audit.patch` = origin/main..9d3bdc4 (1 commit), SHA-256 `fcf8d258539581c8ef640c055ebd7ce21bc881f82b88215b68f2b5a2b0fda916`.
Owner decision (14 Dec 2026): (b) Option A; (c) no workflow_dispatch run. Supersedes draft PR #38 (same scope; its CI failed on the Windows runner because its text tests assumed LF line ends; see below).

## Findings (audit of main cfb0e2f)
1. Job token left on disk. `.github/workflows/ci.yml:25,73,97` (before) used `actions/checkout@v4` with the default `persist-credentials: true`, so the token stayed in `.git/config` while `npm ci` and cargo build scripts ran; in the installer job that token has `contents: write`. Fixed: `ci.yml:27,77,104` (after) `persist-credentials: false`.
2. Misleading comment. `ci.yml:93` (before) said "plain main builds only need read" but the job grants write. GitHub job `permissions` cannot depend on the ref, so write stays (tauri-action needs it for the v* draft release; the token is passed to it only on v* tags, `ci.yml:122`). Comment corrected at `ci.yml:97-98` (after). No other permission change.
3. "Data kept on uninstall" was claimed, never checked. `installer-smoke.ps1:138-149` (before) only listed what remained. Fixed: `installer-smoke.ps1:22-25,143-148,156-159,174-177` (after): a synthetic marker is written in `%LOCALAPPDATA%\TREZQORA\Data` and `\Backups` (paths from `src-tauri/src/state.rs:54-68`), the check fails if either marker is gone after uninstall, and the script removes only its own marker (and a folder only if it made it and it is empty).
4. CLAUDE.md status: `CLAUDE.md:41-42` items 3 and 4 marked DONE (C2 built as F5, `DECISIONS.md:168`). DECISIONS.md: one line (`DECISIONS.md:188`).
Not changed (Owner limit, noted only): `${{ steps.tauri.outputs.artifactPaths }}` is pasted into PowerShell text (`ci.yml:134,153`); paths come from our own build, low risk. Actions are not pinned to SHAs (open item).

## Tests
`src/lib/ciSmoke.build.test.ts` (6 checks x LF and CRLF = 12). Red first on main: 8 failed, 4 passed (the 4 already-true permission checks); failures were the missing `persist-credentials: false` and the missing markers, as expected. Green after the fix: 12 passed.
PowerShell: parsed with pwsh 7.4.6 on Linux (0 parse errors); a dry run with a missing installer printed `SMOKE FAIL: installer not found` and exited 1 without touching the data folders. The real install/uninstall path is proven only on Windows when the installer job runs on main.

## Gates on 9d3bdc4 (Linux container)
cargo fmt --all -- --check 0; cargo clippy --workspace --all-targets -- -D warnings 0; cargo test --workspace 0 (323 passed, 0 failed, 11 ignored); npm run lint 0; npm test 0 (45 files, 198 passed); npm run build 0. pkr_golden.txt unchanged.
NOT run: Windows installer build and smoke run (runs on merge to main), workflow_dispatch (Owner said no), GitHub CI result on this PR (pending at write time).

## Needs the Owner
Review the draft PR, close draft PR #38 as superseded, and approve the merge only when CI is green.

## Update: main merged in (14 Dec 2026)
PR #37 was merged into main (`d706af1`); main was merged into this branch (merge commit `fee988e3a43aefb6b6ff60922e07c8d625cf43ea`, no rebase, no force-push). Conflicts in `DECISIONS.md` and this file were resolved by keeping both sides (no line of either deleted; checked line by line); no code changed in the merge. The SHA-256 above is superseded.
Patch now = `git diff origin/main..fee988e` without the two audit files (5 files, +101 -5; `git apply --check` on main `d706af1` ok): `audit/ci-smoke-audit.patch`, SHA-256 `2ee1445f1d37168150ec89f6fcecabd70515a26b836e6c90af1293cc2a12b063`.
Gates on fee988e (Linux container): cargo fmt 0; cargo clippy --workspace --all-targets -D warnings 0; cargo test --workspace 0 (363 passed, 0 failed, 11 ignored); npm ci 0; npm run lint 0; npm test 0 (48 files, 206 passed); npm run build 0. testdata (pkr_golden.txt) identical to main.
NOT run: Windows installer smoke run (runs on merge to main), workflow_dispatch (Owner said no), GitHub CI on this push (pending at write time).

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
