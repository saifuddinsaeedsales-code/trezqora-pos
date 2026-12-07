//! TREZQORA desktop shell. Thin by design: every rule lives in `trezqora-core` (unit-tested without a UI).
//! Every command re-checks the session on the Rust side; the UI is never trusted.
mod commands;
mod os;
mod state;

use state::AppState;
use tauri::Manager;

pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let paths = state::resolve_paths(app.handle())?;
            app.manage(AppState::new(paths));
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
            commands::recovery_challenge,
            commands::reset_owner_pin,
            commands::unlock_clock,
            commands::apply_renewal,
            commands::rehost_installation,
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
            commands::grn_get,
            commands::ret_post,
            commands::claims_list,
            commands::claim_settle,
            commands::stock_batches,
            commands::stock_write_off,
            commands::recall_record,
            commands::recall_radar,
            commands::shift_current,
            commands::shift_open,
            commands::pos_scan,
            commands::pos_quote,
            commands::pos_dose,
            commands::pos_post,
            commands::pos_reprint,
            commands::pos_hold,
            commands::pos_held_list,
            commands::pos_recall,
            commands::pos_line_cancel,
            commands::cust_search,
            commands::cust_create,
            commands::cust_set_limit,
            commands::cret_lookup,
            commands::cret_post,
            commands::shift_close,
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
        ])
        .run(tauri::generate_context!())
        .expect("error while running TREZQORA");
}
