# TREZQORA POS: launch readiness (Capsule Round, base 2c5f2fa, 8 Dec 2026)

## 1. Verdict: READY WITH CONDITIONS
The Capsule theme is on every screen, the launch-essential gaps found in the audit (invoice list and reprint, sales/margin/tax report, Dashboard sales figures, licence renewal, clock unlock, Owner PIN reset, rehost, Customer Credit limits) are built and tested, and the full quality gate is green with zero regressions. Every workflow a–q passes on a real SQLCipher database seeded with two weeks of realistic DEMO trading, and the books agree across stock, ledgers, reports, shift reports and the hash-chain verifier. The conditions: nothing has yet run as the real installed app on a Windows PC (installer, thermal printer, licence activation, 2-PC LAN, registry anchor, cold start), and one Owner decision is open (CP-30, keeping the open bill across a crash).

## 2. What changed, by module
| Module | Change |
|---|---|
| Theme (all) | Beacon dark theme → Capsule light (navy / white / mint), semantic tokens, component layer (`ui.tsx`), no icons or emoji, AA contrast (table in STAGE-03). |
| TS01 POS | Capsule layout, "Verify pack x/y", integer unit price, no float in payment, quick-cash removed, navy total card, change moment (never steals a scan), FKey bar; returns offer only legal refund modes. |
| TS04 (new) | Invoice list, search (number / customer / phone, dates), reprint marked REPRINT and logged. |
| TF04 (new) | Daily sales, discount, tax, rounding, channels, refunds, net; cost and margin Owner only; CSV. |
| Dashboard | Total Sales, Bills Today, Payment Status, Sales vs Expenses (7 days) from Rust. |
| Owner / Login / Blocked | Renew licence, Unlock clock, Forgot Owner PIN, Move installation (vendor-token flows). |
| TF02 / TS01 | Owner sets Customer Credit limits. |
| TF03 / TF07 | Category cleared after posting; "View report" button. |
| Shell | Error boundary per module; Omni-Bar `/clear` uses a themed confirm. |
| Core (Rust) | `reports.rs` (read-only, permission-checked); 3 commands. No schema change, no migration, no new dependency. |
| Tests | +22 Rust tests (capsule, DB invariants, seed + workflows, perf), +12 vitest. |
| Preview mock | Stateful mock merged; new commands mocked. Not in the Tauri bundle. |

## 3. Issue register summary (`ISSUE-REGISTER.md`)
| Severity | Opened | Fixed / closed | Remaining |
|---|---|---|---|
| BLOCKER | 0 | 0 | 0 |
| HIGH | 6 | 6 | 0 |
| MEDIUM | 9 | 8 | 1 (CP-30, Owner decision) |
| LOW | 14 | 14 | 0 |
| Out of scope | 1 (CP-25 quarantine resolve, separately approved FUTURE) | — | 1 |

## 4. Test evidence
- Gate (REGRESSION.md): 10/10 commands PASS; Rust core 159 + 4 ignored perf, app 7; vitest 69; audits clean.
- DB invariants (DB-VERIFICATION.md): 17 rows PASS, incl. injected-failure rollback on 8 posting types.
- Transactions (TRANSACTION-TESTS.md): workflows a–q and 14 edge cases PASS on layer 1; layer-3 preview walk 13/13 at 1366 and 1920; layer 2 NOT RUN.
- Performance (SECURITY-PERF.md, release, this container): scan-to-line 0.59 ms p95 (budget 5), Ctrl+S to print job 25 ms p95 (300), search 3.2 ms p95 over 50k SKUs (50), TF04 366 days 2.5 ms.

## 5. Remaining limitations (NOT VERIFIED)
- Windows NSIS installer and first-run on a real PC with a vendor-signed licence.
- Physical thermal printer (raw spooler path is type-checked and unit-tested only).
- Real 2-PC LAN pairing and sync on a shop network.
- Windows registry anchor (`m3b_windows_registry_round_trip` runs on Windows only).
- FBR / DRAP live APIs (queue only, nothing is sent).
- Cold start ≤ 3 s and UI responsiveness during backup on the 4 GB reference PC.
- Vendor-token screens checked in the preview only (needs the vendor key).
- Residual risks: open bill lost on a crash (CP-30); `chrono` unmaintained advisory 0543 (no fix upstream); CI action versions pinned by tag, not SHA.

## 6. Missing features and improvements
### Essential before commercial launch
| Item | Business reason | Effort | Owner approval |
|---|---|---|---|
| Windows install + walkthrough on the shop PC (licence, printer, backup to USB) | Only proof the shipped app works end to end | S (your time) | No |
| Keep the open bill across a crash/reload (CP-30): auto-save the bill locally, offer "Resume bill" on start | Power cuts are common; a lost bill means re-scanning and customer wait | S | **Yes** (outside Blueprint) |
| User manual + onboarding sheet (Cashier one page, Owner guide) | Staff training, fewer support calls | M | No |
| Installer / update path (signed NSIS, documented manual update, backup before update) | Safe upgrades in the field | M | **Yes** (signing, any updater dependency) |
| GST / FBR POS integration (if the shop is FBR Tier-1) | Legal requirement for integrated retailers | L | **Yes** (third party, POSID/token) |

### Optional future enhancements
| Item | Business reason | Effort | Owner approval |
|---|---|---|---|
| Invoice search / reprint | done (TS04) | — | — |
| Sales / margin / tax reports | done (TF04) | — | — |
| Low-stock reorder suggestions | exists (TP velocity auto-PO) | — | — |
| Purchase-return credit notes | exists (TM05 claim settlement) | — | — |
| Narcotics register printout | report exists (TV, PDF option); check format with the DRAP inspector | S | No |
| Scheduled automatic backup with off-PC copy | exists at every shift close (local + USB + sync folder); add a timed run for long shifts | S | No |
| End-of-day summary print | one slip for all counters/shifts of the day | S | No |
| Multi-user audit report | filter the audit log by user/date (only recent events shown now) | S | No |
| Customer purchase history | TS04 search by customer covers lookup; per-customer screen | M | No |
| Supplier price history | cost trend per medicine/supplier for buying | M | No |
| DRAP track-and-trace | serial fields and 2D toggle exist; live API later | L | **Yes** (third party) |
| Barcode label printing | shelf/loose-strip labels | M | **Yes** (printer model) |

## 7. Owner actions needed
1. Decide CP-30 (auto-save the open bill): recommended yes.
2. Run the Windows walkthrough on the shop PC with a real licence and the thermal printer; tell us the printer model.
3. Run `cargo test -- --ignored perf_` once on the 4 GB reference PC.
4. Approve signing / update path when ready to ship.
