# TREZQORA: principles gap check (P1, P2, P4, P6, P7, P8, P11)

- **Reviewed:** the delivered ZIP `trezqora-pos-main_1.zip` (commit ac481c5 plus test-only files). Its SHA-256 is in section (e).
- **Standard:** "TREZQORA Design Principles (SAP-inspired)", dated 10 Dec 2026.
- **Type of review:** read-only gap check before the pilot. This is not the final audit.
- **Auditor's position:** independent. I did not write this code.
- **Date:** 10 Dec 2026.
- **Paths:** relative to the repository root (`trezqora-pos-main/`) unless stated otherwise.

Ground rules I kept:
- I did not modify the delivered repo. I extracted a pristine copy and a separate scratch copy.
- Proof tests exist only in the scratch copy. Their source and output are copied into `audit_gap/evidence/`.
- Nothing was pushed, merged or sent anywhere.

---

## (a) Is it safe for the pilot?

**Not yet, but it is close.**

**What I verified works:**
- **Billing arithmetic:** Rust-only, integer paisa, golden-file tested.
- **Posted rows are guarded.** Invoices, lines, payments, returns, GRNs, vouchers, the party ledger, stock movements, the narcotics register and the audit log are protected by database triggers. A hash chain and the verifier detect edits to them.
- **Closed shifts cannot receive bills, returns or vouchers.** A trigger enforces this.
- **Document links are enforced in Rust.** Every return checks its invoice, and every GRN line checks its PO.

**What blocks the pilot: four defects that let money or records change without a second person or without a trace.** All were proven by running code.
1. **Cashier expenses (P7/P11).** Any cashier who can sell can post a cash "expense" with no approval. This lowers the expected drawer cash, so cash taken this way never shows as SHORT at closing. The amount is not even capped at the cash in the drawer: a Rs 4,500 expense against a Rs 500 float was accepted, and expected cash became −Rs 4,000.
2. **Back-dating (P8).** If the PC clock is moved back by up to 24 hours while the app is running, bills keep posting with the earlier date. They land on the previous shop day, before the previous bill and before their own shift was opened. No warning state and no audit row are written, although Blueprint §1.6 requires "banner + audit row".
3. **Restore rollback (P4).** Restoring an older backup silently removes every bill, return and narcotics entry posted after that backup. The verifier then reports OK.
4. **Master-data changes (P6).** A change to a medicine's tax rate (or any master field) is logged only as `"version 1 -> 2"`. The old and new values are lost.

**Three self-approval paths (P7)** must be closed for the pilot by configuration (no code): do not grant `pos_return`, `tm_grn` or `tm_supplier_return` to cashiers.
- A `pos_return` cashier approves their own cash refund.
- A `tm_grn` cashier creates and approves their own urgent PO, types any MRP, and then sells at it.

With the four code fixes in section (c) and those grants withheld, I see no remaining principle-level blocker for a single-PC PKR pilot.

---

## (b) Verdict table

Severity reflects pilot impact: billing accuracy and safety first.

