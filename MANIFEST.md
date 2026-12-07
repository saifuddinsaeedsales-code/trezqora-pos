# TREZQORA Stage 3 delivery manifest

Baseline: Stage 2 tree (stage1 zip + stage2 zip). Paths are relative to the repo root. Unzip over the repo root.

## Added
- `src-tauri/core/src/grn.rs`: GRN against PO, urgent GRN, shared batch/movement writer, GRN view
- `src-tauri/core/src/ledger.rs`: Chained supplier/customer party ledger + balance cache
- `src-tauri/core/src/pdf.rs`: Minimal PDF 1.4 writer (Helvetica) for PO PDFs
- `src-tauri/core/src/perms.rs`: Role/permission/posting-lock checks shared by Stage 3 modules
- `src-tauri/core/src/po.rs`: PO lifecycle, Owner-PIN approval, cancel, PDF, WhatsApp share queue, velocity Auto-PO
- `src-tauri/core/src/returns.rs`: RET-GP supplier returns, claim settlement, write-off, DRAP recall, recall radar
- `src-tauri/core/src/suppliers.rs`: Supplier master
- `src-tauri/core/src/tests_stage3.rs`: 16 Stage 3 tests
- `src-tauri/src/os.rs`: Opens wa.me links and reveals the PDF in Explorer (Windows)
- `src/lib/tp.test.ts`: vitest for money/qty/expiry helpers
- `src/lib/tp.ts`: TP01/TM01 API bindings and integer-money helpers
- `src/screens/Tm01.tsx`: TM01 Stock in/out screen
- `src/screens/Tp01.tsx`: TP01 Purchasing screen
- `src/screens/ui.tsx`: Shared UI bits (tabs, PIN box, medicine picker)

## Modified
- `CLAUDE.md`: Status line
- `DECISIONS.md`: Stage 3 decisions
- `src-tauri/Cargo.lock`: ed25519-dalek 3.0 / curve25519-dalek 5.1, icu_normalizer pinned
- `src-tauri/core/Cargo.toml`: ed25519-dalek 3.0.0, icu_normalizer =2.4.0
- `src-tauri/core/src/importer.rs`: Opening GRN now uses the shared GRN writer
- `src-tauri/core/src/lib.rs`: Register Stage 3 modules
- `src-tauri/core/src/stock.rs`: Generic narcotics register append, is_controlled
- `src-tauri/core/src/tests_stage2.rs`: Fixtures made pub(crate) for reuse
- `src-tauri/core/src/vendor.rs`: Key generation for ed25519-dalek 3.0
- `src-tauri/src/commands.rs`: Stage 3 Tauri commands (role re-checked in Rust)
- `src-tauri/src/lib.rs`: Register Stage 3 commands
- `src/screens/Shell.tsx`: TP01/TM01 in module bar

## Deleted
- none

Not included: `tools/trezqora-keygen`, `target/`, `node_modules/`, `dist/`.
