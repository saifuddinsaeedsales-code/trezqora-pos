# Financial and Inventory Controls Audit

Audit base: `main` at `cfb0e2f`. Read-only. Rating and status words as in `SECURITY_AND_ACCESS_CONTROL_AUDIT.md`.
Launch scope used for fairness: Pakistan only, PKR, MRP tax-inclusive, English receipts, one pharmacy, at most two counters.

## Part A. Financial and accounting controls

### A.1 Summary

| Control | Rating | Severity | Note |
|---|---|---|---|
| Double-entry accounting | **OUT OF SCOPE BY DECISION** | (not scored) | Blueprint TF01 "Accounting model" (`docs/BLUEPRINT.md:160`), DECISIONS line 104. |
| Debit/credit balancing | PARTIAL (party ledger only) | LOW | Party balances = sum of party ledger, checked by the verifier. No general journal. |
| Immutable posted transactions | PASS | - | Triggers on every posted table; hash chain; verifier. |
| Reversal instead of deletion | PASS | - | Corrections are new chained documents (RET-INV, RET-GP, write-off, count adjust). |
| Integer money | PASS | - | `i64` paisa everywhere; no `f32`/`f64` in non-test Rust; checked arithmetic. |
| Currency precision | PASS | - | Paisa; half-up rounding; invoice to nearest rupee; DB CHECK on header arithmetic. |
| VAT / sales-tax calculation | PARTIAL | LOW | Output tax correct for inclusive MRP; no input tax on purchases; start-up tax-mode check (C2) built. |
| Financial reconciliation | PARTIAL | MEDIUM | Six runtime reconciliations; A2-A7 exist only as tests; no day/period close. |
| Prevention of duplicate postings | PARTIAL | MEDIUM | Unique numbers and caps are strong; no server-side idempotency key; supplier invoice number not checked for duplicates. |
| Auditability of financial changes | PASS | LOW | Before/after values in master-data logs (M4); every Owner-PIN approval logged. |

### A.2 Double-entry accounting: OUT OF SCOPE BY DECISION

- **Fact.** "There is no double-entry general journal; 'ledger' means the party ledger" (`docs/BLUEPRINT.md:160`; DECISIONS line 104).
- **What exists instead.** Each financial event is one chained voucher (invoice, return, GRN, supplier return/settlement, CRV/SPV/expense, write-off, shift close). Its effect on a customer or supplier is one `party_ledger_entries` row.
- **Business impact (stated, not scored).**
  - The app cannot produce a trial balance, profit-and-loss statement or balance sheet in the accounting sense.
  - The pharmacy's accountant must rebuild books from TF04 (sales, margin, tax), party statements and expense vouchers.
  - Inventory value is a report (cost of batches), not a ledger account, so there is no inventory-to-books reconciliation.
- **Auditor's opinion.** For a single pharmacy that uses an outside accountant, this decision is acceptable and much simpler than a GL. It is not "SAP-like" finance. The product should not be marketed as an accounting system.

### A.3 Immutable posted transactions (PASS)

- `BEFORE UPDATE` and `BEFORE DELETE` triggers that `RAISE(ABORT)` on: `audit_log`, `stock_movements`, `ledger_vouchers`, `party_ledger_entries`, `narcotics_register`, `grns`, `grn_items`, `customer_returns(_items)`, `supplier_returns(_items)`, `supplier_claim_settlements`, `stock_writeoffs`, `invoice_payments`, `receipt_reprints`, `chain_anchors`, `supplier_payment_allocations` (`schema.sql:743-787`).
- Column-limited triggers: `sales_invoices` (only `fbr_status` / `fbr_invoice_no` may change, `schema.sql:771-773`), `sales_items` (only `returned_ea`, `:774-776`), `stock_batches` (only `remaining_ea` / `batch_status`, `:779`, `:789`), `shifts` (frozen once `CLOSED_LOCKED`, `:777-778`).
- Migration 0008 adds guards for approved POs, completed cycle counts and recalls (`core/migrations/0008_immutability_guards.sql:16-60`).
- Shift guards: no invoice, return or voucher into a non-OPEN shift (`schema.sql:791-793`).
- Hash chain per (counter, table) with keyed HMAC and `items_digest` over lines (Blueprint 1.4; `core/src/chain.rs`). Sale posting re-computes the digest from the inserted rows and rolls back on mismatch (`core/src/pos.rs:888-893`).

