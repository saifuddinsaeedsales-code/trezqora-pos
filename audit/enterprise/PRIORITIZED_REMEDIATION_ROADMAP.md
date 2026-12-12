# Prioritized Remediation Roadmap

Audit base: `main` at `cfb0e2f`. **This is a recommendation only. Nothing here is approved or started.** Each item needs the Owner's explicit approval, a plan, a red-first test and the normal gates, one item at a time (CLAUDE.md working rules).
IDs refer to `FINDINGS_REGISTER.md`. Effort: S = about a day, M = a few days, L = a week or more (rough, for ordering only).

## Phase 0. Before the single-PC pilot (operating rules, no code)

| # | Action | Why | Findings |
|---|---|---|---|
| 0.1 | One OPEN shift per PC at a time; each cashier closes before the next opens | Shared drawer cannot be reconciled otherwise | EA-08 |
| 0.2 | Turn on BitLocker (or at least a Windows password) on the pilot PC | Stolen PC = readable database today | EA-01 |
| 0.3 | Keep the printed recovery code off-site; set USB and synced backup folders; check the cloud client weekly | Only off-site copy is outside the app's view | EA-16, EA-05 |
| 0.4 | Agree with the vendor a same-day rehost licence promise | Selling stops on a new PC until rehost | EA-14 |
| 0.5 | Always type the supplier invoice number on GRNs and check for repeats by hand | No duplicate check in code | EA-10 |
| 0.6 | Run the 100k scale test and a cold-start stopwatch on the pilot PC | Speed measured only on a Linux server | EA-23 |
| 0.7 | Walk through the Windows checklist (roadmap item 7): sale, return, closing, backup, restore on a spare PC, printing | Real app never observed in this audit | EA-41 |
| 0.8 | Do not click "Verify hash chain" during trading; use TV01 "Verify now" | It blocks the counter | EA-03 |

## Phase 1. Before commercial release (code; small, no new dependency unless stated)

| Order | Item | Effort | Findings | Owner decision needed |
|---|---|---|---|---|
| 1 | Flush backup, keyring and anchor files before rename; keep `keyring.json.bak` | S | EA-05 | No |
| 2 | Move `chain_health` off the application lock (or route the button to `tv_verify`) | S | EA-03 | No |
| 3 | Fix CI: remove the stale `RUSTSEC-2026-0620` ignore; record or remove `RUSTSEC-2026-0543`; pin actions to SHAs | S | EA-15 | Yes (security exception) |
| 4 | Day close (F9): chained day row, refuse postings into a closed day, chained reopen | L | EA-02 | Yes (plan's 4 questions) |
| 5 | Shift controls: one OPEN shift per counter (or hand-over), Owner close-on-behalf with PIN | M | EA-08, EA-09 | Yes |
| 6 | Supplier invoice number required on paid GRNs; refuse duplicates per supplier (Owner override) | S | EA-10 | Yes |
| 7 | Batch hold/release and recall-release documents (use the existing `QUARANTINE` status) | M | EA-12 | Yes |
| 8 | Stream the backup container instead of holding it in memory | S-M | EA-06 | No |
| 9 | Command-layer permission tests (Rust, no new dependency) | M | EA-17 | No |
| 10 | Key custody: DPAPI wrap of the hardware key (approved `windows` crate) | M | EA-01 | Yes (locked decision 1.9) |
| 11 | Emergency rehost grace (signed, once per licence) | M | EA-14 | Yes (licensing) |
| 12 | Detect an interrupted restore at boot instead of showing the Wizard | S | EA-36 | No |
| 13 | Refuse a database newer than the app | S | EA-19 | No |
| 14 | Idempotency key on `post_sale` | S | EA-07 | No |
| 15 | Recover from a poisoned state lock | S | EA-04 | No |

## Phase 2. After launch, before multi-staff or larger customers

| Item | Effort | Findings | Owner decision |
|---|---|---|---|
| Supplier payment allocation and ageing (use `supplier_payment_allocations`) | M | EA-11 | Yes |
| Manager role or second approver for write-off, restore-with-rollback, credit limit | M-L | EA-21 | Yes |
| Runtime verifier checks for A2, A4, A6, A7 | S-M | EA-29, EA-39 | No |
| Cloud backup connector (Google Drive / OneDrive API) | L, new dependency, may cost | EA-16 | Yes |
| Rendered screen tests for TS01, TS02, TF01 | M, new dev dependency | EA-17 | Yes |
| MRP change warning on GRN | S | EA-35 | No |
| Cashier PIN minimum 6 digits or lockout alert | S | EA-33 | Yes |
| Performance CI job on a reference Windows machine | M, may cost | EA-23 | Yes |
| Scripted migration rollback per migration | M | EA-20 | No |
| Move remaining lists to the shared `DataTable`; decide the amber banner token | M | EA-38 | Partly |
| Decide which constants become Owner settings | S | EA-40 | Yes |
| Constant-time MAC comparisons | S | EA-18 | No |

## Phase 3. Regulatory and business decisions (not engineering alone)

| Item | Who | Findings |
|---|---|---|
| Tax adviser: is input tax on purchases needed for this pharmacy's registration? | Owner + tax adviser | EA-13 |
| DRAP / provincial inspector: narcotics register format; records for prescription-only medicines; pharmacist on duty; sale on expiry date | Owner + regulatory reviewer | EA-24, EA-34 |
| FBR integration for Tier-1 retailers (separate approved project) | Owner | EA-26 (OOS) |
| Whether to add accounting exports or a GL later | Owner + accountant | EA-25 (OOS) |
| Make the repository private | Owner | EA-27 |
| Restore the missing LD-4 migration plan file or correct the references; define R3 | Owner + developer | EA-32 |

## Suggested order of the very next three approvals

1. **EA-05** (flush files): smallest change that removes a real data-loss path in a power cut.
2. **EA-03** (chain check off the lock): removes a way for the Owner to freeze the counter.
3. **F9 day close (EA-02)**: answer the four questions in `docs/F9_DAY_CLOSE_PLAN.md`, then build.
