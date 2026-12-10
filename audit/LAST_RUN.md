# LAST RUN: R2-B plan only (AED and SAR currency)

Date: 2026-12-10. Branch: `claude/festive-franklin-s8kkdv` from `main` at `38bfcc6`.

## What was done
* Added `docs/R2B_PLAN.md`: PKR/Rs/rounding inventory (Rust and UI, with file:line), ordered patches B1-B8
  (the gate that opens AED/SAR licences is last, B8), PKR golden protection, schema/chain/LAN/restore effects,
  PK/INTL options, rounding OPTIONS only (none chosen), out of scope, risks and sizes, and Owner decisions in Roman Urdu.
* No production code, test code, schema, migration, dependency or locked decision changed.

## Findings worth the Owner's attention (from reading, not from new tests)
* Restore does not compare licence profiles (`restore.rs:216,256,408`; boot `app.rs:489-502`): a backup from a shop
  with another profile would switch the installation's profile. Planned as patch B7, before the gate.
* Opening AED changes the expected result of existing R2-A tests (`tests_r2a.rs:424,787`) and the keygen vectors;
  needs explicit Owner approval (decision D8).
* The B0 target fixture uses `mode: PK` with AED (`r2b0_pkr_baseline.rs:574-577`); if the Owner picks INTL-only
  (M-1) that fixture must change in B8.

## Gates (run in a Linux cloud container)
| Gate | Exit |
|---|---|
| `npm ci` | 0 |
| `npm run lint` | 0 |
| `npm test` | 0 |
| `npm run build` | 0 |
| `cargo fmt --all -- --check` | 0 |
| `cargo clippy --all-targets -- -D warnings` (whole workspace) | 101: the Tauri app crate needs GTK system libraries (`gdk-3.0`) that this container lacks; not a code error |
| `cargo test` (whole workspace) | 101: same GTK build failure |
| `cargo clippy -p trezqora-core --all-targets -- -D warnings` | 0 |
| `cargo test -p trezqora-core` | 0 (270 passed, 0 failed, 12 ignored) |
| `cargo test -p trezqora-core --test r2b0_pkr_baseline -- --ignored` | 101 as designed: the 4 target tests are red (AED/SAR refused "currency is not available in this version"; EXCLUSIVE and tax-mode check not built) |

`pkr_golden.txt` SHA-256 unchanged: `955e6ece0746b8deaa5f669be60c943376b7b7e1511c021555145a40f28768f0`.

NOT run here: workspace clippy/test for the Tauri app crate (no GTK; CI on Windows runs them), Windows build,
installer, real printer, LAN with two PCs.
