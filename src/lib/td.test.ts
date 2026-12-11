import { describe, expect, it } from "vitest";
import { bpToPercent, dotJoin, emptyMedicine, formatPaisa, medicineProblems, percentToBp } from "./td";

describe("percentToBp (integer math, half up)", () => {
  it("whole and decimal", () => {
    expect(percentToBp("17")).toBe(1700);
    expect(percentToBp("17.5")).toBe(1750);
    expect(percentToBp("0.125")).toBe(13);
    expect(percentToBp("0.124")).toBe(12);
    expect(percentToBp(".5")).toBe(50);
    expect(percentToBp("100")).toBe(10000);
  });
  it("rejects junk and out of range", () => {
    for (const bad of ["", ".", "-1", "1e2", "abc", "100.01", "1,5"]) expect(percentToBp(bad)).toBeNull();
  });
  it("round trips for display", () => {
    expect(bpToPercent(1750)).toBe("17.5");
    expect(bpToPercent(1700)).toBe("17");
    expect(bpToPercent(5)).toBe("0.05");
    expect(bpToPercent(0)).toBe("0");
  });
});

describe("formatPaisa", () => {
  it("formats integer paisa", () => {
    expect(formatPaisa(123456)).toBe("1,234.56");
    expect(formatPaisa(5)).toBe("0.05");
    expect(formatPaisa(-150)).toBe("-1.50");
  });
});

describe("medicineProblems", () => {
  it("syrup needs ml", () => {
    const m = { ...emptyMedicine(), brandName: "Calpol", genericFormula: "Paracetamol", dosageForm: "SYRUP" };
    expect(medicineProblems(m)).toContain("SYRUP needs ml per bottle > 0");
    expect(medicineProblems({ ...m, mlPerBottle: 60 })).toEqual([]);
  });
});

describe("dotJoin (TD01 detail lines, Windows PC fix)", () => {
  it("never leaves a stray · when a part is empty", () => {
    expect(dotJoin(["Paracetamol", "TABLET", "ROOM_15_25C", ""])).toBe("Paracetamol · TABLET · ROOM_15_25C");
    expect(dotJoin(["Paracetamol", "", "1x10", "  ", "CONTROLLED"])).toBe("Paracetamol · 1x10 · CONTROLLED");
    expect(dotJoin(["", ""])).toBe("");
  });
  it("keeps every part when all are filled", () => {
    expect(dotJoin(["Paracetamol", "TABLET", "ROOM_15_25C", "GSK"])).toBe("Paracetamol · TABLET · ROOM_15_25C · GSK");
  });
});
