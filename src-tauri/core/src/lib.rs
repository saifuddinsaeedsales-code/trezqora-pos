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
pub mod error;
pub mod ids;
pub mod index;
pub mod keyring;
pub mod license;
pub mod machine;
pub mod migrations;
pub mod recovery;
pub mod session;
pub mod signed;
#[cfg(test)]
mod tests;
pub mod util;
#[cfg(any(test, feature = "vendor"))]
pub mod vendor;

pub use error::{CoreError, Result};
