//! Role and permission re-checks used by every Stage 3+ service function (the UI is never trusted).
//! The Owner holds every right; a cashier needs the named flag from `permissions_json`.
use crate::app::CoreContext;
use crate::auth::{AuthUser, Permissions};
use crate::{CoreError, Result};

pub fn owner(u: &AuthUser, what: &str) -> Result<()> {
    if u.is_owner() {
        Ok(())
    } else {
        Err(CoreError::Forbidden(format!("{what} is Owner-only")))
    }
}

pub fn has(u: &AuthUser, flag: fn(&Permissions) -> bool, name: &str) -> Result<()> {
    if u.is_owner() || flag(&u.permissions) {
        Ok(())
    } else {
        Err(CoreError::Forbidden(format!("needs the {name} permission")))
    }
}

/// Permission check plus the posting lock (clock lock / expired license blocks every write).
pub fn write(ctx: &CoreContext, u: &AuthUser, flag: fn(&Permissions) -> bool, name: &str) -> Result<()> {
    has(u, flag, name)?;
    ctx.ensure_posting_allowed()
}

/// Permission check, then the licensed module (R2-A), then the posting lock. The module check comes before any
/// input validation, so a missing module is always reported as such.
pub fn write_in(
    ctx: &CoreContext,
    u: &AuthUser,
    module: crate::entitlement::Module,
    flag: fn(&Permissions) -> bool,
    name: &str,
) -> Result<()> {
    has(u, flag, name)?;
    ctx.ensure_module(module)?;
    ctx.ensure_posting_allowed()
}

pub fn owner_write_in(ctx: &CoreContext, u: &AuthUser, module: crate::entitlement::Module, what: &str) -> Result<()> {
    owner(u, what)?;
    ctx.ensure_module(module)?;
    ctx.ensure_posting_allowed()
}

pub fn owner_write(ctx: &CoreContext, u: &AuthUser, what: &str) -> Result<()> {
    owner(u, what)?;
    ctx.ensure_posting_allowed()
}

pub fn tp_create_po(p: &Permissions) -> bool {
    p.tp_create_po
}
pub fn tm_grn(p: &Permissions) -> bool {
    p.tm_grn
}
pub fn tm_supplier_return(p: &Permissions) -> bool {
    p.tm_supplier_return
}
pub fn ti_view_stock(p: &Permissions) -> bool {
    p.ti_view_stock
}
