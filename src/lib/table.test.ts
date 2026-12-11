import { describe, expect, it } from "vitest";
import { csvCell, filterRows, paisaPlain, sortRows, toCsv, totals, type Column } from "./table";

interface R { no: string; who: string; lines: number; total: number }
const rows: R[] = [
  { no: "INV-000010", who: "Ali", lines: 2, total: 12550 },
  { no: "INV-000002", who: "=HYPERLINK(\"http://x\")", lines: 1, total: -300 },
  { no: "INV-000003", who: "Sara Khan", lines: 5, total: 100 },
];
const cols: Column<R>[] = [
  { key: "no", label: "Invoice", value: (r) => r.no },
  { key: "who", label: "Customer", value: (r) => r.who },
  { key: "lines", label: "Lines", value: (r) => r.lines, kind: "int", total: true },
  { key: "total", label: "Total", value: (r) => r.total, kind: "paisa", total: true },
];

describe("shared list: filter, sort, totals (SAP-grade item 5)", () => {
  it("filters on every word, case-insensitive, across the shown cells", () => {
    expect(filterRows(rows, cols, "sara").map((r) => r.no)).toEqual(["INV-000003"]);
    expect(filterRows(rows, cols, "inv 125.50").map((r) => r.no)).toEqual(["INV-000010"]);
    expect(filterRows(rows, cols, "  ")).toBe(rows);
    expect(filterRows(rows, cols, "nobody")).toEqual([]);
  });
  it("sorts numbers as numbers and text naturally, both ways, without changing the input", () => {
    expect(sortRows(rows, cols, { key: "total", dir: "asc" }).map((r) => r.total)).toEqual([-300, 100, 12550]);
    expect(sortRows(rows, cols, { key: "total", dir: "desc" }).map((r) => r.total)).toEqual([12550, 100, -300]);
    expect(sortRows(rows, cols, { key: "no", dir: "asc" }).map((r) => r.no)).toEqual(["INV-000002", "INV-000003", "INV-000010"]);
    expect(rows[0].no).toBe("INV-000010");
    expect(sortRows(rows, cols, null)).toBe(rows);
  });
  it("totals are exact integer sums of the rows given (the filtered rows)", () => {
    expect(totals(rows, cols)).toEqual({ lines: 8, total: 12350 });
    expect(totals(filterRows(rows, cols, "sara"), cols)).toEqual({ lines: 5, total: 100 });
    expect(paisaPlain(12350)).toBe("123.50");
    expect(paisaPlain(-5)).toBe("-0.05");
  });
});

describe("CSV export blocks formula injection", () => {
  it("prefixes text that a spreadsheet would run, and keeps our own numbers", () => {
    for (const bad of ["=1+1", "+1", "-2+3", "@SUM(A1)", "\tx", "\rx", "  =cmd"]) {
      expect(csvCell(bad).replace(/^"/, "").startsWith("'")).toBe(true);
    }
    expect(csvCell("-12.50", "paisa")).toBe("-12.50");
    expect(csvCell("-3", "int")).toBe("-3");
    expect(csvCell("-3")).toBe("'-3"); // text that only looks like a number is still neutralised
    expect(csvCell("-1+1", "paisa")).toBe("'-1+1"); // not one of our numbers
    expect(csvCell('a,"b"')).toBe('"a,""b"""');
    expect(csvCell("Ali")).toBe("Ali");
  });
  it("exports exactly the given rows plus a TOTAL line", () => {
    const csv = toCsv(rows, cols).split("\r\n");
    expect(csv[0]).toBe("Invoice,Customer,Lines,Total");
    expect(csv[1]).toBe("INV-000010,Ali,2,125.50");
    expect(csv[2]).toBe(`INV-000002,"'=HYPERLINK(""http://x"")",1,-3.00`);
    expect(csv[4]).toBe("TOTAL,,8,123.50");
    expect(csv.length).toBe(5);
  });
});
