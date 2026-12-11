import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const src = (p: string) => readFileSync(new URL(`../screens/${p}`, import.meta.url), "utf8");

// SAP-grade item 5: the main lists and reports share one filter, sort, totals and CSV export (DataTable), whose CSV
// goes through the formula-injection guard in lib/table.ts and only holds the rows Rust returned for this user.
describe("main lists use the shared list (item 5)", () => {
  it("TS04 invoices, TI01 stock radar and the TI01 batch lists render through DataTable", () => {
    expect(src("Reports.tsx")).toMatch(/<DataTable[\s\S]*name="invoices"/);
    const ti = src("Ti01.tsx");
    expect(ti).toMatch(/<DataTable[\s\S]*name="stock"/);
    expect(ti).toMatch(/<DataTable[\s\S]*name=\{?`?batches/);
  });
  it("DataTable exports with the guarded CSV writer and never asks Rust for more rows", () => {
    const dt = src("DataTable.tsx");
    expect(dt).toContain("toCsv(shown, columns)");
    expect(dt).not.toMatch(/from "\.\.\/lib\/(api|ti|reports|ts)"/);
  });
});