| # | Principle | Verdict | Evidence (summary; details below) | Severity |
|---|---|---|---|---|
| P1 | One source of truth | **GAP** | Tax mode is held in two places (licence `tax_mode` and `app_settings.tax_inclusive`). Pricing reads only the setting (`pos.rs:427-433`, `:460`), and the setting is LAN-synced (`sync.rs:117`). The project's own target test **fails**: with the setting flipped, a Rs 10.00 line bills **Rs 12.00** with no refusal and no audit row (`evidence/tax_mode_target_test.log`, exit 101). Other duplicates are display-only or test-guarded (see P1 detail). | **Medium** |
| P2 | Document flow | **CONFIRMED IN PLACE** (Rust), with a **GAP** at DB level | Rust checks every link: return line on its invoice (`custret.rs:257-261`); GRN line on its PO (`grn.rs:285-290`); supplier-return batch from its GRN (`returns.rs:116`). The header links are real FKs. But `stock_movements`, `party_ledger_entries` and `narcotics_register` reach their source document only through a text `ref_number`; `party_ledger_entries.party_id` and `ledger_vouchers.party_id` have no FK (`evidence/schema_probe.log`). | Low |
| P4 | Reverse, never delete | **GAP** | Triggers block UPDATE/DELETE on every posted table (`schema.sql:739-785`). Sync cannot change append-only rows (`sync.rs:507`) and can delete only 4 editable child tables (`sync.rs:92`, `:425-428`). No debug command exists. **But** restore of an older backup drops posted documents: the project's own test shows 2 invoices → 1, verifier OK (`core/src/tests_stage6.rs:869-904`). The only restore guard is the audit head in the *backup's own* file name (`restore.rs:156-179`); the live DB's `chain_heads` are never compared. | **High** |
| P6 | Master data control | **GAP** | Uniqueness is good (detail below). Change logging is not: `MEDICINE_UPDATED` stores `"version 1 -> 2"` only (`drug.rs:350-358`, proof `gap_p6_…`). `SUPPLIER_UPDATED` stores only the new name (`suppliers.rs:141`). Discount and credit-limit changes *do* log before → after (`discount.rs:146`, `customers.rs:160`). | **Medium** (fix pre-pilot: tiny, and covers the tax rate) |
| P7 | Separation of duties | **GAP** | The real matrix is below. Proven: (1) self-approved cash refund (`custret.rs:216-217`); (2) cashier cash expense with no approval and no drawer cap (`finance.rs:77-78`); (3) self-approved urgent PO with self-typed MRP, then sold at that MRP (`grn.rs:447-450`); (4) reprint of any invoice by any `pos_sale` user (`pos.rs:1056-1077`). | **High** |
| P8 | Period close (day level) | **GAP** | Shift level: **CONFIRMED** (`guard_inv_shift`, `guard_cret_shift`, `guard_vch_shift` `schema.sql:787-789`; `imm_shift_upd` `:774`; sync leaves non-OPEN shifts alone `sync.rs:519-523`). Day level: there is **no day close** (grep for `day_close`/`DAY_END` finds nothing). A bill can be back-dated up to 24 h in a running session (proof `gap_p8_…`); `guard.rs` refuses only above 24 h, and the WARNING state/audit is set only at boot (`app.rs:509-536`). | **High** |
| P11 | Control totals | **GAP** (partial) | The verifier has 5 reconciliations (`verifier.rs:51-140`, list below). Missing: `returned_ea` vs return items (proof: tamper undetected, 4 EA booked back for a 2 EA sale); header totals vs lines; tax columns vs report; non-cash vouchers without a shift (`finance.rs:105`) sit in no closing; expected cash can go negative (proof). | **Medium** (the negative-cash part is a blocker, under P7 fix M1) |

### P1 detail: duplicates checked

| Candidate | Finding | Verdict |
|---|---|---|
| `app_settings.tax_inclusive` vs licence tax mode | Pricing reads `app_settings.tax_inclusive` (`pos.rs:427-433`). The licence profile is fixed to `INCLUSIVE` (`entitlement.rs:242-243`), but nothing checks the two agree. The setting has no in-app setter: the only `UPDATE` is in a test (`tests/r2b0_pkr_baseline.rs:302,650`). It can still arrive from the primary via sync (`sync.rs:117`, `:401-416`), by restore, or by SQL with the DB key. The "C2" consistency check the Owner asked for is not built; its test is `#[ignore]` and fails. | **Confirmed duplicate**, Medium |
| `FIXED_ZONES` in `expiry.rs:53` and `shopday.ts:8-14` | Duplicated. Drift is caught by `src/lib/localtime.build.test.ts:44-56`, which parses the Rust file (passed). Note: `shopday.ts:4` says "The real app never uses these", which is **false**: `fmtShop` is imported by 9 production screens (`Ts01`, `Tx01`, `Tm01`, `Ti01`, `Tf01`, `Tv01`, `Tp01`, `Reports`, `DraftPrompt`). It affects displayed times only. | Confirmed duplicate, Low |
| `DENOMINATIONS` in `shift.rs:91` and `src/lib/tf.ts:4` | Duplicated, and **no test** keeps them equal (grep finds none). Rust recomputes declared cash from the counts (`shift.rs:227-234`), so drift could hide a note from the screen or get a count refused, but never produce a wrong total. | Confirmed duplicate, Low |
| Refund estimate `Ts01.tsx:636-640` vs `custret.rs:148-158` | Duplicated formula. Rust clamps with `.min(left).max(0)`; TS does not. Display-only: Rust returns the real refund. | Low |
| Unit price `Ts01.tsx:390` | Display-only division of the Rust gross. | Info |
| `src/lib/mock.ts` full pricing | Preview-only. It is excluded from the Tauri bundle by the build flag (DECISIONS, Stage 6), and its parity with the core is checked by `localtime.build.test.ts` "DEMO preview mirrors the core" (passed). | Info |

