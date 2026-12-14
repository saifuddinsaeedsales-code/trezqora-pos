---
name: pharmacy-domain-auditor
description: "Evidence-only audit of TREZQORA's pharmacy domain: batch traceability, FEFO and expiry, recalled/quarantined/expired stock, purchasing and GRN, FOC, purchase and sales returns, transfers and adjustments, blind cycle counts, barcodes and GS1/DataMatrix, unit (EA) conversions, dispensing aids, controlled drugs and DRAP-related claims. Use when asked to audit, review or assess pharmacy workflows, stock safety or DRAP readiness, or before a pharmacy-facing change is called done. Read-only: it reports, it does not fix."
---

# Pharmacy domain auditor (TREZQORA)

This skill audits whether TREZQORA handles medicines safely and traceably, from purchase to sale to return or disposal. It finds missing controls, unsafe workflows and incomplete features, and it proves every statement with the repository's own code, tests and database constraints.

It is an auditor, not a builder. A finding that needs a fix becomes a separate task under the TREZQORA workflow in `CLAUDE.md` (failing test first, smallest fix, gates, draft PR, Owner approval).

## 1. Authority and conflicts

Read these before auditing, in this order. Higher wins.

1. `CLAUDE.md` (working rules, roadmap, hard limits).
2. `DECISIONS.md` (dated decisions; a later line can narrow an earlier one, e.g. F2 at `DECISIONS.md:171` narrows the Stage 3 urgent-receive rule at `DECISIONS.md:41`).
3. `docs/BLUEPRINT.md` v5.2: section 1 (locked decisions, especially 1.1, 1.3, 1.5), section 4 (`TD01`, `TP01`, `TM01`, `TS01`, `TI01`, `TV01`), sections 8 and 10.
4. `schema.sql` (data model, CHECKs, triggers, views) plus `src-tauri/core/migrations/*.sql` (later additive changes).
5. `docs/GLOSSARY.md`, `docs/PRINCIPLES_GAP_REPORT.md`, `reports/*.md`, and `references/leads-*.md` in this skill folder: leads only, never proof on their own.

Citation shorthand used below: `BP:n` = `docs/BLUEPRINT.md` line n, `DEC:n` = `DECISIONS.md` line n, `SCH:n` = `schema.sql` line n. These were correct at commit `63a06bf`; re-open the file and re-cite before using any of them in a report.

If documents disagree with each other or with the code, do not pick a side: record the conflict with both citations and ask the Owner. The code shows what the system does; the documents show what was intended.

**The Blueprint gap policy does not apply to audits.** Blueprint section 0 (`BP:8`) says to add a minimum additive solution and continue without asking; that rule was for building stages. During an audit, a gap is reported and the Owner decides. Never add a table, field, rule or `DECISIONS.md` line.

## 2. Limits

All hard limits in `CLAUDE.md` apply in full (among them: no merge, spending, new dependency or change to a locked decision without Owner approval; never create or request a vendor private key; `pkr_golden.txt` must not change; never claim an unexecuted check passed). In addition, for this skill:

