# TREZQORA — Enterprise Pharmacy Business Operating System (MASTER BLUEPRINT v5.2)

> v5.2 = v5.1 + architecture-review fixes (Section 12). `schema.sql` v5.2.0 (Section 5, also shipped as the standalone `schema.sql`) is the single source of truth for data; it was executed and constraint-tested in SQLite 3.53. Locked decisions live here; `CLAUDE.md` holds only the short working rules.

## 0. EXECUTION DIRECTIVES (ZERO EXTERNAL BLOCKERS + STAGE-GATED BUILD)
- **NO EXTERNAL BLOCKERS:** Never pause or ask for fieldwork, shop timings, owner interviews, accountant quotes, tax answers, or hardware tests. Use the locked decisions in Section 1 immediately.
- **THE ONLY PERMITTED PAUSE IS THE STAGE-END STOP.** Build strictly ONE Stage at a time (`STAGE 1` -> `STAGE 6`). At stage end: run `cargo check`, `cargo clippy -- -D warnings`, `cargo test`, `npm run build`; summarize in 3 concise bullets; **STOP** until the user replies `"NEXT STAGE"`. A stage-end stop is not a "gate".
- **BLUEPRINT GAP POLICY:** If a feature in this blueprint needs a table/field/rule that is not written here, add the *minimum additive* solution consistent with Section 1, record it in `DECISIONS.md` (one line each), and continue. Never skip the feature, never ask.
- **100% OFFLINE-FIRST:** Core POS, stock, billing, printing, licensing and backups-to-disk need zero network. Optional network features (cloud backup, WhatsApp, FBR submission, LAN sync) must never block a sale or a print.
- **IMMUTABLE STANDARD:** Key bindings, `UOM = EA`, FEFO/FIFO, Blind Closing, hash-chain/immutability triggers and Ed25519 licensing cannot be altered by users. Configurable only: Cashier Permissions, Compliance toggles (DRAP/FBR/SRB), Backup paths, and non-behavioral Hardware & Receipt setup (printer, header/footer, receipt language).
- **PERFORMANCE TARGETS (4 GB RAM Windows PC, 50,000 SKUs):** in-memory index lookup `<0.5 ms`; barcode scan to line on screen `<=5 ms p95`; search keystroke to results `<=50 ms p95`; `Ctrl+S` to print job submitted `<=300 ms`; cold start `<=3 s`. Tests must assert these where measurable, in a separate non-blocking CI job on a reference machine (shared CI runners are too noisy to gate on).

## 1. LOCKED ENGINEERING DECISIONS (apply from Stage 1)

### 1.1 Money, percentages, time
- All money is **INTEGER paisa** (`_paisa` columns). UI shows PKR with 2 decimals. Importer converts PKR decimals to paisa (round half up). **No floating point for money anywhere** (Rust: `i64`).
- Percentages are **INTEGER basis points** (`_bp`, 1% = 100 bp). Line discount = `mrp*qty*bp/10000` rounded half up to paisa, computed per line.
- Totals: `grand_total = subtotal - discount_total + tax_total + rounding_diff`; `rounding_diff` rounds to the nearest whole rupee. DB `CHECK` constraints enforce line and invoice arithmetic.
- **Tax model:** `app_settings.tax_inclusive` (default 1) means MRP already contains tax: `tax_paisa = 0` and the contained tax is stored in `tax_included_paisa` (informational, hashed). When 0, tax is added on the discounted line amount (`tax_paisa`). Line total = `mrp*qty - discount + tax_paisa` in both modes.
- **Local date rule:** expiry checks, FEFO eligibility, refill dates and day/shift reports use the local date in `app_settings.timezone` (default `Asia/Karachi`), never the UTC date.
- All timestamps stored **UTC** `YYYY-MM-DD HH:MM:SS`; UI converts to local time. Dates `YYYY-MM-DD`. Expiry typed as `MM/YY` is stored as the last day of that month.

### 1.2 Counters, IDs and document numbers
- Every install has exactly one **primary counter** (`C1`, created by the First-Time Wizard). Additional LAN counters are `C2`, `C3`... up to `license.max_counters`.
- **ID allocation (Rust, explicit ids):** `id = ((counter_no - 1) << 40) | local_seq`. Counter 1 yields plain small ids. This prevents id collisions when LAN data merges. Never rely on auto-increment for synced tables.
- **Document numbers** come from `doc_sequences(counter_id, doc_type)`. Counter `C1` format: `INV-000123`, `PO-104`, `GRN-000045`; other counters add the code: `INV-C2-000123`. Omni-Bar jumps accept both forms (`TM PO-104`).

### 1.3 Immutability
Posted records are protected by database triggers (see schema Section 17): chained records, their line items, ledger rows, stock movements and the audit log cannot be updated or deleted. The only post-posting mutable fields are: `sales_items.returned_ea`, `sales_invoices.fbr_status/fbr_invoice_no` (both excluded from hashes), `po_items` receipts, and `stock_batches.remaining_ea/batch_status`. **Corrections happen only through new records:** a wrong posted invoice is reversed with a full `RET-INV` (Owner PIN), never edited or voided in place.

### 1.4 Tamper-evident hash chain (keyed)
- **Chained tables:** `sales_invoices`, `grns`, `customer_returns`, `supplier_returns`, `supplier_claim_settlements`, `ledger_vouchers`, `shifts` (set at close), `stock_writeoffs`, `stock_movements`, `party_ledger_entries`, `narcotics_register`, `audit_log`.
- **Chain scope = (counter_id, table).** Each counter appends only to its own chains (`chain_seq` = 1, 2, 3...), so LAN counters never fork a chain. The Verifier checks every (counter, table) chain independently.
- **Key:** `chain_key = HKDF-SHA256(chain_master_secret, "TREZQORA_CHAIN_V1")`. `chain_master_secret` is 32 random bytes generated at first-run on the primary, stored inside the SQLCipher DB wrapped with the hardware-derived key, and handed to LAN counters at pairing. A keyed HMAC prevents anyone from recomputing a valid chain after editing rows.
- **Genesis:** `prev_hash` of `chain_seq = 1` is `hex(HMAC(chain_key, "GENESIS_TREZQORA_V1|" || counter_code || "|" || table_name))`.
- **Row hash:** `row_hash = hex(HMAC-SHA256(chain_key, prev_hash 0x1F table_name 0x1F counter_id 0x1F chain_seq 0x1F field_1 0x1F field_2 ...))`. Integers in decimal, text as stored (no trimming), NULL as the single byte `0x00`. `0x1F` = unit separator.
- **Hashed fields per table (in this order):**

| Table | Fields |
|---|---|
| `sales_invoices` | invoice_number, shift_id, cashier_id, customer_id, payment_mode, subtotal_paisa, discount_total_paisa, tax_total_paisa, rounding_diff_paisa, grand_total_paisa, offline_qr_payload, items_digest, created_at |
| `grns` | grn_number, po_id, supplier_id, supplier_invoice_no, total_cost_paisa, received_by, items_digest, created_at |
| `customer_returns` | return_number, original_invoice_id, shift_id, refund_mode, refund_amount_paisa, processed_by, approved_by, items_digest, created_at |
| `supplier_returns` | gate_pass_number, grn_id, supplier_id, total_paid_cost_paisa, created_by, items_digest, created_at |
| `supplier_claim_settlements` | return_id, settlement_type, credit_amount_paisa, replacement_grn_id, settled_by, notes, created_at |
| `ledger_vouchers` | voucher_number, shift_id, voucher_type, party_id, expense_category, payment_channel, amount_paisa, notes, created_by, created_at |
| `shifts` | id, cashier_id, opened_at, closed_at, opening_float_paisa, cash_denominations_json, all `declared_*`, all `expected_*` |
| `stock_writeoffs` | writeoff_number, batch_id, medicine_id, qty_ea, cost_value_paisa, reason, approved_by_owner_id, created_at |
| `stock_movements` | batch_id, medicine_id, movement_type, qty_ea, ref_type, ref_number, user_id, created_at |
| `party_ledger_entries` | party_type, party_id, ref_type, ref_number, debit_paisa, credit_paisa, created_at |
| `narcotics_register` | entry_type, medicine_id, batch_id, qty_in_ea, qty_out_ea, ref_number, patient_name, patient_id_phone, doctor_name, prescription_ref, created_by, created_at |
| `audit_log` | event_type, user_id, reference_code, details, created_at |

- **`items_digest`** = `hex(SHA-256(line_1 0x1E line_2 ...))`, lines ordered by id, each line = its fields joined by `0x1F`. Lines covered: `sales_items` (all columns except `returned_ea`) + `invoice_payments`; `grn_items`; `customer_return_items`; `supplier_return_items`. This makes line-item tampering detectable from the header.
- **Honest limit and external anchors:** the chain key lives with the data and is derivable by the running app, so the chain detects casual or partial edits, not a determined insider with the binary. To close that gap, at every shift close and every backup the app records the chain heads in `chain_anchors`, prints the shift-close head hash on the closing slip, and embeds the head in the backup filename. The Owner can compare any later chain against those off-system copies. Rust always supplies `created_at` for chained rows (never the SQL default).
- **Verifier cross-checks (TV01):** chain continuity per (counter, table); `items_digest` recompute; `SUM(invoice_payments) = grand_total`; `v_stock_discrepancies` empty; party balances equal `SUM` of `party_ledger_entries`; narcotics balance equals batch stock for controlled drugs. Any failure raises the Red Tamper Alert (it never silently repairs).

### 1.5 Stock as events (LAN-safe)
- `stock_movements` is the append-only truth; `stock_batches.remaining_ea` is a cache updated in the same transaction. Local posting refuses to go below zero. After a LAN merge, any batch whose cache differs from the movement sum or is negative appears in `v_stock_discrepancies` and as a `TI01`/`TX01` alert for Owner resolution (a write-off or count adjustment movement).
- Receiving a GRN creates a paid batch and, when FOC > 0, a separate `[FOC]` batch (`is_foc = 1`); both get `GRN_IN` movements. Opening imports use `OPENING_IN` against the `GRN-OPENING` record and the seeded `SYS-OPENING` supplier.
- **Batch ordering (confirmed by Owner):** FEFO always comes first, so an earlier-expiring `[FOC]` batch sells before a later-expiring paid batch. When batches have the same expiry (including a blind-verify scan matching paid and `[FOC]` on batch_number + expiry), the paid batch sells first, then lowest `id`; the cashier never sees the choice.
- Batches in status `RECALLED`, `QUARANTINE` or `EXPIRED_BLOCKED`, or past expiry, are never selectable by FEFO. A DRAP recall (`batch_recalls`) sets matching batches to `RECALLED` and writes an audit row.

