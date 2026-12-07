# TREZQORA Stage 4 delivery manifest

Base: repo commit b6d6ddb (zip you sent). Paths are relative to the repo root; unzip over it.

## Added
- `src-tauri/core/src/customers.rs`: Khata customers (create, search, Owner credit limit)
- `src-tauri/core/src/custret.rs`: TS01-A02 RET-INV customer returns (QR or invoice #, Owner PIN / pos_return, double-return lock, refund rounding)
- `src-tauri/core/src/dose.rs`: Prescription & course calculator (tablet + liquid), English + Roman Urdu schedule
- `src-tauri/core/src/pos.rs`: TS01-A01 counter sale: FEFO pick, blind verify, pricing/tax/rounding, split + credit payments, controlled guard, refills, atomic post; scan, held bills, F8 log, dose/receipt helpers
- `src-tauri/core/src/print.rs`: RAW print path: Windows spooler (windows crate) and TCP 9100
- `src-tauri/core/src/receipt.rs`: Signed compact receipt QR, receipt text, ESC/POS bytes
- `src-tauri/core/src/shift.rs`: Open shift with opening float (close is Stage 5)
- `src-tauri/core/src/tests_stage4.rs`: Stage 4 tests (14 + ignored perf test)
- `src/lib/invoke.ts`: invoke wrapper: real Tauri invoke, or browser preview fallback
- `src/lib/mock.ts`: Browser preview fake data (lazy chunk, never loaded in Tauri)
- `src/lib/ts.test.ts`: vitest: payments, Red-Light targets, preview fallback
- `src/lib/ts.ts`: TS01 API bindings and payment/error helpers
- `src/screens/Ts01.tsx`: TS01 screen: counter sale + customer return

## Modified
- `CLAUDE.md`: Status line
- `DECISIONS.md`: Stage 4 decisions
- `MANIFEST.md`: This delivery
- `src-tauri/Cargo.lock`: windows crate added to trezqora-core (Windows only, already in the tree)
- `src-tauri/core/Cargo.toml`: windows 0.62.2 (Windows-only target dependency)
- `src-tauri/core/src/lib.rs`: Register Stage 4 modules
- `src-tauri/core/src/money.rs`: Half-up division, rupee rounding, MAX_PAISA
- `src-tauri/core/src/stock.rs`: Narcotics SALE rows with patient details
- `src-tauri/src/commands.rs`: Stage 4 commands (shift, POS, print, customers, RET-INV)
- `src-tauri/src/lib.rs`: Register Stage 4 commands
- `src/App.tsx`: Browser preview banner
- `src/lib/api.ts`: Use invoke wrapper
- `src/lib/td.ts`: Use invoke wrapper
- `src/lib/tp.ts`: Use invoke wrapper
- `src/screens/Shell.tsx`: TS01 in module bar, key-map footer
- `src/screens/Tx01.tsx`: T-codes TS/TP/TM open their screens; items open TS01
- `src/store/app.ts`: TS01 cart in the UI store (survives Lock Shield), TX01 hand-off

## Deleted
- none

Not included: `tools/trezqora-keygen`, `target/`, `node_modules/`, `dist/`. `package-lock.json` unchanged (no new npm packages).