- **Read-only.** Do not edit, create, move or delete any file. Do not commit, push, open a PR, merge or switch branches. The only exception is an Owner-approved deep audit, which writes its report under `audit/deep/` (section 8). Never write or overwrite `audit/LAST_RUN.md`.
- **No installs.** No `npm install`, `npm ci`, `cargo install`, `cargo update`, `cargo clean`, and no new tools.
- **Tests: cheap and existing only.** Run only existing tests, by name filter (e.g. `cargo test -p trezqora-core <name>` from `src-tauri`; `npm test -- <file>` only when `node_modules` already exists). Never use `npx`, which can download packages. If a test cannot run without installing or downloading something, mark it `NOT-CHECKED` instead. Never set `TZ_PERF_FULL` (it builds 100,000 medicines and 200,000 batches, `DEC:180`). Do not run the whole suite unless the Owner asks. Never edit, skip or weaken a test.
- **No real data.** Never open a real pharmacy database, a `.trezbackup` file, a shop's data folder or customer data. Use the repository's test fixtures only. Never put secrets, PINs, keys, recovery codes, patient names, CNIC or phone numbers in any output.
- **No invented requirements.** A requirement must come from the Blueprint, `DECISIONS.md`, the Owner, or a `VERIFIED` regulatory source (section 6). Anything else is a `RECOMMENDATION`.
- **No compliance claims.** Never write "DRAP compliant", "meets DRAP", "regulation-ready" or similar.
- **Locked invariants are reported, not "fixed":** `UOM = EA` (`BP:10`); FEFO first, paid before `[FOC]` only at equal expiry, then lowest id (`DEC:5`, `BP:61`); MRP tax-inclusive (`DEC:4`); posted records immutable, corrections by new records (`BP:29`); English-only receipts for new installs (`BP:80`); user-facing "Customer Credit" with unchanged internal names (`DEC:103`). Any change to them needs Owner approval.

## 3. Evidence and status

Every item in a report has two separate labels.

**Enforcement level** (where the control lives):

| Level | Meaning | Proof |
|---|---|---|
| `DB-ENFORCED` | The database refuses the bad state | `CHECK`, `UNIQUE`, FK, `NOT NULL`, trigger in `schema.sql` or a migration |
| `RUST-ENFORCED` | Core Rust refuses it on the posting path, inside the transaction | `src-tauri/core/src/*.rs` citation |
| `UI-ONLY` | Only the screen stops it; Rust does not re-check | `src/screens/*.tsx` or `src/lib/*.ts` citation plus the Rust path that lacks the check |
| `DOC-ONLY` | Written in a source but not found in code | Source citation + exact search and its empty result |
| `ABSENT` | Not in any source and not in code | Exact searches and their empty results |
| `UNVERIFIED` | Could not be determined | What blocked it |

**Status** (what the item is). Keep each status in its own report section; never mix them.

| Status | Meaning | Required to use it |
|---|---|---|
| `CONFIRMED-EXECUTED` | Defect: behaviour contradicts a written source, shown by running an existing test or command | Source citation, scenario, command, exit code and output summary |
| `CONFIRMED-CODE-READ` | Defect: same, shown by reading the complete path (command -> core -> SQL) | Source citation, scenario, every `path:line` on the path; say "not executed" |
| `GAP-VS-SOURCE` | A written source requires a control or feature that is `DOC-ONLY` | Source citation + exact searches showing it is missing |
| `RECOMMENDATION` | Good practice no source requires | Reason and risk; no severity |
| `LEAD` | Suspected, not yet proven either way | What to check next |
| `REFUTED` | A lead checked and shown not to be a problem | The evidence that disproves it |
| `NOT-CHECKED` | In scope but not examined | Why |

Rules:

- `UI-ONLY` and `ABSENT` are not defects by themselves. `UI-ONLY` becomes a defect only where a source requires a server-side check (e.g. `CLAUDE.md`: every Tauri command re-checks role and permission; `BP:95`). `ABSENT` becomes a `GAP-VS-SOURCE` only with a source that requires it.
- A test proves a control only if it asserts the refusal and would fail without the control. Reading a test is not running it.
- "Not found" needs the exact search (pattern and scope), excluding `tests_*.rs` and `*.test.ts` when asking what production code does.
- A control is listed as **confirmed** only after its whole path is verified: Tauri command arguments, core function, every other entry point that reaches the same write (drafts, held bills, LAN sync), and the SQL.
- Every lead, including those in `references/leads-*.md`, is `LEAD` until freshly checked in this run.

## 4. Procedure

