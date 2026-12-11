# LAST RUN: embed the vendor PUBLIC key (11 Dec 2026)

Branch `claude/blissful-curie-0iz0ea` from main `baaf4a8`. Owner instruction 11 Dec 2026. Only the public key below was used; the earlier keys the Owner mentioned were never used on this branch.

## Code read first
- `src-tauri/core/src/license.rs:9-11` (before): `VENDOR_PUBLIC_KEY_HEX` was the all-zero placeholder, doc comment pointed to `trezqora-keygen init-keys`.
- `license.rs:57-64` `parse_public_key` refuses all-zero / bad hex with `VendorKeyNotConfigured`; `license.rs:67-73` `vendor_public_key` (debug builds may still override with `TREZQORA_DEV_PUBKEY_HEX`, unchanged).
- Callers of `vendor_public_key()`: `src-tauri/src/commands.rs:102,137,378,387,398,412`, `src-tauri/src/state.rs:81`, `src-tauri/src/tv_cmd.rs:518` (unchanged).
- `src-tauri/core/src/tests.rs:178-194` `license_plan_limits_and_unconfigured_vendor_key` asserted the shipped key was unconfigured.

## What changed
- `license.rs`: `VENDOR_PUBLIC_KEY_HEX = fb39343fb602e9bae6be14e7181877ef88fd4f9144edff5ef833b35f5e5894f5`; doc comment says it comes from the offline vendor console outside this repo.
- `tests.rs` (Owner-approved change to this one test): the refusal check now uses a literal 64-zero string; new assertions: the constant equals the key above, it parses, it differs from the test key, and a licence signed with the test key is refused with `BadSignature`. All earlier assertions kept.
- `DECISIONS.md`: one line (offline HTML vendor console replaces Rust `trezqora-keygen`; public key embedded). `CLAUDE.md` Status keygen line updated.
- No dependency, schema, UI or migration change. No private key created, requested or read.

## Test first
- Before the `license.rs` change the test failed at `tests.rs:196`: left `000...000`, right `fb39...94f5` (expected reason). After: passes.

## Gates (Linux container, final tree)
- `cargo fmt --all -- --check`: 0. `cargo clippy --all-targets -- -D warnings` (workspace; GTK/WebKit dev libraries installed in the container only): 0. `cargo test` (workspace): 0 (core 268 passed, 8 ignored; app 7 passed; r2b0 baseline 8 passed, 4 ignored).
- `npm run lint`: 0. `npm test`: 0 (28 files, 131 tests). `npm run build`: 0.
- `pkr_golden.txt`: unchanged (no diff against main).
- NOT run: Windows CI (runs on the PR), installer job, a real licence issued by the vendor console (no such licence was available), Windows PC.

## Risks / notes
- Release builds now accept licences signed by the matching private key; anyone holding that key file can issue licences, so the Owner must keep it offline and backed up. If it is lost, every future licence needs a new build with a new public key.
- Vendor console output format against `docs/ENTITLEMENT_CONTRACT.md` is still unchecked (roadmap item 5): a real console-issued licence should be tested next.
- `CLAUDE.md` non-negotiable "`trezqora-keygen` and the vendor private key never enter this repo" and older `DECISIONS.md` lines (Stage 1, R2-A) were left as history; the new line supersedes them.
