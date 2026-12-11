# SAP-Inspired Principles Audit

Audit base: `main` at `cfb0e2f`. Read-only.
"SAP-inspired" means design principles that SAP ERP / S/4HANA is known for. It is **not** an SAP certification. TREZQORA has no SAP or ISO certification, and no certification evidence exists in the repository.
Ratings: PASS / PARTIAL / FAIL / UNVERIFIED. OUT OF SCOPE BY DECISION items are explained and not scored as defects.

## Part 1. The fifteen principles in the audit brief (section F)

| # | Principle | Rating | Severity of gap | Evidence (short) | Findings |
|---|---|---|---|---|---|
| 1 | Single Source of Truth | PASS | LOW | Rust core owns all rules; UI never prices; C2 tax-mode check; parity tests for duplicated lists | EA-37 |
| 2 | Master Data Management | PARTIAL | LOW | Unique codes/signatures/barcodes; Owner-only, primary-only edits; before/after logs. No approval workflow for a master change; MRP typed on GRN | EA-35 |
| 3 | Data Integrity | PASS | LOW | Triggers, CHECKs, FKs, hash chain, verifier, posting guard, all integer money | EA-19 |
| 4 | Controlled Transaction Posting | PASS | LOW | One `db::posting` gate for every posting; licence, clock, shift, tax-mode checks; source-scan test | EA-07 |
| 5 | Reversal Instead of Deletion | PARTIAL | MEDIUM | Returns, write-offs, counts are new records. A recall or a batch hold cannot be reversed | EA-12 |
| 6 | Complete Audit Trail | PASS | LOW | Chained `audit_log`, Owner-PIN approvals, F8 cancels, reprints, master before/after | EA-22 |
| 7 | Role-Based Authorization | PASS | LOW | Two roles + 8 rights, re-checked in Rust on every command | EA-33 |
| 8 | Segregation of Duties | PARTIAL | MEDIUM | Cashier self-approvals closed; Owner self-approves everything; shared-drawer shifts | EA-21, EA-08 |
| 9 | Approval Workflows | PARTIAL | LOW | Owner-PIN approval at the point of action (PO, write-off, count, refund, urgent GRN, supplier return, expense). No queued or multi-step approvals | EA-21 |
| 10 | Reconciliation | PARTIAL | MEDIUM | Six runtime checks + blind closing; A2-A7 only as tests; no period close; no AP matching | EA-02, EA-11, EA-29 |
| 11 | Exception Management | PARTIAL | MEDIUM | Tamper alert, LAN quarantine, blocked-post messages, backup banner. No quarantine/hold for stock, no force-close of a stale shift, quarantine rows cannot be resolved yet | EA-09, EA-12 |
| 12 | Change Management | PARTIAL | MEDIUM | DECISIONS log, numbered migrations with verified pre-copy, Owner approvals. Undocumented CI security exception; no down-migrations; no downgrade refusal | EA-15, EA-19, EA-20 |
| 13 | Standardized Business Processes | PASS | LOW | One T-code per view, locked key-map, document numbering, same posting path for every document | EA-38 |
| 14 | Traceability | PASS | LOW | Batch on every sale line, document flow view, narcotics register per batch, recall radar. Movements link to documents by text reference only | EA-39 |
| 15 | Reliable Reporting | PARTIAL | MEDIUM | Reports read the same immutable rows; TF04 day totals tested. Live recomputation, no closed periods; TF04 near 1 s at a year of 100k bills | EA-02 |

### Notes per principle

1. **Single Source of Truth (PASS).**
   - Prices, discounts, tax, FEFO, totals and permissions are computed in Rust only; `quote` and `post_sale` both re-price from the database (`core/src/pos.rs:453-570`, `:582-628`). The screen shows Rust's numbers.
   - Previously duplicated lists are now tied by tests: timezones (`src/lib/localtime.build.test.ts`), denominations (`src/lib/denominations.build.test.ts`, F6).
   - Tax mode was held in two places; the C2 start-up check now refuses pricing on a mismatch (DECISIONS line 168).
   - **EA-37 (LOW):** the browser preview mock (`src/lib/mock.ts`) re-implements pricing and rules for the DEMO. It is excluded from the desktop bundle (DECISIONS line 88), but every rule change must be made twice. Tests compare some outputs, not all.
2. **Master Data Management (PARTIAL).**
   - Medicine `product_code`, `dedup_signature` (NFKC-normalised), barcodes are unique; supplier names unique; customer phones unique (`schema.sql:158`, `:166`, `:185`; `core/src/importer.rs` duplicate checks).
   - Edits are Owner-only and primary-counter-only, refused while posting is blocked (DECISIONS line 27). Before/after values are logged (M4).
   - There is no "request -> approve" step for a master change (the Owner just edits), and no effective-dated price list: MRP comes from each GRN batch (DECISIONS line 40). **EA-35 (LOW):** no sanity check of a typed MRP against the last batch.
