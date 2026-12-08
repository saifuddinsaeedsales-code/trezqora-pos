# Security, performance and stability (Stage 8)

## Security
| Check | Evidence | Result |
|---|---|---|
| Every new/changed command re-checks permission in Rust, one Cashier-refusal test per command | `tests_capsule::capsule_commands_refuse_a_cashier_one_by_one` (rpt_invoices, rpt_sales, rpt_dashboard, cust_set_limit, apply_renewal via `Session::require_owner`, locked session); `cp07_cashier_without_sales_view…`; `tests_seed::wf_q_…` (19 Owner-only actions). Pre-existing recovery commands: `tests::clock_unlock_needs_owner_pin_and_vendor_token`, `owner_pin_reset_token_is_single_use_and_bound`, `rehost_moves_installation_to_new_machine_with_recovery_code` | PASS |
| No secrets in the frontend | grep `private key / secret / BEGIN … KEY / api key` in `src/` → 0 hits; vendor public key and DB key live in Rust only | PASS |
| Tauri capabilities least-privilege | `src-tauri/capabilities/default.json` = `core:default` only, window `main`; CSP `default-src 'self'`, no remote origins | PASS |
| LAN stays on 127.0.0.1 unless the Owner switches it | `lan_net.rs:649` binds 127.0.0.1 unless `listen_lan`; beacon only when primary + `listen_lan`; `tests_stage6::capture_is_off_until_lan_is_enabled_and_local_columns_never_leave`, `unauthenticated_lan_requests_are_rejected`, `replayed_lan_requests_are_rejected` | PASS |
| Input validated in Rust | money ranges, qty > 0, dates, PIN rules, refund modes: `edge_cases_on_the_seed…`, `field_validation_lists_every_problem`, `reports.rs` (date order, max 366 days, max 500 rows, LIKE escaping) | PASS |
| No SQL string building with user data | grep of `format!` + SQL in non-test code: 24 hits, all constant column lists or whitelisted table names (`sync.rs:269` "not a synced table"); every value is a bound parameter | PASS |
| Owner-PIN actions audit-logged | `tests::owner_approvals_are_audited_and_owner_only`; `OWNER_APPROVAL` row kept even on rollback (DB-VERIFICATION note) | PASS |
| Dependency audit | `npm audit` 0; `cargo audit` rc=0 (ignores 0620 fixed-by-upgrade note and 0543 chrono unmaintained, as CI does) | PASS |

## Performance (release build, this container, `cargo test --release -- --ignored perf_`)
| Budget (Blueprint §0) | Measured | Result |
|---|---|---|
| Index lookup < 0.5 ms | 0.0005 ms | PASS |
| Scan to priced line ≤ 5 ms p95 | 0.587 ms | PASS |
| Search keystroke ≤ 50 ms p95 (50,000 SKUs) | 3.21 ms (200 queries) | PASS |
| Ctrl+S (10 lines) to print job ≤ 300 ms | 25.23 ms p95 | PASS |
| New: TF04 366 days / Dashboard / TS04 on the 2-week seed | 2.48 / 1.27 / 1.96 ms p95 (`tests_seed::perf_reports_on_the_two_week_seed`) | PASS |
| Cold start ≤ 3 s | NOT RUN (needs the real app on the reference Windows PC) | NOT VERIFIED |
| No UI freeze during backup / LAN sync | backup and sync run as Rust commands; LAN flood test `lan_net::unauthenticated_flood_never_reaches_the_lock_and_does_not_delay_a_sale` PASS; UI freeze itself not measured | PARTIAL |

Note: this container is not the 4 GB Windows reference PC; numbers show headroom, not a guarantee.

## Stability
| Check | Evidence | Result |
|---|---|---|
| No `unwrap()`/`expect()` on user-data paths | grep in non-test Rust: 2 hits, both safe: `crypto.rs:19` HKDF fixed length, `src/lib.rs:143` Tauri builder at start-up | PASS |
| Readable IPC errors | every command maps `CoreError` to text (`map_err(err)`); UI shows `message(e)` in `ErrorBar` (`role="alert"`) | PASS |
| React error boundaries per module (CP-18) | `src/screens/ErrorBoundary.tsx` around the front page, Owner panel and each module screen (keyed per navigation); bill/session live in the store and survive; `errorBoundary.build.test.ts` (3 tests) | PASS |
| Offline: no network call blocks sale, print or close | no HTTP client in core; FBR is a queue that never sends (`tests_stage6::fbr_switch_queue_never_sends_and_receipt_shows_pending_only`); LAN failures leave local posting untouched (`two_counter_sync_converges…`, quarantine tests) | PASS |