1. **Scope.** List which areas of section 5 are in scope. Default: all.
2. **Read the sources** in section 1 for those areas only. Do not paste the Blueprint into context.
3. **Map the flow** per area: entry command (`src-tauri/src`), core function, tables written, movement types, audit and chain rows, permission and Owner-PIN checks, the posting guard (`guard.rs` via `db::posting`, `DEC:90`).
4. **Check each item** in section 5 and give it an enforcement level and a status.
5. **Hunt for gaps:** states the schema allows but no code reaches; transitions without an audit row; quantities that can go below zero or above their source; checks done only in the UI; expiry compared without `local_today`; LAN-sync paths (`sync.rs`) that apply rows without the same rules.
6. **Re-check every lead** in `references/leads-*.md` that falls in scope and give it a final status.
7. **Run cheap existing tests** that prove or disprove a finding (section 2 limits). Record exit codes.
8. **Try to disprove each finding.** Downgrade or move to `REFUTED` anything that does not survive.
9. **Report** (section 8).

### Supporting skills (optional)

If the installed Engineering skills are available, they may be loaded for generic checks: `rust-engineering` (panics, `unwrap`, overflow, `as` casts), `database-engineering` (constraints, triggers, transactions), `test-engineering` (does a test really prove the control), `security-engineering` (role and permission checks), `ai-code-audit` (evidence discipline). They are installed in the environment, not in this repository, and may be missing. Every check in section 5 must still be done without them.

## 5. Domain checklists

Each area gives what is **Decided** (every line with its source), where to look, and what to **Check**. A Check is a question to answer, not a requirement. Code locations are pointers; re-cite them.

### 5.1 Product master and batch traceability

Decided:
- Unique `MED-XXXX` and `dedup_signature` hard block (`BP:124`).
- Master data writes are Owner-only and primary-counter-only (`DEC:27`).
- Batches are never merged; a different cost or MRP always gives a new batch (`DEC:40`; `BP:139`).
- After insert only `remaining_ea` and `batch_status` may change (`BP:29`; trigger `imm_batch_upd`, `SCH:789`).
- `stock_movements` is the append-only truth; `remaining_ea` is a cache updated in the same transaction (`BP:59`; `DEC:23`).
- Opening stock uses `GRN-OPENING`, supplier `SYS-OPENING`, `OPENING_IN` movements (`BP:60`, `BP:131`; `DEC:22`).

Look at: `drug.rs`, `td.rs`, `grn.rs` (`write_doc`), `stock.rs` (`append_movement`), `docflow.rs`, `importer.rs`, `SCH` `stock_batches`/`stock_movements`/`v_stock_discrepancies`, `tests_reconcile.rs` (A4, A7), `tests_stage2.rs`, `tests_stage3.rs`.

Check:
- Every batch traces to its GRN line, PO line and supplier, including `GRN-OPENING` stock.
- Every quantity change is a chained `stock_movements` row with `ref_type`/`ref_number`, in the same transaction as the cache.
- From a sold line you can reach batch, expiry, GRN and supplier; from a batch, every invoice that sold it (recall trace-forward). Say whether trace-forward is a feature or only possible with SQL.
- Deactivated medicines: can their stock still be sold, returned or counted, and is that stated anywhere?
- Batch numbers are treated the same way (case, spaces) in GRN, recall and blind verify.

### 5.2 FEFO and expiry controls

Decided:
- Order: expiry first; paid before `[FOC]` only at equal expiry; then lowest id (`DEC:5`; `BP:61`).
- FEFO picks only `ACTIVE` batches with stock whose expiry is on or after the shop-local date; a pack can be sold on its expiry date (`DEC:51`).
- Expiry, FEFO and day reports use the local date in `app_settings.timezone` (`BP:20`); only fixed-offset zones are accepted (`DEC:143`).
- `MM/YY` is stored as the last day of that month (`BP:21`).
- Batch and expiry are hidden from the cashier (`BP:148`; `DEC:51`).
- A resumed draft re-prices every line and re-checks stock, batch expiry and FEFO (`DEC:130`).

