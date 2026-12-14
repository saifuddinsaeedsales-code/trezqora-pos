import { invoke } from "./invoke";
import type { SaltPair } from "./td";

export const CHANNELS = ["CASH", "CARD", "BANK_ONLINE", "CREDIT"] as const;
export type Channel = (typeof CHANNELS)[number];
export const REFUND_MODES = ["CASH", "BANK_ONLINE", "CREDIT_ADJUST"] as const;

export interface Shift { id: number; cashierId: number; openedAt: string; openingFloatPaisa: number }
export interface ScanHit { medicineId: number; qtyEa: number }
export interface SaleLineInput { medicineId: number; qtyEa: number; dosePattern: string; durationCode: string; verify: string[] }
export interface PaymentInput { channel: string; amountPaisa: number }
export interface PatientInput { name: string; idPhone: string; doctor: string; prescriptionRef: string }
export interface SaleInput {
  customerId: number | null; lines: SaleLineInput[]; payments: PaymentInput[]; patient: PatientInput; refillPhone: string;
  /** EA-07: one id per bill; Rust refuses a second post with the same id (no double sale). */
  requestId?: string;
}
export interface QuoteLine {
  lineNo: number; medicineId: number; label: string; qtyEa: number; grossPaisa: number; discountPaisa: number; taxPaisa: number;
  lineTotalPaisa: number; verifyNeeded: number; daysSupply: number; schedule: string; controlled: boolean; coldChain: boolean;
}
export interface Quote {
  lines: QuoteLine[]; subtotalPaisa: number; discountTotalPaisa: number; taxTotalPaisa: number; roundingDiffPaisa: number;
  grandTotalPaisa: number; needsPatient: boolean; verifyRequired: boolean; coldChain: string[]; saltAdvisories: SaltPair[];
}
export interface SaleResult {
  invoiceId: number; invoiceNumber: string; grandTotalPaisa: number; roundingDiffPaisa: number; qrPayload: string; createdAt: string;
  refillsRegistered: number; refillSkipped: boolean;
}
export interface DoseResult { daysSupply: number; qtyEa: number; totalMl: number; scheduleEn: string; scheduleRomanUr: string }
export interface HeldBill { id: number; holdCode: string; customerId: number | null; cartJson: string; createdAt: string }
export interface Customer {
  id: number; customerCode: string; name: string; phone: string; cnic: string; creditLimitPaisa: number; currentBalancePaisa: number;
  isActive: boolean;
}
export interface ReceiptLine { text: string; bold: boolean; center: boolean }
export interface Receipt { invoiceNumber: string; widthChars: number; lines: ReceiptLine[]; qr: string }
export interface InvoiceItem {
  salesItemId: number; medicineId: number; label: string; soldEa: number; returnedEa: number; lineTotalPaisa: number; refundedPaisa: number;
}
export interface InvoiceView {
  invoiceId: number; invoiceNumber: string; createdAt: string; customerId: number | null; customerName: string; paymentMode: string;
  grandTotalPaisa: number; roundingDiffPaisa: number; cashierId: number; items: InvoiceItem[];
}
export interface CustomerReturnInput { invoiceRef: string; lines: { salesItemId: number; returnedEa: number }[]; refundMode: string; ownerPin: string }
export interface CustomerReturnResult {
  returnId: number; returnNumber: string; invoiceNumber: string; refundAmountPaisa: number; refundMode: string; fullReturn: boolean;
}

/** Every call is re-checked for role, permission, shift and posting lock in Rust. */
export const ts = {
  shift: () => invoke<Shift | null>("shift_current"),
  openShift: (openingFloatPaisa: number) => invoke<Shift>("shift_open", { openingFloatPaisa }),
  scan: (code: string) => invoke<ScanHit[]>("pos_scan", { code }),
  quote: (input: SaleInput) => invoke<Quote>("pos_quote", { input }),
  dose: (medicineId: number, pattern: string, duration: string) => invoke<DoseResult>("pos_dose", { medicineId, pattern, duration }),
  post: (input: SaleInput) => invoke<SaleResult>("pos_post", { input }),
  reprint: (invoiceNumber: string) => invoke<Receipt>("pos_reprint", { invoiceNumber }),
  hold: (customerId: number | null, cartJson: string) => invoke<HeldBill>("pos_hold", { customerId, cartJson }),
  held: () => invoke<HeldBill[]>("pos_held_list"),
  recall: (id: number) => invoke<HeldBill>("pos_recall", { id }),
  lineCancel: (medicineId: number, qtyEa: number) => invoke<void>("pos_line_cancel", { medicineId, qtyEa }),
  customers: (text: string) => invoke<Customer[]>("cust_search", { text }),
  createCustomer: (input: { name: string; phone: string; cnic: string; creditLimitPaisa: number }) => invoke<Customer>("cust_create", { input }),
  lookupInvoice: (invoiceRef: string) => invoke<InvoiceView>("cret_lookup", { invoiceRef }),
  postReturn: (input: CustomerReturnInput) => invoke<CustomerReturnResult>("cret_post", { input }),
};

