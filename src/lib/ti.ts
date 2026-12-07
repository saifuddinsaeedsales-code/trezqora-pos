import { invoke } from "./invoke";

export interface StockFilter { text: string; coldOnly: boolean; lowOnly: boolean }
export interface StockRow {
  medicineId: number; productCode: string; label: string; packLabel: string; storageTemp: string; coldChain: boolean; rackLocation: string;
  regularEa: number; focEa: number; totalEa: number; boxes: number; strips: number; looseEa: number; blockedEa: number; minStockEa: number;
  lowStock: boolean; costValuePaisa: number | null;
}
export interface BatchRow {
  batchId: number; medicineId: number; label: string; batchNumber: string; expiryDate: string; daysLeft: number; isFoc: boolean;
  batchStatus: string; remainingEa: number; coldChain: boolean; costValuePaisa: number | null;
}
export interface DeadStockRow { medicineId: number; label: string; totalEa: number; lastSaleAt: string | null; costValuePaisa: number | null }
export interface Discrepancy { batchId: number; medicineId: number; label: string; batchNumber: string; cachedEa: number; movementSumEa: number }
export interface CountLine {
  itemId: number; batchId: number; medicineId: number; label: string; batchNumber: string; expiryDate: string; isFoc: boolean;
  physicalCountedEa: number | null; systemEa: number | null; varianceEa: number | null;
}
export interface CycleCount {
  id: number; countNumber: string; status: string; countedBy: number; approvedByOwnerId: number | null; createdAt: string;
  completedAt: string | null; lines: CountLine[];
}
export interface CountSummary { id: number; countNumber: string; status: string; lines: number; counted: number; createdAt: string }
export interface ApproveResult { countNumber: string; adjustments: number; netVarianceEa: number }

/** Every call is re-checked for role and permission in Rust (cost and system quantities are Owner-only). */
export const ti = {
  stock: (filter: StockFilter) => invoke<StockRow[]>("ti_stock", { filter }),
  expiry: (withinDays: 30 | 60 | 90) => invoke<BatchRow[]>("ti_expiry", { withinDays }),
  blocked: () => invoke<BatchRow[]>("ti_blocked"),
  deadStock: (days: number) => invoke<DeadStockRow[]>("ti_dead_stock", { days }),
  discrepancies: () => invoke<Discrepancy[]>("ti_discrepancies"),
  counts: () => invoke<CountSummary[]>("ti_count_list"),
  startCount: (medicineIds: number[]) => invoke<CycleCount>("ti_count_start", { medicineIds }),
  getCount: (id: number) => invoke<CycleCount>("ti_count_get", { id }),
  record: (id: number, entries: { itemId: number; physicalEa: number }[]) => invoke<CycleCount>("ti_count_record", { id, entries }),
  approve: (id: number, ownerPin: string) => invoke<ApproveResult>("ti_count_approve", { id, ownerPin }),
  refresh: (id: number) => invoke<CycleCount>("ti_count_refresh", { id }),
};

/** "1 box 5 strips 3 EA" style label for a stock row. */
export function packText(r: Pick<StockRow, "boxes" | "strips" | "looseEa">): string {
  const parts: string[] = [];
  if (r.boxes) parts.push(`${r.boxes} box`);
  if (r.strips) parts.push(`${r.strips} strip`);
  if (r.looseEa || parts.length === 0) parts.push(`${r.looseEa} EA`);
  return parts.join(" ");
}

/** Expiry band for colouring: expired, within 30, within 60, within 90 days. */
export function expiryBand(daysLeft: number): "EXPIRED" | "30" | "60" | "90" {
  if (daysLeft < 0) return "EXPIRED";
  if (daysLeft <= 30) return "30";
  if (daysLeft <= 60) return "60";
  return "90";
}

/** Typed counts for the blind sheet -> entries for Rust; blanks are skipped, anything else must be a whole number. */
export function countEntries(typed: Record<number, string>): { itemId: number; physicalEa: number }[] | null {
  const out: { itemId: number; physicalEa: number }[] = [];
  for (const [k, v] of Object.entries(typed)) {
    const t = v.trim();
    if (t === "") continue;
    if (!/^\d{1,9}$/.test(t)) return null;
    out.push({ itemId: Number(k), physicalEa: Number(t) });
  }
  return out;
}
