# STAGE 08: Security, performance and stability

## Done
- Per-command Cashier refusal test for every command added or given a screen this round (`tests_capsule::capsule_commands_refuse_a_cashier_one_by_one`).
- React error boundary per module (CP-18): `src/screens/ErrorBoundary.tsx`, wired in `Shell.tsx`; tests in `src/lib/errorBoundary.build.test.ts`.
- Perf: Blueprint §0 tests run in release (all within budget) plus a new ignored perf test for TF04/Dashboard/TS04 on the 2-week seed.
- Audits: unwrap/expect grep, SQL-format grep, capabilities, CSP, LAN binding, secrets grep.

## Evidence
`reports/SECURITY-PERF.md`. Gate: fmt PASS, clippy -D warnings PASS, vitest 69/69, lint PASS; core tests re-run in Stage 9.

## Not verified
Cold start and UI freeze on the 4 GB Windows reference PC.

**Checkpoint:** `stage-8-done`.
