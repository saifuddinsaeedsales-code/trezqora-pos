import { invoke } from "./invoke";

export const DOSAGE_FORMS = ["TABLET", "CAPSULE", "SYRUP", "INJECTION_VIAL", "INJECTION_AMP", "DRIP_IV", "DROPS", "CREAM_GEL", "INHALER", "SURGICAL", "GENERAL"] as const;
export const STORAGE_TEMPS = ["ROOM_15_25C", "COOL_8_15C", "FRIDGE_2_8C", "FREEZER_MINUS_20C"] as const;
export const LIQUID_FORMS = ["SYRUP", "DROPS"];

export interface MedicineInput {
  brandName: string;
  genericFormula: string;
  strength: string;
  manufacturer: string;
  dosageForm: string;
  storageTemp: string;
  packLabel: string;
  stripsPerBox: number;
  eaPerStrip: number;
  mlPerBottle: number;
  rackLocation: string;
  defaultSupplierId: number | null;
  minStockEa: number;
  taxBp: number;
  isControlledDrug: boolean;
}
export interface Barcode { id: number; barcode: string; label: string; packMultiplierEa: number }
export interface Medicine extends MedicineInput {
  id: number;
  productCode: string;
  eaPerBox: number;
  dedupSignature: string;
  entityVersion: number;
  isActive: boolean;
  barcodes: Barcode[];
}
export interface MedicineHit {
  id: number; productCode: string; brandName: string; genericFormula: string; strength: string; manufacturer: string;
  dosageForm: string; packLabel: string; rackLocation: string; isControlledDrug: boolean; isActive: boolean;
}
export interface DiscountInput { scopeType: string; medicineId: number | null; targetValue: string; discountBp: number; isActive: boolean }
export interface DiscountRule extends DiscountInput { id: number; entityVersion: number }
export interface KitItem { medicineId: number; qtyEa: number }
export interface Kit { id: number; kitCode: string; kitName: string; isActive: boolean; items: KitItem[] }
export interface SaltPair { id: number; saltA: string; saltB: string; severity: string; warningNote: string }
export interface RowReport { rowNo: number; ok: boolean; brandName: string; genericFormula: string; hasOpening: boolean; errors: string[] }
export interface Preview {
  fileDigest: string; totalRows: number; validRows: number; invalidRows: number; openingRows: number;
  openingQtyEa: number; openingCostPaisa: number; fileErrors: string[]; canImport: boolean; rows: RowReport[]; rowsTruncated: boolean;
}
export interface ImportResult { medicinesCreated: number; barcodesCreated: number; openingBatches: number; grnNumber: string | null; poNumber: string | null }

export const td = {
  search: (text: string, includeInactive = false) => invoke<MedicineHit[]>("td_search", { text, limit: 50, includeInactive }),
  get: (id: number) => invoke<Medicine>("td_get_medicine", { id }),
  create: (input: MedicineInput, barcodes: { barcode: string; label: string }[]) => invoke<Medicine>("td_create_medicine", { input, barcodes }),
  update: (id: number, expectedVersion: number, input: MedicineInput) => invoke<Medicine>("td_update_medicine", { id, expectedVersion, input }),
  setActive: (id: number, active: boolean) => invoke<Medicine>("td_set_medicine_active", { id, active }),
  addBarcode: (medicineId: number, barcode: string, label: string) => invoke<Medicine>("td_add_barcode", { medicineId, barcode: { barcode, label } }),
  removeBarcode: (barcodeId: number) => invoke<Medicine>("td_remove_barcode", { barcodeId }),
  listDiscounts: () => invoke<DiscountRule[]>("td_list_discounts"),
  saveDiscount: (ownerPin: string, input: DiscountInput) => invoke<DiscountRule>("td_save_discount", { ownerPin, input }),
  listKits: () => invoke<Kit[]>("td_list_kits"),
  saveKit: (input: { id: number | null; kitName: string; items: KitItem[]; isActive: boolean }) => invoke<Kit>("td_save_kit", { input }),
  listSalts: () => invoke<SaltPair[]>("td_list_salts"),
  saveSalt: (input: SaltPair) => invoke<SaltPair>("td_save_salt", { input }),
  removeSalt: (id: number) => invoke<void>("td_remove_salt", { id }),
  template: () => invoke<string>("td_import_template"),
  preview: (fileName: string, bytes: number[]) => invoke<Preview>("td_import_preview", { fileName, bytes }),
  commit: (ownerPin: string, fileName: string, bytes: number[], fileDigest: string) =>
    invoke<ImportResult>("td_import_commit", { ownerPin, fileName, bytes, fileDigest }),
};

