-- Rollback of v5.2.6 (R2-A). No data loss; the app keeps working on the signed licence, replay protection in the anchor.
DROP TABLE IF EXISTS entitlement_state;
