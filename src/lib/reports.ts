import { invoke } from "./invoke";

/** TS04 / TF04 / Dashboard read commands (Capsule Round). Rust checks every permission; money is integer paisa. */
export interface InvoiceFilter { text: string; from: string; to: string }
export interface InvoiceRow {
  invoiceNumber: string; createdAt: string; localDate: string; cashierName: string; customerName: string; paymentMode: string;
  grandTotalPaisa: number; itemsEa: number; returnedEa: number; reprints: number;
}
export interface DayRow {
  date: string; bills: number; grossPaisa: number; discountPaisa: number; taxPaisa: number; roundingPaisa: number; salesPaisa: number;
  cashPaisa: number; cardPaisa: number; bankOnlinePaisa: number; creditPaisa: number; returns: number; returnsPaisa: number; netPaisa: number;
  costPaisa: number | null; focSalesPaisa: number | null; marginPaisa: number | null;
}
export interface SalesReport { from: string; to: string; days: DayRow[]; total: DayRow; marginVisible: boolean }
/** A5: vouchers posted with no open shift, so they are in no blind closing (Owner only). */
export interface OutsideVoucher { voucherNumber: string; createdAt: string; localDate: string; voucherType: string; paymentChannel: string; amountPaisa: number }
export interface OutsideClosing { from: string; to: string; days: { date: string; count: number; totalPaisa: number }[]; vouchers: OutsideVoucher[]; totalPaisa: number }
export interface WeekDay { date: string; salesPaisa: number; expensesPaisa: number }
export interface DashboardKpis {
  today: string; billsToday: number; salesTodayPaisa: number; paidTodayPaisa: number; creditTodayPaisa: number; returnsTodayPaisa: number; week: WeekDay[];
}
export interface Challenge { machineId: string; nonce: string }
/** EA-11: ageing per supplier (Owner) or customer (tf_khata_recovery); buckets 0-30, 31-60, 61-90, over 90 days. */
export interface AgeingRow { partyId: number; partyName: string; bucketsPaisa: number[]; unmatchedPaisa: number; totalPaisa: number; balancePaisa: number }
export interface Ageing { partyType: string; asOf: string; rows: AgeingRow[]; bucketsPaisa: number[]; unmatchedPaisa: number; totalPaisa: number }
export interface OpenBill { refType: string; refNumber: string; localDate: string; ageDays: number; amountPaisa: number; openPaisa: number }
export interface PartyBills { partyType: string; partyId: number; partyName: string; asOf: string; bills: OpenBill[]; unmatchedPaisa: number; totalPaisa: number; balancePaisa: number }
/** EA-11: stock value per medicine (Owner only: cost data). */
export interface StockValueRow { medicineId: number; productCode: string; label: string; sellableEa: number; sellableCostPaisa: number; sellableMrpPaisa: number; blockedEa: number; blockedCostPaisa: number }
export interface StockValue { asOf: string; rows: StockValueRow[]; total: StockValueRow }
/** EA-11: purchases (GRNs and supplier credit notes) in shop days (Owner only). */
export interface PurchaseRow { grnNumber: string; localDate: string; supplierName: string; supplierInvoiceNo: string; paidEa: number; focEa: number; costPaisa: number }
export interface PurchaseSupplier { supplierId: number; supplierName: string; grns: number; costPaisa: number; creditNotesPaisa: number }
export interface PurchaseReport { from: string; to: string; grns: PurchaseRow[]; suppliers: PurchaseSupplier[]; costPaisa: number; creditNotesPaisa: number }
/** EA-11: refill reminders that are due (pos_sale). */
export interface RefillRow { nextRefillDate: string; daysLeft: number; patientName: string; patientPhone: string; medicineLabel: string; invoiceNumber: string; daysSupply: number }

