# DB verification (Stage 6)

All tests run on a real SQLCipher database file (temp dir per test, `tests_stage2::fx`), fixed clock, synthetic data.
Run: `cargo test -p trezqora-core` on 8 Dec 2026, 148 passed, 0 failed, 3 ignored (perf, see SECURITY-PERF).
New in this round: `src-tauri/core/src/tests_dbverify.rs` (6 tests). It holds one SQL checker (`violations`) with 13 invariant queries plus the chain verifier; it runs after the full e2e lifecycle and after every rolled-back posting. The "SQLCipher hmac check failed" lines in the log come from tests that open a DB with a wrong key on purpose.

| # | Invariant | Test(s) | Result |
|---|---|---|---|
| 1 | Migrations from an empty DB (5.2.0 → 5.2.3, no backup needed) | `tests_audit::h_migration_523_fresh_upgraded_backup_and_rollback`, `tests::schema_loads_with_guards_fts_and_immutability` | PASS |
| 1b | Upgrade 5.2.2 → 5.2.3 takes a verified safety copy first, keeps data, back-fills chain heads; failed upgrade rolls back | `h_migration_523_fresh_upgraded_backup_and_rollback`, `tests_stage6::sync_migration_on_fresh_and_upgraded_databases_with_backup_and_rollback`, `tests::migration_runner_takes_safety_backup_first` | PASS |
| 1c | Running migrations on a current 5.2.3 DB applies nothing, takes no backup, changes no data (this round adds no migration) | `tests_dbverify::migrations_on_a_current_5_2_3_database_apply_nothing_and_keep_data` | PASS |
| 2 | Stock cache (`remaining_ea`) = SUM(movements) per batch; never negative | `violations` (queries 1-2) in every `tests_dbverify` test; `tests_stage4::healthy` (`v_stock_discrepancies` = 0); tamper: `tests_e2e::e2e_tamper_stock_movements_and_cache` | PASS |
| 3 | FEFO: earliest expiry, then paid before FOC, then lowest id | `tests_stage4::fefo_split_across_batches_paid_before_foc`, `tests_dbverify::fefo_ties_break_paid_then_lowest_id_and_skip_quarantine` | PASS |
| 3b | Expired, recalled, quarantined batches never sold (expiry on the Karachi shop date) | `tests_stage4::fefo_skips_recalled_expired_and_reports_shortage`, `fefo_ties_break_…_skip_quarantine`, `tests_stage3::grn_rejects_expired_stock_bad_prices_and_flags_cold_chain` | PASS |
| 4 | Invoice: line = MRP×qty − discount + added tax; subtotal/discount/tax = sum of lines; grand = subtotal − discount + tax + rounding, |rounding| ≤ Rs 0.50; payments = grand total; sale movements = sold EA | `violations` (queries 3-7); `tests_stage4::rounding_and_arithmetic_invariants`, `tax_inclusive_and_tax_added_modes_with_discount` | PASS |
| 5 | Returns never exceed what is left; `returned_ea` = sum of return lines; refunds never exceed the invoice | `violations` (queries 8-9); `tests_stage4::partial_return_rounding_and_full_return` | PASS |
| 5b | Double-return lock (same counter and across counters) | `tests_stage4::double_return_is_locked_and_permissions`, `tests_audit::h_double_return_across_counters_is_quarantined_and_sync_continues` | PASS |
| 5c | CREDIT invoice refunds go back to Customer Credit only | `tests_audit::m3d_credit_invoice_returns_reverse_against_the_credit_account_never_cash` | PASS |
| 6 | Customer balance = ledger (debit − credit); supplier balance = ledger (credit − debit); each CRV/SPV and each CREDIT leg has exactly one matching ledger row | `violations` (queries 10-13); `tests_stage5::party_statements_running_balances`, `tests_e2e::e2e_full_lifecycle_balances` | PASS |
| 7 | Shift closing variance per channel nets refunds and expenses; closing locks the shift and anchors the chains | `tests_stage5::variance_per_channel_with_refund_and_expense_netting`, `closing_lock_blind_result_and_anchors`, `e2e_full_lifecycle_balances` (all 5 channels BALANCED) | PASS |
| 8 | Hash chains verify after every workflow; the verifier reports zero issues, and does report every tamper kind | `violations` (chain step); `tests_stage4::healthy` in all posting tests; `tests_stage6::verifier_detects_every_discrepancy_kind_and_raises_tamper_alert`, `tests_audit::m3f_*` (3 truncation tests), `tests_e2e::e2e_tamper_*` (3) | PASS |
| 8b | The SQL checker itself is not vacuous (a 1-EA cache edit, a 1-paisa balance edit, a cleared return count are each caught by name) | `tests_dbverify::db_invariant_checker_is_not_vacuous` | PASS |
| 9 | Atomic posting: a failure injected at the first child-row write and at the very last write (clock record) leaves every posting table, sum, sequence, chain head and audit row unchanged, for GRN, shift open, sale, customer return, expense voucher, supplier payment, write-off, shift close | `tests_dbverify::every_posting_rolls_back_fully_on_an_injected_failure`, `tests_stage4::sale_is_atomic_and_rolls_back_on_failure` (invoice number not burned), `tests_stage2::importer_commit_is_all_or_nothing` | PASS |
| 9b | Rejected postings (no open shift, second shift) change nothing | `tests_dbverify::opening_a_second_shift_or_posting_without_one_changes_nothing` | PASS |
| 10 | Posting guard: licence expiry and clock rollback refuse postings while the app runs; no posting path bypasses the guard; restoring an old DB or deleting the anchor cannot rewind it; unlock needs Owner PIN + vendor token | `tests_audit::b1_*` (4 tests), `tests::license_valid_expired_tampered_wrong_machine`, `tests::clock_tolerance_bands`, `clock_apply_persists_and_never_lowers_highest`, `clock_unlock_needs_owner_pin_and_vendor_token`, `restoring_an_old_db_cannot_rewind_the_clock_guard`, `tests_audit::m3b_deleting_the_anchor_file_and_restoring_an_old_db_does_not_rewind_the_guard` | PASS |
| 11 | Backup restore checks SHA, chain and recovery code before switching; a tampered backup is refused | `tests_stage6::restore_verifies_sha_chain_and_code_before_switching`, `restore_refuses_a_backup_whose_chain_was_tampered` | PASS |

## Note (by design, not a defect)
- An Owner-PIN approval writes its `OWNER_APPROVAL` audit row in its own step before the posting (`auth.rs` `approve_with_owner_pin`), so failed PIN attempts and the lockout survive a rollback. After an injected failure in a PIN-approved posting (return, write-off) that one audit row stays; every posting row is rolled back. The rollback test counts audit rows other than `OWNER_APPROVAL`.

## Not verified
- Disk-full on a real disk and a power cut mid-write (simulated with an aborting trigger, which exercises the same transaction rollback; SQLite's journal recovery itself is not re-tested).
- Windows registry anchor (`m3b_windows_registry_round_trip` runs only on Windows).