### 1.6 Licensing, clock guard, PIN security
- **License:** Ed25519-signed, bound to `Machine ID` (Motherboard UUID + CPU ID + primary disk serial). Option A: each counter PC is licensed separately with its own machine-bound licence key; a secondary joins a shop with its own key, never with the primary's. `trezqora-keygen` is vendor-only; the private key never ships in the app, repo, or any client build — only the public key is embedded. `trezqora-keygen rehost` issues a replacement license when the customer changes hardware.
- **Anchors outside the DB (anti-rollback):** `highest_tx_timestamp`, the trial-start marker and the license-state counter are also stored in an HMAC-protected file under `%PROGRAMDATA%\TREZQORA` (and a registry mirror under `HKEY_CURRENT_USER\Software\TREZQORA`). On boot the higher of the DB and every external value wins, and the running app moves the external values up about once a minute, so restoring an old DB or deleting it does not reset the clock guard or the 7-day trial. These locations are writable by the Windows user: they raise the bar, they are not tamper-proof against a local administrator.
- **Machine ID tolerance:** the ID combines Motherboard UUID, CPU ID and primary disk serial; blank/placeholder values (`To be filled by O.E.M.`, all zeros) are ignored. The license matches when at least 2 of the 3 components are usable and equal (strict 2-of-3, on every counter PC); otherwise `HARDWARE_MISMATCH` and the rehost flow.
- **Clock guard (UTC):** compare now with `highest_tx_timestamp`. Backward jump `<= 10 min` -> ignore. `10 min–24 h` -> `clock_state = WARNING`, banner + audit row, selling continues, `highest_tx_timestamp` is never lowered. `> 24 h` -> `clock_state = LOCKED`: new postings blocked, read-only preserved. Unlock = Owner PIN + vendor-signed `CLOCK_UNLOCK` token bound to a challenge nonce (`recovery_challenges`).
- **Grace:** warn 15 days before expiry; 7-day grace after expiry; then new postings blocked (read-only) until a signed renewal key is entered.
- **PIN rules:** Owner PIN >= 6 digits, Cashier PIN 4–6 digits (argon2id). 5 consecutive failures lock *that user*: 1 min, then 5, 15, 60 min (cap); `lockout_level` tracks the step and resets on success. Locking the Owner never blocks cashiers from selling. All Owner-PIN approvals (PO approval, write-off, returns, discount matrix, permission edits, cycle-count approval) are audit-logged.
- **Owner PIN recovery:** locked-out screen shows `Machine ID + challenge nonce`; vendor returns a signed `OWNER_PIN_RESET` token (expires in 24 h, single use) via `trezqora-keygen recovery`. Success forces a new PIN and writes an audit row.

### 1.7 LAN multi-counter (Stage 6) — security and sync
- **Pairing:** Owner generates a 6-digit pairing code on the primary (valid 5 min, invalidated after 5 wrong attempts). The code is used only as the password of a **SPAKE2** exchange (never directly in a KDF), so a sniffer cannot brute-force it offline. The resulting session key protects the transfer of a 32-byte `lan_shared_secret` (AES-256-GCM, random 96-bit nonces) and `chain_master_secret`, stored wrapped in `counters.shared_secret_enc`. Pairing is refused when active counters already equal `max_counters`.
- **Transport:** every Axum request/response body is AES-256-GCM encrypted with the shared secret and signed (HMAC-SHA256 over method, path, timestamp, nonce). Reject if timestamp skew > 60 s or nonce reused. UDP beacons carry only `counter_code`, port and an HMAC; unpaired devices only show a "pairing available" flag. Unauthenticated LAN requests are dropped.
- **Sync rules:** transactional/chained tables are append-only and sync as `INSERT` (no conflicts: ids are counter-ranged, chains are per counter). Master data (medicines, barcodes, suppliers, discount rules, kits, salt pairs, users, permissions) is authored on the primary only and syncs as `UPDATE` with `entity_version`; primary wins ties. Customers may be created on any counter (counter-ranged ids, unique phone). Held bills stay local to their counter. Credit-limit checks are best-effort across counters until sync completes.
- **Primary down:** secondaries keep selling from their local copy and queue to `lan_sync_outbox`; reconnection syncs automatically and surfaces `v_stock_discrepancies` if any.

### 1.8 Receipts and language
- Thermal receipts and the QR payload use Latin script. **Receipt QR is compact and signed:** `TZQ1|invoice_number|utc_time|grand_total_paisa|first 16 hex chars of HMAC(chain_key, those fields)`, at most about 120 bytes so it scans reliably on 58/80 mm thermal paper. Item detail and dose schedules print as text on the receipt, not in the QR; `RET-INV` looks the invoice up locally. `offline_qr_payload` stores this string. Dose schedules print in **English + Roman Urdu** (e.g. `1-0-1` -> "Subah 1, Dopahar 0, Raat 1 — 7 din / 7 Days"). Setting `receipt_language`: `EN` or `EN_ROMAN_UR`. **Since v5.2.5 (LD-4, Owner-approved) new installs default to `EN` (English only) and the Owner has no switch for it; installs created earlier keep the value stored in their database.** Customer receipts carry the Pharmacy Profile only, never the software vendor's name. Urdu *script* rendering (Nastaliq shaping + raster printing) is explicitly **post-Stage-6 optional** and is not built unless requested.
- PO PDFs are English.
- `Ctrl+S` never waits on the network. If FBR is ON: try submission with a 3 s timeout; if it fails or is offline the receipt prints with the local invoice number and "FBR PENDING", `fbr_status = PENDING`, and an `FBR_INVOICE_SUBMIT` job retries via `offline_job_queue`.

### 1.9 Backup, retention, restore
- **Key custody (disaster recovery):** the DB master key is random. It is wrapped twice: once with the hardware-derived key (daily use) and once with an Owner **recovery code** shown and printed at the First-Time Wizard (Owner must confirm it was stored). Both wraps live in a small header file beside the DB. Backups carry the recovery-code wrap, so a backup restores on a new PC with the recovery code, no vendor needed. Rehost re-wraps the key; it never changes the data.
- **Migration safety:** before applying any migration the app takes an automatic verified backup and refuses to continue if it fails.
- Layers: (1) WAL; (2) encrypted `.trezbackup` every 2 hours and at each shift closing to `backup_local_dir` (fallback `%LOCALAPPDATA%\TREZQORA\Backups` when empty or the drive is missing) and `backup_usb_drive` when present; (3) copy to `backup_sync_folder`; (4) optional cloud upload via `offline_job_queue`. Retention default: keep last 30 daily + 12 monthly snapshots.
- Each backup verifies by re-reading and records SHA-256 in `backup_logs`. `cloud_credentials_enc` is AES-256-GCM with a key derived from the DB key (`HKDF "TREZQORA_CLOUD_CRED_V1"`).
- **Record retention:** the system never purges financial, narcotics, audit or stock-movement records (no purge feature exists). The Owner confirms statutory minimums with their accountant/DRAP; the app imposes none.

### 1.10 Crates
Stack from Section 2 plus `hmac` and `hkdf` (keyed chain, key derivation, LAN signing), `spake2` (LAN pairing), `zeroize` (clearing keys and PINs from memory) and the `windows` crate (raw spooler printing). No other new dependency without a `DECISIONS.md` entry.

## 2. HIGH-SPEED PREMIUM TECH STACK & ANTI-PIRACY SHIELD
- **Backend & Core Engine:** Tauri v2 + **Rust** (`rusqlite` with SQLCipher AES-256, WAL, `mmap_size=268435456`, `cache_size=-64000`, FTS5; `dashmap`; `calamine` & `csv`; `ed25519-dalek`; `aes-gcm` & `argon2`; `sha2`, `hmac`, `hkdf`; `qrcode` & `escpos` (ESC/POS byte generation only); `spake2`; `zeroize`; `windows` (raw printing via the Windows print spooler, no driver replacement); `genpdf`; `axum` + UDP LAN auto-discovery; `tokio` background workers). Forbidden: Electron, Node.js backend, ORMs, OS print dialogs. **Tauri hardening:** strict CSP, minimal Tauri v2 capabilities, every Rust command re-checks the session role and permission (the UI is never trusted), no PII in logs.
- **Frontend UI:** React 19 + TypeScript + Vite + Tailwind CSS + Radix Primitives + Zustand + `@tanstack/react-virtual`. Clean Daylight White & Deep Navy theme with **JetBrains Mono** tabular numerals.
- **6-Layer Anti-Piracy & Tamper-Evident Security** (deterrence, not DRM: a determined attacker with the binary can patch it; the layers raise cost and make tampering visible):
  1. Ed25519 hardware-locked license + vendor-only `trezqora-keygen` (Section 1.6). Plans: `TRIAL_7D`, `SINGLE` (1 PC), `PRO` (`max_counters` seats). Licensing Option A: every counter PC, primary and secondary, holds its own licence bound to that PC's Machine ID; the primary's `max_counters` caps how many counters (primary included) may be active in the shop, and it does not license the other PCs.
  2. Anti-clock-tampering guard with tolerance and signed unlock (Section 1.6).
  3. SQLCipher AES-256 encrypted DB (key derived from hardware + salt stored in the app data header).
  4. Keyed SHA-256 HMAC hash-chain over all financial/audit/stock tables + immutability triggers (Sections 1.3–1.4).
  5. LAN counter-limit enforcement via `counters`, authenticated pairing (Section 1.7).
  6. 7-day friendly grace period (Section 1.6).

## 3. NAVIGATION, UI IDENTITY & IMMUTABLE KEY-MAP
- **Front-Only Omni-Command Bar (`TX01` Home):** exists **ONLY** on `TX01`; hidden inside all modules (`TS01`–`TV01`). Supports full T-Codes (`TS01`), 2-letter codes (`TS`), and reference jumps (`TM PO-104`).
- **Locked Global Key-Map:**
  - `Ctrl + S` -> **Direct Post & Print** (no `Check`/`Post` buttons). Atomic validation -> Green flash + background print `<=300 ms`; invalid -> **Red-Light Guard** focusing the exact error cell.
  - `Enter` -> next field / confirm line.
  - `F2` -> Instant Hold current bill (`held_bills`) and open a clean new bill.
  - `F3` -> Recall Held Bill (`Recall` badge button); recalled bill is removed from `held_bills` and the recall is audit-logged.
  - `F8` -> Remove / Cancel active line (logged to `audit_log`).
  - `Ctrl + L` -> Instant PIN Lock Shield (in-progress bill preserved).
  - `Esc` -> return to `TX01` and focus the Omni-Bar (prompts if unsaved items exist).

## 4. TREZQORA SIGNATURE T-CODE MODULES (SINGLE-SCREEN COCKPITS)

### `TX01` (`TX`) — Executive Radar
- **First-Time Wizard (30 s):** license activation, pharmacy name/address/phone, create counter `C1`, generate `chain_master_secret`, Owner account + PIN (>= 6 digits), printer + receipt setup, backup paths. Shows `Machine ID` for vendor support.
- **Owner View:** Net Sales by channel (Cash/Card/Bank-Online/Credit, split payments counted per channel), Regular vs `[FOC]` Net Profit, Pending `RET-GP` claims (`v_supplier_claims`), Current Drawer Cash, Expiry/Low-Stock/Auto-PO/Cold-Chain/Refill Radar, stock discrepancy alerts, Black-Box Watchdog (`F8` cancels, manual drawer opens, variances, **hash-chain health**), 4-Layer Backup health (`backup_logs`), clock/license state.
- **Cashier Blind View:** hides sales totals, profit, expected cash (unless Owner enables `tx_view_sales`; Net Profit and Blind Closing variance always Owner-only). Shows Omni-Bar, Held Bills count, Expiry alert count.