export const reports = {
  invoices: (filter: InvoiceFilter) => invoke<InvoiceRow[]>("rpt_invoices", { filter }),
  sales: (from: string, to: string) => invoke<SalesReport>("rpt_sales", { from, to }),
  outsideClosing: (from: string, to: string) => invoke<OutsideClosing>("rpt_outside_closing", { from, to }),
  dashboard: () => invoke<DashboardKpis>("rpt_dashboard"),
  supplierAgeing: () => invoke<Ageing>("rpt_supplier_ageing"),
  customerAgeing: () => invoke<Ageing>("rpt_customer_ageing"),
  openBills: (partyType: "SUPPLIER" | "CUSTOMER", partyId: number) => invoke<PartyBills>("rpt_open_bills", { partyType, partyId }),
  stockValue: () => invoke<StockValue>("rpt_stock_value"),
  purchases: (from: string, to: string) => invoke<PurchaseReport>("rpt_purchases", { from, to }),
  refillsDue: (withinDays: number) => invoke<RefillRow[]>("rpt_refills_due", { withinDays }),
};

/** Licence and recovery commands that had no screen before (CP-01..CP-04). */
export const recovery = {
  renew: (key: string) => invoke<void>("apply_renewal", { key }),
  challenge: (purposeName: "OWNER_PIN_RESET" | "CLOCK_UNLOCK") => invoke<Challenge>("recovery_challenge", { purposeName }),
  unlockClock: (ownerPin: string, token: string) => invoke<void>("unlock_clock", { ownerPin, token }),
  resetOwnerPin: (token: string, newPin: string) => invoke<void>("reset_owner_pin", { token, newPin }),
  rehost: (recoveryCode: string, licenseKey: string) => invoke<void>("rehost_installation", { recoveryCode, licenseKey }),
  /** EA-01: this Windows user cannot open the database key (same PC): the recovery code opens and re-locks it. */
  unlockKey: (recoveryCode: string) => invoke<void>("unlock_key_with_recovery_code", { recoveryCode }),
  setCreditLimit: (id: number, limitPaisa: number) => invoke<unknown>("cust_set_limit", { id, limitPaisa }),
};

/** Paid share of the bills (whole percent, integer maths); null when there were no sales. */
export function paidPercent(paidPaisa: number, salesPaisa: number): number | null {
  if (salesPaisa <= 0) return null;
  return Math.floor((paidPaisa * 100 + Math.floor(salesPaisa / 2)) / salesPaisa);
}

/** Local `YYYY-MM-DD` of this computer (used only to pre-fill date boxes; Rust decides the shop day). */
export function localToday(d = new Date()): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

/** Report as CSV text (amounts in rupees with 2 decimals, from integer paisa). */
export function reportCsv(r: SalesReport): string {
  const rs = (p: number | null) => (p === null ? "" : `${p < 0 ? "-" : ""}${Math.trunc(Math.abs(p) / 100)}.${String(Math.abs(p) % 100).padStart(2, "0")}`);
  const head = ["Date", "Bills", "Gross", "Discount", "Tax", "Rounding", "Sales", "Cash", "Card", "Bank online", "Credit", "Returns", "Refunds", "Net"];
  if (r.marginVisible) head.push("Cost", "FOC sales", "Margin");
  const row = (d: DayRow) => {
    const v = [d.date, String(d.bills), rs(d.grossPaisa), rs(d.discountPaisa), rs(d.taxPaisa), rs(d.roundingPaisa), rs(d.salesPaisa), rs(d.cashPaisa), rs(d.cardPaisa), rs(d.bankOnlinePaisa), rs(d.creditPaisa), String(d.returns), rs(d.returnsPaisa), rs(d.netPaisa)];
    if (r.marginVisible) v.push(rs(d.costPaisa), rs(d.focSalesPaisa), rs(d.marginPaisa));
    return v.join(",");
  };
  return [head.join(","), ...r.days.map(row), row({ ...r.total, date: "TOTAL" })].join("\r\n");
}