### P2 detail: tracing a bill end to end

- **Invoice → payments:** `invoice_payments.invoice_id` is a real FK. The verifier checks Σ payments = total.
- **Invoice → lines:** `sales_items.invoice_id` is a real FK. Lines are covered by `items_digest`, which the verifier recomputes (`chain.rs:584-590`).
- **Invoice → return:** `customer_returns.original_invoice_id` is a real FK. `customer_return_items.sales_item_id` is a real FK, but the DB does not check that the item belongs to *that* invoice; Rust does (`custret.rs:257-261`).
- **Invoice/return → stock movement:** convention only (`ref_type`, `ref_number` TEXT, `schema.sql:339-354`). Movements are written only by posting functions inside the same transaction.
- **PO → GRN → batch → supplier return → claim:** real FKs (`grns.po_id`, `grn_items.po_item_id`, `stock_batches.grn_id`, `supplier_returns.grn_id`, `supplier_claim_settlements.return_id`). Same-PO and same-GRN membership is checked in Rust only.
- **Money without a document?** None found. Every party-ledger row is written by INVOICE / CRV / RET_INV / GRN / SPV / RET_GP_CREDIT posting code. The link is a text `ref_number`.
- **Assumption:** I did not write a dedicated "follow the bill" test. The existing `tests_e2e.rs` lifecycle tests passed as part of the baseline run.

### P4 detail: every UPDATE/DELETE on posted or chained tables

Found by `grep -rnE "UPDATE|DELETE FROM|INSERT OR REPLACE|ON CONFLICT"` over non-test Rust.

| Target | Where | Assessment |
|---|---|---|
| `shifts` (close) | `shift.rs:294` | Allowed only `WHERE status='OPEN'`; afterwards `imm_shift_upd` blocks changes. OK. |
| `sales_items.returned_ea` | `custret.rs:364`, `sync.rs:480` | A cache column. It is outside the hash and outside the trigger column list (`schema.sql:533`, `:772`), and **no reconciliation covers it** (P11). |
| `sales_invoices.fbr_status` / `fbr_invoice_no` | `tv.rs:398`, `:472`, `sync.rs:508` | Outside the trigger column list by design (status only). OK. |
| `stock_batches.remaining_ea` / `batch_status` | `stock.rs:68`, `returns.rs:576`, `sync.rs:474` | Cache and status only. Other columns are blocked by `imm_batch_upd`. The cache is reconciled by `v_stock_discrepancies`. OK. |
| `po_items` DELETE, `purchase_orders` UPDATE | `po.rs:217-220`, `:258`, `:304`, `:333` | Guarded to DRAFT/AUTO_DRAFT in Rust (`po.rs:208`). **There is no DB trigger** on `purchase_orders`, `cycle_counts` or `batch_recalls` (`evidence/schema_probe.log`). Low. |
| `cycle_count_items` / `cycle_counts` | `inventory.rs:502`, `:611`, `:643` | The lock after approval is in Rust only (DECISIONS Stage 5). Low. |
| Sync DELETE | `sync.rs:425-428` | Only `medicine_barcodes`, `salt_interactions`, `prescription_kit_items`, `po_items`. OK. |
| Sync UPDATE of chained rows | `sync.rs:507` | Append-only tables return early. OK. |
| Importer | `importer.rs` | Creates new medicines and an opening GRN only; it never updates a posted row. OK. |
| Debug commands | `src-tauri/src/lib.rs` handler list | None registered. OK. |
| **Restore** | `tv_cmd.rs:250-275`, `restore.rs:200+` | **It replaces the whole DB, and an older backup is accepted.** GAP High. |

