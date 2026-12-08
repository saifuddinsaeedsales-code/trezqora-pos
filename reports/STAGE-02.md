# STAGE 02: Audit and issue register

- `reports/ISSUE-REGISTER.md`: 27 issues (0 BLOCKER, 8 HIGH, 8 MEDIUM, 10 LOW, 1 out of scope). Planned stage per issue.
- Method: read every screen file; mapped every wrapper to a Tauri command and every command to a UI caller (8 commands have none); grep for floats in money paths, native dialogs, icons/emoji, raw palette classes; walked every T-Code as Owner and Cashier in the preview; read the Rust for the suspicious paths (credit limit, refund channel, licence/clock commands).
- Most serious functional finding: **CP-05** Customer Credit sales cannot work on a real DB, because new customers get a 0 limit and no screen can raise it.
- No code changed in this stage. **Checkpoint:** `stage-2-done`.
- NOT VERIFIED: behaviour that needs the real desktop app (printing, LAN, Windows registry).
