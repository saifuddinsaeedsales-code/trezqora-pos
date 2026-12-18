// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { mockInvoke } from "./mock";
import { ageFifo } from "./ageing";
import { ALL_TCODES } from "./tcodes";

// EA-11: supplier payments matched to GRNs and supplier ageing (Owner), Customer Credit ageing (tf_khata_recovery),
// stock value and purchases (Owner, cost data) and refills due (pos_sale). Rust decides and checks every right; the
// DEMO mock follows the same rules. Synthetic data only.
type Ageing = { rows: { bucketsPaisa: number[]; unmatchedPaisa: number; totalPaisa: number; balancePaisa: number }[]; bucketsPaisa: number[]; totalPaisa: number };

describe("FIFO matching used by the DEMO ageing (same rule as Rust ageing::fifo, EA-11)", () => {
  it("matches oldest first, moves an over-allocation on, and keeps what is paid beyond the bills as unmatched", () => {
    expect(ageFifo([[50, 0], [40, 0]], 70)).toEqual([[0, 20], 0]);
    expect(ageFifo([[100, 120], [50, 0]], 0)).toEqual([[0, 30], 0]);
    expect(ageFifo([[100, 0]], 130)).toEqual([[0], -30]);
  });
});

describe("EA-11 reports in the DEMO mock", () => {
  it("lets the Owner see ageing, stock value and purchases, and reconciles each ageing row to its balance", async () => {
    await mockInvoke("login", { username: "demo.owner", pin: "111111" });
    for (const cmd of ["rpt_supplier_ageing", "rpt_customer_ageing"]) {
      const a = (await mockInvoke(cmd, {})) as Ageing;
      for (const r of a.rows) {
        expect(r.bucketsPaisa.reduce((x, y) => x + y, 0) + r.unmatchedPaisa).toBe(r.totalPaisa);
        expect(r.totalPaisa).toBe(r.balancePaisa);
      }
      expect(a.totalPaisa).toBe(a.rows.reduce((x, r) => x + r.totalPaisa, 0));
    }
    await expect(mockInvoke("rpt_stock_value", {})).resolves.toBeTruthy();
    await expect(mockInvoke("rpt_purchases", { from: "", to: "" })).resolves.toBeTruthy();
    await expect(mockInvoke("rpt_refills_due", { withinDays: 61 })).rejects.toMatch(/0 to 60/);
    await mockInvoke("logout", {});
  });
  it("refuses cost reports and supplier ageing to a cashier, but lists refills due", async () => {
    await mockInvoke("login", { username: "demo.cashier", pin: "222222" });
    for (const cmd of ["rpt_supplier_ageing", "rpt_stock_value", "rpt_purchases", "rpt_customer_ageing"]) await expect(mockInvoke(cmd, { from: "", to: "" })).rejects.toBeTruthy();
    await expect(mockInvoke("rpt_refills_due", { withinDays: 7 })).resolves.toEqual([]);
    await mockInvoke("logout", {});
  });
});

const read = (p: string) => readFileSync(new URL(p, import.meta.url), "utf8").replace(/\r\n/g, "\n");
const lib = read("./reports.ts");
const screen = read("../screens/Reports.tsx");
describe.each([["LF", screen], ["CRLF", screen.replace(/\n/g, "\r\n")]])("Reports screen (%s)", (_eol, text) => {
  const src = text.replace(/\r\n/g, "\n");
  it("calls the EA-11 commands and offers the five report views", () => {
    for (const c of ['"rpt_supplier_ageing"', '"rpt_customer_ageing"', '"rpt_open_bills", { partyType, partyId }', '"rpt_stock_value"', '"rpt_purchases", { from, to }', '"rpt_refills_due", { withinDays }']) expect(lib).toContain(c);
    for (const t of ["Supplier ageing", "Customer Credit ageing", "Stock value", "Purchases", "Refills due"]) expect(src).toContain(`"${t}"`);
    expect(src).toContain("reports.supplierAgeing(");
    expect(src).toContain("reports.stockValue(");
    expect(src).toContain("reports.refillsDue(");
  });
});

describe("EA-11 T-Codes", () => {
  it("opens each report by its own code with the right gate", () => {
    const by = (c: string) => ALL_TCODES.find((t) => t.code === c);
    expect(by("TF08")).toMatchObject({ screen: "RPT", tab: "Supplier ageing", need: [] });
    expect(by("TF09")).toMatchObject({ screen: "RPT", tab: "Customer Credit ageing", need: ["tf_khata_recovery"] });
    expect(by("TI08")).toMatchObject({ screen: "RPT", tab: "Stock value", need: [] });
    expect(by("TP05")).toMatchObject({ screen: "RPT", tab: "Purchases", need: [] });
    expect(by("TS05")).toMatchObject({ screen: "RPT", tab: "Refills due", need: ["pos_sale"] });
  });
});
