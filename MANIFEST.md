# TREZQORA Stage 4 print fix: patch MANIFEST

Base: commit b6d6ddb + trezqora-stage4.zip. Apply over that tree, keeping repo paths.

## Added
- (none)

## Modified
- src-tauri/core/src/print.rs: removed all `unsafe` code. Windows RAW spooler printing now goes through the `printers` crate. The RawPrinter trait, print_raw, the TCP path and submit() are unchanged.
- src-tauri/core/Cargo.toml: the Windows-only `windows` dependency is replaced by `printers = "=2.3.0"`.
- src-tauri/Cargo.lock: adds printers 2.3.0 (depends only on libc). trezqora-core no longer lists `windows`.
- DECISIONS.md: the Stage 4 printing line now names `printers` 2.3.0 (MIT, Owner-approved 2026-12-07), with the reason.

## Deleted
- (none)

## Notes
- Windows CI is the final proof.
- No real-printer test has been done.
- cargo deny was not run, because there is no deny config.
