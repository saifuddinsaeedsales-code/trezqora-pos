import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { UserDto } from "./api";
import { ledgerFromChain } from "./deck";
import { parseOmni } from "./omnibar";
import { favorites, history, remember, toggleFavorite } from "./prefs";
import { ALL_TCODES, BRANCHES, canOpen, findTcode, setLicensedModules } from "./tcodes";

const user = (role: string, permissions: Record<string, boolean> = {}, id = 1): UserDto => ({ id, username: "u", fullName: "U", role, permissions });
const codes = (u: UserDto) => ALL_TCODES.filter((t) => canOpen(u, t)).map((t) => t.code);

const store = new Map<string, string>();
beforeEach(() => {
  (globalThis as Record<string, unknown>).localStorage = {
    getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => void store.set(k, v),
  };
});
afterEach(() => { store.clear(); delete (globalThis as Record<string, unknown>).localStorage; });

describe("T-Code directory", () => {
  it("has six branches, no TX01, and TS04 / TF04 (Capsule Round)", () => {
    expect(BRANCHES.map((b) => b.no)).toEqual(["01", "02", "03", "04", "05", "06"]);
    const all = ALL_TCODES.map((t) => t.code);
    expect(new Set(all).size).toBe(all.length);
    expect(all).toHaveLength(48); // 43 + EA-11 reports TS05, TP05, TI08, TF08, TF09
    expect(all).not.toContain("TX01");
    for (const c of ["TS04", "TF04"]) expect(all).toContain(c);
  });
  it("shows the Owner everything and each cashier only what their rights allow", () => {
    expect(codes(user("OWNER"))).toHaveLength(ALL_TCODES.length);
    expect(codes(user("CASHIER"))).toEqual(["TD02", "TD06", "TD07"]);
    expect(codes(user("CASHIER", { pos_sale: true }))).toEqual(["TS01", "TS02", "TS03", "TS04", "TS05", "TD02", "TD06", "TD07", "TF01", "TF03"]);
    expect(codes(user("CASHIER", { tx_view_sales: true }))).toEqual(["TD02", "TD06", "TD07", "TF04"]);
    expect(codes(user("CASHIER", { ti_view_stock: true }))).toEqual(["TD02", "TD03", "TD06", "TD07", "TI01", "TI02", "TI03", "TI05", "TI06", "TI07"]);
    expect(codes(user("CASHIER", { tm_grn: true }))).toEqual(["TD02", "TD06", "TD07", "TM01", "TM03"]);
    expect(codes(user("CASHIER", { tm_supplier_return: true }))).toEqual(["TD02", "TD06", "TD07", "TM04"]);
    expect(codes(user("CASHIER", { tf_khata_recovery: true }))).toEqual(["TD02", "TD06", "TD07", "TF02", "TF05", "TF09"]);
    expect(findTcode(user("CASHIER", { pos_sale: true }), "tv01")).toBeNull();
    expect(findTcode(null, "TS01")).toBeNull();
  });
  it("gives every module view its own T-Code, so removing the tab strip hides nothing", () => {
    const views = ALL_TCODES.map((t) => `${t.screen}:${t.tab}`);
    const tabs: Record<string, string[]> = {
      TS01: ["Counter sale", "Customer return"], TD01: ["Medicines", "Discounts", "Kits", "Salts", "Import"],
      TP01: ["Purchase Orders", "Suppliers", "Share queue"],
      TM01: ["Receive (GRN)", "Urgent receive", "Return to supplier", "Claims", "Write-off", "Recall"],
      TI01: ["Stock", "Expiry radar", "Blocked / recalled", "Dead stock", "Discrepancies", "Cycle count"],
      TF01: ["Blind closing", "Customer Credit recovery", "Expense", "Supplier payment", "Statements", "Shift reports"],
      TV01: ["Rights", "Compliance", "Reports", "Verifier", "Backup vault", "LAN sync", "Pharmacy profile", "Screen text", "Settings"],
      RPT: ["Invoices", "Sales report", "Supplier ageing", "Customer Credit ageing", "Stock value", "Purchases", "Refills due"],
    };
    for (const [screen, list] of Object.entries(tabs)) for (const tab of list) expect(views).toContain(`${screen}:${tab}`);
    for (const t of ALL_TCODES) expect(tabs[t.screen]).toContain(t.tab);
    for (const t of ALL_TCODES) expect(parseOmni(t.code)).toEqual({ kind: "tcode", code: t.code });
  });
  it("parses the numbered codes and no longer treats TX as one", () => {
    expect(parseOmni("ti04")).toEqual({ kind: "tcode", code: "TI04" });
    expect(parseOmni("TX01").kind).toBe("item");
    expect(parseOmni("TX").kind).toBe("item");
  });
});

