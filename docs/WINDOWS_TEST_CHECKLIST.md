# Windows PC test checklist

Started by EA-01 (Batch B item 10). Roadmap item 7 completes this checklist before the Windows PC test (item 9).
Use a test PC and synthetic data only. Never write a recovery code, PIN or licence key into this file.

## Shop PC set-up (every shop PC)

- [ ] The Windows user that runs TREZQORA has a sign-in password (required, Owner decision 26 Dec 2026).
- [ ] BitLocker drive encryption is on (recommended, not required).

## EA-01: database key locked for the Windows user (DPAPI)

- [ ] New install: `%LOCALAPPDATA%\TREZQORA\Data\keyring.json` shows `"v": 2`, an empty `"hw": []` and a `"hw_dpapi"` value; `keyring.json.bak` is the same.
- [ ] Upgrade: install the previous version, set up, sell one bill; install this version and start it. The keyring becomes `v: 2`, the bill is still there, Settings no longer shows the "hardware only for now" note, and the audit log has one `KEY_PROTECTION_UPGRADED` row.
- [ ] Another Windows user on the same PC: copy the Data folder to that user's `%LOCALAPPDATA%`; TREZQORA shows "Enter your recovery code". A wrong code changes nothing; the right code opens the shop (no licence key asked) and the audit log has one `KEY_UNLOCKED_WITH_RECOVERY_CODE` row.
- [ ] Rollback: install the previous version over this one. It shows its rehost screen; the recovery code and this PC's existing licence key open the shop with all data.
- [ ] Backup made by this version restores on a second PC with the recovery code (then rehost with that PC's licence).
- [ ] Windows reinstall or profile reset (if a spare PC is available): the recovery code screen appears and opens the shop.
