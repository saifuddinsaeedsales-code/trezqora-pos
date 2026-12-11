# LAST RUN: FBR as an optional module, safety gates only (11 Dec 2026)

Branch `claude/jolly-noether-dwbcwf` (session branch, reset to main 5f0db8f). Owner decision 11 Dec 2026; changes the 7 Dec 2026 Stage 6 FBR switch behaviour.

## Code read first
- `src-tauri/core/src/tv.rs:365` `set_compliance` (before this change) wrote all three switches with no FBR check; `tv.rs:392` `fbr_on_sale` queues a job when the switch is ON; `tv.rs:421-432` `FbrTransport` with the only impl `NotConfigured` (always fails); `tv.rs:360` `fbr_transport_configured: false`.
- `src-tauri/core/src/entitlement.rs:45,56,83` `Module::Fbr` exists and is in `LEGACY_MODULES`; `app.rs:680` `ensure_module` was never called for FBR.
- `docs/ENTITLEMENT_CONTRACT.md` section 3 said FBR is "defined, not gated yet".
- `src/screens/Tv01.tsx:122` FBR row was a plain ON/OFF button; `src/lib/mock.ts:719-720` accepted any switch change; `src/screens/Settings.tsx:151-158` only stores the FBR POS ID (unchanged).

## What changed
- `tv.rs`: new `fbr_enable_blocked(ctx)`; `set_compliance` refuses FBR OFF to ON (inside the Owner-PIN transaction, so nothing is written, no `COMPLIANCE_SET` row) unless the licence has `FBR` AND `test_seams::fbr_connector_available()` is true. ON to OFF, ON to ON and the DRAP/SRB switches are never blocked. `ComplianceView` gains `fbr_can_enable` and `fbr_unavailable_reason`.
- `test_seams.rs`: `fbr_connector_available()` is a compile-time `false` in every non-test build (no setting, DB value or environment variable is read); under `cfg(test)` a per-thread flag set by `set_fbr_connector_for_test`.
- UI: `Tv01.tsx` shows "Not available" plus the English reason instead of the ON button while FBR is OFF (no icon, no amber); if ON from an older database the ON button stays so it can be turned OFF. `tv.ts` type, `mock.ts` refuses OFF to ON like Rust.
- Docs: `ENTITLEMENT_CONTRACT.md` section 3, `entitlement.rs` module doc line, `DECISIONS.md` (one line), `CLAUDE.md` roadmap item 6.

## Tests
- New `core/src/tests_fbr_gate.rs` (6 tests) and `src/lib/fbrgate.build.test.ts` (4 tests). Before the fix: Rust first failed to compile (no seam, no view fields); with the seam and view fields but no enforcement, 3 of 6 failed (refusal tests: set_compliance accepted ON); vitest 3 of 4 failed (no fields, mock accepted ON, TV01 had no reason). After the fix all pass.
- Existing test changed (setup only, every assertion kept): `tests_stage6::fbr_switch_queue_never_sends_and_receipt_shows_pending_only` now injects the test connector around its `set_compliance` call. No other existing test changed.

## Gates (Linux container, final tree)
- `cargo fmt --all -- --check`: 0. `cargo clippy --all-targets -- -D warnings` (whole workspace, GTK/WebKit dev libraries installed in the container only, not in the repo): 0. `cargo test` (whole workspace): 0 (core 268 passed, 8 ignored; app 7 passed; r2b0 baseline 8 passed, 4 ignored).
- `npm run lint`: 0. `npm test`: 0 (28 files, 131 tests). `npm run build`: 0.
- `pkr_golden.txt`: unchanged (git diff against main is empty).
- NOT run: Windows CI (runs on the PR), installer job, a real Windows PC.

## A database that already has the switch ON
No migration. It stays ON: new sales are still marked FBR PENDING and queued, receipts still print "FBR PENDING", nothing is sent. Saving DRAP/SRB keeps it ON. The Owner can turn it OFF in TV01; once OFF it cannot be turned ON again in this build. A restored older backup or a LAN secondary receiving ON from such a primary behaves the same way.

## Risks / notes
- A refused switch-on is not audit-logged (the whole transaction rolls back, as for other refused Owner-PIN writes).
- The existing FBR queue pill in TV01 (`bg-warn`) and the Settings "FBR not connected" notice are unchanged (not new surfaces).
- Entitlement is deterrence, not DRM: a patched binary can bypass the gate.
