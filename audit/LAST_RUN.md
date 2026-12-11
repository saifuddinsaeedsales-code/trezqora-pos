# LAST RUN: SAP-grade round (items 1-8), 11 Dec 2026

Branch `claude/charming-babbage-us5z7a`, draft PR #35 (not merged). Patch `audit/sap-grade-round.patch` = commits b71b0b0..2072148 (9 commits), SHA-256 `1c514d2d730afeb894e67e6ca85260fbb032cde9d5e6bf71c7ad9042f19d54e5`.

## Items
1. Speed (`core/src/tests_perf_scale.rs`). Full run `TZ_PERF_FULL=1` (release, Linux dev container, not the Owner PC): 100,000 medicines, 200,000 batches, 100,000 invoices. p95 ms: open 259, TD01 search 61, barcode scan 0.001, generic search 23, quote 5 lines 0.9, post bill 4.7, GRN 20 lines 106, TS04 today 4.0, TS04 all dates 2.9, TF04 365 days 752, Dashboard 26, stock radar 239, expiry 13, dead stock 150, backup prepare 3.7 / write 3,702 (off lock) / finish 193 (under lock), verifier 22,485 (off lock, clean). Every counter action is under 200 ms, so no product code changed. TF04 is the slowest report; two SQL rewrites were measured (CTE joins, per-day GROUP BY in SQL) and gave no gain (the time is SQLCipher page reads), so neither was kept. The new test bounds counter actions at 200 ms and TF04 at 1 s; a first red run with a 500 ms TF04 bound failed as expected (734 ms).
7. New-PC disaster recovery. Verified: Wizard had no restore; after a new-PC restore boot showed a dead end (licence WrongMachine mapped to Failed, rehost refused). Fix: Wizard "Restore from backup" (shared form), WrongMachine -> rehost screen (`src-tauri/src/state.rs` boot_result). Red first: state test failed without the mapping; newpc UI test failed on old Wizard. Whole path tested on a different machine ID (`tests_new_pc_restore.rs`): wrong code refused, restore, old licence refused, new licence rehost, sign-in, data present, RESTORE/REHOST audit rows, verifier ok. NOT possible: checking the offline vendor console's rehost token format, because the console and its documentation are not in this repo; Rust rehost takes a normal licence key (docs/ENTITLEMENT_CONTRACT.md).
2. Start screen: static screen in index.html before any script, then StartScreen until boot READY; sign-in only after. PowerShell probe kept (native WMI would need unsafe bindings; byte-identical machine ID unproven). No check removed.
3. Window opens maximized; sign-in scrolls inside its own box. The stray scrollbar was not reproduced in Chromium (12 sizes); needs the Owner's look on Windows.
4. Document flow (`core/src/docflow.rs`, command `doc_flow`, "Flow" buttons): read-only, rights checked per document in Rust, hidden documents counted not shown. Limit: payment allocations are never written by the app, so payments show no links.
5. Shared list (DataTable): filter, sort, totals, CSV with formula-injection guard; on TS04 invoices, TI01 stock, expiry and blocked batches. One existing source-shape assertion in `localtime.build.test.ts` was rewritten for the new markup (same intent, label and formatter checked together).
6. Blocked-post messages on bill, return, closing, vouchers, PO save/approve, GRN, urgent GRN, supplier return, write-off, cycle-count approve; Ctrl+S shows the reason.
8. Auto-lock after 5 idle minutes via the existing lock; draft flushed first, bill kept under the Lock Shield. Unused `src/screens/moduleIcon.tsx` deleted (no importer).

## Gates on 2072148
cargo fmt --all --check 0; cargo clippy --workspace --all-targets -D warnings 0; cargo test --workspace 0 (323 passed, 0 failed; full-scale perf run is opt-in and was run separately); npm run lint 0; npm test 0 (186 passed); npm run build 0. pkr_golden.txt unchanged.
NOT run: Windows build/installer, real Windows machine-ID check, GitHub CI result (pending at write time), manual UI walk-through in the desktop app.

## Needs the Owner
Look at items 3 and 6 on the Windows PC; approve or reject TF04 at ~0.75 s for a year of 100k bills; vendor console rehost format check needs its documentation; merge decision. Item 9 not started (waits for the Owner).
