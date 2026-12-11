import { invoke } from "./invoke";

/** SAP-grade item 4: read-only document flow. Rust checks the right to view every document it returns. */
export type DocKind = "PO" | "GRN" | "SUPPLIER_RETURN" | "INVOICE" | "CUSTOMER_RETURN" | "PAYMENT";
export interface DocNode { kind: DocKind; number: string; createdAt: string; party: string; amountPaisa: number | null; detail: string; isStart: boolean }
export interface DocFlow { nodes: DocNode[]; links: { from: string; to: string }[]; hidden: number; truncated: boolean }

export const DOC_LABEL: Record<DocKind, string> = {
  PO: "Purchase order",
  GRN: "Goods received (GRN)",
  SUPPLIER_RETURN: "Supplier return",
  INVOICE: "Sales invoice",
  CUSTOMER_RETURN: "Customer return",
  PAYMENT: "Payment voucher",
};

export const docflow = {
  related: (kind: DocKind, number: string) => invoke<DocFlow>("doc_flow", { kind, number }),
};

/** "GRN:GRN-000004" -> the label shown for a link end. */
export function linkLabel(tag: string): string {
  const i = tag.indexOf(":");
  return i < 0 ? tag : tag.slice(i + 1);
}

/** Order for the list: the start document first, then the business flow (PO, GRN, returns, payments, sales). */
const RANK: Record<DocKind, number> = { PO: 0, GRN: 1, SUPPLIER_RETURN: 2, PAYMENT: 3, INVOICE: 4, CUSTOMER_RETURN: 5 };
export function ordered(nodes: DocNode[]): DocNode[] {
  return nodes.slice().sort((a, b) => Number(b.isStart) - Number(a.isStart) || RANK[a.kind] - RANK[b.kind] || a.number.localeCompare(b.number, "en", { numeric: true }));
}