3. **Data Integrity (PASS).** See `ARCHITECTURE_AND_DATABASE_AUDIT.md` sections 4-6.
4. **Controlled Transaction Posting (PASS).**
   - `db::posting` wraps every posting in one SAVEPOINT that first runs `guard::on_posting` (licence validity, clock state, 24 h rollback refusal, 10 min-24 h WARNING + one `CLOCK_WARNING` row) and finally raises `highest_tx_timestamp` (`core/src/db.rs:109-125`; `core/src/guard.rs:15-49`).
   - A bill, return or voucher dated before the caller's own shift opened is refused (`core/src/shift.rs:52-60`, M2).
   - Test `b1_no_posting_path_bypasses_the_guard` scans the source so a new posting path cannot skip the guard (passed).
   - **EA-07 (LOW):** no idempotency key on `post_sale` (UI flag only).
5. **Reversal Instead of Deletion (PARTIAL, MEDIUM).** Strong for money and stock (see Financial audit A.3-A.4). **EA-12:** a recall is permanent with no release document, and `QUARANTINE` exists in the schema but is never used, so a hold cannot be put on or taken off.
6. **Complete Audit Trail (PASS).**
   - Chained, trigger-protected `audit_log`; events for logins, lockouts, approvals, F8 line removals, held-bill recall, salt advisories, reprints, settings, master changes, restore, clock warnings, tamper alerts.
   - **EA-22 (LOW):** the screen calls the F8 audit command and ignores any error (`src/screens/Ts01.tsx:286` and `:301`, `.catch(() => undefined)`). If that call fails, the line is still removed from the screen with no record. It is a line on an unposted bill, so no money moves.
7. **Role-Based Authorization (PASS).** See Security audit sections 2-3.
8. **Segregation of Duties (PARTIAL).** See Security audit section 6 and Financial audit Part C (EA-08).
9. **Approval Workflows (PARTIAL).** Approvals are "Owner types the PIN at the same screen", not a queue where a request waits for an approver. This suits a shop where the Owner is present. It does not support an absent approver (for example, a branch manager approving later).
10. **Reconciliation (PARTIAL).** See Financial audit A.7 and A.10.
11. **Exception Management (PARTIAL).**
    - Good: Red Tamper Alert from the verifier; LAN rows that would break a rule are held in `lan_sync_quarantine` instead of being lost (DECISIONS line 92); clear blocked-post messages (DECISIONS line 186); backup banner.
    - Gaps: held LAN rows can be seen but not resolved ("a later, separately approved feature", DECISIONS line 92); no stock hold (EA-12); no Owner force-close of an abandoned shift (EA-09); `v_stock_discrepancies` after a LAN merge needs a manual write-off/count to fix.
12. **Change Management (PARTIAL).**
    - Good: every decision is a dated line in `DECISIONS.md`; migrations are additive, numbered, never edited, with a verified copy before upgrade (`core/src/migrations.rs:90-119`); the Owner approves each round.
    - Gaps: `RUSTSEC-2026-0543` ignored in CI with no decision line (EA-15); rollback is manual SQL in migration headers and the runbook, with no tested "down" path (EA-20); an older app version opens a newer database without refusing (EA-19); `CLAUDE.md` says the LD-4 migration plan exists in `audit/R0_R1_LD4_MIGRATION_PLAN.md`, and that file is not in the repository (EA-32).
13. **Standardized Business Processes (PASS).** One T-code per view (DECISIONS line 106), locked key-map (Blueprint 3), same posting gate, same document numbering. **EA-38 (LOW):** list screens are not yet uniform: the shared `DataTable` is used in 3 screens while about 30 other tables are hand-built (grep `<table` in `src/screens`; DECISIONS line 185 "Other lists keep their own tables for now").
14. **Traceability (PASS).**
    - Each sale line stores its batch, cost and MRP (`schema.sql` `sales_items`); each batch links to its GRN and PO line; returns link to invoice lines; the read-only document flow walks PO <-> GRN <-> supplier return <-> claim and invoice <-> return (`core/src/docflow.rs`; DECISIONS line 184).
    - **EA-39 (LOW):** `stock_movements`, `party_ledger_entries` and `narcotics_register` reach their document only through a text `ref_number`, not a foreign key; `party_id` has no FK (10 Dec gap report P2, still true in `schema.sql`). Rust writes them only inside the posting, so it is consistent in practice.
15. **Reliable Reporting (PARTIAL).**
    - Reports read the same immutable rows as the verifier, cut by the shop-local day decided in Rust (DECISIONS line 153). `tf04_day_totals_equal_the_per_invoice_sums` passed.
    - Gaps: no closed periods (EA-02), so a past day can change; cost and margin depend on batch cost typed at GRN; TF04 for a full year at 100k invoices is close to 1 s (see Architecture audit section 9).

