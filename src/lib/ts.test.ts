import { afterEach, describe, expect, it } from "vitest";
import { changeDue, errorTarget, fillPayments, looksLikeCode, refundModesFor } from "./ts";
import { invoke, isTauri } from "./invoke";

describe("payments (integer paisa)", () => {
  it("cash takes what card/bank/credit leave", () => {
    expect(fillPayments(10000, {})).toEqual([{ channel: "CASH", amountPaisa: 10000 }]);
    expect(fillPayments(10000, { CARD: 2500, CREDIT: 1500 })).toEqual([
      { channel: "CASH", amountPaisa: 6000 }, { channel: "CARD", amountPaisa: 2500 }, { channel: "CREDIT", amountPaisa: 1500 },
    ]);
    expect(fillPayments(10000, { CARD: 10000 })).toEqual([{ channel: "CARD", amountPaisa: 10000 }]);
    expect(fillPayments(10000, { BANK_ONLINE: 10001 })).toBeNull();
  });
  it("change due", () => {
    expect(changeDue(9500, 10000)).toBe(500);
    expect(changeDue(9500, 9000)).toBeNull();
  });
});

describe("Red-Light Guard targets", () => {
  it("maps Rust errors to screen parts", () => {
    expect(errorTarget("Line 3: only 2 EA of X can be sold")).toEqual({ kind: "line", index: 2 });
    expect(errorTarget("Payment: payments add up to 1.00")).toEqual({ kind: "payment" });
    expect(errorTarget("Patient: controlled drug")).toEqual({ kind: "patient" });
    expect(errorTarget("open your shift first")).toEqual({ kind: "general" });
  });
  it("barcode auto-trigger only for codes", () => {
    expect(looksLikeCode("8964000123456")).toBe(true);
    expect(looksLikeCode("KIT-0001")).toBe(true);
    expect(looksLikeCode("panadol")).toBe(false);
    expect(looksLikeCode("3*123")).toBe(false);
  });
});

describe("browser preview fallback", () => {
  afterEach(() => { delete (globalThis as Record<string, unknown>).window; });
  it("uses fake data when Tauri is absent", async () => {
    (globalThis as Record<string, unknown>).window = {};
    expect(isTauri()).toBe(false);
    const s = await invoke<{ boot: string; plan: string; user: { fullName: string } }>("app_status");
    expect(s.boot).toBe("READY");
    expect(s.plan).toBe("DEMO");
    expect(s.user.fullName).toContain("DEMO");
    await expect(invoke("pos_post_anything_unknown")).rejects.toContain("DEMO DATA preview");
  });
  it("detects Tauri", () => {
    (globalThis as Record<string, unknown>).window = { __TAURI_INTERNALS__: {} };
    expect(isTauri()).toBe(true);
  });
});

describe("refund channel rule in the UI (CP-06)", () => {
  it("offers only CREDIT_ADJUST for a CREDIT invoice", () => {
    expect(refundModesFor({ paymentMode: "CREDIT", customerId: 7 })).toEqual(["CREDIT_ADJUST"]);
  });
  it("offers money refunds for cash/split invoices, CREDIT_ADJUST only with a customer", () => {
    expect(refundModesFor({ paymentMode: "CASH", customerId: null })).toEqual(["CASH", "BANK_ONLINE"]);
    expect(refundModesFor({ paymentMode: "SPLIT", customerId: 3 })).toEqual(["CASH", "BANK_ONLINE", "CREDIT_ADJUST"]);
  });
});
