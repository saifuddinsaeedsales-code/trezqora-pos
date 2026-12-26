# EA-01 plan: Windows DPAPI protection for the database key

Batch B item 10. Status: APPROVED by the Owner (26 Dec 2026) and implemented on branch `claude/ea01-dpapi`.
Owner answers to section 10:
1. DPAPI scope: the current Windows user only.
2. A Windows sign-in password is required on every shop PC (Windows test checklist); BitLocker is recommended, not required.
3. The `KEY_LOCKED` start-up screen "Enter your recovery code" is approved (same PC, no licence key needed).
4. Rollback: the previous app version + the recovery code + the existing licence key is enough; no extra Owner-PIN action.
5. The feature flag `Win32_Security_Cryptography` on the already-approved `windows` crate is approved. No new crate.

## 1. What is wrong today (EA-01, HIGH)

- The database is encrypted with SQLCipher AES-256 and a random 32-byte master key (`core/src/keyring.rs:83-97`).
- For daily use the master key is sealed with a key made only from the hardware IDs: motherboard, CPU and disk (`keyring.rs:70-74`, `hw_key`). The salt and the sealed copies sit in `keyring.json`, in the same folder as the database (`%LOCALAPPDATA%\TREZQORA\Data`, `src-tauri/src/state.rs:77-88`).
- Any Windows user can read those IDs without administrator rights, and the method is public. So someone with the PC, or with its disk and the three IDs, can rebuild the key and read patient, CNIC, narcotics and business data.
- The recovery-code copy (used for backups and new-PC restores, `keyring.rs:76-79`, `backup.rs:279`) is safe. It is not the problem and does not change.

## 2. The change in one sentence

The hardware-sealed copies of the key get a second lock: Windows DPAPI for the Windows user who runs TREZQORA. Opening the database then needs both this PC's hardware and that Windows user's own sign-in secret.

## 3. Design

| Part | Today | After |
|---|---|---|
| `keyring.json` format | `v: 1`, `salt`, `hw` (hardware wraps), `recovery` | `v: 2`, `salt`, `hw: []`, new `hw_dpapi` = DPAPI-protected copy of the hardware wraps, `recovery` unchanged |
| Daily open (`app.rs:517` `open_app`) | hardware IDs open the key | DPAPI first, then the hardware IDs, open the key |
| Recovery code wrap | unchanged | unchanged (backups and new-PC restore keep working exactly as now) |
| Backup files (`.trezbackup`) | carry `recovery_only()` | identical bytes: `recovery_only()` keeps writing `v: 1` with no DPAPI field, so older app versions still read new backups |
| Where the Windows call lives | none | the app crate `src-tauri/src` (it already uses the `windows` crate with `unsafe` in `single_instance.rs`). `trezqora-core` keeps `#![forbid(unsafe_code)]`; it gets a small `KeyProtector` trait, like the existing `HardwareProbe` |
| DPAPI scope | none | the current Windows user (the data folder is already per user, `%LOCALAPPDATA%`), with `CRYPTPROTECT_UI_FORBIDDEN` and fixed extra entropy `TREZQORA_KEY_V2` + the keyring salt |
| Non-Windows builds and Linux tests | n/a | a `NoProtector` (does nothing) for dev builds, and a test protector that can be told to fail, so every path is tested on Linux |

Places that seal or open the hardware copy, and so get the protector passed in (same pattern as `probe`):
`app.rs:221` `first_time_setup`, `app.rs:381` `join_setup`, `app.rs:517` `open_app`, `app.rs:670` `rehost`,
`restore.rs:321` (re-seal after a restore), `restore.rs:503-507` `open_live`.

Dependency: no new crate. The already-approved `windows` crate needs one more feature flag, `Win32_Security_Cryptography`, for `CryptProtectData` / `CryptUnprotectData` (`LocalFree` is in the already-enabled `Win32_Foundation`). This needs the Owner's approval.

## 4. Migration of existing installs (safe order)

Runs once, at the first start of the new version, on each PC separately (primary and every counter). Nothing is synced over the LAN.

1. Open the key the old way (hardware IDs, `v: 1`). If that fails, nothing changes and the existing rehost screen shows, as today.
2. Build the `v: 2` keyring in memory and test it: DPAPI protect, then DPAPI unprotect, then the hardware unwrap must give the same master key. If any step fails, keep `v: 1`, start normally, show one notice in Settings, and try again at the next start. A sale is never blocked by this step.
3. Write `keyring.json` (`v: 2`) with the existing durable write (temporary file, flush, rename; EA-05). The old `keyring.json.bak` (`v: 1`) is left in place for this step only.
4. Read `keyring.json` back from disk and open the database with it. Only when that works is `keyring.json.bak` replaced by the same `v: 2` file. Until then the `.bak` still opens the shop if anything went wrong.
5. Write one audit row, `KEY_PROTECTION_UPGRADED` (details: "DPAPI current user", no key data).
6. No hardware-only copy is left on disk after step 4. That is the point of the change: a leftover `v: 1` copy would keep EA-01 open.

