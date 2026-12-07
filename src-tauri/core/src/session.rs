//! In-memory login session with the Ctrl+L Lock Shield. Locking keeps the user and does NOT touch any bill
//! state (the in-progress bill lives in the UI and is preserved); unlocking needs that user's PIN.
use crate::audit::Env;
use crate::auth::{self, AuthUser};
use crate::{CoreError, Result};
use rusqlite::Connection;

#[derive(Default)]
pub struct Session {
    user: Option<AuthUser>,
    locked: bool,
}

impl Session {
    pub fn new() -> Self {
        Session::default()
    }
    pub fn login(&mut self, user: AuthUser) {
        self.user = Some(user);
        self.locked = false;
    }
    pub fn logout(&mut self) {
        self.user = None;
        self.locked = false;
    }
    pub fn lock(&mut self) {
        if self.user.is_some() {
            self.locked = true;
        }
    }
    pub fn is_locked(&self) -> bool {
        self.locked
    }
    pub fn user(&self) -> Option<&AuthUser> {
        self.user.as_ref()
    }
    pub fn unlock(&mut self, conn: &Connection, env: &Env, pin: &str, now: &str) -> Result<()> {
        let id = self
            .user
            .as_ref()
            .map(|u| u.id)
            .ok_or_else(|| CoreError::Invalid("not logged in".into()))?;
        auth::verify_user_pin(conn, env, id, pin, now)?;
        self.locked = false;
        Ok(())
    }
    /// Re-reads the signed-in user's role, rights and active flag (after a permission edit or a LAN sync), so a
    /// change applies without waiting for the next login. A deactivated user is signed out.
    pub fn reload(&mut self, conn: &Connection) -> Result<()> {
        if let Some(u) = &self.user {
            match auth::reload_user(conn, u.id)? {
                Some(fresh) => self.user = Some(fresh),
                None => self.logout(),
            }
        }
        Ok(())
    }
    /// Returns the active, unlocked user or an error. Every Tauri command starts with this.
    pub fn require_user(&self) -> Result<&AuthUser> {
        match (&self.user, self.locked) {
            (Some(u), false) => Ok(u),
            (Some(_), true) => Err(CoreError::Invalid("session is locked".into())),
            _ => Err(CoreError::Invalid("not logged in".into())),
        }
    }
    pub fn require_owner(&self) -> Result<&AuthUser> {
        let u = self.require_user()?;
        if u.is_owner() {
            Ok(u)
        } else {
            Err(CoreError::Invalid("Owner access required".into()))
        }
    }
}
