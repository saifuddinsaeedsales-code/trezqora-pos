import { invoke } from "./invoke";

/** Pakistani notes and coins (rupees) accepted in the blind cash count; must match Rust `shift::DENOMINATIONS`. */
export const DENOMINATIONS = [5000, 1000, 500, 100, 50, 20, 10, 5, 2, 1] as const;
export const VOUCHER_CHANNELS = ["CASH", "BANK_ONLINE", "CHEQUE"] as const;

export interface CloseInput {
  denominations: Record<string, number>; declaredCreditPaisa: number; declaredExpensesPaisa: number;
  declaredCardPaisa: number; declaredBankOnlinePaisa: number;
}
export interface CloseResult {
  shiftId: number; closedAt: string; declaredCashPaisa: number; declaredCreditPaisa: number; declaredExpensesPaisa: number;
  declaredCardPaisa: number; declaredBankOnlinePaisa: number; headHash: string; anchorsRecorded: number;
}
export interface ChannelVariance { channel: string; declaredPaisa: number; expectedPaisa: number; variancePaisa: number; status: "SHORT" | "EXCESS" | "BALANCED" }
export interface ShiftReport {
  shiftId: number; cashierId: number; cashierName: string; openedAt: string; closedAt: string; openingFloatPaisa: number;
  cashDenominationsJson: string; channels: ChannelVariance[]; rowHash: string;
}
export interface ShiftSummary { id: number; counterId: number; cashierName: string; openedAt: string; closedAt: string | null; status: string }
export interface VoucherInput {
  kind: "CRV" | "SPV" | "EXPENSE"; partyId: number | null; expenseCategory: string; paymentChannel: string; amountPaisa: number; notes: string;
  /** M1: the Owner PIN approving a non-Owner's CASH expense (Rust ignores it otherwise). */
  ownerPin?: string;
}
/** M1: the core's refusal when a cash expense is more than the open shift's expected cash (it never names an amount). */
export const DRAWER_REFUSAL = "expense is more than the cash in the drawer";
/** M1: the screen asks for the Owner PIN only where Rust requires it: a CASH expense posted by a non-Owner. */
export function expenseNeedsPin(kind: VoucherInput["kind"], channel: string, isOwner: boolean): boolean {
  return kind === "EXPENSE" && channel === "CASH" && !isOwner;
}
export interface Voucher {
  id: number; voucherNumber: string; voucherType: string; partyId: number | null; partyName: string; expenseCategory: string;
  paymentChannel: string; amountPaisa: number; notes: string; shiftId: number | null; createdAt: string;
}
export interface StatementRow { id: number; refType: string; refNumber: string; debitPaisa: number; creditPaisa: number; runningBalancePaisa: number; createdAt: string }
export interface Statement { partyType: string; partyId: number; partyName: string; rows: StatementRow[]; closingBalancePaisa: number; cachedBalancePaisa: number }

/** Every call is re-checked for role, permission, shift and posting lock in Rust. */
export const tf = {
  close: (input: CloseInput) => invoke<CloseResult>("shift_close", { input }),
  /** EA-09: the Owner closes a cashier's open shift on this counter (Owner PIN and reason; Rust checks and logs it). */
  forceClose: (shiftId: number, input: CloseInput, reason: string, ownerPin: string) =>
    invoke<CloseResult>("shift_force_close", { shiftId, input, reason, ownerPin }),
  report: (shiftId: number) => invoke<ShiftReport>("shift_report", { shiftId }),
  shifts: () => invoke<ShiftSummary[]>("shift_list", { limit: 50 }),
  post: (input: VoucherInput) => invoke<Voucher>("fin_post_voucher", { input }),
  vouchers: () => invoke<Voucher[]>("fin_vouchers", { limit: 100 }),
  statement: (partyType: "CUSTOMER" | "SUPPLIER", partyId: number) => invoke<Statement>("fin_statement", { partyType, partyId }),
};

/** Piece counts typed per note -> the map Rust expects (blank or zero dropped). Null when a count is not a whole number. */
export function toDenominations(counts: Record<string, string>): Record<string, number> | null {
  const out: Record<string, number> = {};
  for (const d of DENOMINATIONS) {
    const t = (counts[String(d)] ?? "").trim();
    if (t === "") continue;
    if (!/^\d{1,7}$/.test(t)) return null;
    const n = Number(t);
    if (n > 0) out[String(d)] = n;
  }
  return out;
}

/** Cash counted, in paisa (shown to the cashier as they count; it is their own declaration, not the expected total). */
export function countedPaisa(d: Record<string, number>): number {
  return Object.entries(d).reduce((a, [k, n]) => a + Number(k) * 100 * n, 0);
}

export const statusColor = (s: string) => (s === "SHORT" ? "text-red-700" : s === "EXCESS" ? "text-amber-700" : "text-green-700");
