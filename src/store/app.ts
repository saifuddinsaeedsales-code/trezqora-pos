import { create } from "zustand";
import { api, message, type StatusDto, type Tx01Dto } from "../lib/api";
import type { CartLine } from "../lib/ts";

/** An Omni-Bar item typed on TX01 ("3*panadol"), handed to TS01 to resolve and add. */
export interface PendingItem { qty: number; query: string }

interface S {
  status: StatusDto | null;
  tx01: Tx01Dto | null;
  /** In-progress TS01 bill; survives Lock Shield because it lives in the UI store, not the session. */
  cart: CartLine[];
  pending: PendingItem[];
  screen: string;
  error: string | null;
  refresh: () => Promise<void>;
  loadTx01: () => Promise<void>;
  addLine: (qty: number, query: string) => void;
  takePending: () => PendingItem[];
  setCart: (f: (c: CartLine[]) => CartLine[]) => void;
  clearCart: () => void;
  go: (s: string) => void;
  lock: () => Promise<void>;
  logout: () => Promise<void>;
  setError: (e: string | null) => void;
}

export const useApp = create<S>((set, get) => ({
  status: null,
  tx01: null,
  cart: [],
  pending: [],
  screen: "TX01",
  error: null,
  refresh: async () => {
    try {
      set({ status: await api.status(), error: null });
    } catch (e) {
      set({ error: message(e) });
    }
  },
  loadTx01: async () => {
    try {
      set({ tx01: await api.tx01() });
    } catch (e) {
      set({ error: message(e) });
    }
  },
  addLine: (qty, query) => set((s) => ({ pending: [...s.pending, { qty, query }], screen: "TS01" })),
  takePending: () => {
    const p = get().pending;
    if (p.length) set({ pending: [] });
    return p;
  },
  setCart: (f) => set((s) => ({ cart: f(s.cart) })),
  clearCart: () => set({ cart: [] }),
  go: (screen) => set({ screen }),
  lock: async () => {
    await api.lock();
    await get().refresh();
  },
  logout: async () => {
    await api.logout();
    set({ cart: [], pending: [], screen: "TX01", tx01: null });
    await get().refresh();
  },
  setError: (error) => set({ error }),
}));