### A.4 Reversal instead of deletion (PASS)

- A wrong invoice is reversed only by a customer return (RET-INV) (`core/src/custret.rs`; Blueprint 1.3). Double return is blocked by `CHECK (returned_ea >= 0 AND returned_ea <= sold_ea)` (`schema.sql:535`) and Rust.
- Supplier return (RET-GP) is capped at the batch's remaining stock (DECISIONS line 43). Write-off and count adjustment are new movements.
- Restore of an older backup that would drop posted records is refused unless the Owner accepts it with the PIN, and that is audit-logged (M3; `core/src/restore.rs:650-680`; `tests_m3_restore.rs` passed).
- **Gap (EA-12, MEDIUM).** A recall record can never be changed or deleted (`migrations/0008...sql:56-60`), and no code reverses a recall. A recall typed against the wrong batch number blocks that batch forever; the only exit is a write-off. There is no "recall release" document. See Part B.

### A.5 Integer money and precision (PASS)

- Money is `i64` paisa; multiplication and division go through checked helpers (`core/src/money.rs`); tax and discount use `i128` intermediates and half-up division (`core/src/pos.rs:437-451`).
- grep for `f32`, `f64`, `as f64` in non-test Rust: **no matches**.
- DB checks: `grand_total = subtotal - discount_total + tax_total + rounding_diff` (`schema.sql`, `sales_invoices` CHECK), non-negative totals, `CREDIT` mode needs a customer.
- `pkr_golden.txt` byte-identical test passed (`tests/r2b0_pkr_baseline.rs`, 9 passed).

### A.6 Tax (PARTIAL, LOW)

- **Fact.** Inclusive mode: `tax_paisa = 0`, `tax_included = net * bp / (10000 + bp)` per batch row (`core/src/pos.rs:440-447`). The medicine's own `tax_bp` is used.
- **Fact.** The start-up check C2 refuses pricing when `app_settings.tax_inclusive` disagrees with the licence tax mode (DECISIONS line 168; `quote` and `post_sale` call `ensure_tax_mode_consistent`, `pos.rs:584`, `:626`). The previously failing target test now passes.
- **Fact.** TF04 tax per shop day equals the invoice tax (test `a3_tf04_tax_per_shop_day...`, passed).
- **Gap (EA-13, LOW).** Purchases carry no tax: `grn_items` has cost and MRP but no input-tax, discount or supplier-invoice total columns (`schema.sql`, `grn_items`, `grns`). Tax reporting is output-only. Most medicines in Pakistan are sold at printed retail price; whether the pharmacy needs input-tax records depends on its registration. **UNVERIFIED regulatory point; needs the pharmacy's tax adviser.**

### A.7 Financial reconciliation (PARTIAL, MEDIUM)

- **Runtime verifier** (`core/src/verifier.rs`): hash chains, `SUM(invoice_payments) = grand_total` (`PAYMENTS`), batch cache = movements (`STOCK`), party cache = ledger, narcotics balance = controlled stock (`NARCOTICS`), `returned_ea` cache = return lines (`RETURNS`, added as A1). Any failure writes `TAMPER_ALERT` and never repairs.
- **Blind closing** per shift, five channels; expected values recomputed from immutable rows (`core/src/shift.rs:164`, `expected_for`); variance Owner-only.
- **Vouchers outside any closing** are listed for the Owner (A5, `reports::vouchers_outside_closing`).
- **Only as tests, not at runtime (EA-29, LOW):** A2 header = sum of lines, A4 document = its movements, A6 closed shift expected = recomputed, A7 GRN total = supplier ledger credit (`core/src/tests_reconcile.rs:134-582`). These prove the code is right on a seeded week; they do not check a live shop's database.
- **No day or period close (EA-02, HIGH).** See `SAP_INSPIRED_PRINCIPLES_AUDIT.md` (Period close). Reports are recomputed live from `created_at` (`reports::resolve_days`). A secondary counter's rows can arrive by LAN sync after the day is "finished", and a timezone change re-cuts past days (an accepted Owner decision, DECISIONS line 145). F9 is a plan only (`docs/F9_DAY_CLOSE_PLAN.md`; DECISIONS line 178).
  - **Business impact.** "Yesterday's sales" can change after it was reported to the owner or the accountant. There is no locked daily figure to file tax returns or bank deposits against.
  - **Correction.** Build F9 after the Owner answers its four questions.

