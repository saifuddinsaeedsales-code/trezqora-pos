import { describe, expect, it } from "vitest";
import { createDraftQueue, fromResumed, resumedText, toDraft, type DraftInput, type Resumed } from "./draft";
import { mockInvoke } from "./mock";
import type { CartLine, Customer } from "./ts";

const line = (key: number, medicineId: number, qtyEa: number, label = `Med ${medicineId}`): CartLine => ({
  key, medicineId, label, qtyEa, dosePattern: "", durationCode: "", verify: [], formula: "f", form: "TABLET",
});
const cust: Customer = { id: 7, customerCode: "C-7", name: "Demo", phone: "0000", cnic: "", creditLimitPaisa: 0, currentBalancePaisa: 0, isActive: true };

describe("CP-30 draft shape", () => {
  it("an empty bill deletes the draft; a bill keeps lines, customer and screen labels, never payments or patient", () => {
    expect(toDraft([], cust)).toBeNull();
    const d = toDraft([line(1, 3, 2)], cust) as DraftInput;
    expect(d.customerId).toBe(7);
    expect(d.lines).toEqual([{ medicineId: 3, qtyEa: 2, dosePattern: "", durationCode: "", verify: [] }]);
    expect(Object.keys(d).sort()).toEqual(["cartJson", "customerId", "lines"]);
    expect(d.cartJson).not.toMatch(/payment|patient|ownerPin|approval/i);
  });

  it("resume rebuilds the bill from the core's lines; labels only where they still match", () => {
    const d = toDraft([line(1, 3, 2, "Alpha"), line(2, 4, 1, "Beta")], cust) as DraftInput;
    let k = 0;
    const r: Resumed = { draft: { ...d, lines: [d.lines[0], { ...d.lines[1], medicineId: 9 }] }, changes: [], oldTotalPaisa: 1, newTotalPaisa: 1 };
    const out = fromResumed(r, () => --k);
    expect(out.cart.map((l) => [l.key, l.medicineId, l.qtyEa, l.label])).toEqual([[-1, 3, 2, "Alpha"], [-2, 9, 1, "Medicine #9"]]);
    expect(out.customer?.id).toBe(7);
  });

  it("a damaged screen part or a customer mismatch never breaks resume", () => {
    const lines = [{ medicineId: 5, qtyEa: 1, dosePattern: "", durationCode: "", verify: [] }];
    for (const cartJson of ["", "{not json", "[1,2]", "null", JSON.stringify({ v: 1, cart: "x", customer: { id: 8 } })]) {
      const out = fromResumed({ draft: { customerId: 7, lines, cartJson }, changes: [], oldTotalPaisa: null, newTotalPaisa: null }, () => 1);
      expect(out.cart).toHaveLength(1);
      expect(out.cart[0].label).toBe("Medicine #5");
      expect(out.customer).toBeNull();
    }
  });

  it("the resumed note says plainly whether anything changed", () => {
    expect(resumedText([])).toMatch(/Nothing changed/);
    expect(resumedText(["Line 1 X: amount was 2.00, now 2.40"])).toMatch(/before payment: Line 1 X: amount was 2.00, now 2.40\./);
  });
});

describe("CP-30 save queue", () => {
  it("saves one at a time, newest wins, and flush waits for the last save", async () => {
    const sent: (number | null)[] = [];
    let release: () => void = () => undefined;
    const q = createDraftQueue((d) => new Promise<void>((res) => { sent.push(d ? d.lines.length : null); release = res; }));
    const d = (n: number) => toDraft(Array.from({ length: n }, (_, i) => line(i, i + 1, 1)), null);
    q.push(d(1));
    q.push(d(2));
    q.push(d(3));
    q.push(null);
    expect(sent).toEqual([1]);
    let flushed = false;
    void q.flush().then(() => { flushed = true; });
    release();
    await Promise.resolve(); await Promise.resolve();
    expect(sent).toEqual([1, null]); // 2 and 3 were overtaken by the newest (empty bill)
    expect(flushed).toBe(false);
    release();
    await q.flush();
    expect(flushed).toBe(true);
  });

  it("a failed save is ignored and never blocks the next one", async () => {
    const sent: (number | null)[] = [];
    const q = createDraftQueue(async (d) => { sent.push(d ? d.lines.length : null); if (sent.length === 1) throw new Error("disk"); });
    q.push(toDraft([line(1, 1, 1)], null));
    await q.flush();
    q.push(null);
    await q.flush();
    expect(sent).toEqual([1, null]);
  });
});

describe("CP-30 preview mock", () => {
  it("keeps the draft per user, and a sale deletes it", async () => {
    await mockInvoke("login", { username: "demo.cashier", pin: "222222" });
    const d = toDraft([line(1, 1, 2)], null);
    await mockInvoke("pos_draft_save", { draft: d });
    expect(await mockInvoke("pos_draft_status", {})).toMatchObject({ status: "OK", lines: 1 });
    await mockInvoke("login", { username: "demo.owner", pin: "111111" });
    expect(await mockInvoke("pos_draft_status", {})).toMatchObject({ status: "NONE" });
    await mockInvoke("login", { username: "demo.cashier", pin: "222222" });
    const r = (await mockInvoke("pos_draft_resume", {})) as Resumed;
    expect(r.draft.lines).toEqual(d?.lines);
    expect(r.changes).toEqual([]);
    if (!(await mockInvoke("shift_current", {}))) await mockInvoke("shift_open", { openingFloatPaisa: 0 });
    await mockInvoke("pos_post", { input: { customerId: null, lines: d?.lines, payments: [{ channel: "CASH", amountPaisa: r.newTotalPaisa }], patient: {}, refillPhone: "" } });
    expect(await mockInvoke("pos_draft_status", {})).toMatchObject({ status: "NONE" });
  });
});
