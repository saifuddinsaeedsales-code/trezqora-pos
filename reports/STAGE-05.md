# STAGE 05: Fix issues and build launch-essential screens

## Done
- Core `reports.rs` (no schema change, read-only): `invoice_list` (TS04), `sales_report` (TF04), `dashboard` (KPIs + 7-day sales vs expenses). Commands `rpt_invoices`, `rpt_sales`, `rpt_dashboard`; each re-checks permission in Rust. Days are shop days (Asia/Karachi offset); refunds count on the return day; cost/margin Owner only; FOC stock costs 0.
- TS04 Invoice List & Reprint and TF04 Sales, Margin & Tax Report (`Reports.tsx`, CSV save); registered in `tcodes.ts`, Omni-Bar, nav tests and the preview mock.
- Dashboard: Total Sales, Bills Today, Payment Status (% paid, Customer Credit), insight card and Sales vs Expenses week chart from `rpt_dashboard`; "Hidden" without `tx_view_sales`. Bank Position stays "Not available" (no source).
- Recovery screens (`Recovery.tsx`): Renew licence and Unlock clock (Owner panel; Unlock also on Login when the clock is LOCKED), Forgot Owner PIN (Login), Move installation (Blocked, HARDWARE_MISMATCH). Machine ID + one-time code shown for the vendor.
- Customer Credit limit (CP-05): Owner sets it in TF02 statements and when creating a customer in TS01.
- `Button` defaults to `type="button"`. DECISIONS: 6 more `Capsule Round:` lines incl. the CP-23 crate-wording fix.

## Failing test first
- `tests_capsule.rs` red run: 12 compile errors (no `reports` module) → `/tmp/cz/redgreen/stage5-red.txt`; green: 5 passed (`cp05`, `cp07` ×2, `cp08`, `cp09`). Frontend: `reports.test.ts` (3), `ts.test.ts` refund modes, `nav.test.ts` (42 codes, TS04/TF04 rights).

## Gate (this stage)
| Check | Result |
|---|---|
| cargo fmt --check | PASS |
| cargo clippy -D warnings | PASS |
| cargo test | PASS: core 142 + 3 ignored, app 7 |
| npm run lint (tsc) | PASS |
| vitest | PASS 66/66 |
| npm run build | PASS |
| Tauri-env build, grep DEMO DATA/mock | nothing found |
| npm audit | 0 vulnerabilities |
| cargo audit (ignore 0620, 0543) | PASS rc=0 |

## Not verified
- Vendor-token flows end to end (needs the vendor private key / trezqora-keygen, which must stay outside the repo). Rust paths were already covered by earlier tests; the new forms are checked in the preview only (mock answers with a DEMO message).

**Checkpoint:** `stage-5-done`.
