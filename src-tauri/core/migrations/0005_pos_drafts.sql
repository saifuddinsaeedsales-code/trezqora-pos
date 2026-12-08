-- v5.2.4 (CP-30): crash-safe open bill. One draft per (counter PC, user), written after every change to the bill.
-- A draft is never a posting: no stock, document number, ledger, credit, cash, report or FBR row depends on it.
-- It holds no payments and no approvals. Posting a sale or holding the bill deletes the draft in the same transaction.
-- Local to this install: not chained, not synced (no LAN capture trigger), not shown to any other user.
CREATE TABLE IF NOT EXISTS pos_drafts (
    counter_id INTEGER NOT NULL,
    user_id INTEGER NOT NULL REFERENCES users(id),
    draft_json TEXT NOT NULL,          -- customer, lines (medicine, qty, dose, duration, verify scans), cart display data
    snapshot_json TEXT NOT NULL DEFAULT '', -- line totals and grand total at the last save, to show changes on resume
    updated_at TEXT NOT NULL,
    PRIMARY KEY (counter_id, user_id)
);
