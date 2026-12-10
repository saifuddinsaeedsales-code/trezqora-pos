import { create } from "zustand";
import { mergeLiveStatus } from "../lib/clockPoll";
import { profileApi, type PharmacyProfile } from "../lib/profile";
import { setLicensedModules } from "../lib/tcodes";
import { setShopTimezone } from "../lib/shopday";
import { api, message, type StatusDto, type Tx01Dto } from "../lib/api";
import type { CartLine, Shift } from "../lib/ts";
import { ts } from "../lib/ts";
import type { Customer } from "../lib/ts";
import { draftApi, draftQueue } from "../lib/draft";

/** The front page (Command Deck); every other `screen` value is a T-Code or the owner panel. */
export const HOME = "HOME";
export const OWNER_PANEL = "OWNER";

export interface Leave { labels: string[]; signOut: boolean; run: () => void }
/** Result of the last real ledger check in this session; null = not checked. */
export interface LedgerCheck { ok: boolean; at: string; chains: number; rows: number; detail: string }

/** An Omni-Bar item ("3*panadol"), handed to TS01 to resolve and add. */
export interface PendingItem { qty: number; query: string }

/** CP-30: what changed since a resumed bill was saved, shown on the counter screen before payment. */
export interface ResumedNote { changes: string[]; oldTotalPaisa: number | null; newTotalPaisa: number | null; customer: Customer | null }

interface S {
  status: StatusDto | null;
  tx01: Tx01Dto | null;
  /** In-progress TS01 bill; survives Lock Shield because it lives in the UI store, not the session. */
  cart: CartLine[];
  pending: PendingItem[];
  screen: string;
  /** Changes on every navigation so a screen reopens on the tab its T-Code names. */
  navKey: number;
  /** The counter-sale form is on screen. */
  onCounter: boolean;
  setOnCounter: (v: boolean) => void;
  leave: Leave | null;
  askLeave: (l: Leave | null) => void;
  /** undefined = not loaded yet, null = no open shift, "error" = could not be read. */
  shift: Shift | null | undefined | "error";
  loadShift: () => Promise<void>;
  /** Which home view is showing: the front page or the dashboard. */
  homeTab: "front" | "dashboard";
  setHomeTab: (t: "front" | "dashboard") => void;
  /** The pharmacy's own details; null until loaded (the header then shows the role). */
  profile: PharmacyProfile | null;
  loadProfile: () => Promise<void>;
  ledger: LedgerCheck | null;
  setLedger: (l: LedgerCheck | null) => void;
  error: string | null;
  refresh: () => Promise<void>;
  /** M2: re-reads only the clock/licence/posting flags; never clears the user, an error or any screen state. */
  pollStatus: () => Promise<void>;
  loadTx01: () => Promise<void>;
  addLine: (qty: number, query: string, open?: boolean) => void;
  takePending: () => PendingItem[];
  setCart: (f: (c: CartLine[]) => CartLine[]) => void;
  /** CP-30: the user id whose "Resume bill / Discard" question is settled; the bill is auto-saved only then. */
  draftGate: number | null;
  setDraftGate: (id: number | null) => void;
  resumed: ResumedNote | null;
  setResumed: (r: ResumedNote | null) => void;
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
  screen: HOME,
  navKey: 0,
  onCounter: false,
  setOnCounter: (onCounter) => set({ onCounter }),
  leave: null,
  askLeave: (leave) => set({ leave }),
  shift: undefined,
  loadShift: async () => {
    try {
      set({ shift: await ts.shift() });
    } catch {
      set({ shift: "error" });
    }
  },
  homeTab: "front",
  setHomeTab: (homeTab) => set({ homeTab }),
  profile: null,
  loadProfile: async () => {
    try {
      set({ profile: await profileApi.get() });
    } catch {
      set({ profile: null });
    }
  },
  ledger: null,
  setLedger: (ledger) => set({ ledger }),
  error: null,
  refresh: async () => {
    try {
      const status = await api.status();
      setLicensedModules(status.entitlements?.modules);
      setShopTimezone(status.shopTimezone);
      set(status.user ? { status, error: null } : { status, error: null, ledger: null, shift: undefined, tx01: null, profile: null, homeTab: "front", draftGate: null, resumed: null });
    } catch (e) {
      set({ error: message(e) });
    }
  },
  pollStatus: async () => {
    try {
      const fresh = await api.status();
      const next = mergeLiveStatus(get().status, fresh);
      if (next !== get().status) set({ status: next });
    } catch {
      // A failed background read keeps the last known status; the next poll tries again.
    }
  },
  loadTx01: async () => {
    try {
      set({ tx01: await api.tx01() });
    } catch (e) {
      set({ error: message(e) });
    }
  },
  addLine: (qty, query, open = true) => set((s) => ({ pending: [...s.pending, { qty, query }], ...(open ? { screen: "TS01", navKey: s.navKey + 1, leave: null } : {}) })),
  takePending: () => {
    const p = get().pending;
    if (p.length) set({ pending: [] });
    return p;
  },
  setCart: (f) => set((s) => ({ cart: f(s.cart) })),
  draftGate: null,
  setDraftGate: (draftGate) => set({ draftGate }),
  resumed: null,
  setResumed: (resumed) => set({ resumed }),
  clearCart: () => set({ cart: [] }),
  go: (screen) => set((s) => ({ screen, navKey: s.navKey + 1, leave: null })),
  lock: async () => {
    await api.lock();
    await get().refresh();
  },
  logout: async () => {
    // Signing out discards the bill (the leave dialog says so), so its CP-30 draft goes too; an unsettled draft stays.
    const { status, draftGate } = get();
    await draftQueue.flush();
    if (status?.user && draftGate === status.user.id) await draftApi.discard().catch(() => undefined);
    await api.logout();
    set({ draftGate: null, resumed: null, cart: [], pending: [], screen: HOME, homeTab: "front", profile: null, tx01: null, leave: null, ledger: null, shift: undefined });
    await get().refresh();
  },
  setError: (error) => set({ error }),
}));
