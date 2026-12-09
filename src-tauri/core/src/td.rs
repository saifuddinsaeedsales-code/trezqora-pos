//! TD01 service layer used by the Tauri commands. Every function re-checks the signed-in user's role here, in
//! Rust (the UI is never trusted), refuses writes while postings are blocked (clock lock / expired license),
//! and keeps the in-memory medicine index in sync after each write.
//!
//! Role rules: any signed-in user may search and read master data (the POS needs it; no cost is exposed here).
//! Every write, the discount matrix and the importer are Owner-only; the discount matrix and the import commit
//! also need the Owner PIN (audit-logged).
use crate::app::CoreContext;
use crate::auth::AuthUser;
use crate::discount::{self, AppliedDiscount, DiscountInput, DiscountRule};
use crate::drug::{self, Medicine, MedicineHit, MedicineInput};
use crate::expiry::local_today;
use crate::importer::{self, ImportResult, Preview};
use crate::index::{MedicineIndex, MedicineSummary};
use crate::kits::{self, Kit, KitInput, KitItem, SaltPair};
use crate::units::{Pack, PackQty};
use crate::{CoreError, Result};
use serde::{Deserialize, Serialize};

fn owner_only(u: &AuthUser, what: &str) -> Result<()> {
    if u.is_owner() {
        Ok(())
    } else {
        Err(CoreError::Forbidden(format!("{what} is Owner-only")))
    }
}

fn owner_write(ctx: &CoreContext, u: &AuthUser, what: &str) -> Result<()> {
    owner_only(u, what)?;
    ctx.ensure_module(crate::entitlement::Module::Inventory)?;
    ctx.ensure_posting_allowed()
}

pub fn search(ctx: &CoreContext, u: &AuthUser, text: &str, limit: i64, include_inactive: bool) -> Result<Vec<MedicineHit>> {
    drug::search_medicines(&ctx.conn, text, limit, include_inactive && u.is_owner())
}