### A.8 Prevention of duplicate postings (PARTIAL, MEDIUM)

- **Strong:** document numbers are UNIQUE (`invoice_number`, `grn_number`, ...), per-counter `doc_sequences`, `UNIQUE(counter_id, chain_seq)`; GRN quantity capped by the PO line (DECISIONS line 39); one FBR queue job per invoice; held/draft bill deleted in the same transaction as the sale (DECISIONS line 128).
- **EA-07 (LOW).** `post_sale` has no idempotency key (`core/src/pos.rs:622-628`; `SaleInput` has no request id). Duplicate prevention is a UI flag `busy.current` (`src/screens/Ts01.tsx:259-264`). If the response is lost (window reload during a post) and the cashier presses Ctrl+S again, a second identical bill is posted. Stock and expected cash then disagree with the drawer, and the cashier must find and return the duplicate.
- **EA-10 (MEDIUM).** `supplier_invoice_no` is optional (default `''`) and is not checked for duplicates per supplier (`core/src/grn.rs:347`; `schema.sql` `grns`). The same supplier bill can be entered twice (for example once against the PO and once as an urgent receive), doubling the supplier payable and stock. There is no PO-GRN-invoice "three-way match" on amount.
  - **Correction.** Require the supplier invoice number on paid GRNs and refuse (or Owner-PIN override) a repeat for the same supplier.

### A.9 Auditability of financial changes (PASS)

- Master-data logs now carry `field: old -> new` for medicines and suppliers (M4; `tests_m4_audit.rs` passed). Discount and credit-limit changes already logged before and after (`core/src/discount.rs:146`, `core/src/customers.rs:160`, as cited by the 10 Dec report).
- Every Owner-PIN approval writes `OWNER_APPROVAL` (Security audit, section 5).
- `MEDICINE_UPDATED` does not cover discount rule deletions or kit edits in the same format; those have their own events. Not a gap.

### A.10 Accounts payable and receivable (PARTIAL, MEDIUM)

- Customer Credit: limit enforced at posting (`core/src/pos.rs:663-676`); only the Owner sets a limit (DECISIONS line 55); balance = ledger (verifier). Across two counters the limit is best-effort until sync (Blueprint 1.7). LOW.
- **EA-11 (MEDIUM).** `supplier_payment_allocations` exists and is trigger-protected but nothing in the app writes it (grep: no `INSERT INTO supplier_payment_allocations` in non-test code; DECISIONS lines 69 and 184). Supplier payments (SPV) are not matched to supplier bills (GRNs).
  - **Business impact.** No supplier ageing ("which bills are 60 days overdue"), and disputes about which bill a payment settled cannot be answered from the app.

## Part B. Inventory and pharmacy ERP controls

### B.1 Summary

