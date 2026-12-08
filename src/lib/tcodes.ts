import type { UserDto } from "./api";

/**
 * The T-Code directory: each code is a way into an existing screen (and tab). Visibility mirrors the permission
 * checks the screens already make; Rust re-checks every command, so this is navigation only.
 * TS04 (invoice list) and TF04 (sales/margin/tax reports) are not listed: no screen or command exists for them.
 */
export type ScreenId = "TS01" | "TD01" | "TP01" | "TM01" | "TI01" | "TF01" | "TV01";
export interface TCode {
  code: string; label: string; screen: ScreenId; tab: string; intent?: "new" | "held" | "supplier";
  /** Any one of these rights; "ALL" = every signed-in user; empty = Owner only. */
  need: readonly string[] | "ALL";
}
export interface Branch { no: string; title: string; items: TCode[] }

export const BRANCHES: Branch[] = [
  { no: "01", title: "COUNTER SALES", items: [
    { code: "TS01", label: "Counter POS Billing", screen: "TS01", tab: "Counter sale", need: ["pos_sale"] },
    { code: "TS02", label: "Held / Parked Bills", screen: "TS01", tab: "Counter sale", intent: "held", need: ["pos_sale"] },
    { code: "TS03", label: "Customer Return & Credit Reversal", screen: "TS01", tab: "Customer return", need: ["pos_sale", "pos_return"] },
  ] },
  { no: "02", title: "DRUG MASTER", items: [
    { code: "TD01", label: "Create / Edit Medicine", screen: "TD01", tab: "Medicines", intent: "new", need: [] },
    { code: "TD02", label: "Medicine & Salt Catalog", screen: "TD01", tab: "Medicines", need: "ALL" },
    { code: "TD03", label: "Controlled & DRAP Recall Guard", screen: "TM01", tab: "Recall", need: ["ti_view_stock"] },
    { code: "TD04", label: "Bulk CSV Import (new items)", screen: "TD01", tab: "Import", need: [] },
  ] },
  { no: "03", title: "PROCUREMENT", items: [
    { code: "TP01", label: "Create Purchase Order", screen: "TP01", tab: "Purchase Orders", intent: "new", need: ["tp_create_po"] },
    { code: "TP02", label: "Purchase Orders List", screen: "TP01", tab: "Purchase Orders", need: ["tp_create_po"] },
    { code: "TM01", label: "Post Supplier GRN (+ FOC)", screen: "TM01", tab: "Receive (GRN)", need: ["tm_grn", "tm_supplier_return"] },
    { code: "TM02", label: "Supplier Ledger & GRN History", screen: "TF01", tab: "Statements", intent: "supplier", need: [] },
  ] },
  { no: "04", title: "INVENTORY & EXPIRY", items: [
    { code: "TI01", label: "Live Batch & FEFO Stock", screen: "TI01", tab: "Stock", need: ["ti_view_stock"] },
    { code: "TI02", label: "Expiring <30/60/90d", screen: "TI01", tab: "Expiry radar", need: ["ti_view_stock"] },
    { code: "TI03", label: "Blind Cycle Count", screen: "TI01", tab: "Cycle count", need: ["ti_view_stock"] },
    { code: "TI04", label: "Expiry / Damage Write-Off", screen: "TM01", tab: "Write-off", need: [] },
  ] },
  { no: "05", title: "FINANCE & CLOSING", items: [
    { code: "TF01", label: "Blind 5-Channel Shift Closing", screen: "TF01", tab: "Blind closing", need: ["pos_sale", "pos_return"] },
    { code: "TF02", label: "Customer Credit Accounts", screen: "TF01", tab: "Statements", need: ["tf_khata_recovery"] },
    { code: "TF03", label: "Party Ledger & Vouchers", screen: "TF01", tab: "Expense", need: ["pos_sale", "tf_khata_recovery"] },
  ] },
  { no: "06", title: "GOVERNANCE & SYNC", items: [
    { code: "TV01", label: "Owner & User RBAC", screen: "TV01", tab: "Rights", need: [] },
    { code: "TV02", label: "FBR Queue & Tax Switches", screen: "TV01", tab: "Compliance", need: [] },
    { code: "TV03", label: "LAN Counter Sync & Quarantine", screen: "TV01", tab: "LAN sync", need: [] },
    { code: "TV04", label: "Encrypted Backup & Chain Verifier", screen: "TV01", tab: "Backup vault", need: [] },
  ] },
];

export const ALL_TCODES: TCode[] = BRANCHES.flatMap((b) => b.items);

export function hasRight(user: UserDto | null | undefined, ...flags: string[]): boolean {
  return !!user && (user.role === "OWNER" || flags.some((f) => !!user.permissions?.[f]));
}

export function canOpen(user: UserDto | null | undefined, t: TCode): boolean {
  return !!user && (t.need === "ALL" || hasRight(user, ...t.need));
}

/** The entry for a code this user may open, else null (unknown, retired and forbidden codes look the same). */
export function findTcode(user: UserDto | null | undefined, code: string): TCode | null {
  const t = ALL_TCODES.find((x) => x.code === code.toUpperCase());
  return t && canOpen(user, t) ? t : null;
}
