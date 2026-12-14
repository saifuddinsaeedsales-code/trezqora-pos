-- Rollback of v5.2.4 (CP-30). Refused by Rust while any open bill draft exists, so no unposted bill is lost.
DROP TABLE IF EXISTS pos_drafts;
