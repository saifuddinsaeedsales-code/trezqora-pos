# R2-B plan: AED and SAR currency (PLAN ONLY, nothing built)

Status: proposal for the Owner. No production or test code is changed by this document.
Base: `main` at `38bfcc6`. Order approved by the Owner on 10 Dec 2026: R2-B first, then R2-C (`DECISIONS.md:158`).
R2-B starts only after the Owner accepts this plan and answers the decisions at the end.

Sources read (file:line on `main`):
`docs/ENTITLEMENT_CONTRACT.md`, `src-tauri/core/src/entitlement.rs`, `money.rs`, `pos.rs`, `receipt.rs`, `print.rs`,
`pdf.rs`, `reports.rs`, `src-tauri/core/tests/r2b0_pkr_baseline.rs`, `DECISIONS.md:149-152,158`, plus every other file
found by searching for `PKR`, `Rs`, `rupee`, `rounding_diff`, `FBR`, `DRAP`, `NTN` (cited below).

---

## 0. What exists today (facts from the code)

* The licence may carry `currency` = `PKR`, `USD`, `AED`, `SAR`, `GBP`, `EUR` (`entitlement.rs:68`,
  `ENTITLEMENT_CONTRACT.md:25`) and `mode` = `PK` or `INTL` (`entitlement.rs:67`, contract line 24).
* This build refuses everything except `PK` / `PKR` / `INCLUSIVE` (`entitlement.rs:235-244`), so no AED or SAR shop can
  exist yet. A key without `ent` means `PK|PKR|INCLUSIVE` (`entitlement.rs:62,123-136`).
* The profile `MODE|CURRENCY|TAX_MODE` is fixed per installation (`entitlement.rs:140-143,337-356`) and per shop on LAN
  join (`app.rs:350-358`). So one installation, and one shop, always has exactly one currency.
* Money is stored as integer hundredths (`*_paisa`, `i64`) everywhere (`money.rs:1-4`). AED and SAR also have 100 minor
  units per unit, so the stored numbers do not need a new scale.
* R2-B0 is DONE (PR #21, commit `f3a4ae2`): `testdata/pkr_golden.txt` (886 lines, SHA-256
  `955e6ece0746b8deaa5f669be60c943376b7b7e1511c021555145a40f28768f0`) and the tests in
  `tests/r2b0_pkr_baseline.rs`. Two red target tests wait for the gate:
  `target_aed_licence_is_accepted_and_the_receipt_says_total_aed` (`r2b0_pkr_baseline.rs:613-617`) and
  `target_sar_licence_is_accepted_and_the_receipt_says_total_sar` (`:619-623`), both `#[ignore]` with the reason "R2-B4 gate"; in this plan that gate is patch B8 (the name in the reason text goes away when the `#[ignore]` is removed).

---

## 1. Every place that assumes PKR, "Rs" or whole-rupee rounding

### 1a. Rust (core and app)