### `TD01` (`TD`) — Drug Master, Kits & Standard Bulk Importer
- **Unique code & duplicate hard-block:** auto `MED-XXXX` (generated on primary). `dedup_signature = normalize(brand)|normalize(formula)|normalize(strength)|dosage_form|normalize(pack_label)|strips_per_box|ea_per_strip`, where normalize = Unicode NFKC, lowercase, trim, collapse whitespace, strip punctuation except `. % /`. Existing code is displayed on a duplicate.
- **Forms & storage:** `TABLET`, `CAPSULE`, `SYRUP`, `INJECTION_VIAL`, `INJECTION_AMP`, `DRIP_IV`, `DROPS`, `CREAM_GEL`, `INHALER`, `SURGICAL`, `GENERAL`; `storage_temp` `ROOM_15_25C` / `COOL_8_15C` / `FRIDGE_2_8C` / `FREEZER_MINUS_20C`.
- **UOM = EA** with `strips_per_box`, `ea_per_strip`, `pack_label`, **`ml_per_bottle`** (mandatory > 0 for `SYRUP` and `DROPS`), rack location, default supplier, low-stock threshold, tax basis points, Controlled flag.
- **Multiple barcodes** (`medicine_barcodes`, with `pack_multiplier_ea` for box/strip barcodes).
- **Owner Discount Matrix** (`discount_rules`): Item / Brand (manufacturer) / Category (dosage form). Precedence ITEM > BRAND > CATEGORY, no stacking. Cashiers cannot enter or edit discounts. Every edit audit-logged.
- **Quick-Kits** (`KIT-XXXX`) expand into individual FEFO-verified lines in `TS01`.
- **Salt interactions:** lowercase pairs with `salt_a < salt_b`; matching is on lowercase `generic_formula` tokens; advisories never block.
- **Standard Bulk Importer (`.xlsx`/`.csv`):** 1-click template. Columns: `Brand_Name`, `Generic_Formula`, `Strength`, `Company`, `Dosage_Form`, `Pack_Label`, `Storage_Temp`, `Strips_Per_Box`, `EA_Per_Strip`, `Ml_Per_Bottle`, `Rack_Location`, `Min_Stock_EA`, `Tax_Percent`, `Controlled_Drug`, `Barcode_1D`, `Default_Supplier`, and optional opening-batch columns `Opening_Batch`, `Opening_Expiry` (`YYYY-MM-DD` or `MM/YY`), `Opening_Qty_EA`, `Opening_Cost_PKR`, `Opening_MRP_PKR`. Rust (`calamine`/`csv`) validates every row with a Red/Green preview (enum values, positive ints, `ml_per_bottle` rules, date validity, duplicate `dedup_signature` inside file and vs DB), imports all-or-nothing per confirmed batch, and wraps opening stock into one `GRN-OPENING` (PO type `OPENING_IMPORT`, supplier `SYS-OPENING`, `OPENING_IN` movements, Owner PIN to confirm).

### `TP01` (`TP`) — Smart Procurement & Velocity Auto-PO
- Manual PO: `DRAFT` -> (Owner PIN) `APPROVED_SENT` -> `PARTIAL` -> `COMPLETED_LOCKED` (or `CANCELLED` with reason).
- **Velocity engine:** 7/15/30-day sales velocity (EA/day) from `sales_items` net of returns. Low-stock or days-of-cover below threshold with no open PO -> supplier-grouped `AUTO_DRAFT` POs with recommended quantities.
- Owner reviews/adjusts and approves with Owner PIN; Rust generates `PO-XXXX.pdf` (`genpdf`, `<200 ms`) and opens a WhatsApp chat pre-addressed to the supplier (`wa.me` link with a text message) and reveals the PDF in its folder for the Owner to attach, because WhatsApp links cannot attach files; automatic sending would need the WhatsApp Business API and is out of scope. Offline, the share is queued (`WHATSAPP_PO_PDF`).

### `TM01` (`TM`) — Material & Goods Hub
- **`TM01-A01` GRN:** loads items against an approved PO; strict cap (cannot exceed ordered qty); partial receiving; PO locks at 100%. Urgent local purchase creates a `URGENT_AUTO` PO in the background (approved by the receiving user, audit-logged). Writes `grns` + `grn_items`, paid and `[FOC]` batches, `GRN_IN` movements, supplier ledger credit. Batch/lot-wise cost and MRP (a changed cost/MRP always creates a new batch). Blue Cold-Chain alert for fridge/freezer items.
- **`TM01-A02` Supplier Return & Gate Pass (`RET-GP`):** by GRN number; return qty <= remaining qty of that GRN's batches; Paid vs FOC split; immediate stock deduction (`SUPPLIER_RETURN_OUT`); prints `RET-GP-XXXX` (pending claim). **Settlement** (Owner) writes `supplier_claim_settlements`: `CREDIT_NOTE` (amount deducted from supplier balance, ledger debit) or `REPLACEMENT`.
- **`TM01-A03` Damage/Expiry Write-Off:** Owner PIN + mandatory reason; `stock_writeoffs` + `WRITEOFF_OUT` movement; controlled drugs also write a narcotics register row.
- **`TM01-A04` DRAP Recall:** enter recall ref + medicine + batch number; matching batches become `RECALLED`; Radar lists remaining stock to pull back.