## Part 2. The twelve TREZQORA principles

| # | TREZQORA principle | Rating | Severity of gap | Key evidence | Findings |
|---|---|---|---|---|---|
| T1 | One source of truth | PASS | LOW | Same as SAP #1 | EA-37 |
| T2 | Document flow | PASS | LOW | FK chain PO -> GRN -> batch -> supplier return -> claim; invoice -> return; Rust checks line membership; read-only Flow view. Payments have no links (allocations never written) | EA-11, EA-39 |
| T3 | Controlled posting | PASS | LOW | Same as SAP #4 | EA-07 |
| T4 | Reverse, never delete | PARTIAL | MEDIUM | Same as SAP #5; M3 closed the restore rollback gap | EA-12 |
| T5 | Full audit trail | PASS | LOW | Same as SAP #6 | EA-22 |
| T6 | Master data control | PARTIAL | LOW | Same as SAP #2 | EA-35 |
| T7 | Separation of duties | PARTIAL | MEDIUM | Same as SAP #8 | EA-21, EA-08 |
| T8 | Period close | **FAIL** (day level) / PASS (shift level) | HIGH | Shift close is chained and locks the shift. No day or month close exists; F9 is a plan only | EA-02 |
| T9 | Configuration, not code | PARTIAL | LOW | Configurable: cashier rights, compliance toggles, backup paths, printer, profile, timezone, supplier-return PIN limit. Many business thresholds are constants (expiry radar 30 days, Auto-PO cover 7/30 days, backup every 2 h, retention 30 + 12, 500-row list cap, Rs 5,000 default). Some are locked on purpose (Blueprint 0 "IMMUTABLE STANDARD") | EA-40 |
| T10 | One structure everywhere (no icons) | PARTIAL | LOW | No icons (Capsule Round; `moduleIcon.tsx` deleted); only the logo and two data charts on TX01 use SVG. Tables not yet uniform (EA-38). Old amber `bg-warn` token still used for the shell banner (`src/screens/Shell.tsx:95`), pending an Owner decision (DECISIONS line 145) | EA-38 |
| T11 | Control totals | PARTIAL | MEDIUM | Same as SAP #10 | EA-29, EA-02 |
| T12 | Evidence before claims | PASS | LOW | Every round records gates, exit codes, what was NOT run (`audit/LAST_RUN.md`); red-first tests; this audit could reproduce the core test claims (309 passed). One stale claim found (missing LD-4 plan file) | EA-32 |

### T8 Period close in detail (FAIL at day level, HIGH)

- **Fact.** Shift close: `shifts` becomes `CLOSED_LOCKED`, chained, and triggers refuse any later invoice/return/voucher into it (`schema.sql:777-778`, `:791-793`). Confirmed by `tests_stage5` (passed).
- **Fact.** There is no day, month or year close in code (grep for `day_close`, `DAY_END`, `period` in non-test Rust finds none). `docs/F9_DAY_CLOSE_PLAN.md` is a plan waiting for four Owner answers (DECISIONS line 178).
- **Why it matters.** In SAP, a closed posting period cannot receive postings, so reported figures stay fixed. Here:
  - a secondary counter that was offline can sync yesterday's bills today;
  - an Owner timezone change re-cuts past days (accepted decision);
  - nothing records "the figures for 10 Dec as they were at close".
- **Business impact.** Daily cash deposits, tax filings and the owner's daily report cannot be tied to a frozen number. Disputes about "what did we sell yesterday" have no locked answer.
- **Correction.** Approve and build F9 (chained day-close row with totals; refuse postings dated into a closed day; correction only by a chained reopen).

### T9 Configuration, not code (EA-40, LOW)

- Thresholds above live as constants (examples: `core/src/backup_sched.rs:13-17`; `inventory.rs` list caps; Auto-PO windows in `po.rs`). Changing one needs a new release. For a single-country launch this is acceptable and some values are intentionally locked. Before more customers, decide which of these should become Owner settings.

## Part 3. Overall answer for this file

- **Fully implemented:** single source of truth, data integrity, controlled posting, audit trail, role-based authorization, standardized processes, traceability (with text-reference links), evidence before claims.
- **Partly implemented:** master data control, reversal (stock holds and recalls), segregation of duties, approval workflows, reconciliation/control totals, exception management, change management, reliable reporting, configuration-not-code, one structure everywhere.
- **Missing:** period (day/month) close.
- **Out of scope by decision (not scored):** double-entry general ledger (`docs/BLUEPRINT.md:160`), cloud multi-branch sync and loyalty (`docs/BLUEPRINT.md` section 8), FBR connector (DECISIONS line 162).