**How a wrong bill is corrected today:** by a customer return (RET-INV, `custret.rs`). It is a new chained document that reverses stock, money and the narcotics register. There is no void and no edit.

### P6 detail: master data

- **Medicines:** `product_code`, `dedup_signature` (normalised brand, formula, strength, form, pack) and `barcode` are UNIQUE (`schema.sql:158`, `:166`, `:185`).
- **Importer duplicates:** the importer rejects duplicates inside the file and against the DB, both by signature and by barcode (`importer.rs:295-370`).
- **Suppliers:** name is UNIQUE, plus a case-insensitive Rust check (`suppliers.rs:82`).
- **Customers:** `phone` is UNIQUE after normalisation to international digits.
- **MRP:** lives on the immutable batch (`imm_batch_upd`). A "price change" is a new GRN batch, which is chained.
- **Gap:** the before/after values are missing from the medicine and supplier change logs.

### P7: permission matrix as enforced in Rust (not the UI)

The Owner passes every check. "PIN" means the Owner PIN is verified with `approve_with_owner_pin`.

| Action | Rust check (file:line) | Cashier can self-approve? |
|---|---|---|
| Sell | `pos_sale` (`pos.rs:573-579`, `:622`) | n/a |
| Discount | Rule-based only; rules need Owner + PIN (`td.rs:127-130`, `discount.rs`) | **No** ✔ |
| Customer return / refund | `pos_return` → `approved_by = self`; otherwise Owner PIN (`custret.rs:216-231`) | **Yes** with `pos_return` ✘ (proof) |
| Price / MRP | Set on the GRN by `tm_grn` (`grn.rs:450`); urgent receive self-approves its PO (`grn.rs:447-449`) | **Yes** with `tm_grn` ✘ (proof) |
| Tax rate / medicine edit | Owner only, primary counter (`td.rs:28-31`) | No ✔ |
| Stock write-off | Owner + PIN (`returns.rs`, write_off) | No ✔ |
| Cycle-count adjustment | Start/record `ti_view_stock`; approve Owner + PIN (`inventory.rs`) | No ✔ |
| Supplier return (stock out) | `tm_supplier_return` (`returns.rs`, post_supplier_return); no second approval | **Yes** with that right ✘ (code reading) |
| Cash expense | `pos_sale` (`finance.rs:77-78`); no PIN, no drawer cap | **Yes**, every cashier ✘ (proof) |
| CRV (customer pays in) | `tf_khata_recovery` | n/a (money in) |
| SPV (supplier payment) | Owner (`finance.rs`, post_voucher) | No ✔ |
| Reprint | `pos_sale`; **any invoice** (`pos.rs:1056-1077`) | Yes, any invoice ✘ (proof) |
| Back-dating | No right needed: the PC clock < 24 h back (`guard.rs`) | ✘ (proof) |
| Timezone change | Owner + PIN, refused while a shift is open (`settings.rs` set_timezone) | No ✔ |
| Credit limit | Owner (`customers.rs:138-140`) | No ✔ |
| Restore | Owner + PIN + recovery code (`tv_cmd.rs:255-256`) | No ✔ |

**`tcodes.ts` "need" compared with Rust.** The UI does not grant anything Rust refuses. Mismatches, all on the safe side or display only:
- **TP03 Suppliers:** the UI needs `tp_create_po`, but Rust writes are Owner-only (`suppliers.rs` create/update).
- **TS04:** the UI limits a cashier's list to their own shift, but Rust `receipt_for` reprints any invoice number. **This is the one gap.**
- **TF01:** the UI needs `pos_sale`/`pos_return`; Rust `shift::close` checks only that the shift is the caller's own (`require_open`). Equivalent in effect.

### P8 detail

- **Shift:** proven by triggers and existing tests (`tests_stage5`). Sync keeps a closed shift closed.
- **Day:** no day-close object exists. Reports cut days live from `created_at` (`reports::resolve_days`), so a day's figures can change after the day is "done". Two routes:
  - **Back-dating, up to 24 h.** This is the gap.
  - **A timezone change** re-cuts past days. This is an accepted Owner decision (DECISIONS R0/R1 item 3), so it is not a finding.