| Control | Rating | Severity | Note |
|---|---|---|---|
| Batch-level tracking | PASS | - | Every GRN line makes a batch (paid + separate FOC); cost and MRP per batch; never merged. |
| FEFO enforcement | PASS | - | `ORDER BY expiry_date, is_foc, id`, active, in-date, stock > 0; cashier never chooses. |
| Expired / recalled / quarantined restrictions | PARTIAL | MEDIUM | Expired and recalled are blocked; QUARANTINE and EXPIRED_BLOCKED exist in the schema but no code sets them. |
| Stock adjustments and transfers | PARTIAL | LOW | Write-off and count adjustment are Owner + PIN; no inter-branch transfer (single shop, by scope). |
| Purchase and goods receiving | PARTIAL | MEDIUM | PO cap, Owner approval, urgent PO needs Owner PIN; supplier invoice duplicate not checked (EA-10). |
| Dead stock and expiry management | PASS | LOW | 30/60/90 expiry radar, dead stock (30-365 days), recall radar. |
| Physical stock verification | PASS | - | Blind cycle count, Owner approval, refresh when stock moved after snapshot. |
| Complete stock movement history | PASS | - | `stock_movements` append-only, chained, cache = sum checked by verifier. |
| No negative or inconsistent stock | PASS (local) / PARTIAL (LAN) | LOW | Local posting refuses below zero; LAN merge can expose negatives, shown as discrepancies. |

### B.2 FEFO (PASS)

- **Fact.** `fefo()` reads `batch_status = 'ACTIVE' AND remaining_ea > 0 AND expiry_date >= today` ordered by `expiry_date, is_foc, id` (`core/src/pos.rs:196-257`). This is exactly the locked rule: earliest expiry first; at equal expiry, paid (`is_foc = 0`) before FOC; then lowest id (Blueprint 1.5; DECISIONS line 5).
- **Fact.** `today` is the shop-local date (`expiry::local_today`), not the UTC date (`pos.rs:635`).
- **Fact.** A quantity larger than one batch splits across batches, one `sales_items` row per batch (`pos.rs:485-520`).
- **Fact.** Blind verification (DRAP 2D / GS1, manual `BATCH MM/YY`, product barcode) is checked per pack group without naming the right batch (`pos.rs:372-425`; DECISIONS line 52).
- **Tests run:** FEFO split, recalled/expired skip, paid-before-FOC at equal expiry (`tests_stage4.rs`, passed).
- **Note (EA-24, LOW).** A pack can be sold on its expiry date (`expiry_date >= today`, `pos.rs:205`; DECISIONS line 51). Expiry typed as MM/YY is stored as the last day of the month. There is no "minimum remaining shelf life" rule (for example, do not sell with fewer than 30 days left). Whether DRAP rules or the shop's policy need one is **UNVERIFIED**.

### B.3 Expired, recalled and quarantined stock (PARTIAL, MEDIUM)

- **Fact.** Expired stock is never picked (date filter above). Recalled batches are set to `RECALLED` (`core/src/returns.rs:632`), and later GRNs of the same batch number arrive `RECALLED` (DECISIONS line 46). A customer return to a recalled batch stays blocked (DECISIONS line 61).
- **EA-12 (MEDIUM).** The schema allows `QUARANTINE` and `EXPIRED_BLOCKED` (`schema.sql`, `stock_batches.batch_status` CHECK), but no non-test code sets either value (grep). So there is no way to:
  - put a damaged, temperature-breached or suspect batch on hold while it is checked;
  - release a hold;
  - undo a recall entered against the wrong batch (recalls are immutable and there is no release document).
  - **Business impact.** Staff must write off stock that should only be held, or leave suspect stock sellable. For cold-chain items (fridge/freezer) a temperature breach has no system hold.
  - **Correction.** A small chained "batch hold / release" document (Owner + PIN, reason) that sets `QUARANTINE` and back to `ACTIVE`, and a "recall release" that references the recall. Needs an Owner decision (new feature).

### B.4 Purchase and goods receiving (PARTIAL, MEDIUM)

