import { invoke } from "./invoke";
import type { CartLine, Customer, SaleLineInput } from "./ts";

/**
 * CP-30: crash-safe open bill. The core keeps one draft per counter PC and user in the encrypted database; it is
 * never a posting (no stock, number, ledger, Customer Credit, cash, report or FBR change) and holds no payment,
 * approval or patient details. Posting or holding the bill deletes it in the same transaction.
 */
export interface DraftInput { customerId: number | null; lines: SaleLineInput[]; cartJson: string }
export interface DraftStatus { status: "NONE" | "OK" | "CORRUPT"; updatedAt: string; lines: number }
export interface Resumed { draft: DraftInput; changes: string[]; oldTotalPaisa: number | null; newTotalPaisa: number | null }

export const draftApi = {
  save: (draft: DraftInput) => invoke<void>("pos_draft_save", { draft }),
  status: () => invoke<DraftStatus>("pos_draft_status"),
  resume: () => invoke<Resumed>("pos_draft_resume"),
  discard: () => invoke<void>("pos_draft_discard"),
};

/** What the screen keeps beside the lines: the table rows (labels) and the chosen customer. Opaque to the core. */
interface ScreenPart { v: 1; cart: CartLine[]; customer: Customer | null }

/** The draft for the bill on screen; null = empty bill (deletes the draft). */
export function toDraft(cart: CartLine[], customer: Customer | null): DraftInput | null {
  if (!cart.length) return null;
  const part: ScreenPart = { v: 1, cart, customer };
  return {
    customerId: customer?.id ?? null,
    lines: cart.map((l) => ({ medicineId: l.medicineId, qtyEa: l.qtyEa, dosePattern: l.dosePattern, durationCode: l.durationCode, verify: l.verify })),
    cartJson: JSON.stringify(part),
  };
}

/**
 * The bill to put back on screen. The core's lines are the truth (medicine, quantity, dose); the screen part only
 * adds labels, and only where it still matches line for line. A customer is offered back only if the ids agree.
 */
export function fromResumed(r: Resumed, nextKey: () => number): { cart: CartLine[]; customer: Customer | null } {
  let part: Partial<ScreenPart> = {};
  try {
    const p: unknown = JSON.parse(r.draft.cartJson || "null");
    if (p && typeof p === "object" && !Array.isArray(p)) part = p as Partial<ScreenPart>;
  } catch {
    part = {};
  }
  const shown = Array.isArray(part.cart) ? part.cart : [];
  const cart = r.draft.lines.map((l, i): CartLine => {
    const s = shown[i];
    const same = s && typeof s === "object" && s.medicineId === l.medicineId;
    return {
      key: nextKey(),
      medicineId: l.medicineId,
      label: same && typeof s.label === "string" ? s.label : `Medicine #${l.medicineId}`,
      formula: same && typeof s.formula === "string" ? s.formula : undefined,
      form: same && typeof s.form === "string" ? s.form : undefined,
      qtyEa: l.qtyEa,
      dosePattern: l.dosePattern,
      durationCode: l.durationCode,
      verify: [...l.verify],
    };
  });
  const c = part.customer;
  const customer = r.draft.customerId !== null && c && typeof c === "object" && c.id === r.draft.customerId ? c : null;
  return { cart, customer };
}

/**
 * Saves run one at a time, newest wins: a change made while a save is in flight is saved right after it.
 * Errors are ignored here (the core re-checks everything at posting); billing never waits on a failed save.
 */
export function createDraftQueue(send: (d: DraftInput | null) => Promise<void>) {
  let queued: { d: DraftInput | null } | null = null;
  let running: Promise<void> | null = null;
  const pump = async () => {
    while (queued) {
      const { d } = queued;
      queued = null;
      try {
        await send(d);
      } catch {
        /* a failed save never blocks billing */
      }
    }
    running = null;
  };
  return {
    push(d: DraftInput | null) {
      queued = { d };
      if (!running) running = pump();
    },
    /** Resolves once every queued save has reached the core; post and hold wait for it so no stale save lands after. */
    flush(): Promise<void> {
      return running ?? Promise.resolve();
    },
  };
}

export const draftQueue = createDraftQueue((d) => (d ? draftApi.save(d) : draftApi.discard()));

/** The counter screen's note for a resumed bill, shown until it is posted, held or cleared. */
export function resumedText(changes: string[]): string {
  if (!changes.length) return "Nothing changed since it was saved. Take payment as usual.";
  return `Changed since it was saved, check with the customer before payment: ${changes.join("; ")}.`;
}