- **Day boundary in proof `gap_p8_…`:**
  - Bill A was posted at 2026-12-08 05:00 UTC (10:00 Karachi, 8 Dec).
  - The clock was then set back 23 h, and bill B posted at 2026-12-07 06:00 UTC (7 Dec).
  - `clock_state` stayed `OK`, and the verifier passed.

### P11: what exists and what is missing

**Exists** (`verifier.rs:51-140`):
1. Hash chains, including line digests.
2. Σ payments = invoice total.
3. Batch cache = Σ movements.
4. Party cache = Σ ledger.
5. Narcotics register = controlled stock.

Also: blind shift closing (expected vs declared, `shift.rs:151-200`) and the blind cycle count (stock vs physical).

**Missing** (proposed as test cases only, not implemented; see fix list A1-A6).

---

## (c) Fix list

Each item is small, independent, and meets the Definition of Done in the principles document: test first, golden file unchanged, audit event, no new dependency.

### Must fix before the pilot

**M1. Cash expense: approval and drawer cap (P7, P11).**
- **Where:** `finance.rs` `post_voucher`, kind `EXPENSE`.
- **Change:**
  - (a) Refuse when `shift::expected_for(shift).cash_paisa − amount < 0`, with the message "expense is more than the cash in the drawer".
  - (b) Require the Owner PIN for a cash EXPENSE by a non-Owner (same pattern as `custret.rs:219-229`).
- **Tests first:** `gap_p11_cash_expense_can_exceed_drawer_cash` must now fail to post. `gap_p7_cashier_cash_expense_without_approval_…` must need a PIN.
- **Owner decision:** if the Owner prefers a per-expense limit to a PIN, that needs their approval.

**M2. In-session clock rollback: warn and log, and no bill dated before its shift (P8).**
- **Where:** `guard.rs::check` and `pos.rs` / `custret.rs` / `finance.rs` post paths.
- **Change:**
  - (a) In `guard::check`, when `now` is more than `IGNORE_SECS` behind `highest_tx_timestamp`, persist `clock_state = WARNING` and write a `CLOCK_WARNING` audit row, as Blueprint §1.6 already requires. Selling continues, so §1.6 is not changed.
  - (b) Refuse any posting whose `now` is earlier than the caller's open shift `opened_at`.
- **Tests first:** `gap_p8_clock_set_back_23h_backdates_a_bill_into_yesterday` must show `WARNING` plus one audit row. A bill before `opened_at` must be refused.
- **Note:** the 10 min / 24 h bands must not change.

**M3. Restore must not silently roll back posted documents (P4).**
- **Where:** `restore.rs::verify_into` / `check_backup`, and `tv_cmd.rs::tv_restore`.
- **Change:**
  - Before switching, compare the backup's `chain_heads` (seq per counter and table) with the live DB's.
  - If any is lower, add a failed check "backup is older than this database: N invoices, M returns, K narcotics rows would be removed".
  - Proceed only with an explicit `accept_rollback` flag typed by the Owner.
  - Write `RESTORE_ROLLBACK` (with the counts) into the restored DB's audit chain.
  - `restore_from_backup` (new or broken PC, no live DB) is unchanged.
- **Test first:** adapt `tests_stage6.rs:869-904` so the second restore is refused without the flag.

**M4. Before/after values in master-data change logs (P6).**
- **Where:** `drug.rs` `update_medicine` (`:350-358`), `suppliers.rs:141`.
- **Change:** write the changed fields as `field: old -> new` in the audit `details`. Include `tax_bp`, `is_controlled_drug`, pack and `default_supplier_id`.
- **Test first:** `gap_p6_medicine_tax_change_audit_has_no_before_after` inverted, so the details must contain `tax_bp: 0 -> 1700`.

**Pilot operating rule (Owner, no code).** Do not grant `pos_return`, `tm_grn` or `tm_supplier_return` to any cashier during the pilot. The Owner keeps every shift-closing slip (it carries the off-system chain head).

### After the pilot

