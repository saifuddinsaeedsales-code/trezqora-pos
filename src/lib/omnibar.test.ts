import { describe, expect, it } from "vitest";
import { parseOmni } from "./omnibar";

describe("parseOmni", () => {
  it("empty", () => expect(parseOmni("   ")).toEqual({ kind: "empty" }));
  it("plain text is qty 1", () => expect(parseOmni("panadol")).toEqual({ kind: "item", qty: 1, query: "panadol" }));
  it("barcode digits are not a quantity", () => expect(parseOmni("8901234567890")).toEqual({ kind: "item", qty: 1, query: "8901234567890" }));
  it("qty prefix", () => expect(parseOmni("3*panadol")).toEqual({ kind: "item", qty: 3, query: "panadol" }));
  it("qty suffix", () => expect(parseOmni("panadol x3")).toEqual({ kind: "item", qty: 3, query: "panadol" }));
  it("T-codes full and short", () => {
    expect(parseOmni("TD01")).toEqual({ kind: "tcode", code: "TD01" });
    expect(parseOmni("td")).toEqual({ kind: "tcode", code: "TD01" });
    expect(parseOmni("TZ")).toEqual({ kind: "item", qty: 1, query: "TZ" });
  });
  it("commands", () => expect(parseOmni("/Hold bill 2")).toEqual({ kind: "command", name: "hold", arg: "bill 2" }));
});
