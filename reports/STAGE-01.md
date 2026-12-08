# STAGE 01: Project and theme inspection

**Base:** `trezqora-pos-main 5.zip`, zip comment `2c5f2fa99bc29f17d0da3c0020c5106ef9dd1f64` (matches the prompt; the zip has no `.git`, so the commit is taken from the comment). Theme: `TREZQORA-Capsule-Theme.zip` (25 files). Both unpacked into separate empty folders; work copy is a scratch git repo (`base` tag = untouched tree).

## Done
- `reports/ARCHITECTURE-MAP.md`: 40 T-Codes → screen/view → rights; screen → commands; 116 commands → core modules; core module → tables written.
- Baseline gate (before any code change), see table.
- Baseline screenshots: `reports/screenshots/before/` (Owner: login, front, Dashboard and 40 T-Codes; Cashier: login, front, Dashboard and the 8 codes a `pos_sale` cashier can open; 1366×768 and 1920×1080). TS04/TF04 answer "not available" (no screen at base).
- **Preview mock (correction to prompt §2.2):** at 2c5f2fa `src/lib/mock.ts` is still the old read-only mock (always signed in as Owner, no `demo.cashier`, every write refused). My earlier stateful mock (preview-verify round, 8 Dec) was never merged. I applied it (plus the two handlers added since: `shop_profile`, `shop_profile_set`, and `counterCode` in status) as a separate checkpoint so Cashier baselines could be taken. No visual or production change: the Tauri-env bundle has no mock (grep below).

## Theme inventory (Capsule pack)
| Pattern | Source | Maps to app |
|---|---|---|
| Tokens (navy/page/card/border/raised/muted/mint/mint-ink/mint-soft/green/danger/cold/warn/warn-ink, radii 26/22/36) | theme.css | `src/index.css` @theme |
| Module header (name left, shift pill, user pill right; no logo/omni) | pos.html, held-bills.html, customer-return.html | Shell `ModuleHeading` |
| Capsule scan box (2px navy border, 44px+, full radius) | pos.html | TS01 scan box |
| White card list (rule lines, bold item, mono amounts) | pos.html | `pos-table`, all module tables |
| Alert bar (full radius, word first: COLD CHAIN · …) | pos.html, components-billing | TS01 alerts, `AlertBar` |
| Payment card (CARD / BANK ONLINE / CREDIT capsule inputs) | pos.html | TS01 payment legs |
| Total card (navy, 36px, GRAND TOTAL · PKR, mono mint figure, Cash leg / Cash given / Change, mint Post button) | pos.html | TS01 `TotalCard` |
| Item card + Verify pack x/y, CONTROLLED / COLD CHAIN pills | components-billing | TS01 line, `StatusPill` |
| Change moment ("RETURN CHANGE · PKR x" overlay) | components-change-moment | TS01 after post |
| KPI cards, insight stack, donut, expiry exposure, approvals, business summary | dashboard.html | Tx01 Dashboard |
| Navy command tree panel (branch rows, FAVORITES heading) | dashboard.html | CommandTree |
| Held-bill table, customer-return table + refund card | held-bills.html, customer-return.html | TS02, TS03 |
| F-key text bar (`Ctrl+S post & print · F2 hold · …`) | pos.html | `FKeyBar` |
| Responsive: 1366 and 1920 screenshots; layout uses the same grid at both | screenshots/ | `rem` auto-fit rule kept |

## Baseline gate (before code change)
| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | PASS |
| `cargo clippy --workspace --all-targets -- -D warnings` | PASS (after installing WebKitGTK/GTK dev packages in this Linux sandbox; first run failed only on missing `gdk-3.0` system lib) |
| `cargo test --workspace` | PASS: core 137 passed + 3 ignored (perf), app 7 passed |
| `npm ci` | PASS |
| `npm run lint` | PASS |
| `npm test` | PASS: 15 files, 57 tests |
| `npm run build` | PASS (preview build, includes DEMO DATA by design) |
| `TAURI_ENV_PLATFORM=windows vite build` + `grep -ril "DEMO DATA\|mock" dist` | PASS (nothing found) |
| `npm audit --omit=dev --audit-level=high` | PASS, 0 vulnerabilities |
| `cargo audit` (ignoring 0620, 0543 as CI does) | PASS, rc=0 (cargo-audit installed as a tool, not a project dependency) |

## Not verified
- Windows build/NSIS, real printer, 2-PC LAN, registry anchor (no Windows machine here).

**Checkpoint:** git tag `stage-1-done` (local scratch repo, not pushed).
