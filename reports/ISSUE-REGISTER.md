# Issue register (Stage 2, base 2c5f2fa)

Severity: BLOCKER / HIGH / MEDIUM / LOW. Planned stage = where it is fixed. Status is updated through Stage 9 (final status in the right column).
Evidence = file:line at base, command output, or screenshot in `reports/screenshots/before/`.

| ID | Area | Screen / T-Code | File:line (base) | Sev | Type | Evidence | Stage | Status |
|---|---|---|---|---|---|---|---|---|
| CP-01 | Licensing | Owner panel | `src/lib/api.ts` (no wrapper), `commands.rs` `apply_renewal` | HIGH | missing feature (dead command) | Renewal command exists, no UI calls it. An expired licence blocks posting and the Owner cannot enter the renewal key in the app. | 5 | **fixed S5**: Owner panel "Renew licence" → `apply_renewal` (`Recovery.tsx`) |
| CP-02 | Clock guard | Owner panel | `commands.rs` `unlock_clock`, `recovery_challenge` | HIGH | missing feature (dead command) | A LOCKED clock blocks posting; the Owner-PIN + vendor `CLOCK_UNLOCK` token path documented in DECISIONS has no screen. | 5 | **fixed S5**: "Unlock clock" (challenge + PIN + token) on Owner panel and Login when LOCKED |
| CP-03 | Auth | Login | `commands.rs` `reset_owner_pin` | MEDIUM | missing feature (dead command) | Forgotten Owner PIN: the vendor-token reset has no screen. | 5 | **fixed S5**: Login "Forgot Owner PIN" → challenge + token + new PIN |
| CP-04 | Rehost | Blocked | `Blocked.tsx:13` | MEDIUM | dummy text / missing feature | HARDWARE_MISMATCH text says "use the recovery code and a licence…" but no form calls `rehost_installation`. | 5 | **fixed S5**: Blocked screen rehost form → `rehost_installation` |
| CP-05 | Customer Credit | TS01 / TF02 | `Ts01.tsx:621` (creates with limit 0), `customers.rs:97-100`, `pos.rs:665`; `cust_set_limit` never called | HIGH | broken workflow | New Credit customers get limit 0 and nothing can raise it, so every CREDIT leg fails "over credit limit" in the real app. | 5 | **fixed S5**: Owner limit field in TS01 new-customer and TF02 statement editor; test `cp05_*` |
| CP-06 | Returns | TS03 | `Ts01.tsx:597` | MEDIUM | UI hides nothing Rust refuses | A CREDIT invoice offers CASH / BANK_ONLINE refund; Rust refuses (Audit Fix rule). UI must offer only CREDIT_ADJUST for CREDIT invoices. | 5 | **fixed S4**: `refundModesFor` (CREDIT invoice → CREDIT_ADJUST only); `ts.test.ts` |
| CP-07 | Reports | TS04 | `tcodes.ts:6` | HIGH | missing feature (launch-essential, within Blueprint TS01 reprint + `receipt_reprints`) | No invoice list; reprint only of the bill just posted. | 5 | **fixed S5**: TS04 + `rpt_invoices`; tests `cp07_*` |
| CP-08 | Reports | TF04 | `tcodes.ts:6` | HIGH | missing feature (within Blueprint TX01 Owner view: Net Sales by channel, profit) | No sales / margin / tax report. | 5 | **fixed S5**: TF04 + `rpt_sales` (+CSV); test `cp08_*` |
| CP-09 | Dashboard | Dashboard | `Tx01.tsx:125-127` | MEDIUM | missing data source | Total Sales, Bills Today, Payment Status show "Not available" (no command). | 5 | **fixed S5**: `rpt_dashboard` KPIs + week chart; test `cp09_*` |
| CP-10 | Theme | all | `src/index.css:6-56` | HIGH | UI inconsistency | Dark "Beacon" theme + Tailwind palette remap; Blueprint §9 says Daylight White & Deep Navy. 210+ raw palette classes in screens. | 3 | **fixed S3** |
| CP-11 | Theme | all | `moduleIcon.tsx`, `CommandTree.tsx:23,32`, `Tm01`/`Ti01`/`Ts01` ❄, ⚠ in 9 files, ✓✗●○⊘▶ | MEDIUM | UI inconsistency (Capsule "no icons") | grep of symbols in `src/screens` (Stage 2 run): 55 hits; 6 inline `<svg>` icons. | 3-4 | **fixed S3-4** (symbol grep 0 in screens except logo) |
| CP-12 | POS | TS01 | `Ts01.tsx:546-551` | LOW | design rule | Quick-cash 500/1,000/5,000 buttons are out per Capsule README. | 4 | **fixed S4** (quick cash removed) |
| CP-13 | POS | TS01 | `Ts01.tsx:375` | LOW | wording | Column "Batch/Exp scan" suggests batch is shown; Capsule: "Verify pack x/y". | 4 | **fixed S4** ("Verify pack x/y") |
| CP-14 | POS | TS01 | `Ts01.tsx` post() | MEDIUM | missing feature (Capsule) | No change moment after posting (only a green ring flash). | 4 | **fixed S4**: change moment; `changeMoment.build.test.ts` + live CDP check |
| CP-15 | Money (TS) | TS01 | `Ts01.tsx:362` | LOW | float in money path | `(total / 100).toFixed(2)` builds a payment amount from a float. | 4 | **fixed S4** (`formatPaisa` string, no float) |
| CP-16 | Money (TS) | TS01 | `Ts01.tsx:408` | LOW | float in money display | Unit price shown as `Math.round(gross/qty)`; not used for posting. | 4 | **fixed S4** (integer half-up `unitPrice`) |
| CP-17 | Wording | Shell | `Shell.tsx:91` | LOW | wording | Banner prefixed with ⚠ symbol; Capsule wants the word ("Warning:"). | 3 | **fixed S3** |
| CP-18 | Stability | all modules | `Shell.tsx:96-99` | MEDIUM | stability | No React error boundary: one render error in any module blanks the whole app, POS included. | 8 | **fixed S8**: `ErrorBoundary.tsx` per module; `errorBoundary.build.test.ts` |
| CP-19 | Accessibility | TS01 | `Ts01.tsx:47` errors | LOW | a11y | Module error bars have no `role="alert"`. | 4 | **fixed S4** (`ErrorBar` role=alert) |
| CP-20 | Preview | mock | `src/lib/mock.ts` | MEDIUM | test tooling | Read-only mock at base (workflows a-g cannot run in the preview; no Cashier login). Earlier fix not merged. | 1 | **fixed in Stage 1** (stateful mock applied) |
| CP-21 | Nav | Omni-Bar | `OmniBar.tsx:38` | LOW | dummy control | Any "/command" other than /clear answers "not available yet". Only /clear is specified; message kept but reworded without ⚠. | 3 | **fixed S3** (reworded, no ⚠) |
| CP-22 | Dialogs | TV04, TV03, Omni /clear | `Tv01.tsx:259,335`, `OmniBar.tsx:39` | LOW | UI inconsistency | `window.confirm` native dialogs (unthemed, ignore Esc layers). | 4 | **fixed S3-4**: themed `Confirm` in TV03/TV04 and Omni /clear (grep window.confirm = 0) |
| CP-23 | Docs | DECISIONS | `DECISIONS.md` v5.2 crate line | LOW | wording | Still lists `windows`; printing uses `printers =2.3.0`. | 5 | **fixed S5** (DECISIONS line added) |
| CP-24 | Tables | TM01 | `Tm01.tsx` RowHead | LOW | bug (old) | Earlier nested `<tr>`; at 2c5f2fa RowHead returns `<th>` fragment. Confirm no React DOM warning. | 4 | **closed S4**: no React DOM warning in TM01 at 1280/1366/1600/1920 (CDP console empty) |
| CP-25 | LAN | TV03 | DECISIONS (Audit Fix) | — | missing feature (FUTURE, separately approved) | Quarantine resolve actions. | — | out of scope (report) |
| CP-26 | Favicon | index.html | `public/favicon.svg` | LOW | UI | Found in 9d48473 check: favicon 404. At 2c5f2fa `public/favicon.svg` exists; confirm. | 4 | **fixed S3** (pack logo as `public/favicon.svg`) |
| CP-27 | Perf | TI01 / TD02 | `Ti01.tsx`, `Td01.tsx` long tables | LOW | performance | Tables re-render on every parent change; no memo. | 4/8 | **closed S8, not changed**: no measured problem (reports < 3 ms on the seed); memoising without a measured need adds risk |
| CP-28 | Finance | TF03 | `Tf01.tsx` VoucherForm | LOW | UI | After posting an expense the category stays filled, so Esc raises the unsaved-work dialog. | 7 | **fixed S7** (category cleared after post) |
| CP-29 | Accessibility | TF07 | `Tf01.tsx` Reports | LOW | a11y | Shift report opened only by clicking a table row (no keyboard path). | 7 | **fixed S7** ("View report" button) |
| CP-30 | POS | TS01 | `store/app.ts` (cart in memory) | MEDIUM | gap vs master prompt | A crash or reload between scan and post loses the open bill. Blueprint requires preservation only for Ctrl+L (met). Auto-saving the open bill is outside the Blueprint. | Owner approved (8 Dec): core-owned draft `pos_drafts` (migration 0005), auto-save, Resume bill / Discard, re-check on resume, deleted in the sale/hold transaction. Tests: `tests_drafts.rs` (7), `draft.test.ts` (7). | **fixed (CP-30 round)** |