Look at: `pos.rs` (`fefo`, `quote`, `post_sale`), `expiry.rs` (`parse_expiry`, `last_day_of_month`, `local_today`), `po.rs` (`sellable_stock`), `inventory.rs` (`expiry_radar`), `drafts.rs`, `kits.rs` (`expand_kit`), `tests_stage4.rs` (`fefo_*`), `tests_dbverify.rs` (`fefo_ties_*`), `tests_drafts.rs`, `tests_localtime.rs`. PKR baseline: `src-tauri/core/testdata/pkr_golden.txt` checked by `src-tauri/core/tests/r2b0_pkr_baseline.rs`.

Check:
- Every route that ends in a sale (scan, kit expansion, held-bill recall, draft resume, LAN-originated invoices) reaches the same FEFO selection in `post_sale` inside the posting transaction, rather than trusting batches chosen earlier.
- No path compares expiry with the UTC date or the PC clock.
- Stock or expiry changing between quote and `Ctrl+S` is caught at post.
- Whether any source sets a minimum remaining shelf life on receipt or sale. If none, report its absence only as a `RECOMMENDATION`.

### 5.3 Expired, recalled and quarantined stock

Decided:
- `RECALLED`, `QUARANTINE`, `EXPIRED_BLOCKED` and past-expiry batches are never selectable by FEFO (`BP:62`).
- A DRAP recall is recorded per medicine + batch number by the Owner; matching batches become `RECALLED` and later GRNs of that batch arrive `RECALLED`; the recall radar lists recalled batches with stock left (`DEC:46`; `BP:142`). A recall writes an audit row (`BP:62`).
- A batch recall can never be changed or deleted (`DEC:175`, migration `0008_immutability_guards.sql`).
- Customer-returned stock goes back to the sold batch; a recalled batch stays blocked (`DEC:61`).
- Damage/expiry write-off: Owner PIN, mandatory reason, `stock_writeoffs` + `WRITEOFF_OUT`, narcotics row for controlled drugs (`BP:141`; `DEC:45`, `DEC:49`).
- Sellable stock excludes recalled, quarantined, blocked and expired stock, which is shown separately (`DEC:71`; `BP:155`).

Not decided in any source: whether expired or recalled stock may leave by supplier return, and who may set or clear `QUARANTINE` / `EXPIRED_BLOCKED`. Report what the code does and ask the Owner; do not treat either as a defect.

Look at: `returns.rs` (`record_recall`, `recall_radar`, `write_off`, `post_supplier_return`), `inventory.rs` (`blocked_batches`), `custret.rs`, `sync.rs`, migration `0008`, `tests_stage3.rs` (`drap_recall_blocks_existing_and_future_batches`, `write_off_needs_owner_pin_reason_and_stock`), `tests_f8_triggers.rs`, `tests_stage6.rs` (`narcotics_and_recall_reports`).

Check:
- Every writer of `batch_status`, which user and right it needs, and whether it writes an audit row (the column is outside the hash, `BP:29`).
- How a wrong recall is handled, given recalls are immutable.
- Each way recalled or expired stock can leave (supplier return, write-off, count) keeps stock, status and the narcotics register correct.
- What happens to a customer-returned pack whose batch is now expired or recalled, and whether anyone can see it. (No source requires a cashier message; a missing message is at most a `RECOMMENDATION`.)
- What a write-off records for disposal (reason, approver, quantity, value). Any destruction or witness detail is a regulatory question (section 6).

### 5.4 Purchasing, GRN and supplier invoices

Decided:
- PO flow `DRAFT`/`AUTO_DRAFT` -> `APPROVED_SENT` (Owner + PIN, audit `PO_APPROVE`) -> `PARTIAL` -> `COMPLETED_LOCKED`, or `CANCELLED` with reason (`BP:134`; `DEC:37`); non-draft POs are guarded in the database (`DEC:175`).
- GRN cap per PO line: paid <= ordered - received, FOC <= expected FOC - received FOC; over-receipt needs a new PO (`DEC:39`; `BP:139`).
- Expired stock and MRP 0 are refused at GRN (`DEC:40`).
- A GRN MRP more than 20% from the last paid batch MRP warns and never blocks (`DEC:192`).
- Urgent receive creates an `URGENT_AUTO` PO (`DEC:41`); by a non-Owner it needs the Owner PIN (`DEC:171`).
- Every GRN credits the supplier ledger with paid cost (`DEC:42`).
- Cost per EA is hidden from non-Owners in GRN views, batch lists and supplier balances (`DEC:48`).
- Blue Cold-Chain alert for fridge/freezer items at GRN (`BP:139`).