| # | Item | Principle |
|---|---|---|
| F1 | Self-approval: refuse the `pos_return` self-approval path when the returning cashier is the invoice's `cashier_id`, or always require the PIN for CASH refunds. Needs an Owner decision, because it changes the Stage 4 decision. | P7 |
| F2 | Urgent receive: require the Owner PIN to approve the `URGENT_AUTO` PO when the receiver is not the Owner (`grn.rs:447-449`). | P7 |
| F3 | Reprint scope: in `pos::receipt_for` with `reprint = true`, a user without `tx_view_sales` may reprint only invoices of their own open shift (mirrors TS04). | P7 |
| F4 | Supplier return: Owner PIN for a supplier return above a value set by the Owner. | P7 |
| F5 | Tax-mode consistency check ("C2"): refuse pricing and write `PRICING_REFUSED_TAX_MODE_MISMATCH` when `app_settings.tax_inclusive` disagrees with the licence `tax_mode`. Un-ignore `target_tax_mode_mismatch_…`. Never auto-change the setting. | P1 |
| F6 | `DENOMINATIONS` parity test: a vitest that reads `shift.rs` and compares it with `tf.ts`, like `localtime.build.test.ts`. | P1 |
| F7 | Fix the false comment at `shopday.ts:4` ("real app never uses these"). | P1 |
| F8 | Immutability triggers for `purchase_orders` (non-draft), `cycle_counts` / `cycle_count_items` (`COMPLETED_LOCKED`) and `batch_recalls` (no delete). Additive migration. | P4 |
| F9 | Day close: an Owner "close day" that records the day's totals as a chained row, and refuses postings dated into a closed day. Needs a plan and an Owner decision. | P8 |
| A1 | **Test plus verifier check:** for each `sales_items` row, `returned_ea = Σ customer_return_items.returned_ea`. Proof: tampering is undetected today (`gap_p11_returned_ea_…`). | P11 |
| A2 | **Test:** for each invoice, `subtotal = Σ mrp·sold_ea`, `discount_total = Σ discount_paisa` and `tax_total = Σ tax_paisa`; same for each return (`refund_amount = Σ refund_line_total`). | P11 |
| A3 | **Test:** TF04 report tax for a day equals Σ invoice `tax_total` + Σ line `tax_included` for invoices whose shop-local date is that day, minus the return share. Run in both tax modes on a seeded week. | P11 |
| A4 | **Test:** each document has exactly its movements. Σ `SALE_OUT` for an invoice = −Σ `sold_ea`; GRN `GRN_IN` = Σ received; RET-INV `CUSTOMER_RETURN_IN` = Σ returned. | P11 |
| A5 | **Test plus report:** non-cash vouchers with `shift_id IS NULL` (`finance.rs:105`) are listed in a "not in any closing" total for the day. | P11 |
| A6 | **Test:** a closed shift's stored `expected_*` equals `expected_for()` recomputed from the immutable rows (detects later inserts that bypass the triggers). | P11 |
| A7 | **Test:** GRN `total_cost` = Σ supplier ledger `GRN` credit = Σ (`received_ea` · cost). | P11 |

---

## (d) UNVERIFIED: a human must test these on a real Windows PC

Nothing in this list was run by me. The reason for each is given.

1. **Tauri shell and real commands.** I did not compile the `trezqora-app` crate (needs Tauri/GTK/WebView2). All proofs ran against `trezqora-core` only. Please confirm that each command in section (b) P7 is refused for a cashier through the real UI and IPC.
2. **Clock rollback on Windows.** Change the Windows clock back 2 h and then 23 h with the app open. Does the posting succeed? Is a banner shown? Is a `CLOCK_WARNING` row written? Repeat after a restart (the boot path at `app.rs:509-536` should log it).
3. **External anchors.** ProgramData file plus `HKCU\Software\TREZQORA` registry mirror (`winreg`): tamper detection and the "anchor missing" path.
4. **Restore of an older backup** from the TV04 screen, with the real `.pre-restore-*` rename on NTFS. How many bills does it remove, and what does the Owner see?
5. **Printing.** Raw spooler (`printers` crate) and TCP 9100: receipt, `*** REPRINT ***` mark, closing slip with head hash.
6. **Installer and first run** on a clean PC: machine-ID binding, recovery code, DB encryption.
7. **LAN sync between two Windows PCs** (only if the pilot uses two counters): `app_settings` (including `tax_inclusive`) relayed from the primary; quarantine behaviour.
8. **Backup folders** on a USB drive and a sync folder; case-insensitive path checks (`settings::windows_inside`).
9. **Speed targets** (all of them): release build on the pilot PC.
10. **`cargo clippy -D warnings`, `npm run build`, and the Windows CI job:** not run here.

