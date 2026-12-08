# Transaction tests (Stage 7)

Three layers, reported separately. **Layer 1 is the only database evidence.** Layer 3 checks screens against the DEMO DATA mock only.

- **Layer 1, real DB (authoritative):** Rust tests in `trezqora-core` on a real SQLCipher file (temp dir per test). Seed `tests_seed::seed()`, built only through core functions (`td::create`, `po::create_draft/approve`, `grn::post`, `customers::create`, `pos::post_sale`, `custret::post`, `finance::post_voucher`, `shift::open/close`): 150 DEMO medicines (8 dosage forms incl. syrup/drops with ml, 10 fridge items, 6 controlled), 20 fast movers with 3 paid batches (one expiring 12/26) + 1 FOC batch, 8 DEMO suppliers, 25 DEMO Customer Credit customers (limit Rs 5,000), Owner + 2 Cashiers (A: `pos_sale`; B: `pos_sale, pos_return, ti_view_stock, tf_khata_recovery`), 14 trading days (168 bills, cash/card/split/credit, 5 returns, expenses, recoveries, supplier payments, 28 blind closings). Seed lives in tests only; never in the app bundle or a real DB.
- After every layer-1 workflow `agree()` checks that modules agree: the 13 SQL invariants + hash chains (`tests_dbverify::violations`), stock radar = batches, TF04 = invoices/returns in SQL, Dashboard today = TF04 today, TS04 lists every bill once, every party statement = cached balance, every closed shift report variance = declared − expected, verifier OK.
- **Layer 2, real desktop app:** NOT RUN. First-run setup needs a vendor-signed licence; the signing tool (trezqora-keygen) must stay outside the repo, so a real install cannot be created here. `tauri-driver`/WebKitWebDriver are not installed (would be a new tool). Print and the NSIS installer need Windows. → Owner action: run the Windows walkthrough on a PC with a real licence.
- **Layer 3, browser preview:** headless Chrome via CDP, `npm run dev`, script `l3flow.py` (outside the repo), at 1366×768 and 1920×1080; screenshots `reports/screenshots/layer3/`. Console errors: none.

Run 8 Dec 2026: `cargo test --workspace` → core 158 passed, 3 ignored (perf); app 7 passed.

## Workflows

