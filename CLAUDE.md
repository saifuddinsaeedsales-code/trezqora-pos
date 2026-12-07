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
