# TREZQORA Stage 6 MANIFEST

Base commit: 26735da5cb14995d4d5569494cb7735df22a1105
Scope: Blueprint 6 Stage 6 (TV01 Compliance & LAN) + browser preview fallback. Date 2026-12-07.

## Added
| File | Reason | SHA-256 |
|---|---|---|
| `src-tauri/core/migrations/0003_lan_sync.sql` | Sync migration (schema 5.2.2): lan_local, outbox capture triggers | `692dd1ef9bdd9d2088c9700ae3a3669c7c3c10ebb517718f48df2a15f9d65e4f` |
| `src-tauri/core/src/lan.rs` | TV01/LAN: SPAKE2 pairing, sealed+signed envelopes, replay guard, beacon, counter list/deactivate | `1e1d64c2ea09e08290135e61371be45ba9c3b8e2ac9a82fa3fab021b93de6caa` |
| `src-tauri/core/src/sync.rs` | LAN sync: outbox, apply rules, primary serve, client push/pull steps, network-access switch | `7ca4184d7b692780bd0470a0fda0b416de5a42354059f803354899f6cc1bcab2` |
| `src-tauri/core/src/tv.rs` | TV01: users and rights, compliance switches, FBR offline queue, narcotics and recall reports | `1acf93ebb7c2f94ad5542d2c65f4ac819bcd2dd705e9960e5000bed7976bb5dd` |
| `src-tauri/core/src/verifier.rs` | Discrepancy verifier (chains, payments, stock, balances, narcotics) + TAMPER_ALERT | `8fccea909b0a937d54b9c6ebca045a217caa4cad778809683ecaad6a3864eff4` |
| `src-tauri/core/src/restore.rs` | Backup checks and 1-click restore with rollback | `ed52860c88356f3b9195d0d4767725261dcad035b0b2682162dc4823dcfc2fe4` |
| `src-tauri/core/src/tests_stage6.rs` | Stage 6 tests (14) | `47ac10186529c9b38ce64b247e9c8228c76d771ce478a2432520b392ccbabfc9` |
| `src-tauri/src/lan_net.rs` | axum sync server (127.0.0.1 default), HTTP/1.1 client, UDP beacon, supervisor | `8557de3ddde49ed3408f2c63178c8a2e644c0dd744fb59428c5e268197f8e636` |
| `src-tauri/src/tv_cmd.rs` | 26 Tauri commands for TV01/LAN/restore, role re-checked in Rust | `5f03377712e5b277a93bf93eb6b8e67f33825db0075b16e92c71012e6e328faf` |
| `src/lib/tv.ts` | TV01 frontend API and helpers | `dd29811183e36235ad6c844b60eb5c1f90e970997bc3b9eaf59fc322f9de73cc` |
| `src/lib/tv.test.ts` | TV01 helper tests | `7e6ed76de24e2b288a4cce4f41561fe6570c132e8d08b8b4588622c1c279b89d` |
| `src/screens/Tv01.tsx` | TV01 screen (Rights, Compliance, Reports, Verifier, Backup vault, LAN sync) | `c277a45a64f450c2a74e29c4866b65428c1f4f356b8b25071f271f8560581588` |
| `src/globals.d.ts` | Type for the __TREZQORA_PREVIEW__ build flag | `bac8eac1104f73a7a80c0852b9c4087bf283ecf207dbbcd39b8907fd4b8569c4` |
| `src/lib/invoke.test.ts` | Preview fallback: tests both branches (Tauri present / absent) | `c7486a878c96f3a4781f1d9fec46be8f737266488f6d039d90efbf94abeebd15` |
| `src/lib/mock.test.ts` | Preview fallback: every screen call answers, no real-looking data | `039a4f4e04a2d903aa0dc77bc8295a9bb831fd205b1f2973ef4a5e1c4fc55432` |
| `src/lib/preview.build.test.ts` | Builds Tauri mode and preview mode, greps output for the mock marker | `121fab4ab5c6523b81c92c67d95ae9a698ac291b66f1302bc5b29eef5b9df0ad` |