| # | Workflow | Layer | Evidence | Expected | Actual | Result |
|---|---|---|---|---|---|---|
| a | Add medicine (barcode, syrup ml, cold chain) | 1 | seed (150 × `td::create` with barcode); `tests_stage2::syrup_and_drops_require_ml_per_bottle`, `barcodes_unique_derived_multipliers_and_index_sync` | saved, barcode scannable, ml required for syrup | as expected; seed scan hit in `wf_e_f` | PASS |
| b | PO → Owner approval → share queue | 1 | seed (8 POs approved with Owner PIN); `tests_stage3::po_lifecycle_needs_owner_pin_and_locks_at_100_percent`, `pdf_whatsapp_and_phone_rules` | approval needs PIN, PO locks at 100 %, share queued | as expected | PASS |
| c | GRN with FOC, new batch on cost change, cold chain | 1 | seed (FOC batches); `tests_stage3::foc_goes_to_a_separate_free_batch_and_is_capped`, `changed_cost_or_mrp_always_creates_a_new_batch`, `grn_rejects_expired_stock_bad_prices_and_flags_cold_chain` | separate zero-cost FOC batch, new batch on changed cost, cold-chain flag | as expected | PASS |
| d | Urgent receive | 1 | `tests_seed::edge_cases_on_the_seed_are_refused_and_change_nothing` (urgent GRN), `tests_stage3::urgent_local_purchase_creates_an_approved_po_by_the_receiver` | GRN without a prior PO, invariants hold | as expected | PASS |
| e | POS sale by barcode, FEFO across 2 batches, blind verify, controlled | 1 | `tests_seed::wf_e_f_barcode_sale_fefo_two_batches_controlled_and_split_payment`; `tests_stage4::blind_verify_scans`, `controlled_guard_writes_narcotics_rows_per_batch` | barcode hit; near-expiry batch drained first then next; controlled refused without prescription, then 1 narcotics row | as expected | PASS |
| e | same | 3 | l3 "e controlled needs patient", "e barcode adds lines" | CONTROLLED alert + doctor field; scan adds lines | as expected | PASS |
| f | Split payment Cash + Card + Customer Credit | 1 | `wf_e_f_…` (3 legs, balance +credit leg); `tests_stage4::split_and_credit_payments` | 3 payment rows; customer balance up by the credit leg | as expected | PASS |
| f | same (cash + card) | 3 | l3 "f split cash+card posts" | posts, change moment shown | as expected | PASS |
| g | Hold F2, recall F3, F8, Ctrl+L lock/unlock, bill intact | 1 | `tests_seed::wf_g_hold_recall_lock_unlock_keeps_the_bill`; `tests::lock_shield_keeps_session_and_needs_pin_to_unlock` | wrong PIN refused; recalled cart identical | as expected | PASS |
| g | same | 3 | l3 "g F2 holds", "g Ctrl+L locks and PIN unlocks", "g F3 recall restores the bill" | | as expected | PASS |
| h | Return on cash invoice and on credit invoice | 1 | `tests_seed::wf_h_returns_on_cash_and_credit_invoices_follow_the_refund_rules`; `tests_audit::m3d_*` (3) | cash refund on cash bill; credit bill refuses CASH, CREDIT_ADJUST lowers balance; full return refunds the exact grand total (incl. rounding); over-return and double return refused | as expected | PASS |
| h | same (cash invoice, Owner PIN) | 3 | l3 "h return on cash invoice" | POSTED | as expected | PASS |
| i | Return to supplier + claim | 1 | `tests_seed::wf_i_j_k_…`; `tests_stage3::claims_settle_once_with_credit_note_or_replacement`, `supplier_return_never_exceeds_remaining_and_splits_paid_and_foc` | gate pass, one pending claim, credit note settles it once | as expected | PASS |
| j | Write-off of an expired batch | 1 | `wf_i_j_k_…` (clock moved to 2 Jan 2027) | batch listed as blocked; wrong PIN refused; write-off empties it | as expected | PASS |
| k | Blind cycle count with discrepancy | 1 | `wf_i_j_k_…`; `tests_stage5::cycle_count_adjustments_blind_and_locked` | −2 EA adjustment after Owner approval | as expected | PASS |
| l | Customer Credit recovery + supplier payment | 1 | `tests_seed::wf_l_m_n_…` | CRV clears balance; Cashier A (no right) refused; SPV lowers payable | as expected | PASS |
| m | Expense voucher | 1, 3 | `wf_l_m_n_…`; l3 "m expense voucher posts" | expense netted in closing | as expected | PASS |
| n | Blind 5-channel close + shift report | 1 | `wf_l_m_n_…` (cash Rs 500 short); 28 seed closings; `tests_stage5::variance_per_channel_with_refund_and_expense_netting` | cash SHORT exactly −500.xx, other channels 0 | as expected | PASS |
| n | same | 3 | l3 "n blind close…", "n Owner sees per-channel variance (TF07)" | Cashier sees no figures; Owner report shows SHORT/BALANCED | as expected | PASS |
| o | TS04 reprint, TF04 report | 1 | `tests_seed::wf_o_invoice_search_reprint_and_tf04_on_two_weeks` | 168 bills listed, search finds 1, reprint marked and logged, receipt without TREZQORA, 14 day rows, margin Owner-only, Cashier A refused | as expected | PASS |
| o | same | 3 | l3 "o TS04 lists and reprints", "o TF04 shows the day" | | as expected | PASS |
| p | Backup → restore → verifier | 1 | `tests_seed::wf_p_backup_of_the_seed_restores_and_verifies`; `tests_stage6::restore_*` (2) | backup check OK incl. verifier; restore keeps all 168 bills; verifier OK | as expected | PASS |
| q | Permission matrix: Cashier tries Owner-only actions | 1 | `tests_seed::wf_q_cashier_is_refused_every_owner_only_action` (19 actions); `tests_stage2::every_td01_write_is_owner_only_in_rust`, `tests_stage6::permission_enforcement` | each `Forbidden`, nothing written | as expected | PASS |
| q | same | 3 | l3 "q cashier refused Owner-only codes" (10 codes) + Stage 4 walk (33 codes "not available") | | as expected | PASS |

## Edge cases and failures (layer 1 unless noted)

| Case | Evidence | Result |
|---|---|---|
| Invalid / unknown barcode, unknown item, zero qty, negative qty, qty over stock, empty bill, payment short by 1 paisa, over Customer Credit limit, expired-only stock, locked database (another writer) | `tests_seed::edge_cases_on_the_seed_are_refused_and_change_nothing` (no invoice, no stock change) | PASS |
| Recalled batch | `tests_stage4::fefo_skips_recalled_expired_and_reports_shortage`, `tests_stage3::drap_recall_blocks_existing_and_future_batches` | PASS |
| Over-refund, double return | `wf_h_…`, `tests_stage4::double_return_is_locked_and_permissions` | PASS |
| PIN lockout (1/5/15/60 min) | `tests::pin_lockout_schedule_1_5_15_60_and_reset` | PASS |
| Clock rollback, licence expired | `tests_audit::b1_*` (4) | PASS |
| Disk full mid-posting | `tests_dbverify::every_posting_rolls_back_fully_on_an_injected_failure` (aborting trigger) | PASS |
| Crash between scan and post: bill preserved | The open bill lives in memory only; Ctrl+L and F2 keep it, a crash or reload loses it (layer 3: reload clears the bill). Blueprint asks only for Ctrl+L. | **GAP (CP-30)**, needs Owner decision |

## Found and fixed in this stage
- CP-28 (LOW): after posting an expense, the category stayed filled, so Esc asked "leave unsaved voucher?". Now cleared with the amount.
- CP-29 (LOW): TF07 shift rows opened the report only by mouse click on the row; now a "View report" button (keyboard reachable).
- Checker refinement: a full return refunds the invoice rounding too (documented rule, `custret.rs:5`); the invariant now allows exactly that.