| # | Place | What it assumes |
|---|---|---|
| R1 | `money.rs:101-109` `rupee_rounding_diff` | Bill rounds to a whole unit (50 paisa up). The only rounding rule. |
| R2 | `pos.rs:16,551,556` | `price()` always calls `rupee_rounding_diff(pre)`; `grand_total = pre + rounding`. |
| R3 | `pos.rs:427-433` `settings()` | Reads `tax_inclusive` from `app_settings`, not from the licence (R2-C topic, noted only). |
| R4 | `custret.rs:5,294-298` | A full return refunds the invoice `rounding_diff`. Works for any rule; needs a test per rule. |
| R5 | `receipt.rs:256` | Prints the literal `"TOTAL PKR"`. |
| R6 | `receipt.rs:172-178` | Prints `DRAP Lic` and `NTN/STRN` (Pakistani registrations) when filled. |
| R7 | `receipt.rs:263-266` | Prints `FBR PENDING` when the FBR switch is on. |
| R8 | `receipt.rs:107` `build(conn, id, reprint)` | No currency input; called from `pos.rs:1085` and `src-tauri/src/commands.rs:807`. |
| R9 | `po.rs:468` and `po.rs:486` | PO PDF header `"Rate PKR"` and `"Expected total PKR ..."`. |
| R10 | `shift.rs:103-104` `DENOMINATIONS` | Pakistani notes and coins `[5000 .. 1]`, whole rupees only. |
| R11 | `shift.rs:110,218-245` | Cash-count keys are whole-rupee text (`"500"`) times 100; error texts say `Rs {n}` (`:230,:233`). |
| R12 | `shift.rs:499-540` `closing_slip` | Amounts without a currency word (fine); default zone `Asia/Karachi` (`:519`). |
| R13 | `importer.rs:42-51,401-410` | Template columns `Opening_Cost_PKR`, `Opening_MRP_PKR` and their error texts. |
| R14 | `money.rs:58-60` `parse_pkr_to_paisa` | Name only; the maths is generic 2-decimal parsing. |
| R15 | `money.rs:73-77` `format_paisa` | Always 2 decimals, no symbol. Fine for AED/SAR (also 2 decimals). |
| R16 | `money.rs:89-90` `MAX_PAISA` | Comment says "PKR 100 billion"; the bound itself is currency-neutral. |
| R17 | `tv.rs:300-385,388-416` | FBR / SRB / DRAP switches and the FBR offline queue (Pakistan-only). |
| R18 | `settings.rs:44-45,189,274-283` | FBR POS ID setting (Pakistan-only). |
| R19 | `sync.rs:106-122` `SETTINGS` | Syncs `ntn_strn`, `fbr_pos_enabled`, `srb_tax_enabled`, `drap_2d_enabled`, `tax_inclusive`, `timezone`. No currency field exists or syncs (good). |
| R20 | `receipt.rs:20-30` `qr_payload` | Total in minor units, no currency text. Currency-neutral; no change. |
| R21 | `reports.rs:263-330` `sales_report`, `reports.rs:407` `dashboard` | Sums of minor units, no currency text. No change in Rust. |
| R22 | `pdf.rs:33-46` `escape` | Any non-ASCII character prints as `?`; so only ASCII codes (`AED`, `SAR`) can be used, never a currency symbol. |
| R23 | `print.rs` (whole file) | Sends bytes only; no currency assumption. ESC/POS text comes from `receipt.rs:320`. |
| R24 | `entitlement.rs:7,235-244` | The gate itself (opened only in the last patch). |
| R25 | `schema.sql:37,45,502,512` | `tax_inclusive`, `receipt_language`, `rounding_diff_paisa` and the CHECK `grand = subtotal - discount + tax + rounding`. Rule-neutral; no change needed. |

### 1b. UI (React / TypeScript)

| # | Place | What it assumes |
|---|---|---|
| U1 | `src/lib/td.ts:100-105` `formatPaisa` | 2 decimals with thousands commas; no symbol. Currency-neutral. |
| U2 | `src/lib/tp.ts:88-97` `rupeesToPaisa` | Name only; generic 2-decimal string maths. |
| U3 | `src/lib/tf.ts:3-4` `DENOMINATIONS` | Copy of the Pakistani list; must match `shift.rs:104`. |
| U4 | `src/screens/Ts01.tsx:65,386,462,545,579,581,623,664,708` | "Opening float (Rs)", "GRAND TOTAL · PKR", "RETURN CHANGE · PKR", "bill PKR", "Credit limit PKR", "refund PKR", "RETURN TOTAL · PKR". |
| U5 | `src/lib/changeMoment.ts:2` | Comment "RETURN CHANGE · PKR x". |
| U6 | `src/screens/Tf01.tsx:76,97,104,188,195,241,252,253` | "PKR", "Rs {d}" for each note, "Amount PKR", "Rs" credit limit. |
| U7 | `src/screens/Tm01.tsx:66,247,358,372` | "Rs/EA", "Claim value PKR", "cost PKR", "Rs" batch price. |
| U8 | `src/screens/Tp01.tsx:146,209,253` | "Cost/EA (Rs)", "Expected total PKR", "Payable (PKR)". |
| U9 | `src/screens/Tx01.tsx:130,134,138,156,158,195,203,216` | Dashboard "Rs" texts; `:195` even decides "known" by `value.startsWith("Rs ")`. |
| U10 | `src/screens/Td01.tsx:367` | "Costs and MRP are PKR per EA". |
| U11 | `src/screens/Reports.tsx:63,143` and `src/lib/reports.ts:49` | Table header and KPI "Rs"; CSV comment "rupees". |
| U12 | `src/screens/Settings.tsx:59,151-158` | Shows `ent.currency` (already correct); FBR section (Pakistan-only). |
| U13 | `src/screens/Tv01.tsx:121-127,172,432-433` | DRAP 2D, FBR, SRB switches; DRAP / NTN-STRN on the receipt preview. |
| U14 | `src/lib/profile.ts:20` | "NTN / STRN" field. |
| U15 | `src/lib/mock.ts:4,28,228,409,453,652` | Browser preview copy of the rules: `roundingDiff` whole rupee, `"TOTAL PKR"`, Pakistani denominations, legacy profile, "Rs ... Pakistani note or coin". |
| U16 | `src/lib/api.ts:7-9` | `entitlements.currency` already reaches the UI (the single source the UI should read). |