### `TS01` (`TS`) — High-Speed POS & Returns
- **`TS01-A01` Counter Sale:** barcode auto-trigger (no `Enter`), Quick-Kit expansion, `EA` math with nearest-rupee rounding, payments `CASH` / `CARD` / `BANK_ONLINE` / `CREDIT` (registered Customer Credit customer) **or SPLIT** across channels (`invoice_payments`; sum must equal grand total; a CREDIT leg needs a customer and respects credit limit).
- **Prescription & Course Calculator:** `Dose Pattern` (`1-0-1`, `1-1-1`, `0-0-1`, `0.5-0-0.5`, `Q8H`, `Q6H`, `BD`, `TDS`, `OD`, or liquid `5ml 1-1-1`) + `Duration` (`5D`, `1W`, `2W`, `1M`, `6M`, custom days). Tablets/vials/drips -> EA; liquids -> `ceil(total_ml / ml_per_bottle)` bottles. Prints the English schedule (plus Roman Urdu only where `receipt_language` is `EN_ROMAN_UR`, i.e. installs created before v5.2.5); `days_supply >= 15` registers a refill on the Radar.
- **Salt advisory (amber), Cold-Chain ice-pack warning (blue).**
- **Multi-batch FEFO/FIFO + 3-in-1 Blind Verification:** earliest expiry first, batch/expiry hidden; one input box accepts DRAP 2D scan, 1D barcode, or manual `MM/YY` batch+expiry; auto-splits across the next batch (one `sales_items` row per batch). Recalled/quarantined/expired batches are skipped.
- **Controlled Drug Guard:** `Ctrl+S` blocked until Patient Name, Phone/CNIC, Doctor, Prescription Ref are entered; writes a narcotics register `SALE` row per batch.
- **Offline Receipt QR:** compact signed reference per Section 1.8 (invoice #, UTC time, total, short HMAC); the receipt body prints pharmacy, items, batch, expiry, storage temp, dose schedule, qty, discount, total and FBR # if any.
- **Posting is one atomic transaction:** invoice + items + payments + `SALE_OUT` movements + `remaining_ea` cache + ledger (if CREDIT) + narcotics rows + refill rows + chain rows.
- **`TS01-A02` Customer Return (`RET-INV`):** original invoice # (or receipt QR) + Owner PIN (unless the cashier holds `pos_return`); partial or full (a full return is the only way to reverse a posted invoice); `returned_ea` hard-locks double return; stock restored via `CUSTOMER_RETURN_IN`; line refund = `line_total*returned_ea/sold_ea` rounded half up, the final return of a line takes the remainder so refunds never exceed the line total; the invoice `rounding_diff` is refunded only on a full return; refund by CASH / BANK_ONLINE / CREDIT_ADJUST; linked to the open shift so closing nets it out.

### `TI01` (`TI`) — Inventory & Batch Radar
- Virtualized live stock in EA + Box/Strip (`Regular` vs `[FOC]`; cost hidden from cashiers), Cold-Chain filter, 30/60/90-day Expiry Radar, Dead-Stock report, recalled/quarantined list, discrepancy list.
- **Blind Cycle Count** (`cycle_counts`): system qty hidden while counting; Owner approval locks the count and posts `COUNT_ADJUST` movements for variances.

### `TF01` (`TF`) — Finance, Ledgers & 5-Channel Blind Closing
- **`TF01-A01` Blind Closing:** cashier enters cash denominations (`cash_denominations_json`), credit sales, shift expenses, card total, bank/online total without seeing expected totals. Expected cash = opening float + cash sales + cash portion of splits + cash CRV - cash refunds - cash expenses - cash SPV. `Ctrl+S` locks the shift (chained) and reveals per-channel `Short` / `Excess` / `Balanced` to the Owner only.
- **Accounting model (terminology):** every financial event is one single-source voucher (sales invoice, customer return, GRN, supplier return/claim settlement, `CRV`/`SPV`/expense voucher, write-off, shift close) in a per-counter hash chain; its effect on a customer or supplier is a `party_ledger_entries` row (debit/credit on that party only). There is no double-entry general journal; "ledger" means the party ledger.
- **`TF01-A02` Customer Credit recovery (`CRV`):** cash/bank receipts from customers against their Credit Account (see `docs/GLOSSARY.md`); party ledger credit; shift totals updated.
- **`TF01-A03` Supplier Ledger (`SPV`) & claim settlement:** payments by cash/bank/cheque; statements from `v_party_statement`; settle `RET-GP` claims (Credit Note or Replacement).
- **Expenses:** `EXPENSE` vouchers tied to the open shift.

### `TV01` (`TV`) — Compliance, Granular Rights & Backup Vault
- **Granular Cashier Rights** (`permissions_json`): `pos_sale`, `pos_return`, `tm_grn`, `tm_supplier_return`, `tp_create_po`, `ti_view_stock`, `tf_khata_recovery`, `tx_view_sales`. Zero cost/profit visibility, blind closing and audit logging stay enforced regardless.
- **Plug & Play toggles (default OFF):** DRAP 2D Track & Trace + Recall + Narcotics Register reports (PDF from `v_narcotics_balance`); FBR Tier-1 POS IMS + Fiscal QR (submission via queue, Section 1.8); SRB/provincial tax slabs (line-level `tax_bp`).
- **Audit & Hash-Chain Verifier** (Section 1.4 cross-checks), **Backup Vault + 1-Click Disaster Recovery** (restore verifies SHA-256 and chain before switching).
- **LAN Sync Center:** pairing, counter list, sync status (Section 1.7).

## 5. COMPLETE PRODUCTION DATABASE SCHEMA (`schema.sql` v5.2.0)
Identical to the standalone `schema.sql`.

```sql
-- ============================================================================
-- TREZQORA schema.sql v5.2.0
-- NOTE v5.2: every created_at / opened_at / closed_at on chained rows MUST be supplied by Rust (UTC); DEFAULT datetime('now') is a fallback for non-chained rows only.
-- Rules: money = INTEGER paisa (1 PKR = 100 paisa), percentages = INTEGER basis points (1% = 100 bp),
--        timestamps = UTC 'YYYY-MM-DD HH:MM:SS', dates = 'YYYY-MM-DD', quantities = INTEGER EA.
--        Transactional IDs are allocated by Rust: id = ((counter_no - 1) << 40) | local_seq (counter 1 = plain small ids).
--        Chained tables carry counter_id + chain_seq + prev_hash + row_hash (HMAC-SHA256, see Blueprint Section 1.4).
-- ============================================================================
PRAGMA journal_mode = WAL;
PRAGMA synchronous = FULL; -- v5.2: no lost commits on power loss
PRAGMA foreign_keys = ON;
PRAGMA temp_store = MEMORY;
PRAGMA mmap_size = 268435456;
PRAGMA cache_size = -64000;

-- 0. Schema versioning (every later stage adds numbered migrations; never edit applied ones)
CREATE TABLE IF NOT EXISTS schema_migrations (
    version TEXT PRIMARY KEY,
    description TEXT NOT NULL,
    applied_at TEXT NOT NULL DEFAULT (datetime('now'))
);
INSERT OR IGNORE INTO schema_migrations(version, description) VALUES ('5.2.0', 'Baseline schema v5.2');

-- 1. System settings, compliance toggles, hardware/receipt setup, 4-layer backup config
CREATE TABLE IF NOT EXISTS app_settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    pharmacy_name TEXT NOT NULL,
    pharmacy_address TEXT NOT NULL DEFAULT '',
    pharmacy_phone TEXT NOT NULL DEFAULT '',
    drap_license_no TEXT NOT NULL DEFAULT '',
    ntn_strn TEXT NOT NULL DEFAULT '',
    drap_2d_enabled INTEGER NOT NULL DEFAULT 0 CHECK (drap_2d_enabled IN (0,1)),
    fbr_pos_enabled INTEGER NOT NULL DEFAULT 0 CHECK (fbr_pos_enabled IN (0,1)),
    fbr_pos_id TEXT NOT NULL DEFAULT '',
    srb_tax_enabled INTEGER NOT NULL DEFAULT 0 CHECK (srb_tax_enabled IN (0,1)),
    default_tax_bp INTEGER NOT NULL DEFAULT 0 CHECK (default_tax_bp BETWEEN 0 AND 10000),
    tax_inclusive INTEGER NOT NULL DEFAULT 1 CHECK (tax_inclusive IN (0,1)), -- 1 = MRP already includes tax: Rust stores tax_paisa = 0 and tax_included_paisa informational
    timezone TEXT NOT NULL DEFAULT 'Asia/Karachi', -- IANA zone; FEFO/expiry/day reports use the local date
    printer_name TEXT NOT NULL DEFAULT '',
    printer_connection TEXT NOT NULL DEFAULT 'USB' CHECK (printer_connection IN ('USB', 'COM', 'NETWORK')),
    printer_address TEXT NOT NULL DEFAULT '',
    paper_width_mm INTEGER NOT NULL DEFAULT 80 CHECK (paper_width_mm IN (58, 80)),
    receipt_header TEXT NOT NULL DEFAULT '',
    receipt_footer TEXT NOT NULL DEFAULT '',
    receipt_language TEXT NOT NULL DEFAULT 'EN_ROMAN_UR' CHECK (receipt_language IN ('EN', 'EN_ROMAN_UR')),
    backup_local_dir TEXT NOT NULL DEFAULT '', -- '' = runtime fallback %LOCALAPPDATA%\TREZQORA\Backups
    backup_usb_drive TEXT NOT NULL DEFAULT '',
    backup_sync_folder TEXT NOT NULL DEFAULT '',
    cloud_backup_enabled INTEGER NOT NULL DEFAULT 0 CHECK (cloud_backup_enabled IN (0,1)),
    cloud_credentials_enc BLOB, -- AES-256-GCM, key = HKDF(db_key, "TREZQORA_CLOUD_CRED_V1")
    is_initialized INTEGER NOT NULL DEFAULT 0 CHECK (is_initialized IN (0,1)),
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- 2. Offline hardware-locked license & anti-clock-tamper state
CREATE TABLE IF NOT EXISTS license_state (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    machine_id TEXT NOT NULL,
    license_key_b64 TEXT NOT NULL,
    plan_tier TEXT NOT NULL CHECK (plan_tier IN ('TRIAL_7D', 'SINGLE', 'PRO')),
    max_counters INTEGER NOT NULL DEFAULT 1 CHECK (max_counters >= 1),
    expiry_date TEXT NOT NULL,                 -- YYYY-MM-DD
    highest_tx_timestamp TEXT NOT NULL,        -- UTC, monotonic highest business timestamp
    last_verified_timestamp TEXT NOT NULL,     -- UTC, last boot/check wall-clock
    clock_state TEXT NOT NULL DEFAULT 'OK' CHECK (clock_state IN ('OK', 'WARNING', 'LOCKED')),
    lock_state TEXT NOT NULL DEFAULT 'NONE' CHECK (lock_state IN ('NONE', 'CLOCK_TAMPER', 'HARDWARE_MISMATCH'))
);

-- 3. Users, PIN security & granular cashier permissions (single source of truth for Owner & Staff)
CREATE TABLE IF NOT EXISTS users (
    id INTEGER PRIMARY KEY,
    username TEXT NOT NULL UNIQUE,
    full_name TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('OWNER', 'CASHIER')),
    pin_hash TEXT NOT NULL, -- argon2id
    entity_version INTEGER NOT NULL DEFAULT 1,
    permissions_json TEXT NOT NULL DEFAULT '{"pos_sale":true,"pos_return":false,"tm_grn":false,"tm_supplier_return":false,"tp_create_po":false,"ti_view_stock":false,"tf_khata_recovery":false,"tx_view_sales":false}'
        CHECK (json_valid(permissions_json)),
    failed_attempts INTEGER NOT NULL DEFAULT 0,
    lockout_level INTEGER NOT NULL DEFAULT 0 CHECK (lockout_level >= 0), -- 0:none 1:1min 2:5min 3:15min 4+:60min; reset on successful login
    locked_until TEXT,           -- UTC, NULL = not locked
    last_login_at TEXT,
    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0,1)),
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- 4. Counter registry (single PC = exactly one row 'C1'), document sequences, LAN sync
CREATE TABLE IF NOT EXISTS counters (
    id INTEGER PRIMARY KEY,                    -- counter_no (1 = primary)
    counter_code TEXT NOT NULL UNIQUE,         -- 'C1', 'C2' ...
    machine_id TEXT NOT NULL UNIQUE,
    counter_name TEXT NOT NULL,
    ip_address TEXT NOT NULL DEFAULT '',
    port INTEGER NOT NULL DEFAULT 0,
    is_primary INTEGER NOT NULL DEFAULT 0 CHECK (is_primary IN (0,1)),
    shared_secret_enc BLOB,                    -- LAN pairing secret, AES-256-GCM wrapped
    paired_at TEXT,
    last_seen_at TEXT NOT NULL DEFAULT (datetime('now')),
    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0,1))
);
CREATE UNIQUE INDEX IF NOT EXISTS uq_one_primary ON counters(is_primary) WHERE is_primary = 1;

CREATE TABLE IF NOT EXISTS doc_sequences (
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    doc_type TEXT NOT NULL, -- 'INV','RET-INV','GRN','RET-GP','WO','CRV','SPV','EXP','HOLD','CNT','PO','CUST','SUP','MED','KIT'
    next_seq INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (counter_id, doc_type)
);

CREATE TABLE IF NOT EXISTS lan_sync_outbox (
    id INTEGER PRIMARY KEY,
    origin_counter_id INTEGER NOT NULL REFERENCES counters(id),
    entity_table TEXT NOT NULL,
    entity_id INTEGER NOT NULL,
    operation TEXT NOT NULL CHECK (operation IN ('INSERT', 'UPDATE')),
    entity_version INTEGER NOT NULL DEFAULT 1, -- UPDATE only for primary-authored master data; higher version wins, primary wins ties
    payload_json TEXT NOT NULL CHECK (json_valid(payload_json)),
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS lan_sync_ack (
    outbox_id INTEGER NOT NULL REFERENCES lan_sync_outbox(id) ON DELETE CASCADE,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    acked_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (outbox_id, counter_id)
);

-- 5. Suppliers & credit customers (Customer Credit). Balances are caches rebuilt from party_ledger_entries.
CREATE TABLE IF NOT EXISTS suppliers (
    id INTEGER PRIMARY KEY,
    supplier_code TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL UNIQUE,
    whatsapp_phone TEXT NOT NULL DEFAULT '',
    address TEXT NOT NULL DEFAULT '',
    current_balance_paisa INTEGER NOT NULL DEFAULT 0, -- payable (+)
    entity_version INTEGER NOT NULL DEFAULT 1,
    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0,1)),
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
INSERT OR IGNORE INTO suppliers(supplier_code, name) VALUES ('SYS-OPENING', 'Opening Stock (System)');

CREATE TABLE IF NOT EXISTS customers (
    id INTEGER PRIMARY KEY,
    customer_code TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    phone TEXT NOT NULL UNIQUE,
    cnic TEXT NOT NULL DEFAULT '',
    credit_limit_paisa INTEGER NOT NULL DEFAULT 0 CHECK (credit_limit_paisa >= 0),
    current_balance_paisa INTEGER NOT NULL DEFAULT 0, -- receivable (+)
    entity_version INTEGER NOT NULL DEFAULT 1,
    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0,1)),
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- 6. Medicine master (UOM = EA). dedup_signature = normalized brand|formula|strength|dosage_form|pack_label|strips_per_box|ea_per_strip
CREATE TABLE IF NOT EXISTS medicines (
    id INTEGER PRIMARY KEY,
    product_code TEXT NOT NULL UNIQUE,
    brand_name TEXT NOT NULL,
    generic_formula TEXT NOT NULL,
    strength TEXT NOT NULL DEFAULT '',
    manufacturer TEXT NOT NULL DEFAULT '',
    dosage_form TEXT NOT NULL DEFAULT 'TABLET' CHECK (dosage_form IN ('TABLET', 'CAPSULE', 'SYRUP', 'INJECTION_VIAL', 'INJECTION_AMP', 'DRIP_IV', 'DROPS', 'CREAM_GEL', 'INHALER', 'SURGICAL', 'GENERAL')),
    storage_temp TEXT NOT NULL DEFAULT 'ROOM_15_25C' CHECK (storage_temp IN ('ROOM_15_25C', 'COOL_8_15C', 'FRIDGE_2_8C', 'FREEZER_MINUS_20C')),
    pack_label TEXT NOT NULL DEFAULT '1x10',
    dedup_signature TEXT NOT NULL UNIQUE,
    strips_per_box INTEGER NOT NULL DEFAULT 1 CHECK (strips_per_box >= 1),
    ea_per_strip INTEGER NOT NULL DEFAULT 1 CHECK (ea_per_strip >= 1),
    ea_per_box INTEGER GENERATED ALWAYS AS (strips_per_box * ea_per_strip) STORED,
    ml_per_bottle INTEGER NOT NULL DEFAULT 0 CHECK (ml_per_bottle >= 0),
    rack_location TEXT NOT NULL DEFAULT '',
    default_supplier_id INTEGER REFERENCES suppliers(id),
    min_stock_ea INTEGER NOT NULL DEFAULT 20 CHECK (min_stock_ea >= 0),
    tax_bp INTEGER NOT NULL DEFAULT 0 CHECK (tax_bp BETWEEN 0 AND 10000),
    is_controlled_drug INTEGER NOT NULL DEFAULT 0 CHECK (is_controlled_drug IN (0,1)),
    entity_version INTEGER NOT NULL DEFAULT 1,
    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0,1)),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    CHECK (dosage_form NOT IN ('SYRUP', 'DROPS') OR ml_per_bottle > 0)
);

CREATE TABLE IF NOT EXISTS medicine_barcodes (
    id INTEGER PRIMARY KEY,
    medicine_id INTEGER NOT NULL REFERENCES medicines(id) ON DELETE CASCADE,
    barcode TEXT NOT NULL UNIQUE,
    pack_multiplier_ea INTEGER NOT NULL DEFAULT 1 CHECK (pack_multiplier_ea >= 1),
    label TEXT NOT NULL DEFAULT 'UNIT'
);

CREATE VIRTUAL TABLE IF NOT EXISTS medicines_fts USING fts5(
    product_code, brand_name, generic_formula, manufacturer, rack_location,
    content='medicines', content_rowid='id', prefix='2 3 4'
);

CREATE TRIGGER IF NOT EXISTS medicines_ai AFTER INSERT ON medicines BEGIN
    INSERT INTO medicines_fts(rowid, product_code, brand_name, generic_formula, manufacturer, rack_location)
    VALUES (new.id, new.product_code, new.brand_name, new.generic_formula, new.manufacturer, new.rack_location);
END;

CREATE TRIGGER IF NOT EXISTS medicines_au AFTER UPDATE OF product_code, brand_name, generic_formula, manufacturer, rack_location ON medicines BEGIN
    INSERT INTO medicines_fts(medicines_fts, rowid, product_code, brand_name, generic_formula, manufacturer, rack_location)
    VALUES ('delete', old.id, old.product_code, old.brand_name, old.generic_formula, old.manufacturer, old.rack_location);
    INSERT INTO medicines_fts(rowid, product_code, brand_name, generic_formula, manufacturer, rack_location)
    VALUES (new.id, new.product_code, new.brand_name, new.generic_formula, new.manufacturer, new.rack_location);
END;

CREATE TRIGGER IF NOT EXISTS medicines_ad AFTER DELETE ON medicines BEGIN
    INSERT INTO medicines_fts(medicines_fts, rowid, product_code, brand_name, generic_formula, manufacturer, rack_location)
    VALUES ('delete', old.id, old.product_code, old.brand_name, old.generic_formula, old.manufacturer, old.rack_location);
END;

-- 7. Owner discount matrix. Precedence: ITEM > BRAND > CATEGORY (most specific wins, no stacking).
CREATE TABLE IF NOT EXISTS discount_rules (
    id INTEGER PRIMARY KEY,
    scope_type TEXT NOT NULL CHECK (scope_type IN ('ITEM', 'BRAND', 'CATEGORY')),
    medicine_id INTEGER REFERENCES medicines(id) ON DELETE CASCADE,
    target_value TEXT NOT NULL DEFAULT '', -- manufacturer (BRAND) or dosage_form (CATEGORY)
    discount_bp INTEGER NOT NULL CHECK (discount_bp BETWEEN 0 AND 10000),
    entity_version INTEGER NOT NULL DEFAULT 1,
    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0,1)),
    updated_by INTEGER NOT NULL REFERENCES users(id),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    CHECK (
        (scope_type = 'ITEM' AND medicine_id IS NOT NULL AND target_value = '') OR
        (scope_type IN ('BRAND', 'CATEGORY') AND medicine_id IS NULL AND target_value <> '')
    )
);
CREATE UNIQUE INDEX IF NOT EXISTS uq_discount_scope ON discount_rules(scope_type, COALESCE(medicine_id, 0), target_value);

-- 8. Salt interactions (lowercase, salt_a < salt_b) & quick-kits
CREATE TABLE IF NOT EXISTS salt_interactions (
    id INTEGER PRIMARY KEY,
    salt_a TEXT NOT NULL,
    salt_b TEXT NOT NULL,
    severity TEXT NOT NULL DEFAULT 'MODERATE' CHECK (severity IN ('MODERATE', 'SEVERE')),
    warning_note TEXT NOT NULL,
    CHECK (salt_a = lower(salt_a) AND salt_b = lower(salt_b) AND salt_a < salt_b),
    UNIQUE (salt_a, salt_b)
);

CREATE TABLE IF NOT EXISTS prescription_kits (
    id INTEGER PRIMARY KEY,
    kit_code TEXT NOT NULL UNIQUE,
    kit_name TEXT NOT NULL,
    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0,1))
);

CREATE TABLE IF NOT EXISTS prescription_kit_items (
    id INTEGER PRIMARY KEY,
    kit_id INTEGER NOT NULL REFERENCES prescription_kits(id) ON DELETE CASCADE,
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    qty_ea INTEGER NOT NULL CHECK (qty_ea > 0),
    UNIQUE (kit_id, medicine_id)
);

-- 9. Purchase orders
CREATE TABLE IF NOT EXISTS purchase_orders (
    id INTEGER PRIMARY KEY,
    po_number TEXT NOT NULL UNIQUE,
    supplier_id INTEGER NOT NULL REFERENCES suppliers(id),
    po_type TEXT NOT NULL CHECK (po_type IN ('MANUAL', 'AUTO_VELOCITY', 'URGENT_AUTO', 'OPENING_IMPORT')),
    status TEXT NOT NULL CHECK (status IN ('DRAFT', 'AUTO_DRAFT', 'APPROVED_SENT', 'PARTIAL', 'COMPLETED_LOCKED', 'CANCELLED')),
    created_by INTEGER NOT NULL REFERENCES users(id),
    approved_by INTEGER REFERENCES users(id),
    approved_at TEXT,
    pdf_path TEXT NOT NULL DEFAULT '',
    cancel_reason TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    CHECK (status IN ('DRAFT', 'AUTO_DRAFT', 'CANCELLED') OR approved_by IS NOT NULL)
);

CREATE TABLE IF NOT EXISTS po_items (
    id INTEGER PRIMARY KEY,
    po_id INTEGER NOT NULL REFERENCES purchase_orders(id) ON DELETE CASCADE,
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    ordered_ea INTEGER NOT NULL CHECK (ordered_ea > 0),
    expected_foc_ea INTEGER NOT NULL DEFAULT 0 CHECK (expected_foc_ea >= 0),
    received_ea INTEGER NOT NULL DEFAULT 0 CHECK (received_ea >= 0 AND received_ea <= ordered_ea),
    received_foc_ea INTEGER NOT NULL DEFAULT 0 CHECK (received_foc_ea >= 0),
    expected_cost_per_ea_paisa INTEGER NOT NULL DEFAULT 0 CHECK (expected_cost_per_ea_paisa >= 0),
    UNIQUE (po_id, medicine_id)
);

-- 10. Goods receipt (header chained; lines covered by items_digest)
CREATE TABLE IF NOT EXISTS grns (
    id INTEGER PRIMARY KEY,
    grn_number TEXT NOT NULL UNIQUE,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    po_id INTEGER NOT NULL REFERENCES purchase_orders(id),
    supplier_id INTEGER NOT NULL REFERENCES suppliers(id),
    supplier_invoice_no TEXT NOT NULL DEFAULT '',
    total_cost_paisa INTEGER NOT NULL DEFAULT 0 CHECK (total_cost_paisa >= 0),
    received_by INTEGER NOT NULL REFERENCES users(id),
    items_digest TEXT NOT NULL,
    chain_seq INTEGER NOT NULL,
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (counter_id, chain_seq)
);

CREATE TABLE IF NOT EXISTS grn_items (
    id INTEGER PRIMARY KEY,
    grn_id INTEGER NOT NULL REFERENCES grns(id),
    po_item_id INTEGER NOT NULL REFERENCES po_items(id),
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    batch_number TEXT NOT NULL,
    expiry_date TEXT NOT NULL CHECK (expiry_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'), -- MM/YY input stored as last day of month
    drap_serial TEXT NOT NULL DEFAULT '',
    received_ea INTEGER NOT NULL DEFAULT 0 CHECK (received_ea >= 0),
    received_foc_ea INTEGER NOT NULL DEFAULT 0 CHECK (received_foc_ea >= 0),
    cost_per_ea_paisa INTEGER NOT NULL CHECK (cost_per_ea_paisa >= 0),
    mrp_per_ea_paisa INTEGER NOT NULL CHECK (mrp_per_ea_paisa >= 0),
    CHECK (received_ea + received_foc_ea > 0)
);

-- 11. Stock batches (cache of movements). One GRN line yields up to two batches: paid and [FOC].
CREATE TABLE IF NOT EXISTS stock_batches (
    id INTEGER PRIMARY KEY,
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    grn_id INTEGER NOT NULL REFERENCES grns(id),
    grn_item_id INTEGER REFERENCES grn_items(id),
    po_item_id INTEGER REFERENCES po_items(id),
    batch_number TEXT NOT NULL,
    expiry_date TEXT NOT NULL CHECK (expiry_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
    drap_serial TEXT NOT NULL DEFAULT '',
    is_foc INTEGER NOT NULL DEFAULT 0 CHECK (is_foc IN (0,1)),
    batch_status TEXT NOT NULL DEFAULT 'ACTIVE' CHECK (batch_status IN ('ACTIVE', 'QUARANTINE', 'RECALLED', 'EXPIRED_BLOCKED')),
    cost_per_ea_paisa INTEGER NOT NULL CHECK (cost_per_ea_paisa >= 0),
    mrp_per_ea_paisa INTEGER NOT NULL CHECK (mrp_per_ea_paisa >= 0),
    initial_ea INTEGER NOT NULL CHECK (initial_ea > 0),
    remaining_ea INTEGER NOT NULL, -- cache = SUM(stock_movements.qty_ea); local posts enforce >= 0, LAN merge may expose negatives -> v_stock_discrepancies
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (grn_item_id, is_foc)
);
CREATE INDEX IF NOT EXISTS idx_batches_fefo ON stock_batches(medicine_id, expiry_date, id) WHERE remaining_ea > 0 AND batch_status = 'ACTIVE';

-- Append-only stock event log (LAN-safe: counters only ever append their own movements)
CREATE TABLE IF NOT EXISTS stock_movements (
    id INTEGER PRIMARY KEY,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    chain_seq INTEGER NOT NULL,
    batch_id INTEGER NOT NULL REFERENCES stock_batches(id),
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    movement_type TEXT NOT NULL CHECK (movement_type IN ('GRN_IN', 'OPENING_IN', 'SALE_OUT', 'CUSTOMER_RETURN_IN', 'SUPPLIER_RETURN_OUT', 'WRITEOFF_OUT', 'COUNT_ADJUST')),
    qty_ea INTEGER NOT NULL CHECK (qty_ea <> 0), -- signed delta
    ref_type TEXT NOT NULL,
    ref_number TEXT NOT NULL,
    user_id INTEGER NOT NULL REFERENCES users(id),
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (counter_id, chain_seq)
);
CREATE INDEX IF NOT EXISTS idx_movements_batch ON stock_movements(batch_id);

-- DRAP batch recalls (marks matching stock_batches as RECALLED; sale of recalled batches is blocked)
CREATE TABLE IF NOT EXISTS batch_recalls (
    id INTEGER PRIMARY KEY,
    recall_ref TEXT NOT NULL UNIQUE,
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    batch_number TEXT NOT NULL,
    reason TEXT NOT NULL,
    created_by INTEGER NOT NULL REFERENCES users(id),
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- 12. Supplier returns (RET-GP). Claim state lives in supplier_claim_settlements (immutable returns).
CREATE TABLE IF NOT EXISTS supplier_returns (
    id INTEGER PRIMARY KEY,
    gate_pass_number TEXT NOT NULL UNIQUE,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    grn_id INTEGER NOT NULL REFERENCES grns(id),
    supplier_id INTEGER NOT NULL REFERENCES suppliers(id),
    total_paid_cost_paisa INTEGER NOT NULL DEFAULT 0 CHECK (total_paid_cost_paisa >= 0),
    created_by INTEGER NOT NULL REFERENCES users(id),
    items_digest TEXT NOT NULL,
    chain_seq INTEGER NOT NULL,
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (counter_id, chain_seq)
);

CREATE TABLE IF NOT EXISTS supplier_return_items (
    id INTEGER PRIMARY KEY,
    return_id INTEGER NOT NULL REFERENCES supplier_returns(id),
    batch_id INTEGER NOT NULL REFERENCES stock_batches(id),
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    is_foc INTEGER NOT NULL DEFAULT 0 CHECK (is_foc IN (0,1)),
    returned_ea INTEGER NOT NULL CHECK (returned_ea > 0),
    cost_per_ea_paisa INTEGER NOT NULL CHECK (cost_per_ea_paisa >= 0)
);

CREATE TABLE IF NOT EXISTS supplier_claim_settlements (
    id INTEGER PRIMARY KEY,
    return_id INTEGER NOT NULL UNIQUE REFERENCES supplier_returns(id),
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    settlement_type TEXT NOT NULL CHECK (settlement_type IN ('CREDIT_NOTE', 'REPLACEMENT')),
    credit_amount_paisa INTEGER NOT NULL DEFAULT 0 CHECK (credit_amount_paisa >= 0),
    replacement_grn_id INTEGER REFERENCES grns(id),
    settled_by INTEGER NOT NULL REFERENCES users(id),
    notes TEXT NOT NULL DEFAULT '',
    chain_seq INTEGER NOT NULL,
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    CHECK (settlement_type = 'REPLACEMENT' OR credit_amount_paisa > 0),
    UNIQUE (counter_id, chain_seq)
);

-- Stock write-offs (Owner PIN + reason) & blind cycle counts
CREATE TABLE IF NOT EXISTS stock_writeoffs (
    id INTEGER PRIMARY KEY,
    writeoff_number TEXT NOT NULL UNIQUE,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    batch_id INTEGER NOT NULL REFERENCES stock_batches(id),
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    qty_ea INTEGER NOT NULL CHECK (qty_ea > 0),
    cost_value_paisa INTEGER NOT NULL CHECK (cost_value_paisa >= 0),
    reason TEXT NOT NULL CHECK (length(trim(reason)) > 0),
    approved_by_owner_id INTEGER NOT NULL REFERENCES users(id),
    chain_seq INTEGER NOT NULL,
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (counter_id, chain_seq)
);

CREATE TABLE IF NOT EXISTS cycle_counts (
    id INTEGER PRIMARY KEY,
    count_number TEXT NOT NULL UNIQUE,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    status TEXT NOT NULL DEFAULT 'IN_PROGRESS' CHECK (status IN ('IN_PROGRESS', 'COMPLETED_LOCKED')),
    counted_by INTEGER NOT NULL REFERENCES users(id),
    approved_by_owner_id INTEGER REFERENCES users(id),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    completed_at TEXT,
    CHECK (status = 'IN_PROGRESS' OR (approved_by_owner_id IS NOT NULL AND completed_at IS NOT NULL))
);

CREATE TABLE IF NOT EXISTS cycle_count_items (
    id INTEGER PRIMARY KEY,
    cycle_count_id INTEGER NOT NULL REFERENCES cycle_counts(id) ON DELETE CASCADE,
    batch_id INTEGER NOT NULL REFERENCES stock_batches(id),
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    system_ea INTEGER NOT NULL,
    physical_counted_ea INTEGER CHECK (physical_counted_ea IS NULL OR physical_counted_ea >= 0),
    variance_ea INTEGER GENERATED ALWAYS AS (COALESCE(physical_counted_ea, 0) - system_ea) STORED,
    UNIQUE (cycle_count_id, batch_id)
);

-- 13. Shifts (5-channel blind closing). Hash fields are NULL while OPEN and set at close.
-- expected_cash = opening_float + cash invoices + split cash + CRV cash - cash refunds - cash expenses - cash SPV (computed by Rust).
CREATE TABLE IF NOT EXISTS shifts (
    id INTEGER PRIMARY KEY,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    cashier_id INTEGER NOT NULL REFERENCES users(id),
    opened_at TEXT NOT NULL DEFAULT (datetime('now')),
    closed_at TEXT,
    status TEXT NOT NULL DEFAULT 'OPEN' CHECK (status IN ('OPEN', 'CLOSED_LOCKED')),
    opening_float_paisa INTEGER NOT NULL DEFAULT 0 CHECK (opening_float_paisa >= 0),
    cash_denominations_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(cash_denominations_json)),
    declared_cash_paisa INTEGER NOT NULL DEFAULT 0,
    declared_credit_paisa INTEGER NOT NULL DEFAULT 0,
    declared_expenses_paisa INTEGER NOT NULL DEFAULT 0,
    declared_card_paisa INTEGER NOT NULL DEFAULT 0,
    declared_bank_online_paisa INTEGER NOT NULL DEFAULT 0,
    expected_cash_paisa INTEGER NOT NULL DEFAULT 0,
    expected_credit_paisa INTEGER NOT NULL DEFAULT 0,
    expected_card_paisa INTEGER NOT NULL DEFAULT 0,
    expected_bank_online_paisa INTEGER NOT NULL DEFAULT 0,
    chain_seq INTEGER,
    prev_hash TEXT,
    row_hash TEXT,
    CHECK (status = 'OPEN' OR (closed_at IS NOT NULL AND chain_seq IS NOT NULL AND prev_hash IS NOT NULL AND row_hash IS NOT NULL)),
    UNIQUE (counter_id, chain_seq)
);

-- 14. Held bills (F2/F3), sales invoices, payments, items, refills, narcotics register, customer returns
CREATE TABLE IF NOT EXISTS held_bills (
    id INTEGER PRIMARY KEY,
    hold_code TEXT NOT NULL UNIQUE,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    cashier_id INTEGER NOT NULL REFERENCES users(id),
    customer_id INTEGER REFERENCES customers(id),
    cart_json TEXT NOT NULL CHECK (json_valid(cart_json)),
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS sales_invoices (
    id INTEGER PRIMARY KEY,
    invoice_number TEXT NOT NULL UNIQUE,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    shift_id INTEGER NOT NULL REFERENCES shifts(id),
    cashier_id INTEGER NOT NULL REFERENCES users(id),
    customer_id INTEGER REFERENCES customers(id),
    payment_mode TEXT NOT NULL CHECK (payment_mode IN ('CASH', 'CARD', 'BANK_ONLINE', 'CREDIT', 'SPLIT')),
    subtotal_paisa INTEGER NOT NULL,
    discount_total_paisa INTEGER NOT NULL DEFAULT 0 CHECK (discount_total_paisa >= 0),
    tax_total_paisa INTEGER NOT NULL DEFAULT 0 CHECK (tax_total_paisa >= 0),
    rounding_diff_paisa INTEGER NOT NULL DEFAULT 0,
    grand_total_paisa INTEGER NOT NULL CHECK (grand_total_paisa >= 0),
    fbr_status TEXT NOT NULL DEFAULT 'NOT_REQUIRED' CHECK (fbr_status IN ('NOT_REQUIRED', 'PENDING', 'SUBMITTED', 'FAILED')),
    fbr_invoice_no TEXT NOT NULL DEFAULT '',
    offline_qr_payload TEXT NOT NULL,
    items_digest TEXT NOT NULL, -- covers sales_items + invoice_payments
    chain_seq INTEGER NOT NULL,
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    CHECK (grand_total_paisa = subtotal_paisa - discount_total_paisa + tax_total_paisa + rounding_diff_paisa),
    CHECK (payment_mode <> 'CREDIT' OR customer_id IS NOT NULL), -- SPLIT with a CREDIT leg is validated in Rust
    UNIQUE (counter_id, chain_seq)
);
CREATE INDEX IF NOT EXISTS idx_invoices_shift ON sales_invoices(shift_id);

CREATE TABLE IF NOT EXISTS invoice_payments (
    id INTEGER PRIMARY KEY,
    invoice_id INTEGER NOT NULL REFERENCES sales_invoices(id),
    channel TEXT NOT NULL CHECK (channel IN ('CASH', 'CARD', 'BANK_ONLINE', 'CREDIT')),
    amount_paisa INTEGER NOT NULL CHECK (amount_paisa > 0),
    UNIQUE (invoice_id, channel)
);

CREATE TABLE IF NOT EXISTS sales_items (
    id INTEGER PRIMARY KEY,
    invoice_id INTEGER NOT NULL REFERENCES sales_invoices(id),
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    batch_id INTEGER NOT NULL REFERENCES stock_batches(id),
    is_foc INTEGER NOT NULL DEFAULT 0 CHECK (is_foc IN (0,1)),
    sold_ea INTEGER NOT NULL CHECK (sold_ea > 0),
    returned_ea INTEGER NOT NULL DEFAULT 0 CHECK (returned_ea >= 0 AND returned_ea <= sold_ea), -- mutable, excluded from hash
    dose_pattern TEXT NOT NULL DEFAULT '',
    duration_code TEXT NOT NULL DEFAULT '',
    days_supply INTEGER NOT NULL DEFAULT 0 CHECK (days_supply >= 0),
    cost_per_ea_paisa INTEGER NOT NULL CHECK (cost_per_ea_paisa >= 0),
    mrp_per_ea_paisa INTEGER NOT NULL CHECK (mrp_per_ea_paisa >= 0),
    discount_rule_id INTEGER REFERENCES discount_rules(id),
    discount_bp INTEGER NOT NULL DEFAULT 0 CHECK (discount_bp BETWEEN 0 AND 10000),
    discount_paisa INTEGER NOT NULL DEFAULT 0 CHECK (discount_paisa >= 0),
    tax_bp INTEGER NOT NULL DEFAULT 0 CHECK (tax_bp BETWEEN 0 AND 10000),
    tax_paisa INTEGER NOT NULL DEFAULT 0 CHECK (tax_paisa >= 0), -- tax ADDED on top of MRP (0 when tax_inclusive)
    tax_included_paisa INTEGER NOT NULL DEFAULT 0 CHECK (tax_included_paisa >= 0), -- informational: tax contained in MRP
    line_total_paisa INTEGER NOT NULL,
    CHECK (line_total_paisa = mrp_per_ea_paisa * sold_ea - discount_paisa + tax_paisa)
);
CREATE INDEX IF NOT EXISTS idx_sales_items_invoice ON sales_items(invoice_id);

CREATE TABLE IF NOT EXISTS patient_refill_schedules (
    id INTEGER PRIMARY KEY,
    invoice_id INTEGER NOT NULL REFERENCES sales_invoices(id),
    patient_name TEXT NOT NULL DEFAULT 'Walk-in Patient',
    patient_phone TEXT NOT NULL,
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    days_supply INTEGER NOT NULL CHECK (days_supply >= 15),
    next_refill_date TEXT NOT NULL, -- YYYY-MM-DD
    reminded_at TEXT
);

-- Narcotics / controlled register: sales, receipts, returns, write-offs and adjustments (running balance via view)
CREATE TABLE IF NOT EXISTS narcotics_register (
    id INTEGER PRIMARY KEY,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    chain_seq INTEGER NOT NULL,
    entry_type TEXT NOT NULL CHECK (entry_type IN ('SALE', 'RECEIPT', 'CUSTOMER_RETURN', 'SUPPLIER_RETURN', 'WRITEOFF', 'ADJUSTMENT')),
    medicine_id INTEGER NOT NULL REFERENCES medicines(id),
    batch_id INTEGER NOT NULL REFERENCES stock_batches(id),
    qty_in_ea INTEGER NOT NULL DEFAULT 0 CHECK (qty_in_ea >= 0),
    qty_out_ea INTEGER NOT NULL DEFAULT 0 CHECK (qty_out_ea >= 0),
    ref_number TEXT NOT NULL,
    patient_name TEXT NOT NULL DEFAULT '',
    patient_id_phone TEXT NOT NULL DEFAULT '',
    doctor_name TEXT NOT NULL DEFAULT '',
    prescription_ref TEXT NOT NULL DEFAULT '',
    created_by INTEGER NOT NULL REFERENCES users(id),
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    CHECK (qty_in_ea + qty_out_ea > 0),
    CHECK (entry_type <> 'SALE' OR (patient_name <> '' AND patient_id_phone <> '' AND doctor_name <> '' AND prescription_ref <> '')),
    UNIQUE (counter_id, chain_seq)
);

-- Customer returns (RET-INV). Stock restoration is a CUSTOMER_RETURN_IN movement.
CREATE TABLE IF NOT EXISTS customer_returns (
    id INTEGER PRIMARY KEY,
    return_number TEXT NOT NULL UNIQUE,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    shift_id INTEGER NOT NULL REFERENCES shifts(id),
    original_invoice_id INTEGER NOT NULL REFERENCES sales_invoices(id),
    refund_mode TEXT NOT NULL CHECK (refund_mode IN ('CASH', 'BANK_ONLINE', 'CREDIT_ADJUST')),
    refund_amount_paisa INTEGER NOT NULL CHECK (refund_amount_paisa >= 0),
    processed_by INTEGER NOT NULL REFERENCES users(id),
    approved_by INTEGER NOT NULL REFERENCES users(id), -- Owner, or the cashier themself when pos_return is granted
    items_digest TEXT NOT NULL,
    chain_seq INTEGER NOT NULL,
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (counter_id, chain_seq)
);

CREATE TABLE IF NOT EXISTS customer_return_items (
    id INTEGER PRIMARY KEY,
    return_id INTEGER NOT NULL REFERENCES customer_returns(id),
    sales_item_id INTEGER NOT NULL REFERENCES sales_items(id),
    batch_id INTEGER NOT NULL REFERENCES stock_batches(id),
    returned_ea INTEGER NOT NULL CHECK (returned_ea > 0),
    refund_line_total_paisa INTEGER NOT NULL CHECK (refund_line_total_paisa >= 0)
);

-- 15. Finance vouchers & party ledger (running balance is computed in v_party_statement)
CREATE TABLE IF NOT EXISTS ledger_vouchers (
    id INTEGER PRIMARY KEY,
    voucher_number TEXT NOT NULL UNIQUE,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    shift_id INTEGER REFERENCES shifts(id),
    voucher_type TEXT NOT NULL CHECK (voucher_type IN ('CRV_CUSTOMER_RECEIPT', 'SPV_SUPPLIER_PAYMENT', 'EXPENSE')),
    party_id INTEGER, -- CRV -> customers.id, SPV -> suppliers.id, EXPENSE -> NULL
    expense_category TEXT NOT NULL DEFAULT '',
    payment_channel TEXT NOT NULL CHECK (payment_channel IN ('CASH', 'BANK_ONLINE', 'CHEQUE')),
    amount_paisa INTEGER NOT NULL CHECK (amount_paisa > 0),
    notes TEXT NOT NULL DEFAULT '',
    created_by INTEGER NOT NULL REFERENCES users(id),
    chain_seq INTEGER NOT NULL,
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    CHECK ((voucher_type = 'EXPENSE' AND party_id IS NULL) OR (voucher_type <> 'EXPENSE' AND party_id IS NOT NULL)),
    UNIQUE (counter_id, chain_seq)
);

-- Sign convention: CUSTOMER balance = SUM(debit - credit) (receivable +); SUPPLIER balance = SUM(credit - debit) (payable +)
CREATE TABLE IF NOT EXISTS party_ledger_entries (
    id INTEGER PRIMARY KEY,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    chain_seq INTEGER NOT NULL,
    party_type TEXT NOT NULL CHECK (party_type IN ('CUSTOMER', 'SUPPLIER')),
    party_id INTEGER NOT NULL,
    ref_type TEXT NOT NULL CHECK (ref_type IN ('INVOICE', 'CRV', 'RET_INV', 'GRN', 'SPV', 'RET_GP_CREDIT', 'OPENING_BALANCE')),
    ref_number TEXT NOT NULL,
    debit_paisa INTEGER NOT NULL DEFAULT 0 CHECK (debit_paisa >= 0),
    credit_paisa INTEGER NOT NULL DEFAULT 0 CHECK (credit_paisa >= 0),
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    CHECK (debit_paisa + credit_paisa > 0 AND (debit_paisa = 0 OR credit_paisa = 0)),
    UNIQUE (counter_id, chain_seq)
);
CREATE INDEX IF NOT EXISTS idx_party_ledger_party ON party_ledger_entries(party_type, party_id);


-- 15b. v5.2 additions: supplier payment allocation (aging), receipt reprint log, external chain anchors, LAN sync cursor
CREATE TABLE IF NOT EXISTS supplier_payment_allocations (
    id INTEGER PRIMARY KEY,
    voucher_id INTEGER NOT NULL REFERENCES ledger_vouchers(id),
    grn_id INTEGER NOT NULL REFERENCES grns(id),
    amount_paisa INTEGER NOT NULL CHECK (amount_paisa > 0),
    UNIQUE (voucher_id, grn_id)
);

CREATE TABLE IF NOT EXISTS receipt_reprints (
    id INTEGER PRIMARY KEY,
    invoice_id INTEGER NOT NULL REFERENCES sales_invoices(id),
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    printed_by INTEGER NOT NULL REFERENCES users(id),
    created_at TEXT NOT NULL
);

-- Chain heads recorded for external comparison (printed on shift-close slips, embedded in backup names)
CREATE TABLE IF NOT EXISTS chain_anchors (
    id INTEGER PRIMARY KEY,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    table_name TEXT NOT NULL,
    chain_seq INTEGER NOT NULL,
    row_hash TEXT NOT NULL,
    anchored_for TEXT NOT NULL, -- 'SHIFT_CLOSE' | 'BACKUP'
    created_at TEXT NOT NULL
);

-- Pull cursor per remote counter (last outbox id applied from that counter)
CREATE TABLE IF NOT EXISTS lan_sync_cursor (
    remote_counter_id INTEGER PRIMARY KEY REFERENCES counters(id),
    last_outbox_id INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- One OPEN shift per cashier per counter
CREATE UNIQUE INDEX IF NOT EXISTS uq_one_open_shift ON shifts(counter_id, cashier_id) WHERE status = 'OPEN';

-- 16. Backup logs, offline job queue, PIN/clock recovery challenges, black-box audit trail
CREATE TABLE IF NOT EXISTS backup_logs (
    id INTEGER PRIMARY KEY,
    layer TEXT NOT NULL CHECK (layer IN ('L2_LOCAL', 'L2_USB', 'L3_SYNC_FOLDER', 'L4_CLOUD_API', 'RESTORE')),
    destination_path TEXT NOT NULL,
    file_size_bytes INTEGER NOT NULL DEFAULT 0,
    sha256_hex TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL CHECK (status IN ('SUCCESS', 'FAILED')),
    error_msg TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS offline_job_queue (
    id INTEGER PRIMARY KEY,
    job_type TEXT NOT NULL CHECK (job_type IN ('CLOUD_BACKUP_UPLOAD', 'WHATSAPP_PO_PDF', 'FBR_INVOICE_SUBMIT')),
    payload_json TEXT NOT NULL CHECK (json_valid(payload_json)),
    status TEXT NOT NULL DEFAULT 'PENDING' CHECK (status IN ('PENDING', 'COMPLETED', 'FAILED')),
    attempts INTEGER NOT NULL DEFAULT 0,
    next_attempt_at TEXT NOT NULL DEFAULT (datetime('now')),
    last_error TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS recovery_challenges (
    id INTEGER PRIMARY KEY,
    purpose TEXT NOT NULL CHECK (purpose IN ('OWNER_PIN_RESET', 'CLOCK_UNLOCK')),
    nonce TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    expires_at TEXT NOT NULL,
    used_at TEXT
);

CREATE TABLE IF NOT EXISTS audit_log (
    id INTEGER PRIMARY KEY,
    counter_id INTEGER NOT NULL REFERENCES counters(id),
    chain_seq INTEGER NOT NULL,
    event_type TEXT NOT NULL,
    user_id INTEGER REFERENCES users(id),
    reference_code TEXT NOT NULL DEFAULT '',
    details TEXT NOT NULL,
    prev_hash TEXT NOT NULL,
    row_hash TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (counter_id, chain_seq)
);

-- 17. Immutability guards: posted/chained records can never be updated or deleted
CREATE TRIGGER IF NOT EXISTS imm_audit_upd BEFORE UPDATE ON audit_log BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_audit_del BEFORE DELETE ON audit_log BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_move_upd BEFORE UPDATE ON stock_movements BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_move_del BEFORE DELETE ON stock_movements BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_vch_upd BEFORE UPDATE ON ledger_vouchers BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_vch_del BEFORE DELETE ON ledger_vouchers BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_ple_upd BEFORE UPDATE ON party_ledger_entries BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_ple_del BEFORE DELETE ON party_ledger_entries BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_narc_upd BEFORE UPDATE ON narcotics_register BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_narc_del BEFORE DELETE ON narcotics_register BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_grn_upd BEFORE UPDATE ON grns BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_grn_del BEFORE DELETE ON grns BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_grni_upd BEFORE UPDATE ON grn_items BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_grni_del BEFORE DELETE ON grn_items BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_cret_upd BEFORE UPDATE ON customer_returns BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_cret_del BEFORE DELETE ON customer_returns BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_creti_upd BEFORE UPDATE ON customer_return_items BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_creti_del BEFORE DELETE ON customer_return_items BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_sret_upd BEFORE UPDATE ON supplier_returns BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_sret_del BEFORE DELETE ON supplier_returns BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_sreti_upd BEFORE UPDATE ON supplier_return_items BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_sreti_del BEFORE DELETE ON supplier_return_items BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_scs_upd BEFORE UPDATE ON supplier_claim_settlements BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_scs_del BEFORE DELETE ON supplier_claim_settlements BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_wo_upd BEFORE UPDATE ON stock_writeoffs BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_wo_del BEFORE DELETE ON stock_writeoffs BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_pay_upd BEFORE UPDATE ON invoice_payments BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_pay_del BEFORE DELETE ON invoice_payments BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_inv_del BEFORE DELETE ON sales_invoices BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
-- sales_invoices: only fbr_status / fbr_invoice_no may change after posting (excluded from hash)
CREATE TRIGGER IF NOT EXISTS imm_inv_upd BEFORE UPDATE OF invoice_number, counter_id, shift_id, cashier_id, customer_id, payment_mode, subtotal_paisa, discount_total_paisa, tax_total_paisa, rounding_diff_paisa, grand_total_paisa, offline_qr_payload, items_digest, chain_seq, prev_hash, row_hash, created_at ON sales_invoices BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_si_del BEFORE DELETE ON sales_items BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
-- sales_items: only returned_ea may change after posting
CREATE TRIGGER IF NOT EXISTS imm_si_upd BEFORE UPDATE OF invoice_id, medicine_id, batch_id, is_foc, sold_ea, dose_pattern, duration_code, days_supply, cost_per_ea_paisa, mrp_per_ea_paisa, discount_rule_id, discount_bp, discount_paisa, tax_bp, tax_paisa, tax_included_paisa, line_total_paisa ON sales_items BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_shift_del BEFORE DELETE ON shifts BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_shift_upd BEFORE UPDATE ON shifts WHEN OLD.status = 'CLOSED_LOCKED' BEGIN SELECT RAISE(ABORT, 'TREZQORA: locked shift'); END;
CREATE TRIGGER IF NOT EXISTS imm_batch_del BEFORE DELETE ON stock_batches BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;

-- v5.2 guards
CREATE TRIGGER IF NOT EXISTS imm_rr_upd BEFORE UPDATE ON receipt_reprints BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_rr_del BEFORE DELETE ON receipt_reprints BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_anchor_upd BEFORE UPDATE ON chain_anchors BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_anchor_del BEFORE DELETE ON chain_anchors BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_spa_upd BEFORE UPDATE ON supplier_payment_allocations BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
CREATE TRIGGER IF NOT EXISTS imm_spa_del BEFORE DELETE ON supplier_payment_allocations BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
-- stock_batches: only remaining_ea / batch_status may change after creation
CREATE TRIGGER IF NOT EXISTS imm_batch_upd BEFORE UPDATE OF medicine_id, grn_id, grn_item_id, po_item_id, batch_number, expiry_date, drap_serial, is_foc, cost_per_ea_paisa, mrp_per_ea_paisa, initial_ea, created_at ON stock_batches BEGIN SELECT RAISE(ABORT, 'TREZQORA: immutable record'); END;
-- no posting into a shift that is not OPEN
CREATE TRIGGER IF NOT EXISTS guard_inv_shift BEFORE INSERT ON sales_invoices WHEN (SELECT status FROM shifts WHERE id = NEW.shift_id) <> 'OPEN' BEGIN SELECT RAISE(ABORT, 'TREZQORA: shift not open'); END;
CREATE TRIGGER IF NOT EXISTS guard_cret_shift BEFORE INSERT ON customer_returns WHEN (SELECT status FROM shifts WHERE id = NEW.shift_id) <> 'OPEN' BEGIN SELECT RAISE(ABORT, 'TREZQORA: shift not open'); END;
CREATE TRIGGER IF NOT EXISTS guard_vch_shift BEFORE INSERT ON ledger_vouchers WHEN NEW.shift_id IS NOT NULL AND (SELECT status FROM shifts WHERE id = NEW.shift_id) <> 'OPEN' BEGIN SELECT RAISE(ABORT, 'TREZQORA: shift not open'); END;

-- 18. Views
CREATE VIEW IF NOT EXISTS v_supplier_claims AS
SELECT sr.id AS return_id, sr.gate_pass_number, sr.supplier_id, sr.grn_id, sr.total_paid_cost_paisa,
       CASE WHEN s.id IS NULL THEN 'PENDING_CLAIM'
            WHEN s.settlement_type = 'CREDIT_NOTE' THEN 'SETTLED_CREDIT'
            ELSE 'SETTLED_REPLACEMENT' END AS claim_status,
       COALESCE(s.credit_amount_paisa, 0) AS settled_credit_paisa
FROM supplier_returns sr LEFT JOIN supplier_claim_settlements s ON s.return_id = sr.id;

CREATE VIEW IF NOT EXISTS v_party_statement AS
SELECT id, party_type, party_id, ref_type, ref_number, debit_paisa, credit_paisa, created_at,
       SUM(CASE party_type WHEN 'CUSTOMER' THEN debit_paisa - credit_paisa ELSE credit_paisa - debit_paisa END)
           OVER (PARTITION BY party_type, party_id ORDER BY created_at, counter_id, id) AS running_balance_paisa
FROM party_ledger_entries;

CREATE VIEW IF NOT EXISTS v_narcotics_balance AS
SELECT id, medicine_id, batch_id, entry_type, ref_number, qty_in_ea, qty_out_ea, created_at,
       SUM(qty_in_ea - qty_out_ea) OVER (PARTITION BY medicine_id ORDER BY created_at, counter_id, id) AS running_balance_ea
FROM narcotics_register;

CREATE VIEW IF NOT EXISTS v_stock_discrepancies AS
SELECT b.id AS batch_id, b.medicine_id, b.remaining_ea AS cached_ea,
       COALESCE((SELECT SUM(m.qty_ea) FROM stock_movements m WHERE m.batch_id = b.id), 0) AS movement_sum_ea
FROM stock_batches b
WHERE b.remaining_ea < 0
   OR b.remaining_ea <> COALESCE((SELECT SUM(m.qty_ea) FROM stock_movements m WHERE m.batch_id = b.id), 0);
```

## 6. STRICT 6-STAGE EXECUTION ROADMAP (ONE STAGE AT A TIME)
Every stage ends with: `cargo check`, `cargo clippy -- -D warnings`, `cargo test`, `npm run build` all passing, plus the stage's mandatory tests below. Then a 3-bullet summary and **STOP & WAIT** for `"NEXT STAGE"`.

1. **STAGE 1 — Foundation, Licensing, Security Core:** Tauri v2 + Rust + React 19 + TS scaffold; SQLCipher open + `schema.sql` + `schema_migrations` runner; ID allocator + `doc_sequences`; keyed hash-chain engine (append + verify) and immutability behavior; Ed25519 license validator + `trezqora-keygen` (license, rehost, recovery, clock-unlock); clock guard; PIN login with lockout + Owner PIN recovery; `Ctrl+L` Lock Shield; `DashMap` index; 4-Layer Backup engine skeleton + `backup_logs`; First-Time Wizard; `TX01` with Omni-Bar and `Esc`. **Tests:** license valid/expired/tampered/wrong-machine; clock tolerance bands; chain append/verify/tamper detection (edit, delete, reorder, wrong key); wrong DB key fails to open; PIN lockout schedule; id allocator uniqueness; recovery-code restore on a clean machine; DB-restore/delete does not reset clock guard or trial; blank-hardware-ID and 2-of-3 matching; chain anchors written at shift close and backup. **STOP & WAIT.**
2. **STAGE 2 — Drug Master, Kits, Importer (`TD01`):** code generation, normalized `dedup_signature`, EA packing + `ml_per_bottle`, forms/storage, barcodes, discount matrix, kits, salt pairs, importer with template, `GRN-OPENING`. **Tests:** normalization cases, duplicate block, syrup requires ml, importer preview/validation/all-or-nothing, paisa conversion. **STOP & WAIT.**
3. **STAGE 3 — Procurement & Goods Movement (`TP01`, `TM01`):** PO lifecycle, velocity Auto-PO, Owner PIN approval, PDF + WhatsApp queue, GRN (cap, partial, FOC bucket, batch cost/MRP, cold-chain), `RET-GP` + settlements, write-off, recall. **Tests:** PO cap/lock, separate FOC batch, new batch on cost change, return <= remaining, movement sums equal cache. **STOP & WAIT.**
4. **STAGE 4 — POS, Calculator, Returns (`TS01`):** everything in `TS01` incl. split payments, FEFO/FIFO + blind verify, controlled guard + narcotics rows, offline QR, ESC/POS print, `RET-INV`. **Tests:** FEFO split across batches, skipped recalled/expired batches, dose calculator table (tablet + liquid), rounding/arithmetic invariants, double-return lock, atomic rollback on failure, tax-inclusive and tax-added modes, partial-return rounding, compact QR size cap, raw-spooler print path, performance assertions from Section 0. **STOP & WAIT.**
5. **STAGE 5 — Inventory & Finance (`TI01`, `TF01`):** stock radar, expiry, blind cycle count, 5-channel blind closing with refund/expense netting, CRV, SPV, party statements. **Tests:** variance per channel, closing lock, running balances, cycle-count adjustments. **STOP & WAIT.**
6. **STAGE 6 — Compliance & LAN (`TV01`):** permissions UI, DRAP/FBR/SRB toggles, FBR queue, narcotics + recall reports, full Verifier, Disaster Recovery, LAN pairing/auth/sync. **Tests:** permission enforcement, unauthenticated LAN rejection, replay rejection, two-counter sync convergence with no chain forks, SPAKE2 pairing (wrong code x5 invalidates it), discrepancy detection, restore integrity. Before FBR/DRAP work starts, verify their real API and registration requirements (Section 10). **COMPLETE.**

## 7. DEFINITION OF DONE (every stage)
No compile or clippy warnings; no `unwrap()` in non-test code paths that handle user data; every DB write inside a transaction; every Owner-PIN action audit-logged; no floating point in money paths; UI never blocks on disk/network (background `tokio` tasks); `DECISIONS.md` updated for any gap decision.

## 8. NON-GOALS (do not build unless the user explicitly asks)
Urdu-script rendering, e-commerce/online ordering, cloud-hosted multi-branch sync, loyalty/points, insurance billing, any feature not listed in Sections 3–4.

## 9. PRODUCT STANDARDS
Daylight White & Deep Navy theme; JetBrains Mono tabular numerals for prices, batches, quantities, T-Codes; single-screen cockpits; keyboard-first.

## 10. OPEN ITEMS FOR THE OWNER (never blocking; defaults apply)
Statutory record-retention minimums; exact FBR/SRB field requirements and registration/certification rules for FBR Tier-1 and DRAP track-and-trace (unverified, research before Stage 6); preferred thermal printer model; Windows code-signing certificate (costs money, needs Owner approval); source and clinical review of the salt-interaction data set, plus a liability disclaimer. The defaults in Section 1 are used until the Owner changes the allowed settings.

## 11. CHANGELOG v5.0 -> v5.1
- **Money and time:** all money to integer paisa, percentages to basis points, timestamps to UTC; arithmetic `CHECK`s on lines and invoices.
- **Hash-chain:** keyed HMAC (not plain SHA-256), per-(counter, table) chains, exact hashed-field list, `items_digest` over line items, chain now also covers `stock_movements`, `party_ledger_entries`, `narcotics_register`, `supplier_claim_settlements`; immutability triggers added.
- **Multi-counter:** counter-ranged ids, counter-prefixed document numbers, event-sourced stock (`stock_movements`), authenticated and encrypted LAN, sync ack table, master-data authority rules, `counter_id` on shifts/invoices/returns.
- **Security:** PIN lockout, Owner PIN recovery, clock-guard tolerance with signed unlock, rehost flow, key management for cloud credentials.
- **Business gaps closed:** split payments, line-level tax, batch recall status, shift linkage for refunds/vouchers, discount precedence + `discount_rule_id`, narcotics register with receipts/balance, FBR queue + status, supplier settlements as immutable records, seeded `SYS-OPENING` supplier, GRN-OPENING flow.
- **Regressions restored:** `ml_per_bottle` and liquid calculation, full importer column spec, dose schedule language (Roman Urdu default; Urdu script deferred).
- **Process:** gap policy, `schema_migrations`, printer/receipt settings, backup fallback path, per-stage mandatory tests, performance targets, Definition of Done, non-goals.
## 12. CHANGELOG v5.1 -> v5.2 (architecture review)
- **Recovery and rollback:** random DB master key double-wrapped (hardware + Owner recovery code); external HMAC-protected anchors for clock guard and trial; automatic backup before migrations; `synchronous = FULL`.
- **Integrity:** hashed-field lists extended (voucher category/notes, movement/write-off medicine, settlement notes); `stock_batches` immutable except `remaining_ea`/`batch_status`; chain anchors; honest tamper-evidence limit stated.
- **Money/time:** tax-inclusive MRP model with `tax_included_paisa`; local-date rule and `timezone` setting; partial-return rounding rule; Rust supplies chained timestamps.
- **Schema:** `lockout_level`, `entity_version` on master tables, `lan_sync_cursor`, one OPEN shift per cashier/counter, no posting into non-open shifts, `supplier_payment_allocations`, `receipt_reprints`, `chain_anchors`, FTS5 prefix index, narrower FTS update trigger, more `doc_sequences` types. Renames: `shift_closings`->`shifts`, `lan_counters`->`counters`, `audit_blackbox`->`audit_log`.
- **LAN/security:** SPAKE2 pairing, `zeroize`, Tauri hardening rules, 2-of-3 machine-ID matching.
- **Features corrected:** compact signed receipt QR; raw Windows spooler printing; WhatsApp reduced to a pre-addressed chat plus PDF reveal; FBR/DRAP marked as research items; module sub-codes now `TS01-A01` style.
- **Naming:** "tamper-proof" changed to "tamper-evident"; "FINAL" dropped from the title.