/** One bill line as the cashier edits it (kept in the UI store so it survives the Lock Shield). */
export interface CartLine {
  key: number; medicineId: number; label: string; qtyEa: number; dosePattern: string; durationCode: string; verify: string[];
  /** Shown on the bill table only; bills held before these existed do not carry them. */
  formula?: string; form?: string;
}

/** What one EA of a dosage form is, for the Unit column. */
export function unitName(form: string | undefined): string {
  if (!form) return "EA";
  if (/TABLET/.test(form)) return "Tablet";
  if (/CAPSULE/.test(form)) return "Capsule";
  if (/SYRUP|SUSPENSION|DROPS|SOLUTION|LIQUID/.test(form)) return "Bottle";
  if (/VIAL/.test(form)) return "Vial";
  if (/AMPOULE|AMPULE/.test(form)) return "Ampoule";
  return "EA";
}

/**
 * EA-22: F8 / Clear bill. Each line is removed only after Rust has written its LINE_CANCELLED_F8 audit row (one at a
 * time, in order). Returns the keys of the logged lines; a line whose logging failed stays on the bill and `error`
 * says why.
 */
export async function cancelLogged(
  lines: CartLine[], log: (medicineId: number, qtyEa: number) => Promise<void>,
): Promise<{ removed: Set<number>; error: string }> {
  const removed = new Set<number>();
  for (const l of lines) {
    try {
      await log(l.medicineId, l.qtyEa);
      removed.add(l.key);
    } catch (e) {
      const why = typeof e === "string" ? e : e instanceof Error ? e.message : "unexpected error";
      return { removed, error: `Line not removed: the removal could not be recorded in the audit log (${why}).` };
    }
  }
  return { removed, error: "" };
}

/** EA-07: a fresh id for one bill's post (random, never reused for another bill). */
export const newRequestId = (): string => crypto.randomUUID();

export const emptyPatient = (): PatientInput => ({ name: "", idPhone: "", doctor: "", prescriptionRef: "" });

export function toSaleInput(
  cart: CartLine[], customerId: number | null, payments: PaymentInput[], patient: PatientInput, refillPhone: string,
): SaleInput {
  return {
    customerId,
    lines: cart.map((l) => ({ medicineId: l.medicineId, qtyEa: l.qtyEa, dosePattern: l.dosePattern, durationCode: l.durationCode, verify: l.verify })),
    payments: payments.filter((p) => p.amountPaisa > 0),
    patient,
    refillPhone,
  };
}

/**
 * Payments for the bill: the typed non-cash legs, and CASH takes whatever is left (never negative).
 * Returns null when the typed legs already exceed the total.
 */
export function fillPayments(total: number, legs: Partial<Record<Channel, number>>): PaymentInput[] | null {
  const other = (["CARD", "BANK_ONLINE", "CREDIT"] as const).reduce((a, c) => a + (legs[c] ?? 0), 0);
  if (other > total) return null;
  const out: PaymentInput[] = [];
  if (total - other > 0) out.push({ channel: "CASH", amountPaisa: total - other });
  for (const c of ["CARD", "BANK_ONLINE", "CREDIT"] as const) if ((legs[c] ?? 0) > 0) out.push({ channel: c, amountPaisa: legs[c] ?? 0 });
  return out;
}

/** Change due to the customer for the cash leg; null when the tendered cash is short. */
export function changeDue(cashLeg: number, tendered: number): number | null {
  return tendered >= cashLeg ? tendered - cashLeg : null;
}

/** Red-Light Guard: which part of the screen a Rust error points at ("Line 3: ...", "Payment: ...", "Patient: ..."). */
export function errorTarget(msg: string): { kind: "line"; index: number } | { kind: "payment" | "patient" | "customer" | "general" } {
  const m = /^Line (\d+):/.exec(msg);
  if (m) return { kind: "line", index: Number(m[1]) - 1 };
  if (msg.startsWith("Payment:")) return { kind: "payment" };
  if (msg.startsWith("Patient:")) return { kind: "patient" };
  if (msg.startsWith("Customer:")) return { kind: "customer" };
  return { kind: "general" };
}

/** Text typed in the scan box: digits-only barcodes and KIT codes fire immediately (no Enter). */
export function looksLikeCode(s: string): boolean {
  return /^\d{8,14}$/.test(s.trim()) || /^KIT-\d{4,}$/i.test(s.trim());
}

/** Refund modes the rules allow for this invoice: a CREDIT invoice goes back to the Credit Account only (Audit Fix Round). */
export function refundModesFor(inv: Pick<InvoiceView, "paymentMode" | "customerId">): string[] {
  if (inv.paymentMode === "CREDIT") return ["CREDIT_ADJUST"];
  return REFUND_MODES.filter((m) => m !== "CREDIT_ADJUST" || inv.customerId);
}

