//! TREZQORA core engine. No UI or Tauri dependencies, so everything here is unit-testable.
//! Money is integer paisa, percentages basis points, timestamps UTC `YYYY-MM-DD HH:MM:SS`.
#![forbid(unsafe_code)]

pub mod ageing;
pub mod anchor;
pub mod app;
pub mod audit;
pub mod auth;
pub mod backup;
pub mod backup_sched;
pub mod bookreports;
pub mod chain;
pub mod clock;
pub mod crypto;
pub mod customers;
pub mod custret;
pub mod db;
pub mod discount;
pub mod docflow;
pub mod dose;
pub mod drafts;
pub mod drug;
pub mod entitlement;
pub mod error;
pub mod expiry;
pub mod finance;
pub mod grn;
pub mod guard;
pub mod ids;
pub mod importer;
pub mod index;
pub mod inventory;
pub mod keyprotect;
pub mod keyring;
pub mod kits;
pub mod lan;
pub mod ledger;
pub mod license;
pub mod machine;
pub mod migrations;
pub mod money;
pub mod pdf;
pub mod perms;
pub mod po;
pub mod pos;
pub mod print;
pub mod receipt;
pub mod recovery;
pub mod reports;
pub mod restore;
pub mod returns;
pub mod session;
pub mod settings;
pub mod shift;
pub mod signed;
pub mod stock;
pub mod suppliers;
pub mod sync;
pub mod td;
pub(crate) mod test_seams;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_audit;
#[cfg(test)]
mod tests_backup_missing;
#[cfg(test)]
mod tests_capsule;
#[cfg(test)]
mod tests_dayfix;
#[cfg(test)]
mod tests_dbverify;
#[cfg(test)]
mod tests_docflow;
#[cfg(test)]
mod tests_drafts;
#[cfg(test)]
mod tests_e2e;
#[cfg(test)]
mod tests_ea01_dpapi;
#[cfg(test)]
mod tests_ea03_chain_health;
#[cfg(test)]
mod tests_ea04_poison;
#[cfg(test)]
mod tests_ea05_durable;
#[cfg(test)]
mod tests_ea06_stream;
#[cfg(test)]
mod tests_ea07_idempotency;
#[cfg(test)]
mod tests_ea08_09_shift_control;
#[cfg(test)]
mod tests_ea10_supplier_invoice;
#[cfg(test)]
mod tests_ea11_reports;
#[cfg(test)]
mod tests_ea12_batch_hold;
#[cfg(test)]
mod tests_ea16_sync_folder;
#[cfg(test)]
mod tests_ea18_ct_eq;
#[cfg(test)]
mod tests_ea19_newer_db;
#[cfg(test)]
mod tests_ea20_rollback;
#[cfg(test)]
mod tests_ea24_near_expiry;
#[cfg(test)]
mod tests_ea30_prelogin_restore;
#[cfg(test)]
mod tests_ea33_pin_alert;
#[cfg(test)]
mod tests_ea35_mrp_warning;
#[cfg(test)]
mod tests_ea36_interrupted_restore;
#[cfg(test)]
mod tests_ea37_parity;
#[cfg(test)]
mod tests_f1_self_return;
#[cfg(test)]
mod tests_f2_urgent;
#[cfg(test)]
mod tests_f3_reprint;
#[cfg(test)]
mod tests_f4_supplier_return;
#[cfg(test)]
mod tests_f5_tax_mode;
#[cfg(test)]
mod tests_f8_triggers;
#[cfg(test)]
mod tests_fbr_gate;
#[cfg(test)]
mod tests_localtime;
#[cfg(test)]
mod tests_m1_expense;
#[cfg(test)]
mod tests_m2_clock;
#[cfg(test)]
mod tests_m3_restore;
#[cfg(test)]
mod tests_m4_audit;
#[cfg(test)]
mod tests_new_pc_restore;
#[cfg(test)]
mod tests_perf_scale;
#[cfg(test)]
mod tests_r0;
#[cfg(test)]
mod tests_r2a;
#[cfg(test)]
mod tests_reconcile;
#[cfg(test)]
mod tests_seed;
#[cfg(test)]
mod tests_stage2;
#[cfg(test)]
mod tests_stage3;
#[cfg(test)]
mod tests_stage4;
#[cfg(test)]
mod tests_stage5;
#[cfg(test)]
mod tests_stage6;
#[cfg(test)]
mod tests_ui_profile;
pub mod tv;
pub mod units;
pub mod util;
#[cfg(any(test, feature = "vendor"))]
pub mod vendor;
pub mod verifier;

pub use error::{CoreError, Result};