## Modified
| File | Reason | SHA-256 |
|---|---|---|
| `CLAUDE.md` | Status line: Stage 6 built | `f030326f549b5a6f7657ec7eb24ba8295539eaae007c83f4fc9ea0f472bc552b` |
| `DECISIONS.md` | Stage 6 approvals (dated 2026-12-07) and gap decisions | `088375aed544cdc3a93eeb05665149e0712bb0ffcf74411cb644e3f918dd81f7` |
| `src-tauri/Cargo.toml` | Adds axum 0.8 and tokio 1 (approved) | `245ae7f2e79657fe3620d7ee85682f955c4ade0c8dd14aedb0d030827dda759e` |
| `src-tauri/Cargo.lock` | Lockfile for the new crates | `651de1c65a6a3debe489e4cac47dc242f6bdbcaaa85d850de4b5a568e2f0ff3d` |
| `src-tauri/core/Cargo.toml` | Adds spake2 =0.5.0-pre.0 (Blueprint crate; pre-release avoids RUSTSEC-2026-0620) | `13e113a65dda68b3623e671de72bdf533d37a7c8d70cf72753dc930a735d0c77` |
| `src-tauri/core/src/app.rs` | Per-PC counter id, secret seal helpers, pre-migration verified copy, join_setup | `62b6e7a8f6ca76b7529f80da0f436dd86d5d0bb0c05a931a630737b81db41a2e` |
| `src-tauri/core/src/auth.rs` | reload_user (rights changes take effect) | `52f07cb5772cc1e5a53ddb773e94d6c5102eb45992c63ba947bb7dc6f32ef05a` |
| `src-tauri/core/src/session.rs` | Session::reload | `2e21bb33d2191d3a8afdf99e1594344128bd4777f5c3b4d402656d0c5294155f` |
| `src-tauri/core/src/lib.rs` | Registers new modules | `c490d338c8ec81814137c7037e5df9d8741d92ede844de4a6b957e0d1ef9c765` |
| `src-tauri/core/src/migrations.rs` | Migration 0003 + WAL checkpoint before backup | `9701fa4701b5a9dbfd7b2312cd209edcaadd95d345572f0d256e3f63f97d0ad9` |
| `src-tauri/core/src/pos.rs` | Queues FBR job / PENDING on each sale | `8bab36cee88813b59e27ada261df52fa7f0bbb7988ddbf4c74e15c65aaf759a0` |
| `src-tauri/core/src/receipt.rs` | Prints only FBR PENDING (no invoice number) | `d231adad4991a2aeb403579eaf9c26f9bf2722e2ef2718aa48b49f00f59557c8` |
| `src-tauri/core/src/tests.rs` | Expected migration list includes 5.2.2 | `f14254c75e61a44e40aebd68c731e438765a540aaf9395c34fa0c7fbc3a66951` |
| `src-tauri/src/commands.rs` | Helpers made pub(crate) for tv_cmd | `4fc1cfb74c806646a63532ffe4ee7aaabf1bcc8bcd978b6e57fd35e57cd7df60` |
| `src-tauri/src/lib.rs` | Registers TV01/LAN commands, starts LAN workers | `74705306cf55c5973ad7e55b39b14828a380e157a2a626fa5e64025af56f9428` |
| `src-tauri/src/state.rs` | Pairing session, replay guard, server handle, last sync | `9eb6abc111fa19db35a91a5ec2434f36b18fa3117811fd5e04545bbc10bb39b9` |
| `src/App.tsx` | DEMO DATA banner, only in preview build | `c4f5098a6f50853e2f32ecb4db34e50bab9d8f0bf5958e5a4c80d37d4d632fa2` |
| `src/lib/invoke.ts` | Mock loaded only via dynamic import in the absent-Tauri preview branch | `63f1855ad4c2db9847df7c2b9946e091d00a8eda28afc59a0ec3ea1b3877bd46` |
| `src/lib/mock.ts` | Obviously fake DEMO data; TV01 handlers; mock marker | `724195441e94bcb5f04270e1a228e6b8bbbc26a1284022d1e65f984124ebd311` |
| `src/lib/ts.test.ts` | Expectations updated to DEMO data | `323f11add9b80afbe77382f10297b6341caa318fdb7fe9156ec1dbd7658b8292` |
| `src/screens/Blocked.tsx` | Restore-from-backup form | `903531f760d2e07b445532b82dc705aefee6861915f219d076aa871ed229c246` |
| `src/screens/Shell.tsx` | TV01 replaces Reports placeholder | `352bcef6fa8890940df4b63b3b2ade600124a639f3dee504299c6d49ae18b44d` |
| `src/screens/Tx01.tsx` | Every T-code opens its screen | `60d0338fbe11f424bacf1c469e66bf36d72f2215eaf4b72222ba44a54e7f4655` |
| `src/screens/Wizard.tsx` | New shop / Join shop (pairing) | `c7e437cd0ca095749937824d704c1ba187f8d1d11571e9cf9bdffb32cfb4fcbe` |
| `tsconfig.json` | Excludes *.build.test.ts from tsc (needs node types, runs in vitest only) | `dd996144af4dfc7ef899d034d2b2bda2c67a96368ce40f01d1bd6e21d023b2b0` |
| `vite.config.ts` | __TREZQORA_PREVIEW__ flag, false in Tauri CLI builds | `b9f3a0c93d59ac018f3560887b38ec2518206083ff351baead297e8332536e36` |