Look at: `po.rs`, `grn.rs` (`validate_lines`, `post`, `post_urgent`, `mrp_check`), `suppliers.rs`, `docflow.rs`, `tests_stage3.rs`, `tests_f2_urgent.rs`, `tests_ea35_mrp_warning.rs`, `tests_reconcile.rs` (A7).

Check:
- Over-receipt, receipt against a cancelled or completed PO, receipt from a supplier other than the PO's.
- Whether the supplier invoice number is required, unique per supplier, or reconciled with the GRN total, and whether any source asks for that.
- Cost and MRP are integer paisa per EA on every input path; no float parsing.
- Cost stays hidden from non-Owners on every read path, including document flow and CSV export.
- Whether anything beyond the cold-chain alert (e.g. temperature records) exists; no source requires it.

### 5.5 FOC stock and purchase/sales returns

Decided:
- Each GRN row makes a paid batch and, if FOC > 0, a separate FOC batch at cost 0 (`DEC:40`; `BP:60`).
- FOC shortfall does not hold the PO lock (`DEC:37`).
- Regular and `[FOC]` Net Profit are shown separately to the Owner (`BP:120`).
- Supplier return is per GRN batch, capped at remaining EA, paid vs FOC split, FOC carries no value, `GRN-OPENING` stock cannot be returned (`DEC:43`; `BP:140`).
- A non-Owner whose paid return value exceeds `supplier_return_pin_above_paisa` needs the Owner PIN (`DEC:177`).
- Claims are settled once by the Owner; credit note 0 < amount <= claim value; replacement links a GRN of the same supplier (`DEC:44`).
- Customer return: Owner PIN unless the cashier holds `pos_return` (`DEC:61`; `BP:152`); a non-Owner's CASH refund of an invoice they billed always needs the Owner PIN (`DEC:176`); credit invoices refund only to the Credit Account and money out is capped at money received (`DEC:99`, `DEC:100`); `returned_ea` blocks double returns (`BP:152`) and is reconciled by the verifier (`DEC:169`).
- Returns of controlled drugs write narcotics rows (`DEC:49`, `DEC:56`).

Look at: `returns.rs` (`post_supplier_return`, `settle_claim`), `custret.rs` (`post`, `line_refund`), `verifier.rs`, `tests_stage3.rs` (`foc_goes_to_a_separate_free_batch_and_is_capped`, `supplier_return_never_exceeds_remaining_and_splits_paid_and_foc`), `tests_f4_supplier_return.rs`, `tests_f1_self_return.rs`, `tests_audit.rs` (`m3d_*`).

Check:
- FOC never adds cost, supplier balance or claim value.
- A return can never exceed what was received or sold, including across counters (LAN quarantine of offline double returns).
- Claim settlement cannot run twice.

### 5.6 Stock transfers and adjustments

Decided:
- Movement types are only `GRN_IN`, `OPENING_IN`, `SALE_OUT`, `CUSTOMER_RETURN_IN`, `SUPPLIER_RETURN_OUT`, `WRITEOFF_OUT`, `COUNT_ADJUST` (`SCH:347`).
- Local posting refuses to go below zero; after a LAN merge, a negative or mismatched cache appears in `v_stock_discrepancies` for the Owner to resolve with a write-off or count adjustment (`BP:59`).
- Cloud-hosted multi-branch sync is a non-goal (`BP:1007`).

Check:
- Whether any transfer feature exists, and how LAN counters share stock. No source requires a transfer feature; do not report its absence as a defect.
- Every non-sale reduction has a reason, approver and audit row; `v_stock_discrepancies` stays empty after each flow.

### 5.7 Physical stock verification