## Launch-essential / future classification (seed list)
| Item | Class | Plan |
|---|---|---|
| TS04 invoice list + reprint | LAUNCH-ESSENTIAL (within Blueprint TS01 reprint, `receipt_reprints`) | build Stage 5 |
| TF04 sales / margin / tax report | LAUNCH-ESSENTIAL (within Blueprint TX01 Owner view) | build Stage 5 |
| Dashboard sales/bills/payment KPIs | LAUNCH-ESSENTIAL (within Blueprint TX01) | build Stage 5 |
| Licence renewal / clock unlock / PIN reset / rehost screens | LAUNCH-ESSENTIAL (within Blueprint §1.6, commands exist) | build Stage 5 |
| Credit limit editing | LAUNCH-ESSENTIAL (within Blueprint TS01 "respects credit limit") | build Stage 5 |
| Quarantine resolve | FUTURE (DECISIONS: separately approved) | report |
| Low-stock reorder suggestions | exists (TP01 velocity auto-PO) | — |
| Barcode label printing, scheduled off-PC backup, end-of-day print, user manual | outside Blueprint §3-4 / needs approval | report (Stage 10) |

## Walk coverage
Every T-Code opened as Owner (40) and as `pos_sale` Cashier (8 visible, 32 answer "not available") in the browser preview at 1366 and 1920 (`reports/screenshots/before/`). No console errors or React warnings during the walk (CDP log empty). Every screen file read; every `onClick` checked for no-op handlers (none found by grep `onClick={() => {}}`/`undefined`). Commands without a UI caller listed in ARCHITECTURE-MAP §2.
