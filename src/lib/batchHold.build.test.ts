// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { mockInvoke } from "./mock";

// EA-12: the Owner puts a batch on hold (never sold) and releases it, and releases a withdrawn DRAP recall; Owner PIN
// and reason each time (Rust checks and audit-logs; the DEMO mock follows the rule). Synthetic data only.
type B = { batchId: number; batchNumber: string; batchStatus: string };
const batches = async () => (await mockInvoke("stock_batches", { medicineId: 1 })) as B[];
const hold = (batchId: number, reason: string, ownerPin: string, on: boolean) => mockInvoke("batch_hold", { ownerPin, batchId, reason, hold: on });

describe("batch hold in the DEMO mock (EA-12)", () => {
  it("holds and releases a batch with the Owner PIN and a reason; a held batch is not sold", async () => {
    await mockInvoke("login", { username: "demo.owner", pin: "111111" });
    const b1 = (await batches()).find((b) => b.batchNumber === "DEMO-B1") as B;
    await expect(hold(b1.batchId, " ", "111111", true)).rejects.toMatch(/reason/);
    await expect(hold(b1.batchId, "seal broken", "000000", true)).rejects.toBeTruthy();
    await hold(b1.batchId, "seal broken", "111111", true);
    expect((await batches()).find((b) => b.batchId === b1.batchId)?.batchStatus).toBe("QUARANTINE");
    await expect(hold(b1.batchId, "seal broken", "111111", true)).rejects.toMatch(/already on hold/);
    // DEMO-B1 (30 EA) + DEMO-B2 (100 EA): while B1 is held only 100 EA can be sold.
    const all = () => mockInvoke("pos_quote", { input: { customerId: null, lines: [{ medicineId: 1, qtyEa: 130, dosePattern: "", durationCode: "" }] } });
    await expect(all()).rejects.toMatch(/only 100 EA/);
    await hold(b1.batchId, "checked", "111111", false);
    expect((await batches()).find((b) => b.batchId === b1.batchId)?.batchStatus).toBe("ACTIVE");
    await expect(all()).resolves.toBeTruthy();
    await expect(mockInvoke("recall_release", { ownerPin: "111111", recallRef: "DRAP-X", reason: "withdrawn" })).rejects.toMatch(/not found/);
    await mockInvoke("logout", {});
  });
});

const read = (p: string) => readFileSync(new URL(p, import.meta.url), "utf8").replace(/\r\n/g, "\n");
const tp = read("./tp.ts");
const tm01 = read("../screens/Tm01.tsx");
describe.each([["LF", tm01], ["CRLF", tm01.replace(/\n/g, "\r\n")]])("TM01 hold and recall release (%s)", (_eol, text) => {
  const src = text.replace(/\r\n/g, "\n");
  it("offers hold / release on the batch and release of a withdrawn recall, each with reason and Owner PIN", () => {
    expect(tp).toContain('invoke<void>("batch_hold", { ownerPin, batchId, reason, hold })');
    expect(tp).toContain('invoke<RecalledBatch[]>("recall_release", { ownerPin, recallRef, reason })');
    expect(src).toContain("tm.holdBatch(");
    expect(src).toContain("tm.releaseRecall(");
    expect(src).toContain("Hold batch (never sold)");
    expect(src).toContain("Release hold");
    expect(src).toContain("Release a withdrawn recall");
  });
});
