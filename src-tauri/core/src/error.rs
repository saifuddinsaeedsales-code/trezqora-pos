use std::fmt;

/// Every failure the core can report. User-facing messages never contain secrets.
#[derive(Debug)]
pub enum CoreError {
    Db(rusqlite::Error),
    Io(std::io::Error),
    Json(serde_json::Error),
    Crypto(String),
    Invalid(String),
    /// Wrong DB key or not a TREZQORA database.
    WrongKey,
    /// The machine's hardware no longer matches the key wrap / license.
    HardwareMismatch,
    /// EA-01: this Windows user cannot open the key (Windows reinstalled, profile reset): the recovery code opens it.
    KeyLocked,
    License(crate::license::LicenseError),
    Auth(crate::auth::AuthError),
    /// Postings are blocked (clock lock or license expired); read-only still works.
    PostingBlocked(String),
    /// Duplicate hard-block (Blueprint 4 TD01): the same normalized medicine already exists.
    Duplicate {
        existing_code: String,
    },
    /// The signed-in user's role or permission does not allow this action (re-checked in Rust).
    Forbidden(String),
}

pub type Result<T> = std::result::Result<T, CoreError>;

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CoreError::Db(e) => write!(f, "database error: {e}"),
            CoreError::Io(e) => write!(f, "file error: {e}"),
            CoreError::Json(e) => write!(f, "data format error: {e}"),
            CoreError::Crypto(m) => write!(f, "security error: {m}"),
            CoreError::Invalid(m) => write!(f, "{m}"),
            CoreError::WrongKey => write!(f, "database cannot be opened with this key"),
            CoreError::HardwareMismatch => write!(f, "this computer does not match the one this installation was created on"),
            CoreError::KeyLocked => write!(f, "this Windows user cannot open the database key; enter your recovery code"),
            CoreError::License(e) => write!(f, "license: {e}"),
            CoreError::Auth(e) => write!(f, "{e}"),
            CoreError::PostingBlocked(m) => write!(f, "posting blocked: {m}"),
            CoreError::Duplicate { existing_code } => write!(f, "duplicate blocked: this medicine already exists as {existing_code}"),
            CoreError::Forbidden(m) => write!(f, "not allowed: {m}"),
        }
    }
}

impl std::error::Error for CoreError {}

impl From<rusqlite::Error> for CoreError {
    fn from(e: rusqlite::Error) -> Self {
        CoreError::Db(e)
    }
}
impl From<std::io::Error> for CoreError {
    fn from(e: std::io::Error) -> Self {
        CoreError::Io(e)
    }
}
impl From<serde_json::Error> for CoreError {
    fn from(e: serde_json::Error) -> Self {
        CoreError::Json(e)
    }
}
impl From<crate::license::LicenseError> for CoreError {
    fn from(e: crate::license::LicenseError) -> Self {
        CoreError::License(e)
    }
}
impl From<crate::auth::AuthError> for CoreError {
    fn from(e: crate::auth::AuthError) -> Self {
        CoreError::Auth(e)
    }
}