---

## 2. Small ordered patches (each: failing tests first, then the smallest fix)

General rules for every patch: new branch from latest `main`, draft PR, one `.patch` with SHA-256, all gates
(`cargo fmt --check`, `cargo clippy --all-targets -D warnings`, `cargo test`, `npm run lint`, `npm test`, `npm run build`),
`r2b0_pkr_golden_file` must stay green with the golden file unchanged.

**Test seam while the gate is closed.** AED/SAR licences are refused until the last patch, so patches B1-B7 test AED/SAR
inside the crate by setting `ctx.license.ent.currency` (and `mode`) on a test shop after setup. `CoreContext.license`
is already `pub` (`app.rs:113,120`) and `tests_r2a.rs:668-676` already uses this pattern. No production seam is added.

| Patch | Content | Failing tests written first | Size (estimate) |
|---|---|---|---|
| **B0** | DONE (PR #21): PKR golden file, properties, red targets. | - | - |
| **B1** | `money.rs`: a small currency description (code, 2 decimals) and the rounding rule as data (for PKR: whole unit, exactly today's `rupee_rounding_diff`). A function `cash_rounding_diff(rule, minor)`. Only the rule the Owner picks for AED/SAR (decision D3) gets a mapping; nothing calls it yet. | (a) property: PKR rule equals `rupee_rounding_diff` for every value in -1,000,000..=1,000,000; (b) unit tests of the chosen AED/SAR rule at its edges (e.g. for a 5-fils step: 2, 3, 7, 8, negative values); (c) unknown currency code is an error, never PKR. | ~60 prod / ~120 test lines |
| **B2** | Currency comes ONLY from the verified licence (`ctx.license.ent.currency`), never from the database or Settings. `pos::price` (`pos.rs:453,551`) takes the rule from it; quote and post use the same rule. `custret` unchanged in code, but tested. | (a) seam-AED shop: quote of 1 x 10.02 gives the D3 rule result; (b) the posted invoice satisfies the schema CHECK and the chain verifier; (c) full return of that invoice refunds the rounding diff (`custret.rs:294-298`), partial return does not; (d) golden unchanged. | ~30 prod / ~150 test |
| **B3** | Printed and PDF text: `receipt.rs:256` prints `TOTAL {code}`; `receipt::build` gets the code (callers `pos.rs:1085`, `commands.rs:807`); PO PDF `po.rs:468,486`; `shift.rs:230,233` texts. PKR output stays byte-identical (`TOTAL PKR`, `Rate PKR`, `Rs 500 ...`). | seam-AED and seam-SAR receipts contain `TOTAL AED` / `TOTAL SAR` and no `PKR` (same assertions as `r2b0_pkr_baseline.rs:578-611`); PO PDF bytes contain `Rate AED`; PKR golden unchanged. | ~25 prod / ~100 test |
| **B4** | Cash count per currency: `shift.rs:104` list chosen by licence currency; keys for AED/SAR coins below 1 need minor-unit keys (decision D4). PKR keys (`"500"`) stay exactly as today. | seam-AED: an AED note is accepted, a Pakistani-only note (e.g. 5000 if not in the AED list) is refused; a 0.25/0.50 coin (if in the list) counts the right minor units; PKR closing slip and errors unchanged. | ~50 prod / ~120 test |
| **B5** | Pakistan-only features under a non-PKR licence (decision D2): FBR switch and queue (`tv.rs:360-416`), FBR POS ID (`settings.rs:274-283`), DRAP/NTN lines on the receipt (`receipt.rs:172-178`), importer column names (`importer.rs:42-51`, decision D6). | seam-AED: enabling FBR is refused with a clear reason; no `FBR_INVOICE_SUBMIT` job is queued for a sale; no `FBR PENDING` on the receipt; PKR behaviour unchanged (existing Stage 6 tests stay green). | ~40 prod / ~120 test |
| **B6** | UI: one helper `currencyCode()` from `status.entitlements.currency` (legacy/null = `PKR`); replace the hard-coded texts in U4-U11 and U15; `tf.ts` list per currency; mock mirrors B1-B5. For PKR the visible text stays as today, including "Rs" where it is used today (decision D5). | Vitest: helper gives `PKR` for null/legacy; AED labels render `AED` and never `PKR`/`Rs`; mock AED quote follows the D3 rule; PKR snapshots of labels unchanged; `npm run build` type-checks. | ~80 prod / ~120 test (many files, small edits) |
| **B7** | Restore guard: a backup whose licence profile differs from this installation's fixed profile is refused before switching (today `restore.rs:216,256,408` do not compare profiles; boot reads the licence from the restored DB at `app.rs:489-495` and does not compare profiles at `app.rs:496-502`). Decision D7 says whether an Owner-PIN override exists. LAN: add tests only (join already refuses, `app.rs:350-358`). | (a) restoring a seam-PKR backup on a seam-AED install is refused, live data untouched; (b) same profile restores as today (M3 tests stay green); (c) LAN: a settings sync row never carries a currency and a secondary with another profile is refused (extends `tests_r2a.rs:688-720`). | ~40 prod / ~150 test |
| **B8 (LAST: the gate)** | `entitlement.rs:235-241` honours AED and SAR (with the mode rule from D1); USD, GBP, EUR and `EXCLUSIVE` stay refused. Contract doc rows (`ENTITLEMENT_CONTRACT.md:24-25,32-33`) and `entitlement_vectors.json` regenerated (dummy key only). `entitlement.rs:7` comment. One `DECISIONS.md` line. | Remove `#[ignore]` from the two AED/SAR targets (`r2b0_pkr_baseline.rs:613-623`); new vectors `currency-aed` (OK), `currency-sar` (OK), `currency-usd` (still Unsupported); AED + `EXCLUSIVE` still Unsupported; every PKR vector unchanged. | ~10 prod / ~60 test + regenerated vectors |

B8 changes the expected result of existing R2-A tests: `tests_r2a.rs:424` ("currency AED" expects
`EntitlementUnsupported`) and the vector `currency-aed` (`tests_r2a.rs:787`, `entitlement_vectors.json:76-80`). This is a
change of expectation, not a weakening (USD stays refused, so refusal coverage remains), but it touches existing tests
and the keygen contract, so it needs the Owner's explicit approval (decision D8). If D1 couples AED/SAR to `INTL`, the
fixture `ent()` in `r2b0_pkr_baseline.rs:574-577` (it uses `mode: "PK"` with AED) must change to `INTL` in B8 as well.

---

## 3. How `pkr_golden.txt` and all PKR behaviour stay unchanged

1. `pkr_golden.txt` is never regenerated in R2-B. `r2b0_pkr_golden_file` (`r2b0_pkr_baseline.rs:409-433`) runs in every
   gate; any PKR difference fails the build. The golden SHA-256 above is re-checked in every patch report.
2. The PKR rounding rule in B1 is proven equal to `rupee_rounding_diff` over two million values, and the golden pricing
   grid (`r2b0_pkr_baseline.rs:222-243`) still calls the old function.
3. Every change selects behaviour by the verified licence currency; `PKR` (and every legacy key) takes the existing code
   path with the existing literals (`TOTAL PKR`, `Rate PKR`, `Rs ...`, Pakistani denominations).
4. No PKR row, setting or migration is touched; existing Stage 1-6, R0-R2-A and M1-M4 tests run unchanged.
5. UI: PKR labels are kept as today; B6 adds Vitest checks that legacy/PKR text is unchanged.

---

## 4. Migration, schema, old records, hash chains, LAN sync, restore

**Schema / migration.** Options (Owner may keep the recommendation):
* **S-A (recommended): no migration.** Currency is read from the verified licence at every boot (`app.rs:489-495`),
  which is already fixed per installation and per shop. Nothing new is stored.
* S-B: additive migration 5.2.7 with an informational `app_settings.currency_code`. Adds a second source of truth that
  could disagree with the licence; would also need a "never sync" rule (`sync.rs:107-122`).
* S-C: a currency column on each invoice. Not needed (one currency per installation) and would either change the chain
  field list (`chain.rs:105-122`) or sit outside the hash. Not recommended.

**Old records.** None are rewritten. All amounts are already minor units; PKR invoices stay PKR because an installation's
profile can never change (`entitlement.rs:348-353`).

**Hash chains and verifier.** Chains hash numbers and text fields only (`chain.rs:105-122`), not a currency. With S-A
nothing in any hashed field changes, so every existing chain verifies as before. `rounding_diff_paisa` is already hashed
and already allowed to be any value that satisfies `schema.sql:512`.

**LAN sync.** One shop = one profile: a secondary with a different profile is refused at join (`app.rs:350-358`;
`lan.rs:336-339,632`). Sync rows carry minor-unit numbers only. An older build (before B8) cannot even install an
AED/SAR licence (`entitlement.rs:239-241`), so mixed versions cannot mix currencies; all PCs of an AED/SAR shop must run
the B8 build or later. PKR shops are unaffected.

**Restore between installs.** Today a backup carries its own licence and `entitlement_state`; restoring it switches the
installation to that backup's profile without any profile check (see B7). B7 adds the check. Backups made by PKR shops
restore exactly as today on PKR installs.

---

## 5. Mode `PK` / `INTL` versus AED / SAR, and what stays Pakistan-only

Today `mode` has no effect beyond being part of the profile (`entitlement.rs:140-143`); only `PK` is accepted
(`entitlement.rs:236-238`). Options (decision D1):

* **M-1: strict pairing.** `PK` only with `PKR`; `INTL` only with a non-PKR currency. R2-B opens `INTL+AED` and
  `INTL+SAR`; `PK+AED`, `PK+SAR` and `INTL+PKR` are refused as invalid. Clear meaning, but the B0 target fixture
  (`r2b0_pkr_baseline.rs:574-577`, `PK+AED`) must be changed to `INTL` (a test change needing approval).
* **M-2: independent.** Mode and currency are separate; R2-B opens `PK+AED` and `PK+SAR` (as the B0 targets expect) and
  `INTL` stays refused. Smallest change, but a UAE/KSA shop would be labelled "PK" and Pakistan-only features would need
  a currency test instead of a mode test.
* **M-3: both accepted.** `PK` or `INTL` with AED/SAR. Most flexible, most combinations to test.

Pakistan-only in this product (by name in the code; their legal meaning is not stated here): FBR (`tv.rs:388-516`,
`settings.rs:274-283`, module `FBR` `entitlement.rs:32,83`), SRB provincial tax switch (`tv.rs:316`), DRAP 2D, DRAP
licence and DRAP recall wording (`tv.rs:314`, `receipt.rs:172`, `Tm01.tsx:408-412`), NTN/STRN (`receipt.rs:172`,
`profile.ts:20`), Pakistani denominations (`shift.rs:103-104`), the `Asia/Karachi` default zone (`shift.rs:519`,
`schema.sql:38`). Proposal for B5 (to be confirmed in D2): for a non-PKR licence, FBR and SRB cannot be switched on and
the FBR module grants nothing; DRAP/NTN fields stay but are hidden on receipts when empty (as today). Country tax-invoice
wording (for example a tax registration number line) is NOT in R2-B (`DECISIONS.md:152`).

---

## 6. Rounding for AED / SAR (options only; nothing chosen)

`DECISIONS.md:152` says 0.05 cash rounding is PROPOSED only, until a local compliance reviewer confirms. This plan does
not choose and makes no claim about what any law or tax authority requires. Options for decision D3:

| Option | Rule | Rounding diff range | Notes |
|---|---|---|---|
| O-1 | Nearest 0.05 (5 minor units), half up | -2..=+2 | The PROPOSED value in `DECISIONS.md:152`. |
| O-2 | No bill rounding (exact to 0.01) | always 0 | Simplest; customer pays exact amount. |
| O-3 | Nearest 0.25 or 0.50, half up | -12..=+12 or -24..=+25 | Only if the reviewer advises a coarser step. |
| O-4 | Whole unit, like PKR | -49..=+50 | Reuses today's rule unchanged. |
| O-5 | Round only the CASH part of a payment | depends | Today rounding is decided in the quote before payment (`pos.rs:551`) and fixed by `schema.sql:512`; this needs a larger design and probably a schema change. Not recommended for R2-B. |

Also to decide: the tie rule (half up as today `money.rs:101-109`, or another rule the reviewer names). Whatever is
chosen is fixed per currency, not a user setting (same as PKR).

---

## 7. Out of scope

* `EXCLUSIVE` tax mode (R2-C), including the start-up tax-mode check target (`r2b0_pkr_baseline.rs:626-676`).
* USD, GBP, EUR; mixed-currency invoices; currency conversion; tax-invoice wording per country (`DECISIONS.md:152`).
* LD-4 migration of old installs' receipt language; the keygen (outside this repo; compatibility still unchecked).

---

## 8. Risks, sizes, and what needs a Windows PC or a real printer

**Risks**
1. A missed hard-coded "PKR"/"Rs" shows wrong text on an AED/SAR screen (mitigation: B3/B6 tests assert no `PKR`/`Rs`
   on seam-AED output; one final repository-wide search in B8).
2. UI and Rust rounding drift (mitigation: mock mirrors B1 and Vitest checks the same edge values).
3. Cross-profile restore switches a shop's currency silently until B7 lands (no AED/SAR shop exists before B8, so B7
   lands first by design).
4. B8 changes the keygen contract; the external keygen must emit AED/SAR keys in the same format (not yet checked).
5. The rounding rule is not legally confirmed; picking it is the Owner's decision after a local reviewer.
6. Opening the gate is the only irreversible step for a shop: once an AED/SAR install exists, its profile is fixed.

**Sizes (production / test lines, estimates):** B1 S (60/120), B2 S (30/150), B3 S (25/100), B4 M (50/120),
B5 M (40/120), B6 M (80/120, about 12 files), B7 M (40/150), B8 S (10/60 + vectors). Total about 335 production lines.

**Cannot be tested here (needs a Windows PC and/or a real printer)**
* Real thermal printing of `TOTAL AED` / `TOTAL SAR` on 58 mm and 80 mm paper (ASCII only, same length as `TOTAL PKR`,
  so width should not change, but must be seen on paper); the Windows spooler path (`print.rs:121-165`).
* PO PDF opening in a Windows PDF viewer; WebView2 rendering of the new labels; the installer.
* A two-PC LAN shop with AED licences; restore on a second physical PC.
* A licence signed by the Owner's real keygen (tests use the dummy key only; no real key is created or requested).
* Cash drawer and cash count with real AED/SAR notes and coins.

---

## Owner decisions needed (simple Roman Urdu)

1. **D1 (mode):** AED/SAR licence ka mode kya ho: sirf `INTL` (M-1), `PK` hi rahe (M-2), ya dono chalein (M-3)?
2. **D2 (Pakistan-only cheezein):** AED/SAR shop mein FBR aur SRB band rahein aur DRAP/NTN receipt par na aayein, kya yeh manzoor hai?
3. **D3 (rounding):** AED/SAR bill ki rounding kaunsi ho: 0.05 (O-1), koi rounding nahin (O-2), 0.25/0.50 (O-3), poora dirham/riyal (O-4); aur kya pehle local reviewer se tasdeeq karwayenge?
4. **D4 (cash count):** UAE aur KSA ke notes aur coins ki list aap ya reviewer confirm karein (chhote coins jaise 0.25/0.50 bhi).
5. **D5 (screen text):** PKR shop mein "Rs" aur "PKR" bilkul pehle jaisa rahe, aur AED/SAR shop mein sirf code ("AED"/"SAR") dikhe, kya theek hai?
6. **D6 (import file):** Import template ke column naam (`Opening_Cost_PKR`) AED/SAR shop ke liye bhi wahi rahein ya naya neutral naam ho?
7. **D7 (restore):** Doosri currency wala backup restore karna bilkul mana ho, ya Owner PIN se ijazat ho?
8. **D8 (aakhri gate):** Aakhri patch (B8) mein purane R2-A tests ka expected result (AED "mana" se "manzoor") badlega aur keygen contract update hoga, kya iski ijazat hai?
9. **Plan:** Kya yeh plan (B1 se B8, isi tarteeb se) manzoor hai, taake B1 shuru ho sake?
