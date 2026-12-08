import type { ChainHealthDto } from "./api";
import type { LedgerCheck } from "../store/app";

/** A ledger check counts as VERIFIED only when it really checked chains and reported no issue. */
export function ledgerFromChain(r: ChainHealthDto, at: string): LedgerCheck | null {
  if (!r.ok) return { ok: false, at, chains: r.chainsChecked, rows: r.rowsChecked, detail: r.issues.join("; ") };
  if (r.chainsChecked < 1 || r.issues.length) return null;
  return { ok: true, at, chains: r.chainsChecked, rows: r.rowsChecked, detail: "" };
}

export const clockText = (d = new Date()) => d.toTimeString().slice(0, 5);