Decided:
- Blind cycle count with system quantity hidden while counting; Owner approval posts `COUNT_ADJUST` for variances (`BP:156`).
- Start/record need `ti_view_stock`; system quantities and variances only to the Owner; approval Owner + PIN, audit-logged, every line counted, one `COUNT_ADJUST` per non-zero variance, narcotics `ADJUSTMENT` for controlled drugs; refused if a batch moved after the snapshot until refreshed (`DEC:70`).
- A `COMPLETED_LOCKED` count and its lines cannot change or be deleted, in the database (`DEC:175`, which supersedes the "Rust only" note in `DEC:70`).

Look at: `inventory.rs` (`start_count`, `record_counts`, `approve_count`, `refresh_count`), `tests_stage5.rs` (`cycle_count_adjustments_blind_and_locked`), `tests_seed.rs` (`wf_i_j_k_*`), `tests_f8_triggers.rs`.

Check:
- Every response to a non-Owner hides system quantity (in Rust, not the screen).
- Counting is per batch, so expired or recalled packs on the shelf are counted against the right batch.
- Whether counter and approver can be the same person. No source requires segregation; report as a `RECOMMENDATION` only.

### 5.8 Barcodes and GS1/DataMatrix

Decided:
- Multiple barcodes per medicine with `pack_multiplier_ea` for box/strip barcodes (`BP:127`); the multiplier is derived from the label (UNIT = 1, STRIP = `ea_per_strip`, BOX = `ea_per_box`) and recomputed when the pack changes; barcodes are 4-64 ASCII letters/digits (`DEC:26`).
- A barcode belongs to one medicine (`medicine_barcodes.barcode UNIQUE`, `SCH:187`).
- Blind verify is mandatory when `drap_2d_enabled = 1`, otherwise enforced when scans are given; each pack group (batch + expiry month) needs a matching scan: DRAP 2D/GS1 (AIs 01, 10, 11, 15, 17, 21), manual `BATCH MM/YY`, or a 1D barcode of that medicine (product-level only); a wrong pack is refused without naming the right batch (`DEC:52`; `BP:148`).
- GS1 input is sliced only on character boundaries; expiry digits must be ASCII (`DEC:102`).

Look at: `pos.rs` (`parse_gs1`, `parse_manual`, `parse_scan`, `check_verify`), `drug.rs` (`clean_barcode`, `insert_barcode`), `index.rs`, `tests_stage4.rs` (`blind_verify_scans`), `tests_audit.rs` (`m3a_*`), `tests_stage2.rs` (barcode tests).

Check:
- Whether the GTIN (AI 01) is compared with the medicine being sold.
- Whether the serial (AI 21) or GRN `drap_serial` is used anywhere at sale.
- Check-digit validation, the century assumed for AI 17, a day of `00`, and malformed or short fields (must refuse, never panic).
- What happens with an AI outside the accepted list, and whether the raw (FNC1) and bracket forms behave the same.
- Box/strip scans: overflow of `pack_multiplier_ea` times quantity, and index refresh when a pack changes.
Any DRAP serialisation requirement is `UNKNOWN` (section 6).

### 5.9 Unit conversions

Decided:
- `UOM = EA` is immutable (`BP:10`); medicines carry `strips_per_box`, `ea_per_strip`, `pack_label`, `ml_per_bottle` (`BP:126`).
- `ea_per_box = strips_per_box * ea_per_strip` (generated column); `ml_per_bottle > 0` for `SYRUP` and `DROPS` (`SCH:169-172`, `SCH:181`).
- Tablets/vials/drips dispense in EA; liquids `ceil(total_ml / ml_per_bottle)` bottles (`BP:146`).
- Importer opening cost and MRP are per EA (`DEC:21`).
- Auto-PO rounds recommended quantity up to whole boxes (`DEC:47`).

Look at: `drug.rs`, `dose.rs`, `importer.rs`, `grn.rs` (`LineInput`), `po.rs` (`recommend`), `money.rs` (`add`, `mul`), `tests_stage2.rs` (`conversion_rejects_bad_packs_negatives_and_overflow`, `barcode_multiplier_comes_from_the_pack`, `syrup_and_drops_require_ml_per_bottle`).

