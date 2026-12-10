import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";
import { mockInvoke } from "./mock";

type Inv = { invoiceNumber: string; createdAt: string; localDate: string };
type Sales = { from: string; to: string; total: { bills: number } };
const at = (iso: string) => vi.setSystemTime(new Date(iso));
const list = (f: Record<string, string>) => mockInvoke("rpt_invoices", { filter: { text: "", from: "", to: "", ...f } }) as Promise<Inv[]>;

async function bill(): Promise<void> {
  const input = { customerId: null, lines: [{ medicineId: 1, qtyEa: 1, dosePattern: "", durationCode: "" }], payments: [] as { channel: string; amountPaisa: number }[] };
  const q = (await mockInvoke("pos_quote", { input })) as { grandTotalPaisa: number };
  input.payments = [{ channel: "CASH", amountPaisa: q.grandTotalPaisa }];
  await mockInvoke("pos_post", { input });
}

describe("DEMO preview day cut (shop timezone, not UTC and not the PC)", () => {
  beforeAll(async () => {
    vi.useFakeTimers();
    at("2026-12-09T18:00:00Z"); // 23:00 on 9 Dec in Karachi
    await mockInvoke("shift_open", { openingFloatPaisa: 0 });
    await bill();
    at("2026-12-09T19:51:00Z"); // 00:51 on 10 Dec in Karachi
    await bill();
    at("2026-12-09T19:55:00Z");
  });
  afterAll(() => { vi.useRealTimers(); });

  it("shows the Karachi date and finds the 00:51 bill by the shop's today", async () => {
    const night = (await list({ from: "2026-12-10", to: "2026-12-10" }));
    expect(night).toHaveLength(1);
    expect(night[0].createdAt).toBe("2026-12-09 19:51:00");
    expect(night[0].localDate).toBe("2026-12-10");
    const evening = await list({ from: "2026-12-09", to: "2026-12-09" });
    expect(evening).toHaveLength(1);
    expect(evening[0].localDate).toBe("2026-12-09");
  });
  it("blank From/To is the shop's today, like Rust", async () => {
    const blank = await list({});
    expect(blank.map((r) => r.localDate)).toEqual(["2026-12-10"]);
    expect(await list({ text: "INV" })).toHaveLength(2); // a search still looks at every date
  });
  it("the sales report buckets by the shop day and defaults to the shop's today", async () => {
    const r = (await mockInvoke("rpt_sales", { from: "", to: "" })) as Sales;
    expect([r.from, r.to, r.total.bills]).toEqual(["2026-12-10", "2026-12-10", 1]);
    const both = (await mockInvoke("rpt_sales", { from: "2026-12-09", to: "" })) as Sales;
    expect([both.from, both.to, both.total.bills]).toEqual(["2026-12-09", "2026-12-10", 2]);
  });
  it("the narcotics register resolves blank dates and refuses a start after the end", async () => {
    await expect(mockInvoke("tv_narcotics_report", { from: "", to: "" })).resolves.toBeDefined();
    await expect(mockInvoke("tv_narcotics_report", { from: "2026-12-20", to: "" })).rejects.toThrow(/start date is after the end date/);
  });
  it("a different shop zone moves the cut: in Dubai both bills are 9 Dec", async () => {
    await mockInvoke("settings_set_timezone", { ownerPin: "111111", timezone: "Asia/Dubai" });
    const blank = await list({});
    expect(blank.map((r) => r.localDate)).toEqual(["2026-12-09", "2026-12-09"]);
    const r = (await mockInvoke("rpt_sales", { from: "", to: "" })) as Sales;
    expect([r.from, r.to, r.total.bills]).toEqual(["2026-12-09", "2026-12-09", 2]);
    await mockInvoke("settings_set_timezone", { ownerPin: "111111", timezone: "Asia/Karachi" });
  });
});