- PO lifecycle DRAFT -> Owner + PIN -> APPROVED_SENT -> PARTIAL -> COMPLETED_LOCKED, cancel with reason; approved POs immutable in Rust and (since 5.2.7) in the DB (DECISIONS lines 37-38, 175).
- GRN capped by PO line for paid and FOC quantity; expired stock and MRP 0 refused; separate FOC batch; new batch for any cost/MRP change (DECISIONS lines 39-40).
- Urgent receive by a non-Owner needs the Owner PIN (F2, DECISIONS line 171).
- MRP is typed on the GRN by the receiver (`grn.rs`; DECISIONS line 40). There is no check against the medicine's last MRP or a maximum price. A typo of Rs 1,000 instead of Rs 100 sells at Rs 1,000 until noticed. **EA-35 (LOW)**: add a warning when the new MRP differs from the last batch by more than a set percentage.
- Supplier invoice duplicate: EA-10 above.

### B.5 Stock adjustments, physical verification and history (PASS)

- Write-off: Owner + PIN, reason, quantity <= remaining, narcotics row for controlled drugs (DECISIONS lines 45, 49).
- Blind cycle count: system quantities hidden from non-Owners, every line counted before approval, refresh if a batch moved after the snapshot, `COUNT_ADJUST` per variance, lock enforced in Rust and DB (DECISIONS lines 70, 175).
- `stock_movements` is the append-only truth; `remaining_ea` is updated in the same transaction and refuses to go below zero (`core/src/stock.rs:30-32`, `:66-69`). `v_stock_discrepancies` lists cache-vs-movement differences (`schema.sql:816-820`).
- Transfers between branches: not applicable (single shop; multi-branch is a Blueprint section 8 non-goal).

### B.6 Narcotics / controlled drugs (PASS in code; regulatory UNVERIFIED)

- Posting is blocked until patient name, phone/CNIC, doctor and prescription reference are filled (`pos.rs:643-652`).
- One chained narcotics row per batch for sale, receipt, supplier return, write-off, customer return, count adjustment (DECISIONS lines 49, 56, 70). Verifier checks register balance = controlled stock.
- Narcotics register PDF in TV06.
- **UNVERIFIED:** whether the register's layout meets the provincial drug inspector's format, and whether non-controlled prescription-only medicines need a record or a pharmacist sign-off (**EA-34, LOW**). Needs a local regulatory reviewer.

## Part C. Shift and cash controls

- Blind five-channel closing with expected values recomputed from immutable rows; variance Owner-only (DECISIONS lines 66-67). Cash expense capped at drawer cash, Owner PIN for non-Owners (M1).
- **EA-08 (MEDIUM).** The unique index allows one OPEN shift per *cashier per counter* (`schema.sql:692`, `uq_one_open_shift ON shifts(counter_id, cashier_id) WHERE status = 'OPEN'`). Two users can therefore have open shifts on the same PC at the same time, each with its own float and expected cash, while they share one physical drawer.
  - **Business impact.** The blind closing compares each shift's expected cash with a count of the *same* drawer, so a shortage can be hidden or blamed on the wrong person.
  - **Correction.** Either one OPEN shift per counter, or a hand-over step that closes the first shift before the second opens. Owner decision (it changes the Stage 4 shift rule).
- **EA-09 (MEDIUM).** Only the shift's own cashier can close it (`core/src/shift.rs:46-48`, `require_open` by `user_id`; no Owner force-close found by grep). A cashier who leaves without closing leaves the shift OPEN indefinitely. That blocks the timezone change (refused while any shift is open, DECISIONS line 145) and leaves the cash unreconciled.
  - **Correction.** Owner "close on behalf" with Owner PIN, the cash counted by the Owner, and an audit row naming both people.

## Part D. Evidence of tests run for this file

All from `cargo test -p trezqora-core` on `cfb0e2f` (exit 0, 300 + 9 passed, 11 ignored): `tests_stage3`, `tests_stage4`, `tests_stage5`, `tests_e2e`, `tests_reconcile` (A1-A7), `tests_m1_expense`, `tests_f1_self_return`, `tests_f2_urgent`, `tests_f4_supplier_return`, `tests_f8_triggers`, `tests_m3_restore`, `tests_m4_audit`, `r2b0_pkr_baseline`. Ignored tests are listed in `TESTING_AND_CODE_QUALITY_AUDIT.md`.
