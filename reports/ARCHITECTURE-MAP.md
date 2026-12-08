# Architecture map (Stage 1, base 2c5f2fa)

Generated from the source by script, then checked by hand for the T-Code rows. Screen = file in `src/screens/`; view = the `tab` value in `src/lib/tcodes.ts`. Rights = any one of these (Owner always passes; "Owner" = Owner only). Rust re-checks every command.

## 1. T-Codes → screen → rights

| T-Code | Label | Screen / view | Rights (UI) |
|---|---|---|---|
| TS01 | POS | TS01.tsx / Counter sale | [pos_sale] |
| TS02 | Held / Parked Bills | TS01.tsx / Counter sale (held) | [pos_sale] |
| TS03 | Customer Return & Credit Reversal | TS01.tsx / Customer return | [pos_sale, pos_return] |
| TD01 | Create / Edit Medicine | TD01.tsx / Medicines (new) | Owner |
| TD02 | Medicine & Salt Catalog | TD01.tsx / Medicines | ALL |
| TD03 | Controlled & DRAP Recall Guard | TM01.tsx / Recall | [ti_view_stock] |
| TD04 | Bulk CSV Import (new items) | TD01.tsx / Import | Owner |
| TD05 | Discount Rules | TD01.tsx / Discounts | Owner |
| TD06 | Medicine Kits | TD01.tsx / Kits | ALL |
| TD07 | Salt Interaction Pairs | TD01.tsx / Salts | ALL |
| TP01 | Create Purchase Order | TP01.tsx / Purchase Orders (new) | [tp_create_po] |
| TP02 | Purchase Orders List | TP01.tsx / Purchase Orders | [tp_create_po] |
| TP03 | Suppliers | TP01.tsx / Suppliers | [tp_create_po] |
| TP04 | PO Share Queue | TP01.tsx / Share queue | [tp_create_po] |
| TM01 | Post Supplier GRN (+ FOC) | TM01.tsx / Receive (GRN) | [tm_grn] |
| TM02 | Supplier Ledger & GRN History | TF01.tsx / Statements (supplier) | Owner |
| TM03 | Urgent Receive (no PO) | TM01.tsx / Urgent receive | [tm_grn] |
| TM04 | Return to Supplier | TM01.tsx / Return to supplier | [tm_supplier_return] |
| TM05 | Supplier Claims | TM01.tsx / Claims | Owner |
| TI01 | Live Batch & FEFO Stock | TI01.tsx / Stock | [ti_view_stock] |
| TI02 | Expiring <30/60/90d | TI01.tsx / Expiry radar | [ti_view_stock] |
| TI03 | Blind Cycle Count | TI01.tsx / Cycle count | [ti_view_stock] |
| TI04 | Expiry / Damage Write-Off | TM01.tsx / Write-off | Owner |
| TI05 | Blocked / Recalled Stock | TI01.tsx / Blocked / recalled | [ti_view_stock] |
| TI06 | Dead Stock | TI01.tsx / Dead stock | [ti_view_stock] |
| TI07 | Stock Discrepancies | TI01.tsx / Discrepancies | [ti_view_stock] |
| TF01 | Blind 5-Channel Shift Closing | TF01.tsx / Blind closing | [pos_sale, pos_return] |
| TF02 | Customer Credit Accounts | TF01.tsx / Statements | [tf_khata_recovery] |
| TF03 | Expense Voucher | TF01.tsx / Expense | [pos_sale] |
| TF05 | Customer Credit Recovery | TF01.tsx / Customer Credit recovery | [tf_khata_recovery] |
| TF06 | Supplier Payment | TF01.tsx / Supplier payment | Owner |
| TF07 | Shift Reports | TF01.tsx / Shift reports | Owner |
| TV01 | Owner & User RBAC | TV01.tsx / Rights | Owner |
| TV02 | FBR Queue & Tax Switches | TV01.tsx / Compliance | Owner |
| TV03 | LAN Counter Sync & Quarantine | TV01.tsx / LAN sync | Owner |
| TV04 | Encrypted Backup & Restore | TV01.tsx / Backup vault | Owner |
| TV05 | Chain Verifier | TV01.tsx / Verifier | Owner |
| TV06 | Narcotics & Recall Reports | TV01.tsx / Reports | Owner |
| TV07 | Pharmacy Profile | TV01.tsx / Pharmacy profile | Owner |
| TV08 | Front & Dashboard Text | TV01.tsx / Screen text | Owner |
| TS04 | Invoice list & reprint | **missing at base** | - |
| TF04 | Sales / margin / tax report | **missing at base** | - |

Non-T-Code screens: TX01 front page + Dashboard (`Tx01.tsx`, `CommandTree.tsx`, `OmniBar.tsx`), Wizard (`Wizard.tsx`), Login (`Login.tsx`), Lock Shield (`LockShield.tsx`), Blocked/restore (`Blocked.tsx`), Owner panel "Licence & backup" (`Owner.tsx`), Receipt preview (`ReceiptPreview.tsx`), unsaved-work prompt (`LeaveDialog.tsx`), module frame (`Shell.tsx`).

