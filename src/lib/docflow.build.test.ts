// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { linkLabel, ordered, type DocNode } from "./docflow";

const read = (p: string) => readFileSync(new URL(p, import.meta.url), "utf8");
const node = (kind: DocNode["kind"], number: string, isStart = false): DocNode => ({ kind, number, createdAt: "", party: "", amountPaisa: null, detail: "", isStart });

describe("document flow (SAP-grade item 4)", () => {
  it("lists the start document first, then PO, GRN, returns and payments, then sales", () => {
    const got = ordered([node("CUSTOMER_RETURN", "RET-1"), node("GRN", "GRN-2"), node("PO", "PO-1"), node("GRN", "GRN-10", true), node("SUPPLIER_RETURN", "GP-1")]);
    expect(got.map((n) => n.number)).toEqual(["GRN-10", "PO-1", "GRN-2", "GP-1", "RET-1"]);
    expect(linkLabel("GRN:GRN-C1-000004")).toBe("GRN-C1-000004");
  });

  it("is reachable from the PO, GRN, gate pass, invoice and payment screens, and only reads", () => {
    const where: [string, string][] = [
      ["../screens/Tp01.tsx", '<FlowButton kind="PO" number={po.poNumber} />'],
      ["../screens/Tm01.tsx", '<FlowButton kind="GRN" number={grn.grnNumber} />'],
      ["../screens/Tm01.tsx", '<FlowButton kind="SUPPLIER_RETURN" number={c.gatePassNumber} />'],
      ["../screens/Reports.tsx", '<FlowButton kind="INVOICE" number={r.invoiceNumber} />'],
      ["../screens/Ts01.tsx", '<FlowButton kind="INVOICE" number={inv.invoiceNumber} />'],
      ["../screens/Tf01.tsx", '<FlowButton kind="PAYMENT" number={v.voucherNumber} />'],
    ];
    for (const [file, tag] of where) expect(read(file), file).toContain(tag);
    // The dialog calls only the read command; Rust re-checks the right to view each document.
    const dlg = read("../screens/DocFlow.tsx");
    expect(dlg).toContain("docflow.related(");
    expect(read("./docflow.ts")).toMatch(/invoke<DocFlow>\("doc_flow", \{ kind, number \}\)/);
    expect(dlg).not.toMatch(/\binvoke\(|\b(api|ts|tm|tp|tf|td|tv|ti)\.\w+\(/);
    const rust = read("../../src-tauri/src/commands.rs");
    const cmd = rust.slice(rust.indexOf("pub async fn doc_flow"), rust.indexOf("pub async fn doc_flow") + 400);
    expect(cmd).toContain("td_ctx(&g)?"); // signed-in, unlocked session required
    expect(cmd).toContain("docflow::related(ctx, &u, &kind, &number)");
  });
});
