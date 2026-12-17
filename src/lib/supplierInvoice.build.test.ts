// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { mockInvoke } from "./mock";
import { isRepeatInvoiceError } from "./tp";

// EA-10: the supplier invoice number is required on a GRN; the same number from the same supplier needs the Owner
// PIN (Rust checks and audit-logs it; the DEMO mock follows the rule). Synthetic data only.
type Po = { id: number; items: { id: number }[] };
const grn = (po: Po, invoice: string, pin?: string) =>
  mockInvoke("grn_post", {
    input: {
      poId: po.id, supplierInvoiceNo: invoice,
      lines: [{ poItemId: po.items[0].id, batchNumber: "SI-B", expiry: "12/30", drapSerial: "", receivedEa: 1, receivedFocEa: 0, costPerEaPaisa: 100, mrpPerEaPaisa: 200 }],
    },
    invoiceOverridePin: pin,
  });

describe("supplier invoice on GRN in the DEMO mock (EA-10)", () => {
  it("requires the number and asks for the Owner PIN on a repeat", async () => {
    await mockInvoke("login", { username: "demo.owner", pin: "111111" });
    const draft = (await mockInvoke("po_create", { input: { supplierId: 1, items: [{ medicineId: 1, orderedEa: 10, expectedFocEa: 0, expectedCostPerEaPaisa: 100 }] } })) as Po;
    const po = (await mockInvoke("po_approve", { id: draft.id, ownerPin: "111111" })) as Po;
    await expect(grn(po, "  ")).rejects.toMatch(/supplier invoice number is required/);
    await expect(grn(po, "DEMO-BILL-1")).resolves.toBeTruthy();
    let repeat = "";
    try { await grn(po, " demo-bill-1 "); } catch (e) { repeat = String(e); }
    expect(isRepeatInvoiceError(repeat)).toBe(true);
    expect(isRepeatInvoiceError("the supplier invoice number is required")).toBe(false);
    await expect(grn(po, "DEMO-BILL-1", "000000")).rejects.toBeTruthy();
    await expect(grn(po, "DEMO-BILL-1", "111111")).resolves.toBeTruthy();
    await expect(grn(po, "DEMO-BILL-2")).resolves.toBeTruthy();
    await mockInvoke("logout", {});
  });
});

// TM01 asks for the number and offers the Owner PIN only after a repeat; checked on an LF and a CRLF copy.
const screen = readFileSync(new URL("../screens/Tm01.tsx", import.meta.url), "utf8").replace(/\r\n/g, "\n");
describe.each([["LF", screen], ["CRLF", screen.replace(/\n/g, "\r\n")]])("TM01 supplier invoice (%s)", (_eol, text) => {
  const src = text.replace(/\r\n/g, "\n");
  it("blocks posting without the number in both receive screens", () => {
    expect(src.match(/\[invoice\.trim\(\) === "", "Enter the supplier invoice number\."\]/g) ?? []).toHaveLength(2);
  });
  it("passes the Owner PIN for a repeat only after the repeat was refused", () => {
    expect(src.match(/isRepeatInvoiceError\(/g) ?? []).toHaveLength(2);
    expect(src).toContain("tm.post(");
    expect(src).toContain("repeat ? repeatPin : \"\"");
    expect(src.match(/Owner PIN to accept this repeated invoice/g) ?? []).toHaveLength(2);
  });
});
