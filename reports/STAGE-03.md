# STAGE 03: Design system and theme integration (frontend only)

## Done
- `src/index.css`: Beacon `@theme` and the Tailwind palette remap (slate/red/amber/green/blue/violet) removed. Capsule tokens from `theme.css` copied unchanged, plus semantic tokens `page, card, ink, muted, border, line, raised, primary, on-primary, primary-soft, accent-text, danger, danger-soft, cold, cold-soft, warn, warn-ink, nav, on-nav, muted-on-nav`. `color-scheme: light`. JetBrains Mono 400/700/**800** from the existing `@fontsource/jetbrains-mono` (no new dependency). The `rem` auto-fit rule is kept. `prefers-reduced-motion` disables animations.
- Component layer in `src/screens/ui.tsx` (no dependency): `Button` (primary/secondary/danger/ghost, 44px capsule), `tz-input` capsule inputs/selects/textarea, `Card`, `KpiCard`, `ErrorBar` (`role="alert"`), `AlertBar` (danger/cold/warn/info/ok, label word first), `StatusPill` (CONTROLLED, COLD CHAIN, Expired, Near expiry, Blocked, Recalled, FOC, Low stock …), `EmptyState`, `ListState` (loading/error/empty), `Dialog` (focus trap, Esc through `guard.ts` layers, bill keys blocked), `Confirm`, `FKeyBar`, `PinBox`, `MedPicker`. Table style `tz-table` (sticky header, rule lines, right-aligned mono `num`). The TotalCard and change moment are styled here and used in TS01 (Stage 4).
- Shell: module header = module name + shift pill + user pill (no icon, no logo, no Omni-Bar). POS header = "POS" + scan box (logo removed inside the module, Capsule rule). Front page keeps the logo + Omni-Bar (capsule, navy outline). Posting banner says "Warning:".
- Command tree: navy panel, mint Dashboard button, branch rows "01 · COUNTER SALES" with Show/Hide words, favourites toggled by a "Pin"/"Pinned" word (★/☆ removed).
- Dashboard (Tx01): Capsule KPI cards (icons removed), navy insight card, stock-health donut in navy/green, word-only rows with a "Review" link (badge glyphs removed), word states (VERIFIED / FAILED / NOT CHECKED).
- Login, Lock Shield, Leave dialog, Wizard, Blocked, Owner panel, receipt preview: capsule cards, inputs, buttons; errors with `role="alert"`; labels tied to inputs on Login.
- Icons/emoji: `moduleIcon.tsx` **deleted** (planned by the prompt §2.5, logged in DECISIONS); all inline `<svg>` icons removed except the logo; ❄ ⚠ ✓ ✗ ● ○ ⊘ ★ ☆ ▾ ▸ ← ✕ × ≤ → replaced by words or `StatusPill`/`AlertBar` (TS01 remainder done in Stage 4). Logo/favicon = the pack's `logo.svg` mark.
- 395 class replacements by script (`remap.py`) + targeted edits.

## Evidence
- `grep -rnE "\b(bg|text|border|ring|from|to|fill|stroke|divide|outline)-(slate|red|amber|green|blue|violet)-[0-9]" src/screens | wc -l` → **0**.
- Contrast (WCAG AA, computed):

| Pair | Ratio | AA |
|---|---|---|
| ink on card | 16.52:1 | PASS |
| ink on page | 15.38:1 | PASS |
| muted on card | 6.98:1 | PASS |
| muted on page | 6.50:1 | PASS |
| muted on raised | 5.71:1 | PASS |
| accent-text (green) on card | 6.56:1 | PASS |
| danger on card | 7.88:1 | PASS |
| danger on danger-soft | 6.51:1 | PASS |
| white on danger | 7.88:1 | PASS |
| cold on card | 7.55:1 | PASS |
| white on cold | 7.55:1 | PASS |
| warn-ink on warn | 9.66:1 | PASS |
| mint-ink on mint | 9.42:1 | PASS |
| mint-ink on mint-soft | 13.96:1 | PASS |
| white on navy | 16.52:1 | PASS |
| muted-on-navy on navy | 10.62:1 | PASS |
| mint on navy (total figure) | 9.35:1 | PASS |
| control outline on card (non-text, 3:1): pack #8a9ab5 = 2.85:1, so the app uses #7d8daa | 3.35:1 | PASS |
| ink on primary-soft | 13.85:1 | PASS |
| ink on raised | 13.53:1 | PASS |
| mint text on white | not used (grep: no `text-primary` on light surfaces) | rule |

- Gate (frontend only changed; Rust untouched since the Stage 1 green run): `npm run lint` PASS, `npm test` 57/57 PASS, `npm run build` PASS, Tauri-env build + grep DEMO DATA/mock → nothing found.
- Screens checked in the preview at 1366×768 (front, Dashboard, TS01, TD02, TM01, TV01, TF01, TI01); no console errors.

## Not verified
- Real WebView2 rendering on Windows (fonts: Segoe UI exists there; the Linux preview falls back to system-ui).

**Checkpoint:** `stage-3-done`.