## Deleted
None.

## New crates
Direct: `axum` 0.8.9 (default features off; http1, tokio), `tokio` 1.54.1 (already in the tree via tauri; now direct: net, time, sync, rt), `spake2` 0.5.0-pre.0.
New in Cargo.lock: axum 0.8.9, axum-core 0.5.6, cmov 0.5.4, ctutils 0.4.9, hkdf 0.13.0, hmac 0.13.0, httpdate 1.0.3, matchit 0.8.4, rand_core 0.10.1, spake2 0.5.0-pre.0, tokio-macros 2.7.2. Removed: none.
No HTTP client crate (the LAN client is hand-written over std TcpStream). No npm package added or changed.

## Capabilities / CSP
No change. `src-tauri/capabilities/` and `src-tauri/tauri.conf.json` are identical to the base commit.

## Command results (Linux x86_64, Rust 1.97, after `npm ci`)
| Command | Exit | Result |
|---|---|---|
| `npm ci` | 0 | added 64 packages |
| `cargo fmt --all -- --check` | 0 | clean |
| `cargo clippy --all-targets --all-features --locked -- -D warnings` | 0 | no warnings |
| `cargo test --all-features --locked` | 0 | core 110 passed, 3 ignored (perf); app 2 passed |
| `npm run build` (tsc + vite) | 0 | ok |
| `npm test` | 0 | 10 files, 40 tests passed |
| `cargo audit --ignore RUSTSEC-2026-0620` | 0 | 0 vulnerabilities; 1 warning: RUSTSEC-2026-0543 chrono unmaintained (pre-existing, no fix). 0620 not present in the tree. |
| `cargo audit` (no ignore) | 0 | same as above |
| `npm audit --omit=dev --audit-level=high` | 0 | found 0 vulnerabilities |
| `TAURI_ENV_PLATFORM=windows npm run build` + grep dist for `DEMO DATA`, `TREZQORA_DEMO_MOCK_V1`, `mockInvoke`, `DEMO Fakeamol` | 0 | 0 matches, no mock chunk |
| Headless Chrome on `npm run dev` | - | TX01, TS01, TD01, TP01, TM01, TI01, TF01, TV01 (6 tabs), Owner render with DEMO DATA banner, no console errors |

## Not run
- Windows build, NSIS installer and Windows printing: need Windows CI.
- Tauri desktop UI and a real two-PC LAN pairing/sync: no Windows PCs here; covered by core tests with an in-process transport and by http client unit tests.
- Live FBR sending: not built (approved scope).
