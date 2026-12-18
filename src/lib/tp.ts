import { invoke } from "./invoke";

// ---- Suppliers ----
export interface SupplierInput { name: string; whatsappPhone: string; address: string; isActive: boolean }
export interface Supplier extends SupplierInput { id: number; supplierCode: string; currentBalancePaisa: number; entityVersion: number }

// ---- Purchase orders (TP01) ----
export interface PoLineInput { medicineId: number; orderedEa: number; expectedFocEa: number; expectedCostPerEaPaisa: number }
export interface PoInput { supplierId: number; items: PoLineInput[] }
export interface PoLine {
  id: number; medicineId: number; productCode: string; brandName: string; strength: string; storageTemp: string; eaPerBox: number;
  orderedEa: number; expectedFocEa: number; receivedEa: number; receivedFocEa: number; expectedCostPerEaPaisa: number;
}
export interface Po {
  id: number; poNumber: string; supplierId: number; supplierName: string; poType: string; status: string; createdBy: number;
  approvedBy: number | null; approvedAt: string | null; pdfPath: string; cancelReason: string; createdAt: string;
  expectedTotalPaisa: number; items: PoLine[];
}
export interface ShareInfo { poNumber: string; waUrl: string; pdfPath: string }
export interface PendingShare { jobId: number; poId: number; poNumber: string; attempts: number; lastError: string }
export interface AutoPoResult { created: Po[]; skippedNoSupplier: string[] }

// ---- Receiving (TM01) ----
export interface GrnLineInput {
  poItemId: number; batchNumber: string; expiry: string; drapSerial: string; receivedEa: number; receivedFocEa: number;
  costPerEaPaisa: number; mrpPerEaPaisa: number;
}
export interface GrnInput { poId: number; supplierInvoiceNo: string; lines: GrnLineInput[] }
export interface UrgentLineInput extends Omit<GrnLineInput, "poItemId"> { medicineId: number }
/** `ownerPin`: F2, needed when the receiver is not the Owner (Rust checks it). */
export interface UrgentInput { supplierId: number; supplierInvoiceNo: string; lines: UrgentLineInput[]; ownerPin: string }
export interface GrnResult {
  grnId: number; grnNumber: string; poNumber: string; poStatus: string; totalCostPaisa: number; batchIds: number[]; coldChainItems: string[];
}
export interface GrnBatch {
  batchId: number; medicineId: number; brandName: string; batchNumber: string; expiryDate: string; isFoc: boolean; batchStatus: string;
  initialEa: number; remainingEa: number; costPerEaPaisa: number;
}
export interface GrnView {
  grnId: number; grnNumber: string; supplierId: number; supplierName: string; poNumber: string; createdAt: string; totalCostPaisa: number;
  batches: GrnBatch[];
}
export interface ReturnResult { returnId: number; gatePassNumber: string; supplierId: number; totalPaidCostPaisa: number; paidEa: number; focEa: number }
export interface Claim {
  returnId: number; gatePassNumber: string; supplierId: number; supplierName: string; totalPaidCostPaisa: number; claimStatus: string;
  settledCreditPaisa: number;
}
export interface SettlementInput { returnId: number; settlementType: "CREDIT_NOTE" | "REPLACEMENT"; creditAmountPaisa: number; replacementGrnId: number | null; notes: string }
export interface StockBatch {
  batchId: number; batchNumber: string; expiryDate: string; isFoc: boolean; batchStatus: string; remainingEa: number; costPerEaPaisa: number;
  grnNumber: string;
}
export interface WriteOffResult { writeoffNumber: string; costValuePaisa: number }
export interface RecallInput { recallRef: string; medicineId: number; batchNumber: string; reason: string }
export interface RecalledBatch {
  batchId: number; medicineId: number; brandName: string; batchNumber: string; expiryDate: string; isFoc: boolean; remainingEa: number;
  recallRef: string;
}

/** Every call is re-checked for role, permission and posting lock in Rust. */
export const tp = {
  suppliers: (includeInactive = false) => invoke<Supplier[]>("sup_list", { includeInactive }),
  createSupplier: (input: SupplierInput) => invoke<Supplier>("sup_create", { input }),
  updateSupplier: (id: number, expectedVersion: number, input: SupplierInput) => invoke<Supplier>("sup_update", { id, expectedVersion, input }),
  list: (status: string | null = null) => invoke<Po[]>("po_list", { status }),
  create: (input: PoInput) => invoke<Po>("po_create", { input }),
  update: (id: number, input: PoInput) => invoke<Po>("po_update", { id, input }),
  approve: (id: number, ownerPin: string) => invoke<Po>("po_approve", { id, ownerPin }),
  cancel: (id: number, reason: string) => invoke<Po>("po_cancel", { id, reason }),
  autoGenerate: () => invoke<AutoPoResult>("po_auto_generate"),
  share: (id: number) => invoke<ShareInfo>("po_share", { id }),
  pendingShares: () => invoke<PendingShare[]>("po_pending_shares"),
};

