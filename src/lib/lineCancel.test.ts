import { describe, expect, it } from "vitest";
import { cancelLogged, type CartLine } from "./ts";

// EA-22 (enterprise audit): F8 / Clear bill remove a line only after Rust has written its LINE_CANCELLED_F8 audit
// row. If logging fails the line stays on the bill and the cashier sees why.
const line = (key: number, medicineId: number, qtyEa: number): CartLine => ({
  key, medicineId, label: `Med ${medicineId}`, qtyEa, dosePattern: "", durationCode: "", verify: [], formula: "f", form: "TABLET",
});

describe("EA-22 line cancel is logged before the line leaves the bill", () => {
  it("a logged line is removed", async () => {
    const logged: [number, number][] = [];
    const r = await cancelLogged([line(1, 3, 2)], async (m, q) => { logged.push([m, q]); });
    expect(logged).toEqual([[3, 2]]);
    expect([...r.removed]).toEqual([1]);
    expect(r.error).toBe("");
  });

  it("a line whose audit row fails stays on the bill and the error is shown", async () => {
    const r = await cancelLogged([line(1, 3, 2), line(2, 4, 1)], async (m) => { if (m === 4) throw "database is locked"; });
    expect([...r.removed]).toEqual([1]);
    expect(r.error).toContain("not removed");
    expect(r.error).toContain("database is locked");
  });
});
