import { describe, expect, it } from "vitest";
import { localToday, paidPercent, reportCsv, type SalesReport } from "./reports";

const day = { date: "2026-12-08", bills: 2, grossPaisa: 3000, discountPaisa: 0, taxPaisa: 0, roundingPaisa: 0, salesPaisa: 3000, cashPaisa: 2000, cardPaisa: 400, bankOnlinePaisa: 0, creditPaisa: 600, returns: 1, returnsPaisa: 400, netPaisa: 2600, costPaisa: 1300, focSalesPaisa: 0, marginPaisa: 1300 };

describe("reports helpers (integer paisa)", () => {
  it("paid percent rounds half up without floats and handles no sales", () => {
    expect(paidPercent(2400, 3000)).toBe(80);
    expect(paidPercent(1, 3)).toBe(33);
    expect(paidPercent(2, 3)).toBe(67);
    expect(paidPercent(0, 0)).toBeNull();
  });
  it("CSV has margin columns only when visible, and exact rupee text", () => {
    const owner: SalesReport = { from: "2026-12-08", to: "2026-12-08", days: [day], total: day, marginVisible: true };
    const csv = reportCsv(owner).split("\r\n");
    expect(csv[0]).toContain("Margin");
    expect(csv[1]).toBe("2026-12-08,2,30.00,0.00,0.00,0.00,30.00,20.00,4.00,0.00,6.00,1,4.00,26.00,13.00,0.00,13.00");
    const viewer = reportCsv({ ...owner, marginVisible: false, days: [{ ...day, costPaisa: null, marginPaisa: null, focSalesPaisa: null }] });
    expect(viewer).not.toContain("Margin");
  });
  it("local date text", () => {
    expect(localToday(new Date(2026, 0, 5))).toBe("2026-01-05");
  });
});
