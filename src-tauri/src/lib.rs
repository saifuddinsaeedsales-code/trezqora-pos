//! TREZQORA desktop shell. Thin by design: every rule lives in `trezqora-core` (unit-tested without a UI).
//! Every command re-checks the session on the Rust side; the UI is never trusted.
mod backup_worker;
mod commands;
mod dpapi;
mod lan_net;
mod os;
mod settings_cmd;
mod single_instance;
mod state;
mod tv_cmd;

#[cfg(test)]
mod tests_ea01_wiring;
#[cfg(test)]
mod tests_ea17_perm;

use state::AppState;
use tauri::Manager;

pub fn run() {
    // One TREZQORA per Windows user: a second start brings the open window forward and exits before the
    // database is opened or any worker starts. A lock problem never stops the shop from opening.
    let lock_dir = single_instance::lock_dir();
    let _instance = match lock_dir.as_deref().map(single_instance::acquire) {
        Some(single_instance::Instance::Second) => {
            if let Some(pid) = lock_dir.as_deref().and_then(single_instance::holder_pid) {
                single_instance::focus_existing(pid);
            }
            return;
        }
        other => other,
    };
    tauri::Builder::default()
        .setup(|app| {
            let paths = state::resolve_paths(app.handle())?;
            app.manage(AppState::new(paths));
            app.manage(lan_net::Gate::new());
            lan_net::spawn_workers(app.handle().clone());
            backup_worker::spawn_worker(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_status,
            commands::run_wizard,
            commands::login,
            commands::logout,
            commands::lock_session,
            commands::unlock_session,
            commands::tx01_summary,
            commands::chain_health,
            commands::run_backup_now,
            commands::backup_status,
            settings_cmd::settings_get,
            settings_cmd::settings_set_hardware,
            settings_cmd::settings_set_backup,
            settings_cmd::settings_set_fbr_pos_id,
            settings_cmd::settings_set_supplier_return_limit,
            settings_cmd::settings_set_near_expiry_block,
            settings_cmd::settings_set_timezone,
            settings_cmd::settings_test_backup,
            settings_cmd::settings_test_print,
            commands::recovery_challenge,
            commands::reset_owner_pin,
            commands::unlock_clock,
            commands::pin_lock_alerts_ack,
            commands::apply_renewal,
            commands::rehost_installation,
            commands::unlock_key_with_recovery_code,
            commands::td_search,
            commands::td_get_medicine,
            commands::td_create_medicine,
            commands::td_update_medicine,
            commands::td_set_medicine_active,
            commands::td_add_barcode,
            commands::td_remove_barcode,
            commands::td_lookup_barcode,
            commands::td_pack_breakdown,
            commands::td_list_discounts,
            commands::td_save_discount,
            commands::td_list_kits,
            commands::td_save_kit,
            commands::td_list_salts,
            commands::td_save_salt,
            commands::td_remove_salt,
            commands::td_import_template,
            commands::td_import_preview,
            commands::td_import_commit,
            commands::sup_list,
            commands::sup_create,
            commands::sup_update,
            commands::po_list,
            commands::po_create,
            commands::po_update,
            commands::po_approve,
            commands::po_cancel,
            commands::po_auto_generate,
            commands::po_share,
            commands::po_pending_shares,
            commands::grn_post,
            commands::grn_post_urgent,
            commands::grn_mrp_check,
            commands::grn_get,
            commands::doc_flow,
            commands::ret_post,
            commands::claims_list,
            commands::claim_settle,
            commands::stock_batches,
            commands::stock_write_off,
            commands::recall_record,
            commands::recall_radar,
            commands::batch_hold,
            commands::recall_release,
            commands::shift_current,
            commands::shift_open,
            commands::pos_scan,
            commands::pos_quote,
            commands::pos_dose,
            commands::pos_post,
            commands::pos_reprint,
            commands::rpt_invoices,
            commands::rpt_sales,
            commands::rpt_outside_closing,
            commands::rpt_supplier_ageing,
            commands::rpt_customer_ageing,
            commands::rpt_open_bills,
            commands::rpt_stock_value,
            commands::rpt_purchases,
            commands::rpt_refills_due,
            commands::rpt_dashboard,
            commands::pos_hold,
            commands::pos_held_list,
            commands::pos_draft_save,
            commands::pos_draft_status,
            commands::pos_draft_resume,
            commands::pos_draft_discard,
            commands::pos_recall,
            commands::pos_line_cancel,
            commands::cust_search,
            commands::cust_create,
            commands::cust_set_limit,
            commands::cret_lookup,
            commands::cret_post,
            commands::shift_close,
            commands::shift_force_close,
            commands::shift_report,
            commands::shift_list,
            commands::fin_post_voucher,
            commands::fin_vouchers,
            commands::fin_statement,
            commands::ti_stock,
            commands::ti_expiry,
            commands::ti_blocked,
            commands::ti_dead_stock,
            commands::ti_discrepancies,
            commands::ti_count_list,
            commands::ti_count_start,
            commands::ti_count_get,
            commands::ti_count_record,
            commands::ti_count_approve,
            commands::ti_count_refresh,
            tv_cmd::tv_users,
            tv_cmd::tv_user_create,
            tv_cmd::tv_user_permissions,
            tv_cmd::tv_user_active,
            tv_cmd::tv_user_reset_pin,
            tv_cmd::shop_profile,
            tv_cmd::shop_profile_set,
            tv_cmd::tv_compliance,
            tv_cmd::tv_compliance_set,
            tv_cmd::tv_fbr_queue,
            tv_cmd::tv_fbr_retry,
            tv_cmd::tv_narcotics_report,
            tv_cmd::tv_recall_report,
            tv_cmd::tv_reveal_report,
            tv_cmd::tv_verify,
            tv_cmd::tv_backups,
            tv_cmd::tv_restore_check,
            tv_cmd::tv_restore,
            tv_cmd::restore_from_backup,
            tv_cmd::lan_status,
            tv_cmd::lan_quarantine,
            tv_cmd::lan_pairing_start,
            tv_cmd::lan_pairing_cancel,
            tv_cmd::lan_set_listen,
            tv_cmd::lan_counter_deactivate,
            tv_cmd::lan_set_primary_address,
            tv_cmd::lan_sync_now,
            tv_cmd::lan_discover,
            tv_cmd::join_shop,
        ])
        .run(tauri::generate_context!())
        .expect("error while running TREZQORA");
}
