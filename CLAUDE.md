# TREZQORA: working rules (short)

Full locked spec: `docs/BLUEPRINT.md` (v5.2). Data model: `schema.sql` (v5.2.0, single source of truth). Gap decisions: `DECISIONS.md`.
Read the relevant blueprint section before building a stage; do not copy the whole spec into context.

## Process
- Build ONE stage at a time (STAGE 1 to 6, Blueprint section 6). At stage end run `cargo check`, `cargo clippy -- -D warnings`, `cargo test`, `npm run build`, summarize in 3 bullets, then STOP until the user says "NEXT STAGE".
- Gap policy: if a feature needs something not written, add the minimum additive solution, log one line in `DECISIONS.md`, continue.
- No external blockers: use the locked decisions in Blueprint section 1.
- Get explicit approval before spending money, contacting third parties, changing locked decisions, or adding a dependency not listed in Blueprint 1.10.

## Non-negotiables
- Money = integer paisa (`i64`), percentages = basis points, timestamps = UTC, no floats in money paths.
- Offline-first: network features never block a sale or print.
- Chained and posted records are immutable; corrections are new records. Rust supplies `created_at` on chained rows.
- Key-map, `UOM = EA`, FEFO/FIFO, blind closing, hash chain, Ed25519 licensing are not user-configurable.
- Every DB write in a transaction; every Owner-PIN action audit-logged; no `unwrap()` on user-data paths; UI never blocks on disk/network.
- Every Tauri command re-checks role and permission server-side.
- `trezqora-keygen` and the vendor private key never enter this repo or any client build.

## Key-map (global)
Ctrl+S post and print, Enter next field, F2 hold, F3 recall, F8 cancel line, Ctrl+L lock, Esc back to TX01.

## Status
Stage 1 (foundation, licensing, security core), Stage 2 (TD01 Drug Master, kits, salt pairs, discount matrix, importer, GRN-OPENING), Stage 3 (TP01 purchasing, TM01 GRN/returns/claims/write-off/recall), Stage 4 (TS01 POS, dose calculator, printing, RET-INV), Stage 5 (TI01 inventory radar + blind cycle count, TF01 blind closing, CRV/SPV/expenses, party statements) and Stage 6 (TV01 rights/compliance/reports, verifier, restore, FBR queue, LAN pairing + sync) built. All Blueprint 6 stages are built; release steps need the Owner's approval.

After the stages (details and dates in `DECISIONS.md`):
- Done: UI Rounds 1-4, Capsule Round, Audit Fix Round (accepted 8 Dec 2026), CP-30 (draft bill resume), R0 (indexes, off-lock backup/verifier/Auto-PO, scheduled backup, retention), R1 (TV09 Settings, LD-4 English receipts for new installs, shop timezone), R2-A (signed entitlements; LD-3 approved for R2-A only), day-cut fix, shop-local time display.
- Done from `docs/PRINCIPLES_GAP_REPORT.md` section (c): M1 (cash expense: Owner PIN for non-Owner, drawer cap), M2 (in-session clock rollback: one WARNING + `CLOCK_WARNING`, no bill before shift open), M3 (restore refuses a backup that would drop posted records), M4 (before/after values in `MEDICINE_UPDATED` / `SUPPLIER_UPDATED` change logs).
- Launch scope (Owner decision 11 Dec 2026): Pakistan only. R2-B (AED/SAR) is removed from the roadmap and its PR #28 is to be closed unmerged. R2-C (EXCLUSIVE tax mode) and R3 move to after launch; R3 is not defined anywhere in this repo yet.
- Keygen: the offline HTML vendor console (outside this repo, password-protected key file) replaces the Rust `trezqora-keygen`; the vendor public key is embedded in `license.rs` (11 Dec 2026). Its compatibility with `docs/ENTITLEMENT_CONTRACT.md` is not yet checked (roadmap item 5).
- On hold / awaiting the Owner: LD-4 migration of existing installs' receipt language (plan named in `DECISIONS.md`; that file is not in this repo), CI actions pinned to commit SHAs before first release (open item).

## Working rules until launch
Role: expert lead developer (product, UI/UX, code, database,
security, testing). The Owner is not a programmer.

Roadmap, one item at a time:
1. Flaky lan_net test: DONE (PR #25). M1, M2, M3: DONE.
2. M4 (docs/PRINCIPLES_GAP_REPORT.md): DONE.
3. CI installer smoke check: DONE (`.github/scripts/installer-smoke.ps1`, passed on main 11 Dec 2026; audited 12 Dec 2026).
4. Start-up tax-mode consistency check ("C2"): DONE (F5; target test in `src-tauri/core/tests/r2b0_pkr_baseline.rs` runs always).
5. Vendor PUBLIC key and keygen compatibility with `docs/ENTITLEMENT_CONTRACT.md` (public key only; never create or request a private key)
6. FBR integration decision: FBR is an optional module; safety gates DONE (11 Dec 2026, switch-on refused until a connector exists). Building a connector is not approved.
7. Cashier and Owner manuals, Windows test checklist
8. Final full audit
9. Windows PC test, fixes, Pakistan launch

After launch (plan first, wait for approval): R2-C (EXCLUSIVE tax mode), then R3 (not defined in this repo; the Owner must define it). R2-B (AED/SAR) is removed.

For every task: read the code first and cite file:line; write a
failing test first, then the smallest fix; review your own change as
a hostile auditor; run all gates; new branch and draft PR; one .patch
with full SHA-256.

Report: numbered list in simple Roman Urdu, one sentence each, ending
with what needs the Owner and one next action.

Constraints: No merge, spending, new dependency or change to a locked
decision without the Owner's approval. No unrelated refactoring. Do not skip or weaken tests.
pkr_golden.txt must not change. Never create or request a vendor
private key. Never claim an unexecuted check passed. If anything
conflicts with the code or these rules, stop and ask.
