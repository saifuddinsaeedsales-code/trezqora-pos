import { describe, expect, it } from "vitest";
import { PERMISSION_KEYS, issueSummary, pinResetProblem, secondsLeft, validAddress, validPairingCode } from "./tv";

describe("TV01 helpers", () => {
  it("lists the eight granular rights", () => {
    expect(PERMISSION_KEYS.map(([k]) => k)).toEqual([
      "pos_sale", "pos_return", "tm_grn", "tm_supplier_return", "tp_create_po", "ti_view_stock", "tf_khata_recovery", "tx_view_sales",
    ]);
  });
  it("checks LAN addresses and pairing codes", () => {
    expect(validAddress("192.168.1.10:47815")).toBe(true);
    expect(validAddress("192.168.1.300:47815")).toBe(false);
    expect(validAddress("192.168.1.10:80")).toBe(false);
    expect(validAddress("pharmacy-pc")).toBe(false);
    expect(validPairingCode("042917")).toBe(true);
    expect(validPairingCode("42917")).toBe(false);
    expect(validPairingCode("04291a")).toBe(false);
  });
  it("counts down a pairing code", () => {
    const now = new Date("2026-12-07T10:00:00Z");
    expect(secondsLeft("2026-12-07 10:05:00", now)).toBe(300);
    expect(secondsLeft("2026-12-07 09:00:00", now)).toBe(0);
    expect(secondsLeft("garbage", now)).toBe(0);
  });
  it("summarises tamper issues by kind", () => {
    expect(issueSummary([{ kind: "CHAIN", detail: "a" }, { kind: "STOCK", detail: "b" }, { kind: "CHAIN", detail: "c" }])).toBe("CHAIN: 2, STOCK: 1");
  });
});

describe("Reset PIN dialog check (Windows PC fix)", () => {
  it("needs a new PIN and the same PIN twice; format stays the core's job", () => {
    expect(pinResetProblem("", "")).toBe("Type the new PIN");
    expect(pinResetProblem("1234", "")).toBe("Type the new PIN again");
    expect(pinResetProblem("1234", "1243")).toBe("The two PINs do not match");
    expect(pinResetProblem("1234", "1234")).toBe("");
    expect(pinResetProblem("12", "12")).toBe("");
  });
});