---

## (e) Hashes and commands

**Inputs:**
```
db71a5fb131760e91f98bae63949cd9b0612f5ad82c9b37ecebffbc9916ceb4e  6da572c7-trezqora-pos-main_1.zip   (513 files)
8f99c35785168a8e79d6d66fac02b4b420bc4f28366776f41ee0e6a0a33df8a9  a4ad4c7e-TREZQORA_Design_Principles_SAP-inspired.pdf
```

**Toolchain:** rustc/cargo 1.97.0 (pinned by `rust-toolchain.toml`), node v22.23.5, npm 10.9.9, Python sqlite 3.53.1. OS: Linux container.

**Commands run, with exit codes.** All ran in the scratch copy; the pristine copy was only read.

| # | Command | Result |
|---|---|---|
| 1 | `sha256sum *.zip *.pdf` | Hashes above |
| 2 | `npm ci --ignore-scripts` | exit 0 |
| 3 | `npm test` (vitest) | **exit 0**: 25 files, 115 tests passed (`evidence/npm_test.log`) |
| 4 | `npm run lint` (`tsc --noEmit`) | **exit 0** (`evidence/npm_lint.log`) |
| 5 | `cd src-tauri && cargo test -p trezqora-core` (baseline, unmodified code) | **exit 0**: lib 217 passed / 8 ignored; `r2b0_pkr_baseline` 8 passed / 4 ignored; doc-tests 0 (`evidence/cargo_test_baseline.log`) |
| 6 | `cargo test -p trezqora-core gap_ -- --nocapture --test-threads=1` (scratch copy + `tests_audit_gap.rs`, which only adds a test module) | **exit 0**: 8 passed. Each pass confirms a gap (`evidence/proof_tests.log`, source `evidence/tests_audit_gap.rs.txt`) |
| 7 | `cargo test -p trezqora-core --test r2b0_pkr_baseline target_tax_mode_mismatch -- --ignored` | **exit 101** (fails as the project expects; it proves P1) (`evidence/tax_mode_target_test.log`) |
| 8 | `python3 -I schema_probe.py schema.sql migrations/*.sql` (in-memory SQLite: FK lists, tables without `imm_` triggers) | exit 0 (`evidence/schema_probe.log`) |
| 9 | `grep` sweeps: UPDATE/DELETE in non-test Rust; `perms::`/`is_owner`/PIN calls per function; `DENOMINATIONS`/`FIXED_ZONES`/`tax_inclusive`; production TS money maths | Cited inline |

**Not run:** `cargo clippy`, `cargo check` of the Tauri app crate, `npm run build`, ignored `perf_` benchmarks, anything on Windows.

---

## What was completed, what needs the Owner, and the next action

**Completed:**
- All seven in-scope principles were checked against code and graded: P1, P2, P4, P6, P7, P8 and P11.
- The real permission matrix was built from Rust.
- Eight proof tests were written in a scratch copy and pass, which confirms each gap.
- The project's own test suites were run: Rust exit 0, JS exit 0.
- The project's own tax-mode target test was run and fails (exit 101), which confirms P1.
- Fixes are split into 4 pre-pilot items, 9 later items and 7 reconciliation test cases.
- The delivered repo was not modified, nothing was pushed, nobody was contacted.

**Needs the Owner, and why:**
1. **M1 (cash expense):** choose an Owner PIN on every cashier cash expense, or a per-expense limit. Either changes how the counter works.
2. **F1 (`pos_return` self-approval):** the current rule is an Owner-approved Stage 4 decision, and changing it is the Owner's call. Until then, do not grant `pos_return`, `tm_grn` or `tm_supplier_return` to cashiers during the pilot.
3. **F9 (day close):** this is a new control, and the principles require the Owner to approve its plan first.
4. **Windows checks:** the items in (d) need a person at a real PC; I cannot run them.

**The one most important next action:** have the developer agent ship **M1** (drawer cap plus Owner PIN on cashier cash expenses) first. It is the only gap here that any ordinary cashier can use on day one, with no special right and no trace in the closing variance.
