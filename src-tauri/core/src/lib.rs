//! TREZQORA core engine. No UI or Tauri dependencies, so everything here is unit-testable.
//! Money is integer paisa, percentages basis points, timestamps UTC `YYYY-MM-DD HH:MM:SS`.
#![forbid(unsafe_code)]

pub mod anchor;
pub mod app;
pub mod audit;
pub mod auth;
pub mod backup;
pub mod chain;
pub mod clock;
pub mod crypto;
pub mod db;
pub mod discount;
pub mod drug;
pub mod error;
pub mod expiry;
pub mod ids;
pub mod importer;
pub mod index;
pub mod keyring;
pub mod kits;
pub mod license;
pub mod machine;
pub mod migrations;
pub mod money;
pub mod recovery;
pub mod session;
pub mod signed;
pub mod stock;
pub mod td;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_stage2;
pub mod units;
pub mod util;
#[cfg(any(test, feature = "vendor"))]
pub mod vendor;

pub use error::{CoreError, Result};
