# TREZQORA entitlement contract (R2-A, LD-3), contract version `ev` = 1

Audience: whoever builds the vendor keygen (a separate, later approval). This document and
`src-tauri/core/testdata/entitlement_vectors.json` are the whole contract. The vectors are signed with a
**dummy** key (seed = the 32 ASCII bytes `TREZQORA-DUMMY-TEST-KEY-NOT-REAL`); no real key exists in this repository.

## 1. Where it lives
A licence key is `base64url(payload) . base64url(ed25519 signature)` over the exact payload bytes (unchanged since
Stage 1). R2-A adds one optional member, `ent`, inside the signed payload JSON. Nothing else about the key changes.
A key **without** `ent` (every key issued before R2-A) stays valid and means the legacy profile:
`PK / PKR / INCLUSIVE`, time zone untouched, modules POS, INVENTORY, PURCHASING, FINANCE, MULTI_COUNTER,
CONTROLLED_DRUGS, FBR.

## 2. The `ent` block
```json
"ent": { "ev": 1, "mode": "PK", "currency": "PKR", "tax_mode": "INCLUSIVE",
         "timezone": "Asia/Karachi", "max_branches": 1,
         "modules": ["POS","INVENTORY","PURCHASING","FINANCE","MULTI_COUNTER"],
         "features": { } }
```
| Field | Rule |
|---|---|
| `ev` | Must be the whole number 1. Any other value is refused with "update the application". |
| `mode` | `PK` or `INTL` are defined. **This build honours `PK` only**; `INTL` is refused (EntitlementUnsupported). |
| `currency` | `PKR`, `USD`, `AED`, `SAR`, `GBP`, `EUR` are defined. **This build honours `PKR` only.** |
| `tax_mode` | `INCLUSIVE` or `EXCLUSIVE` are defined. **This build honours `INCLUSIVE` only.** |
| `timezone` | Exactly one of `Asia/Karachi`, `Asia/Dubai`, `Asia/Riyadh` (fixed offsets, no daylight saving). Anything else is refused (EntitlementInvalid). |
| `max_branches` | Whole number 1..=1000. Recorded and shown; not enforced by any screen yet. |
| `modules` | List of module names (below). Unknown names are ignored and audited. |
| `features` | Optional object of name to true/false. Stored; no feature reads it yet. |

Defined-but-unsupported values are **refused, never silently downgraded** (so a UAE licence cannot quietly run as
Pakistan). They become usable only when R2-B / R2-C are approved and built.

## 3. Modules
`POS`, `INVENTORY`, `PURCHASING`, `FINANCE`, `MULTI_COUNTER` are enforced where a write path exists today.
`CONTROLLED_DRUGS` is defined, not gated yet (no safe gating point). `FBR` is an optional module (Owner decision
11 Dec 2026): the FBR switch can go from OFF to ON only when the licence has `FBR` AND a real FBR connector exists in
the build; no connector exists yet, so every build refuses it today. Turning FBR OFF is always allowed, and the
DRAP/SRB switches always save. Leaving `FBR` out of a key only blocks switching it on; nothing else is refused. `REPORTS_HUB`, `ADVISORY`,
`BRANCH_SYNC` are reserved for later stages. Unknown module names are ignored (forward compatibility), reported in the
audit log, and never grant anything.

## 4. Rules a keygen must follow
* Canonical form: compact JSON (no insignificant whitespace), UTF-8, field names exactly as above. The signature covers the bytes you emit; this build never re-serialises them.
* Payload size cap 4096 bytes; larger is refused as malformed.
* Unknown fields inside `ent` and in the payload are ignored (additive evolution). A breaking change must raise `ev`.
* `issued_at` (already in the payload) is the replay clock: a key whose `issued_at` is **earlier** than the newest one already applied is refused (same-day keys are allowed, so a re-host on the issue day works). Use date-only `YYYY-MM-DD` as today.
* Keep signing offline; never place the private key in a repository or a client build.

## 5. Client behaviour (for support staff)
* Verified at every boot from the signed bytes; the database copy is never trusted. Editing the database grants nothing.
* **Missing module:** its screens are hidden and every new entry for it is refused with "<module> is not included in this licence; your data stays readable and exportable." Reads, reports, export, backup, restore, the verifier and shift closing keep working (downgrade never traps data).
* **Replay:** applying a key (setup, renewal, re-host) older than the newest one already seen on this install is refused (audit `LICENSE_REPLAY_REFUSED`); the newest `issued_at` is also remembered in the tamper-evident anchor, so reinstalling does not reset it. Boot itself never refuses on replay (no lock-out); restoring an old database restores its old licence, a documented residual risk.
* **Profile lock:** a renewal or LAN join may not change mode/currency/tax mode (EntitlementMismatch, audit `LICENSE_PROFILE_REFUSED`).
* **Time zone:** on first-time setup an explicit `timezone` becomes the initial shop time zone; the Owner can still change it in Settings (R1 rule).
* Entitlement is deterrence, not DRM (Blueprint section 2): a patched binary can bypass it.

## 6. Test vectors
`core/testdata/entitlement_vectors.json` holds the dummy public key, a fixed machine id, a fixed "today", and 16 named
keys with their payload text and expected outcome (OK, EntitlementUnsupported, EntitlementInvalid, BadSignature,
WrongMachine). A keygen implementation must reproduce the `OK` payloads' structure and the client must give the stated
result for every vector. The test `r2a_test_vectors_for_the_keygen_contract_are_current_and_verify_with_the_dummy_key` fails if the file drifts from the code.
Regenerate (dummy key only): `R2A_WRITE_VECTORS=1 cargo test -p trezqora-core r2a_test_vectors`.