describe("favorites and history", () => {
  it("are kept per user and drop TX01 and forbidden codes", () => {
    const owner = user("OWNER", {}, 1);
    const cashier = user("CASHIER", { pos_sale: true }, 2);
    store.set("trezqora.fav.2", JSON.stringify(["TX01", "TV01", "TS01"]));
    store.set("trezqora.hist.2", JSON.stringify(["TX01", "TV01", "TS03"]));
    expect(favorites(cashier)).toEqual(["TS01"]);
    expect(history(cashier)).toEqual(["TS03"]);
    expect(favorites(owner)).toEqual([]);
    expect(toggleFavorite(owner, "TV01")).toEqual(["TV01"]);
    expect(favorites(cashier)).toEqual(["TS01"]);
    expect(toggleFavorite(owner, "TV01")).toEqual([]);
  });
  it("keeps the last 10, newest first", () => {
    const owner = user("OWNER");
    for (const t of ALL_TCODES) remember(owner, t.code);
    remember(owner, "TS01");
    const h = history(owner);
    expect(h).toHaveLength(10);
    expect(h[0]).toBe("TS01");
  });
  it("survives broken or missing storage", () => {
    store.set("trezqora.fav.1", "{not json");
    expect(favorites(user("OWNER"))).toEqual([]);
    delete (globalThis as Record<string, unknown>).localStorage;
    expect(() => remember(user("OWNER"), "TS01")).not.toThrow();
  });
});

describe("ledger health", () => {
  const r = (ok: boolean, chainsChecked: number, issues: string[] = []) => ({ ok, chainsChecked, rowsChecked: 5, issues });
  it("is VERIFIED only after a real clean check", () => {
    expect(ledgerFromChain(r(true, 3), "10:00")?.ok).toBe(true);
    expect(ledgerFromChain(r(true, 0), "10:00")).toBeNull();
    expect(ledgerFromChain(r(true, 3, ["no database"]), "10:00")).toBeNull();
    expect(ledgerFromChain(r(false, 3, ["broken"]), "10:00")).toMatchObject({ ok: false, detail: "broken" });
  });
});

describe("R2-A licensed modules (navigation only; Rust enforces)", () => {
  afterEach(() => setLicensedModules(null));
  it("shows everything when the licence profile is unknown or legacy", () => {
    setLicensedModules(null);
    expect(codes(user("OWNER"))).toHaveLength(ALL_TCODES.length);
  });
  it("hides the codes of an unlicensed module and keeps reads and other modules", () => {
    setLicensedModules(["POS", "INVENTORY"]);
    const c = codes(user("OWNER"));
    for (const hidden of ["TP01", "TM01", "TF03", "TF06", "TV03"]) expect(c).not.toContain(hidden);
    for (const shown of ["TS01", "TD01", "TI04", "TI01", "TS04", "TF04", "TV04", "TV05", "TF01"]) expect(c).toContain(shown);
    expect(findTcode(user("OWNER"), "tp01")).toBeNull();
    expect(findTcode(user("OWNER"), "TS01")?.code).toBe("TS01");
  });
  it("an empty module list hides every module-bound code but never backup or the verifier", () => {
    setLicensedModules([]);
    const c = codes(user("OWNER"));
    expect(c).toContain("TV04"); expect(c).toContain("TV05"); expect(c).not.toContain("TS01");
  });
});