/** EA-10: the refusal Rust (and the mock) give for a supplier invoice number already on a GRN of the same supplier. */
export function isRepeatInvoiceError(msg: string): boolean {
  return msg.includes("the Owner PIN can accept the repeat");
}

export const tm = {
  /** EA-10: `invoiceOverridePin` = the Owner PIN that accepts a repeated supplier invoice number (only after a refusal). */
  post: (input: GrnInput, invoiceOverridePin = "") => invoke<GrnResult>("grn_post", { input, invoiceOverridePin }),
  postUrgent: (input: UrgentInput, invoiceOverridePin = "") => invoke<GrnResult>("grn_post_urgent", { input, invoiceOverridePin }),
  /** EA-35: warnings for an MRP far from the medicine's last batch (never blocks the GRN). */
  mrpCheck: (lines: { medicineId: number; mrpPerEaPaisa: number }[]) => invoke<string[]>("grn_mrp_check", { lines }),
  get: (number: string) => invoke<GrnView>("grn_get", { number }),
  returnToSupplier: (grnNumber: string, lines: { batchId: number; returnedEa: number }[], ownerPin = "") => invoke<ReturnResult>("ret_post", { grnNumber, lines, ownerPin }),
  claims: (pendingOnly: boolean) => invoke<Claim[]>("claims_list", { pendingOnly }),
  settle: (input: SettlementInput) => invoke<number>("claim_settle", { input }),
  batches: (medicineId: number) => invoke<StockBatch[]>("stock_batches", { medicineId }),
  writeOff: (ownerPin: string, input: { batchId: number; qtyEa: number; reason: string }) => invoke<WriteOffResult>("stock_write_off", { ownerPin, input }),
  recordRecall: (input: RecallInput) => invoke<RecalledBatch[]>("recall_record", { input }),
  radar: () => invoke<RecalledBatch[]>("recall_radar"),
  /** EA-12: Owner puts a batch on hold (QUARANTINE, never sold) or releases it; Owner PIN + reason, audit-logged in Rust. */
  holdBatch: (ownerPin: string, batchId: number, reason: string, hold: boolean) => invoke<void>("batch_hold", { ownerPin, batchId, reason, hold }),
  /** EA-12: Owner releases a DRAP recall that was withdrawn; Owner PIN + reason, audit-logged in Rust. */
  releaseRecall: (ownerPin: string, recallRef: string, reason: string) => invoke<RecalledBatch[]>("recall_release", { ownerPin, recallRef, reason }),
};

/**
 * "12.5" / "1,234.56" -> integer paisa using string math only (no floats in money paths). Null for anything that is
 * not a plain non-negative amount with at most 2 decimals.
 */
export function rupeesToPaisa(text: string): number | null {
  const s = text.trim().replace(/,/g, "");
  const m = /^(\d*)(?:\.(\d{0,2}))?$/.exec(s);
  if (!s || !m || (m[1] === "" && (m[2] ?? "") === "")) return null;
  const whole = m[1] === "" ? 0 : Number.parseInt(m[1], 10);
  const paisa = whole * 100 + Number.parseInt((m[2] ?? "").padEnd(2, "0"), 10);
  return Number.isSafeInteger(paisa) ? paisa : null;
}

/** Whole boxes + loose EA -> EA. Null when either part is not a non-negative whole number. */
export function toEa(boxes: string, loose: string, eaPerBox: number): number | null {
  const b = boxes.trim() === "" ? 0 : Number(boxes);
  const l = loose.trim() === "" ? 0 : Number(loose);
  if (!Number.isInteger(b) || !Number.isInteger(l) || b < 0 || l < 0 || eaPerBox < 1) return null;
  const ea = b * eaPerBox + l;
  return Number.isSafeInteger(ea) ? ea : null;
}

/** 25 EA with 10 per box -> "2 box + 5". Display only. */
export function eaLabel(ea: number, eaPerBox: number): string {
  if (eaPerBox <= 1) return `${ea} EA`;
  const b = Math.trunc(ea / eaPerBox);
  const l = ea % eaPerBox;
  return b && l ? `${b} box + ${l}` : b ? `${b} box` : `${l} EA`;
}

/** Client hint for expiry text; Rust parses and validates again. Accepts MM/YY, MM/YYYY, YYYY-MM-DD. */
export function expiryLooksValid(s: string): boolean {
  const t = s.trim();
  let m = /^(\d{2})\/(\d{2}|\d{4})$/.exec(t);
  if (m) return Number(m[1]) >= 1 && Number(m[1]) <= 12;
  m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(t);
  return !!m && Number(m[2]) >= 1 && Number(m[2]) <= 12 && Number(m[3]) >= 1 && Number(m[3]) <= 31;
}

/** Remaining receivable on a PO line (paid and FOC are capped separately). */
export function openQty(l: PoLine): { paid: number; foc: number } {
  return { paid: Math.max(0, l.orderedEa - l.receivedEa), foc: Math.max(0, l.expectedFocEa - l.receivedFocEa) };
}

export const isColdChain = (storageTemp: string) => storageTemp === "FRIDGE_2_8C" || storageTemp === "FREEZER_MINUS_20C";