## 5. What happens when DPAPI cannot open the key

This happens if Windows is reinstalled, the Windows user profile is deleted or recreated, an administrator resets the user's password (a user changing their own password is fine), or the data folder is copied to another Windows user.

- Today's rule is kept: the database never opens without a key, and nothing is deleted.
- New start-up state `KEY_LOCKED` with one screen: "Enter your recovery code". The code opens the key from its own wrap (`keyring.rs:152`), then the key is sealed again for this Windows user and this PC (`v: 2`), and the app starts. No licence key is needed when the PC is the same.
- If the hardware also changed, the existing rehost screen is used, as today (recovery code + licence for this PC).
- Both paths write an audit row. A wrong recovery code changes nothing.

## 6. Rollback plan

| Situation | What to do | Data loss |
|---|---|---|
| The migration fails on a PC (step 2 or 4) | Nothing to do: that PC stays on `v: 1` and works as today; the next start tries again | None |
| The Owner wants to go back to the previous app version | Install the previous version. It cannot read the DPAPI field, so it shows its rehost screen: enter the recovery code and this PC's existing licence key. It then writes a `v: 1` keyring. (Option to decide, question 4: a built-in Owner-PIN action "turn off the Windows lock" before downgrading.) | None |
| A PC is lost, stolen or replaced | New PC: restore the last backup with the recovery code, as today (`tests_new_pc_restore.rs`). The new PC is sealed with DPAPI for its own user | Only what was after the last backup, as today |
| The recovery code is lost | As today: there is no way in without it. The plan does not change this. The Settings screen will say it more plainly | As today |

Before release, the rollback row "previous app version" is tested on a Windows PC (manual step in the Windows test checklist, roadmap item 7).

## 7. Honest limits (what DPAPI does NOT fix)

- DPAPI for a Windows user is only as strong as that user's Windows sign-in. If the shop's Windows account has no password, a person with the disk and DPAPI tools can still get the key, though it is much harder than reading three hardware IDs. Real protection for a stolen PC needs a Windows password, and BitLocker as well.
- Someone who can use the PC while the Windows user is signed in can still run TREZQORA. The PINs, Owner PIN and Ctrl+L lock stay the protection there.
- A Windows administrator on the same PC can reach another user's DPAPI secrets. This is outside what an app can prevent.

## 8. Tests that will be written first (RED, then GREEN)

Linux CI (test protector):
1. A new install writes `v: 2`; the file has no hardware-only wrap; the database opens only when protector and hardware both match.
2. Migration: a `v: 1` install opens, becomes `v: 2`, and `.bak` is replaced only after the read-back works. A failure injected at each step leaves a keyring that still opens the shop.
3. Protector refuses (user changed): start-up gives `KEY_LOCKED`; the recovery code opens the shop and seals again; a wrong code changes nothing.
4. Backups: `recovery_only()` bytes are unchanged from main (same JSON shape, `v: 1`); new-PC restore with the recovery code still works; restore on the same PC seals `v: 2`.
5. Hardware part change with DPAPI fine: still 2-of-3 matching, wraps refreshed, still `v: 2`.
6. Every new and changed command keeps its session and role checks (EA-17 guard test).

Windows CI (`ci.yml` already runs `cargo test` on `windows-latest`):
7. A real DPAPI round trip in the app crate; tampered data is refused; nothing is written to logs.

Not testable in CI and left to the Windows PC test: Windows reinstall, profile reset, the downgrade path.

## 9. Files that will change (after approval)

`src-tauri/core/src/keyring.rs`, `app.rs`, `restore.rs`, `error.rs`; a new `src-tauri/src/dpapi.rs`; `src-tauri/src/state.rs`, `commands.rs`, `lib.rs`; `src-tauri/Cargo.toml` (one feature flag); the start-up screen for `KEY_LOCKED`; the Settings security text (`src/screens/Settings.tsx:184-185`); `DECISIONS.md`; new tests. `pkr_golden.txt` does not change. No database migration (the key file is outside the database).

## 10. Questions for the Owner

1. Scope: lock the key to the current Windows user (recommended; the data folder is already per user), or to the whole PC (any Windows user on it can open it; weaker)?
2. Will every shop PC have a Windows sign-in password? Should the Windows test checklist also require BitLocker? Without a password, DPAPI helps much less (section 7).
3. Is the new "Enter your recovery code" start-up screen for `KEY_LOCKED` approved (same PC, no licence key needed)?
4. Rollback: is "previous version + recovery code + existing licence key" enough, or do you also want an Owner-PIN action "turn off the Windows lock" before a downgrade?
5. Is adding the feature flag `Win32_Security_Cryptography` to the already-approved `windows` crate approved (no new crate)?

Until these are answered, no code is written for EA-01.