export function emptyMedicine(): MedicineInput {
  return {
    brandName: "", genericFormula: "", strength: "", manufacturer: "", dosageForm: "TABLET", storageTemp: "ROOM_15_25C",
    packLabel: "1x10", stripsPerBox: 1, eaPerStrip: 10, mlPerBottle: 0, rackLocation: "", defaultSupplierId: null,
    minStockEa: 20, taxBp: 0, isControlledDrug: false,
  };
}

/**
 * "17.5" -> 1750 basis points, half up on the third decimal, using integer string math only (mirrors Rust
 * `parse_percent_to_bp`). Returns null for anything that is not a plain 0..100 decimal.
 */
export function percentToBp(text: string): number | null {
  const s = text.trim();
  const m = /^(\d*)(?:\.(\d*))?$/.exec(s);
  if (!s || !m || (m[1] === "" && (m[2] ?? "") === "")) return null;
  const whole = m[1] === "" ? 0 : Number.parseInt(m[1], 10);
  const frac = (m[2] ?? "").padEnd(3, "0");
  let bp = whole * 100 + Number.parseInt(frac.slice(0, 2), 10);
  if (frac.charCodeAt(2) >= 53) bp += 1; // '5'
  return Number.isSafeInteger(bp) && bp <= 10_000 ? bp : null;
}

/** 1750 -> "17.5" */
export function bpToPercent(bp: number): string {
  const s = `${Math.trunc(bp / 100)}.${String(bp % 100).padStart(2, "0")}`;
  return s.replace(/\.?0+$/, "");
}

/** Integer paisa -> "1,234.56" (display only). */
export function formatPaisa(paisa: number): string {
  const neg = paisa < 0;
  const a = Math.abs(paisa);
  const rupees = Math.trunc(a / 100).toString().replace(/\B(?=(\d{3})+(?!\d))/g, ",");
  return `${neg ? "-" : ""}${rupees}.${String(a % 100).padStart(2, "0")}`;
}

/** Client-side hint only; Rust validates again. */
export function medicineProblems(m: MedicineInput): string[] {
  const p: string[] = [];
  if (!m.brandName.trim()) p.push("Brand name is required");
  if (!m.genericFormula.trim()) p.push("Generic formula is required");
  if (!Number.isInteger(m.stripsPerBox) || m.stripsPerBox < 1) p.push("Strips per box must be a whole number ≥ 1");
  if (!Number.isInteger(m.eaPerStrip) || m.eaPerStrip < 1) p.push("EA per strip must be a whole number ≥ 1");
  if (LIQUID_FORMS.includes(m.dosageForm) && !(m.mlPerBottle > 0)) p.push(`${m.dosageForm} needs ml per bottle > 0`);
  return p;
}

export function saveTextFile(name: string, text: string) {
  const url = URL.createObjectURL(new Blob([text], { type: "text/csv;charset=utf-8" }));
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  URL.revokeObjectURL(url);
}

/** Joins detail parts with " · ", skipping empty ones, so a blank Company never leaves a stray "·". */
export function dotJoin(parts: string[]): string {
  return parts.map((p) => p.trim()).filter((p) => p !== "").join(" · ");
}
