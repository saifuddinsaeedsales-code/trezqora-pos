# Regression (Stage 9)

## Full gate (MASTER-PROMPT §4), final tree, 8 Dec 2026
| Command | Baseline (2c5f2fa, Stage 1) | Final | Result |
|---|---|---|---|
| `cargo fmt --all -- --check` | PASS | PASS | = |
| `cargo clippy --workspace --all-targets -- -D warnings` | PASS | PASS | = |
| `cargo test --workspace` | core 137 + 3 ignored, app 7 | core 159 + 4 ignored (perf), app 7 | 0 failures |
| `npm ci` | PASS | PASS | = |
| `npm run lint` | PASS | PASS | = |
| `npm test` | 57 | 69 | 0 failures |
| `npm run build` | PASS | PASS | = |
| `TAURI_ENV_PLATFORM=windows npm run build` + `grep -ri "DEMO DATA\|mock" dist/` | nothing found | nothing found (rc 1) | = |
| `cargo audit` (ignores 0620, 0543 as CI) | rc 0 | rc 0 | = |
| `npm audit --omit=dev --audit-level=high` | 0 | 0 | = |
| Windows NSIS build | NOT RUN | NOT RUN (needs Windows) | — |

No test was disabled or skipped; the 4 ignored tests are the perf tests (run in release in Stage 8, all PASS).

## Stage 7 workflows re-run on the final build
- Layer 1: `tests_seed` (10) + `tests_dbverify` (6) inside the run above: all PASS.
- Layer 3: `l3flow.py` 13/13 PASS at 1366×768 and 13/13 at 1920×1080, console clean.

## Locked key map on every screen
`keymap.py`, Owner, all 42 T-Codes: Ctrl+L shows the Lock Shield and the PIN unlocks back to the same screen; Ctrl+K and "/" go to the front page with the Omni-Bar focused; Esc goes to the front page. 42/42 PASS. POS keys (Ctrl+S, Enter, F2, F3, F8) in the layer-3 walk and `changeMoment.build.test.ts`: PASS.

## Wording and receipt checks
- `preview.build.test.ts`, `terms.build.test.ts`: PASS (part of `npm test`).
- "Khata" in user-facing text (`src/`, Rust strings outside tests): 0 hits.
- TREZQORA in receipt output: 0 (`tests_ui_profile::customer_bill_carries_the_pharmacy_and_never_the_product_name`, `tests_seed::wf_o_…` asserts it on a reprint). One staff-facing error text in `receipt.rs:33` ("this QR is not a TREZQORA receipt") is never printed.

## Controls before and after
- Census of every T-Code (Owner, preview) on the base commit and the final tree (`regression/census-base.json`, `census-after.json`): the same number of inputs and buttons on all 40 screens reached by the Omni-Bar. The only name differences were the medicine search box, which had gained one generic aria-label; it now uses each screen's own label (e.g. "Medicine to write off"). Removed on purpose (DECISIONS): quick-cash 500/1,000/5,000 (Capsule rule), module icons, star glyphs. Added: TS04, TF04, recovery forms, credit-limit editor, "View report", "Exact".
- Screenshots: `screenshots/before/` (108) vs `screenshots/after/` (118, + TS04/TF04).

## Pre-existing failures
None at baseline; none now.
