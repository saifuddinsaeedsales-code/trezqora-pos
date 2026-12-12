-- Rollback of v5.2.9 (EA-07). No posted record changes; posting then has only the screen's double-post guard.
DROP TRIGGER IF EXISTS imm_sale_post_requests_upd;
DROP TRIGGER IF EXISTS imm_sale_post_requests_del;
DROP TABLE IF EXISTS sale_post_requests;