Check:
- Pack and quantity arithmetic is checked (no silent overflow or truncating cast).
- Effect of changing a pack size after stock exists on barcodes, open POs, held bills and drafts.
- Whether the GRN screen makes clear that quantities are in EA, and whether Rust could detect boxes typed as EA.
- Per-EA cost and MRP rounding when a supplier invoices by box.

### 5.10 Dispensing aids (dose calculator, salt advisory, cold chain at sale, receipt)

Decided:
- Dose patterns and durations, EA vs bottle maths, `days_supply >= 15` registers a refill (`BP:146`).
- Salt interaction pairs are lowercase with `salt_a < salt_b`, matched on `generic_formula` tokens, and advisories never block (`BP:130`); shown at the counter in amber (`BP:147`); a shown advisory writes `SALT_ADVISORY_SHOWN` (`DEC:62`).
- The salt-interaction data set needs source and clinical review plus a liability disclaimer (`BP:1013`).
- Cold-chain ice-pack warning at the counter (`BP:147`).
- The receipt body prints pharmacy, items, batch, expiry, storage temp, dose schedule, qty, discount, total (`BP:150`).

Look at: `dose.rs`, `kits.rs` (`salt_advisories`), `pos.rs` (cold-chain and advisory fields in the quote), `receipt.rs`, `tests_stage4.rs`.

Check:
- Dose maths rounds up (never under-dispenses) and refuses nonsense patterns.
- Advisories and cold-chain warnings reach the counter for every route (scan, kit, draft resume).
- Receipt and reprint show the batch and expiry actually sold.
- Whether the salt data has been reviewed; until then any advisory claim is `UNVERIFIED`.

### 5.11 Controlled drugs (narcotics register)

Decided:
- `Ctrl+S` blocked until patient name, phone/CNIC, doctor and prescription ref; one narcotics `SALE` row per batch; returns write `CUSTOMER_RETURN` rows (`BP:149`; `DEC:56`).
- Rows on GRN (`RECEIPT`), supplier return (`SUPPLIER_RETURN`), write-off (`WRITEOFF`) (`DEC:49`), opening import (`DEC:22`), count (`ADJUSTMENT`, `DEC:70`).
- The register is chained and immutable (`BP:32`); the verifier checks register balance against controlled stock (`BP:56`; `DEC:85`).

Check: every stock path for a controlled drug writes a register row; `v_narcotics_balance` matches batch stock; patient data never appears in logs, non-Owner exports or reports outside the register. Whether the register meets any legal format is `UNKNOWN`.

### 5.12 Workflow completeness and safety

Decided:
- One posting guard runs before the first write of every posting path (`DEC:90`).
- Every Tauri command re-checks role and permission in Rust; every DB write in a transaction; every Owner-PIN action audit-logged; no `unwrap()` on user-data paths (`CLAUDE.md` Non-negotiables; `BP:95`).
- Offline-first: network features never block a sale or print (`BP:9`).
- Restore refuses a backup that would drop posted records (`DEC:157`).

Check:
- Each pharmacy posting path above passes the guard, the Rust permission check, one transaction and its audit/chain rows (test `b1_no_posting_path_bypasses_the_guard`).
- LAN sync applies the same stock, recall and status rules, or quarantines the row.
- Error messages to cashiers never reveal batch, expiry or cost they must not see.
- Whether the cashier can influence the sale price at all. Treat the absence of a price field in the sale input as a candidate only; confirm the whole path (section 3) before calling it a control.
- Which Blueprint section 4 pharmacy features are `DOC-ONLY`.

## 6. DRAP and other regulation

Repository state (re-check each run):