## 2. Screen → Tauri commands (through `src/lib/*.ts` wrappers)

| Screen | Commands |
|---|---|
| Blocked.tsx | `restore_from_backup` |
| LockShield.tsx | `unlock_session` |
| Login.tsx | `login` |
| Td01.tsx | `td_add_barcode`, `td_create_medicine`, `td_get_medicine`, `td_import_commit`, `td_import_preview`, `td_import_template`, `td_list_discounts`, `td_list_kits`, `td_list_salts`, `td_remove_barcode`, `td_remove_salt`, `td_save_discount`, `td_save_kit`, `td_save_salt`, `td_search`, `td_set_medicine_active`, `td_update_medicine` |
| Tf01.tsx | `cust_search`, `fin_post_voucher`, `fin_statement`, `fin_vouchers`, `shift_close`, `shift_current`, `shift_list`, `shift_report`, `sup_list` |
| Ti01.tsx | `ti_blocked`, `ti_count_approve`, `ti_count_get`, `ti_count_list`, `ti_count_record`, `ti_count_refresh`, `ti_count_start`, `ti_dead_stock`, `ti_discrepancies`, `ti_expiry`, `ti_stock` |
| Tm01.tsx | `claim_settle`, `claims_list`, `grn_get`, `grn_post`, `grn_post_urgent`, `po_list`, `recall_radar`, `recall_record`, `ret_post`, `stock_batches`, `stock_write_off`, `sup_list`, `td_get_medicine` |
| Tp01.tsx | `po_approve`, `po_auto_generate`, `po_cancel`, `po_create`, `po_list`, `po_pending_shares`, `po_share`, `po_update`, `sup_create`, `sup_list`, `sup_update`, `td_get_medicine` |
| Ts01.tsx | `cret_lookup`, `cret_post`, `cust_create`, `cust_search`, `pos_dose`, `pos_held_list`, `pos_hold`, `pos_line_cancel`, `pos_post`, `pos_quote`, `pos_recall`, `pos_reprint`, `pos_scan`, `shift_current`, `shift_open`, `td_get_medicine`, `td_search` |
| Tv01.tsx | `tv_narcotics_report`, `tv_recall_report`, `shop_profile_set`, `lan_counter_deactivate`, `lan_pairing_cancel`, `lan_pairing_start`, `lan_quarantine`, `lan_set_listen`, `lan_set_primary_address`, `lan_status`, `lan_sync_now`, `tv_backups`, `tv_compliance`, `tv_compliance_set`, `tv_fbr_queue`, `tv_fbr_retry`, `tv_restore`, `tv_restore_check`, `tv_reveal_report`, `tv_user_active`, `tv_user_create`, `tv_user_permissions`, `tv_user_reset_pin`, `tv_users`, `tv_verify` |
| Owner.tsx | `chain_health`, `run_backup_now` |
| Tx01.tsx | `chain_health`, `claims_list`, `po_list`, `ti_blocked`, `ti_count_list`, `ti_discrepancies`, `ti_expiry`, `ti_stock` |
| Wizard.tsx | `join_shop`, `lan_discover`, `run_wizard` |
| ui.tsx | `td_search` |
| app.ts | `app_status`, `lock_session`, `logout`, `shift_current`, `tx01_summary` |

Commands with no UI caller at base: `apply_renewal`, `unlock_clock`, `recovery_challenge`, `reset_owner_pin`, `rehost_installation`, `cust_set_limit`, `td_lookup_barcode`, `td_pack_breakdown` (see ISSUE-REGISTER).


## 3. Tauri command → core module

`src-tauri/src/commands.rs` (87) and `tv_cmd.rs` (29).

