# LAST RUN: remaining PRINCIPLES_GAP_REPORT section (c) items (11 Dec 2026)

Branch `claude/brave-tesla-q3586c`. The task said to branch from `claude/funny-hamilton-62qcae` (PR #33), but PR #33 was
already merged into `main` (origin/main `9070988` is its merge) and that branch no longer exists, so this branch starts
at `9070988`, which contains all of PR #33. One commit per item, then this audit commit and the patch commit. The
previous run's report is in git history (`git show 9070988:audit/LAST_RUN.md`). Line numbers below are after the change.

## Items, code read, tests first
Each new test was run before the fix and seen failing for the expected reason, except where it says "passed first run"
(an A-item the code already satisfied: the test is kept as a guard, no failure was invented).

| Item | Code (file:line) | What changed | Test first |
|---|---|---|---|
| F5 (C2) | `core/src/app.rs:134` `tax_mode_mismatch`, `:705` `check_tax_mode`, `:719` `ensure_tax_mode_consistent`, `:603` start-up; `pos.rs:584,626` quote/post; `sync.rs:1105` after a sync pull | Pricing refused (PostingBlocked) when `app_settings.tax_inclusive` disagrees with the licence tax mode; one `PRICING_REFUSED_TAX_MODE_MISMATCH` audit row per change; the setting is never changed automatically | `tests/r2b0_pkr_baseline.rs` target test un-ignored: failed (quote billed Rs 12.00), passes; `tests_f5_tax_mode.rs` sync case failed without the sync line |
| A1 | `core/src/verifier.rs:145` | New verifier check `RETURNS`: cached `sales_items.returned_ea` = Σ `customer_return_items` | `tests_reconcile.rs` a1: tamper undetected before, detected after |
| A2 | headers vs lines | test only | passed first run, both tax modes |
| A3 | TF04 tax per shop day | test only | passed first run (8 shop days, both modes) for sales tax; **"minus the return share" NOT built**: TF04 does not subtract it today and adding it changes TF04 and `pkr_golden.txt`; needs the Owner |
| A4 | documents vs movements | test only | passed first run (INV, GRN incl. FOC, RET-INV) |
| A5 | `core/src/reports.rs:418` `vouchers_outside_closing`; Tauri `rpt_outside_closing`; `Reports.tsx` card | Owner-only "Not in any closing" total per shop day | failed first (function missing) |
| A6 | `shift::expected_for` | test only | passed first run |
| A7 | GRN total vs ledger | test only | passed first run (incl. urgent GRN) |
| F2 | `core/src/grn.rs:460-475` | Urgent receive by a non-Owner needs the Owner PIN (own step, `OWNER_APPROVAL` `URGENT_PO`); PO `approved_by` = Owner | `tests_f2_urgent.rs` 3 of 4 failed first |
| F3 | `core/src/pos.rs:1061-1075` | Reprint by a user without `tx_view_sales` only for own invoices in an OPEN shift | `tests_f3_reprint.rs` failed first |
| F6 | `src/lib/denominations.build.test.ts` | Rust `shift::DENOMINATIONS` = `tf.ts` = DEMO list | passed first run; a manual drift of `tf.ts` made it fail (reverted) |
| F7 | `src/lib/shopday.ts` header | comment corrected | `shopday.comment.build.test.ts` failed first |
| F8 | `core/migrations/0008_immutability_guards.sql`, `migrations.rs` 5.2.7 | 10 BEFORE triggers (non-draft POs and lines, completed counts, recalls) | `tests_f8_triggers.rs` failed first; includes an upgrade of an existing database |
| F1 | `core/src/custret.rs:223-224` | Non-Owner cash refund on an invoice they billed needs the Owner PIN even with `pos_return` (`CUSTOMER_RETURN_OWN_CASH`) | `tests_f1_self_return.rs` failed first |
| F4 | `core/src/returns.rs:66` `pin_limit_paisa`, `:75` `paid_value`, check before and inside the posting; `settings.rs:300` setter; `migrations/0009_supplier_return_pin_limit.sql` 5.2.8 | Non-Owner supplier return with paid value above the limit (default 500000 paisa = Rs 5,000) needs the Owner PIN (`OWNER_APPROVAL` `SUPPLIER_RETURN`); limit set by Owner + PIN, audit "old -> new paisa"; TM04 PIN box, TV09 field | `tests_f4_supplier_return.rs` failed first (compile: no PIN parameter, no setting); includes an upgrade test |
| F9 | `docs/F9_DAY_CLOSE_PLAN.md` | plan only, no code | n/a |
| Dependabot | `.github/dependabot.yml` | `open-pull-requests-limit: 0` for github-actions, npm, cargo; existing Dependabot PRs not touched | YAML parsed |

Tests changed because a rule changed (not weakened): `tests_stage3.rs` urgent test now proves refusal without the PIN
and approval by the Owner; `tests_m2_clock.rs` and `tests_seed.rs` pass the Owner PIN where F1 now needs it; callers of
`post_supplier_return` pass `""` (Owner); migration version lists add 5.2.7 and 5.2.8. `tests_audit.rs` b1 allowlist
adds `app.rs check_tax_mode` (its own audit savepoint). No test deleted, skipped or ignored.

## Gates (final code commit `6f08107`, Linux container)
- `cargo fmt --all --check` 0; `cargo clippy --workspace --all-targets -- -D warnings` 0; `cargo test --workspace` 0
  (app 13; core 294 passed + 8 ignored; r2b0 9 passed + 3 ignored: one ignore fewer than before, the F5 target test now runs).
- `npm run lint` 0; `npm test` 0 (35 files, 161 tests); `npm run build` 0.
- `pkr_golden.txt`: not in the diff (`git diff --quiet` 0).

## NOT run / not proven
- Windows CI and the installer job (run on the PR), any run on a real Windows PC, the new screens' look on the shop PC.
- The DEMO preview has no handler for supplier returns or urgent receive (as before), so those two PIN boxes are not
  exercised in the browser preview.

## Risks and what needs the Owner
1. A3 return share: TF04 tax does not subtract returns; changing it changes reports and `pkr_golden.txt` (Owner decision).
2. F4 limit is per return document and per counter (not LAN-synced): a large return can be split into small ones, and
   each counter keeps its own limit (default Rs 5,000 everywhere). Free goods (FOC) count as 0.
3. F5 is checked at start-up and after each sync, not after an in-session raw database edit (caught at next start-up).
4. F8: a LAN sync row that would change a guarded record is now refused by the database and quarantined.
5. F9 needs the Owner's answers to the four questions in the plan before any code.

## Patch
- `audit/gap-report-c.patch` = `git format-patch --stdout 9070988..238fcae58a7a4097f292e6d480297beaff43eb0e` (18 commits). SHA-256 `148b709b383c8a36e294b5c2b1e438824d0d8ec5c946d03298aa1860d73180bd`.

## Status after push (11 Dec 2026)
- Done: every item above is committed and pushed on `claude/brave-tesla-q3586c`, which contains the latest `main`
  (`9070988`, PR #33 merged); draft PR #34 is open with base `main`. Nothing is merged.
- CI on PR #34 did NOT run: GitHub refused to start the jobs ("recent account payments have failed or your spending
  limit needs to be increased"). This is a billing block, not a test failure; fixing it needs the Owner (spending).
  The Windows installer job was skipped for the same reason.
- Left: green CI on PR #34 after the billing is fixed; Owner decisions on A3 return share, F4 split-return risk, and
  the four F9 questions; a real Windows PC test. The patch above covers the code; this status note is after it.
