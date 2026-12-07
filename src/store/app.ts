import { create } from "zustand";
import { api, message, type StatusDto, type Tx01Dto } from "../lib/api";

export interface CartLine { id: number; qty: number; query: string }

interface S {
  status: StatusDto | null;
  tx01: Tx01Dto | null;
  /** In-progress bill; survives Lock Shield because it lives in the UI store, not the session. */
  cart: CartLine[];
  screen: string;
  error: string | null;
  refresh: () => Promise<void>;
  loadTx01: () => Promise<void>;
  addLine: (qty: number, query: string) => void;
  clearCart: () => void;
  go: (s: string) => void;
  lock: () => Promise<void>;
  logout: () => Promise<void>;
  setError: (e: string | null) => void;
}

let seq = 1;
export const useApp = create<S>((set, get) => ({
  status: null,
  tx01: null,
  cart: [],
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
  addLine: (qty, query) => set((s) => ({ cart: [...s.cart, { id: seq++, qty, query }] })),
  clearCart: () => set({ cart: [] }),
  go: (screen) => set({ screen }),
  lock: async () => {
    await api.lock();
    await get().refresh();
  },
  logout: async () => {
    await api.logout();
    set({ cart: [], screen: "TX01", tx01: null });
    await get().refresh();
  },
  setError: (error) => set({ error }),
}));