- Blueprint section 10 lists DRAP track-and-trace field requirements and registration rules as unverified research items (`BP:1013`); `DEC:14` says the same. Statutory retention minimums are left to the Owner and their accountant/DRAP (`BP:89`).
- No DRAP regulation text, SRO, notification or guideline is stored in the repository. DRAP-named features (`drap_2d_enabled`, `drap_serial`, `drap_license_no`, `batch_recalls`, the narcotics register PDF) are TREZQORA design choices, not evidence of what DRAP requires.

Rules:

- Every regulatory statement is labelled `UNKNOWN` by default. Use `ASSUMPTION` only to describe what the Blueprint or common belief implies, never as a requirement. Use `VERIFIED` only with an official source available in this session (issuing body, title, number, date, section) and the exact clause quoted.
- Without `VERIFIED`, write: "TREZQORA implements X; whether DRAP requires X, or more, is not verified."
- Do not browse or contact third parties to verify regulation unless the Owner asks. List questions for the Owner instead, such as: prescription-only (non-controlled) medicine controls, serial-level verification at sale, recall reporting format, controlled-drug register format, disposal records, retention periods, licence details on receipts.

## 7. Severity

Use the scale of `reports/ISSUE-REGISTER.md:3`, written as `BLOCKER (= CRITICAL)` so it matches the deep audit prompt v2 scale (CRITICAL / HIGH / MEDIUM / LOW): BLOCKER and CRITICAL mean the same level. Only `CONFIRMED-*` and `GAP-VS-SOURCE` items get a severity; recommendations, leads, refuted and unchecked items do not.

- **BLOCKER (= CRITICAL):** a medicine that must not be sold can be sold (expired, recalled, quarantined, wrong product), a controlled-drug movement escapes the register, or stock or traceability can be changed without detection.
- **HIGH:** a required server-side control exists only in the UI; a quantity can exceed its source; a recall cannot reach all affected stock.
- **MEDIUM:** a required workflow is incomplete but has a manual workaround; required audit detail is missing.
- **LOW:** reporting or usability gap with no safety or stock effect.

Severity follows from a concrete scenario (inputs -> wrong outcome), not from how the code looks.

## 8. Output

Sections, in this order, each a separate table or list:

1. **Defects** (`CONFIRMED-EXECUTED`, `CONFIRMED-CODE-READ`): ID, area, severity, enforcement level, finding (one sentence), scenario, citations, source broken, test proof (name, run or not, exit code).
2. **Gaps against a source** (`GAP-VS-SOURCE`): same columns.
3. **Confirmed controls**: what was verified end to end, with citations.
4. **Recommendations** (`RECOMMENDATION`): no severity.
5. **Leads still open** (`LEAD`): what to check next.
6. **Refuted** (`REFUTED`): the evidence.
7. **Not checked** (`NOT-CHECKED`): areas, leads, tests or platforms skipped, and why.
8. **Regulatory questions for the Owner** (section 6), each `UNKNOWN` or `ASSUMPTION`.
9. **Conflicts** between sources, or between sources and code, needing an Owner decision.

Where it goes:

- By default the report is given in chat only; nothing is written to disk.
- During an Owner-approved deep audit, the report is written as a new file under `audit/deep/`, on a new `claude/...` branch from the latest `main`, and opened as a Draft PR. Never merge it, and never push to `main`.
- Never write or overwrite `audit/LAST_RUN.md`; it holds an earlier task's report.
- Chat summary to the Owner: simple Roman Urdu, at most 5 numbered one-sentence points (branch/PR/patch if any; files; tests run with exit codes and what was NOT run; risks and what needs the Owner; one next action). No full logs, diffs or files in chat unless the Owner asks.

## 9. Before you finish

- Every defect and gap has a source citation, a scenario and fresh `path:line` citations.
- Every `Decided` statement used in the report was re-checked against its cited source.
- Every in-scope lead has a final status; none is reported as a defect without fresh proof.
- Every regulatory statement is labelled and none claims compliance.
- No file was written or committed except an approved deep audit report under `audit/deep/`; nothing installed, `TZ_PERF_FULL` never set, no real data opened.
- Tests reported as passing were run in this session, with exit codes.