| Command | Core module(s) |
|---|---|
| `app_status` | - |
| `run_wizard` | app, license |
| `login` | auth / ctx.as_ref |
| `logout` | - |
| `lock_session` | - |
| `unlock_session` | - / ctx.as_ref |
| `tx01_summary` | - / ctx.as_ref |
| `chain_health` | chain / ctx.as_ref |
| `run_backup_now` | - / ctx.as_ref, ctx.run_backup |
| `recovery_challenge` | - / ctx.as_ref, ctx.challenge |
| `reset_owner_pin` | license / ctx.as_mut, ctx.reset_owner_pin |
| `unlock_clock` | auth, license / ctx.as_mut, ctx.unlock_clock |
| `apply_renewal` | license / ctx.apply_renewal, ctx.as_mut |
| `rehost_installation` | app, license |
| `td_search` | td |
| `td_get_medicine` | td |
| `td_create_medicine` | td |
| `td_update_medicine` | td |
| `td_set_medicine_active` | td |
| `td_add_barcode` | td |
| `td_remove_barcode` | td |
| `td_lookup_barcode` | td |
| `td_pack_breakdown` | td |
| `td_list_discounts` | td |
| `td_save_discount` | td |
| `td_list_kits` | td |
| `td_save_kit` | td |
| `td_list_salts` | td |
| `td_save_salt` | td |
| `td_remove_salt` | td |
| `td_import_template` | td |
| `td_import_preview` | td |
| `td_import_commit` | td / ctx.as_mut |
| `sup_list` | suppliers |
| `sup_create` | suppliers |
| `sup_update` | suppliers |
| `po_list` | po |
| `po_create` | po |
| `po_update` | po |
| `po_approve` | po |
| `po_cancel` | po |
| `po_auto_generate` | po |
| `po_share` | po |
| `po_pending_shares` | po |
| `grn_post` | grn |
| `grn_post_urgent` | grn |
| `grn_get` | grn |
| `ret_post` | returns |
| `claims_list` | returns |
| `claim_settle` | returns |
| `stock_batches` | returns |
| `stock_write_off` | returns |
| `recall_record` | returns |
| `recall_radar` | returns |
| `shift_current` | shift |
| `shift_open` | shift |
| `pos_scan` | pos |
| `pos_quote` | pos |
| `pos_dose` | pos |
| `pos_post` | pos, print, receipt |
| `pos_reprint` | pos, print, receipt |
| `pos_hold` | pos |
| `pos_held_list` | pos |
| `pos_recall` | pos |
| `pos_line_cancel` | pos |
| `cust_search` | customers |
| `cust_create` | customers |
| `cust_set_limit` | customers |
| `cret_lookup` | custret |
| `cret_post` | custret |
| `shift_close` | print, receipt, shift / ctx.run_backup |
| `shift_report` | shift |
| `shift_list` | shift |
| `fin_post_voucher` | finance |
| `fin_vouchers` | finance |
| `fin_statement` | finance |
| `ti_stock` | inventory |
| `ti_expiry` | inventory |
| `ti_blocked` | inventory |
| `ti_dead_stock` | inventory |
| `ti_discrepancies` | inventory |
| `ti_count_list` | inventory |
| `ti_count_start` | inventory |
| `ti_count_get` | inventory |
| `ti_count_record` | inventory |
| `ti_count_approve` | inventory |
| `ti_count_refresh` | inventory |
| `tv_users` | tv |
| `tv_user_create` | tv |
| `tv_user_permissions` | tv |
| `tv_user_active` | tv |
| `tv_user_reset_pin` | tv |
| `tv_compliance` | tv |
| `tv_compliance_set` | tv |
| `shop_profile` | tv |
| `shop_profile_set` | tv |
| `lan_quarantine` | sync |
| `tv_fbr_queue` | tv |
| `tv_fbr_retry` | tv |
| `tv_narcotics_report` | tv |
| `tv_recall_report` | tv |
| `tv_reveal_report` | - |
| `tv_verify` | verifier |
| `tv_backups` | backup, restore / ctx.backup_dirs |
| `tv_restore_check` | restore |
| `tv_restore` | auth, restore |
| `restore_from_backup` | restore |
| `lan_status` | lan, sync |
| `lan_pairing_start` | lan |
| `lan_pairing_cancel` | - |
| `lan_set_listen` | sync |
| `lan_counter_deactivate` | lan |
| `lan_set_primary_address` | - |
| `lan_sync_now` | - |
| `lan_discover` | - |
| `join_shop` | app, lan, license |


## 4. Core module → tables written

| Module | Tables written (INSERT/UPDATE) |
|---|---|
| anchor | chain_anchors |
| app | app_settings, counters, lan_local, license_state, secrets |
| audit | audit_log |
| auth | users |
| backup | backup_logs |
| clock | license_state |
| customers | customers |
| custret | customer_return_items, customer_returns, sales_items |
| discount | discount_rules |
| drug | medicine_barcodes, medicines |
| finance | ledger_vouchers |
| grn | grn_items, grns, po_items, stock_batches |
| ids | doc_sequences |
| importer | po_items, purchase_orders |
| inventory | cycle_count_items, cycle_counts |
| kits | prescription_kit_items, prescription_kits, salt_interactions |
| lan | counters |
| ledger | party_ledger_entries |
| migrations | schema_migrations |
| po | offline_job_queue, po_items, purchase_orders |
| pos | held_bills, invoice_payments, patient_refill_schedules, receipt_reprints, sales_invoices, sales_items |
| recovery | recovery_challenges |
| restore | backup_logs |
| returns | batch_recalls, stock_batches, stock_writeoffs, supplier_claim_settlements, supplier_return_items, supplier_returns |
| shift | shifts |
| stock | narcotics_register, stock_batches, stock_movements |
| suppliers | suppliers |
| sync | SET, app_settings, counters, customers, lan_local, lan_sync_ack, lan_sync_cursor, lan_sync_outbox, lan_sync_quarantine, sales_items, stock_batches, suppliers |
| tv | app_settings, offline_job_queue, sales_invoices, users |