pub fn get(ctx: &CoreContext, u: &AuthUser, id: i64) -> Result<Medicine> {
    let m = drug::get_medicine(&ctx.conn, id)?;
    if !m.is_active && !u.is_owner() {
        return Err(CoreError::Invalid("medicine not found".into()));
    }
    Ok(m)
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct NewBarcode {
    pub barcode: String,
    #[serde(default = "unit")]
    pub label: String,
}
fn unit() -> String {
    "UNIT".into()
}

pub fn create(ctx: &CoreContext, u: &AuthUser, input: &MedicineInput, barcodes: &[NewBarcode], now: &str) -> Result<Medicine> {
    owner_write(ctx, u, "adding medicines")?;
    let bcs: Vec<(String, String)> = barcodes.iter().map(|b| (b.barcode.clone(), b.label.clone())).collect();
    let m = drug::create_medicine(&ctx.conn, &ctx.env, u.id, input, &bcs, now)?;
    ctx.index.refresh_medicine(&ctx.conn, m.id)?;
    Ok(m)
}

pub fn update(ctx: &CoreContext, u: &AuthUser, id: i64, expected_version: i64, input: &MedicineInput, now: &str) -> Result<Medicine> {
    owner_write(ctx, u, "editing medicines")?;
    let m = drug::update_medicine(&ctx.conn, &ctx.env, u.id, id, expected_version, input, now)?;
    ctx.index.refresh_medicine(&ctx.conn, id)?;
    Ok(m)
}

pub fn set_active(ctx: &CoreContext, u: &AuthUser, id: i64, active: bool, now: &str) -> Result<Medicine> {
    owner_write(ctx, u, "activating or deactivating medicines")?;
    let m = drug::set_medicine_active(&ctx.conn, &ctx.env, u.id, id, active, now)?;
    ctx.index.refresh_medicine(&ctx.conn, id)?;
    Ok(m)
}

pub fn add_barcode(ctx: &CoreContext, u: &AuthUser, medicine_id: i64, b: &NewBarcode, now: &str) -> Result<Medicine> {
    owner_write(ctx, u, "editing barcodes")?;
    let m = drug::add_barcode(&ctx.conn, &ctx.env, u.id, medicine_id, &b.barcode, &b.label, now)?;
    ctx.index.refresh_medicine(&ctx.conn, medicine_id)?;
    Ok(m)
}

pub fn remove_barcode(ctx: &CoreContext, u: &AuthUser, barcode_id: i64, now: &str) -> Result<Medicine> {
    owner_write(ctx, u, "editing barcodes")?;
    let m = drug::remove_barcode(&ctx.conn, &ctx.env, u.id, barcode_id, now)?;
    ctx.index.refresh_medicine(&ctx.conn, m.id)?;
    Ok(m)
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BarcodeHit {
    pub medicine_id: i64,
    pub product_code: String,
    pub brand_name: String,
    pub pack_multiplier_ea: i64,
}

/// Sub-millisecond barcode lookup from the in-memory index (any signed-in user).
pub fn lookup_barcode(index: &MedicineIndex, _u: &AuthUser, barcode: &str) -> Option<BarcodeHit> {
    let (mid, mult) = index.lookup_barcode(barcode.trim())?;
    let MedicineSummary {
        product_code, brand_name, ..
    } = index.get(mid)?;
    Some(BarcodeHit {
        medicine_id: mid,
        product_code,
        brand_name,
        pack_multiplier_ea: mult,
    })
}

/// EA -> boxes/strips/loose EA for a medicine (exact; see `units`).
pub fn pack_breakdown(ctx: &CoreContext, u: &AuthUser, medicine_id: i64, ea: i64) -> Result<PackQty> {
    let m = get(ctx, u, medicine_id)?;
    Pack::new(m.input.strips_per_box, m.input.ea_per_strip)?.split_ea(ea)
}

pub fn list_discounts(ctx: &CoreContext, u: &AuthUser) -> Result<Vec<DiscountRule>> {
    owner_only(u, "the discount matrix")?;
    discount::list_rules(&ctx.conn)
}

pub fn save_discount(ctx: &CoreContext, u: &AuthUser, owner_pin: &str, input: &DiscountInput, now: &str) -> Result<DiscountRule> {
    owner_write(ctx, u, "the discount matrix")?;
    discount::save_rule(&ctx.conn, &ctx.env, u.id, owner_pin, input, now)
}

pub fn resolve_discount(ctx: &CoreContext, _u: &AuthUser, medicine_id: i64) -> Result<Option<AppliedDiscount>> {
    discount::resolve(&ctx.conn, medicine_id)
}

pub fn list_kits(ctx: &CoreContext, _u: &AuthUser) -> Result<Vec<Kit>> {
    kits::list_kits(&ctx.conn)
}

pub fn save_kit(ctx: &CoreContext, u: &AuthUser, input: &KitInput, now: &str) -> Result<Kit> {
    owner_write(ctx, u, "editing kits")?;
    kits::save_kit(&ctx.conn, &ctx.env, u.id, input, now)
}

pub fn expand_kit(ctx: &CoreContext, _u: &AuthUser, kit_code: &str) -> Result<Vec<KitItem>> {
    kits::expand_kit(&ctx.conn, kit_code)
}

pub fn list_salts(ctx: &CoreContext, _u: &AuthUser) -> Result<Vec<SaltPair>> {
    kits::list_salt_pairs(&ctx.conn)
}

pub fn save_salt(ctx: &CoreContext, u: &AuthUser, input: &SaltPair, now: &str) -> Result<SaltPair> {
    owner_write(ctx, u, "editing salt interactions")?;
    kits::save_salt_pair(&ctx.conn, &ctx.env, u.id, input, now)
}

pub fn remove_salt(ctx: &CoreContext, u: &AuthUser, id: i64, now: &str) -> Result<()> {
    owner_write(ctx, u, "editing salt interactions")?;
    kits::remove_salt_pair(&ctx.conn, &ctx.env, u.id, id, now)
}

pub fn salt_advisories(ctx: &CoreContext, _u: &AuthUser, medicine_ids: &[i64]) -> Result<Vec<SaltPair>> {
    kits::salt_advisories(&ctx.conn, medicine_ids)
}

pub fn import_template(u: &AuthUser) -> Result<String> {
    owner_only(u, "the bulk importer")?;
    Ok(importer::template_csv())
}

pub fn import_preview(ctx: &CoreContext, u: &AuthUser, file_name: &str, bytes: &[u8], now: &str) -> Result<Preview> {
    owner_only(u, "the bulk importer")?;
    importer::preview(&ctx.conn, file_name, bytes, &local_today(&ctx.conn, now)?)
}

pub fn import_commit(
    ctx: &mut CoreContext,
    u: &AuthUser,
    owner_pin: &str,
    file_name: &str,
    bytes: &[u8],
    expected_digest: &str,
    now: &str,
) -> Result<ImportResult> {
    owner_write(ctx, u, "the bulk importer")?;
    let today = local_today(&ctx.conn, now)?;
    let req = importer::CommitRequest {
        owner_id: u.id,
        owner_pin,
        file_name,
        bytes,
        expected_digest,
        today_local: &today,
    };
    let r = importer::commit(&ctx.conn, &ctx.env, &req, now)?;
    ctx.index = MedicineIndex::load(&ctx.conn)?;
    Ok(r)
}
