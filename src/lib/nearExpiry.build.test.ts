// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { mockInvoke } from "./mock";

// EA-24: optional "do not sell stock with 30 days or less to expiry" (TX01 / TI02 near-expiry warning level). Default
// OFF, Owner + Owner PIN, audit-logged in Rust. The DEMO mock follows the same rule. Synthetic data only.
type View = { blockNearExpirySale: boolean };
const quote = (qtyEa: number) =>
  mockInvoke("pos_quote", { input: { customerId: null, lines: [{ medicineId: 1, qtyEa, dosePattern: "", durationCode: "" }] } });

describe("near-expiry sale block in the DEMO mock (EA-24)", () => {
  it("is OFF by default, Owner + PIN only, and then keeps the 25-day DEMO batch out of the sale", async () => {
    await mockInvoke("login", { username: "demo.cashier", pin: "222222" });
    await expect(mockInvoke("settings_set_near_expiry_block", { ownerPin: "111111", on: true })).rejects.toBeTruthy();
    await mockInvoke("logout", {});
    await mockInvoke("login", { username: "demo.owner", pin: "111111" });
    expect(((await mockInvoke("settings_get", {})) as View).blockNearExpirySale).toBe(false);
    await expect(quote(130)).resolves.toBeTruthy(); // 30 (25 days left) + 100 (400 days left)
    await expect(mockInvoke("settings_set_near_expiry_block", { ownerPin: "000000", on: true })).rejects.toBeTruthy();
    const on = (await mockInvoke("settings_set_near_expiry_block", { ownerPin: "111111", on: true })) as View;
    expect(on.blockNearExpirySale).toBe(true);
    await expect(quote(101)).rejects.toMatch(/only 100 EA/);
    await expect(quote(100)).resolves.toBeTruthy();
    const off = (await mockInvoke("settings_set_near_expiry_block", { ownerPin: "111111", on: false })) as View;
    expect(off.blockNearExpirySale).toBe(false);
    await expect(quote(130)).resolves.toBeTruthy();
    await mockInvoke("logout", {});
  });
});

// The Settings screen offers the switch; checked on an LF and a CRLF copy (Windows CI is CRLF).
const screen = readFileSync(new URL("../screens/Settings.tsx", import.meta.url), "utf8").replace(/\r\n/g, "\n");
describe.each([["LF", screen], ["CRLF", screen.replace(/\n/g, "\r\n")]])("Settings near-expiry switch (%s)", (_eol, text) => {
  const src = text.replace(/\r\n/g, "\n");
  const at = src.indexOf("Near-expiry sales");
  const block = at < 0 ? "" : src.slice(at, at + 1400);
  it("has an Owner-PIN switch that says it is off by default and what it does", () => {
    expect(at).toBeGreaterThan(0);
    expect(block).toContain("settingsApi.setNearExpiryBlock(pin, ");
    expect(block).toContain("needPin");
    expect(block).toContain("30 days or less");
    expect(block).toContain("Off by default");
    expect(block).not.toMatch(/\b(bg|text|border|tz-alert|tz-pill)-warn|amber/); // no amber token (the word "warning" is fine)
  });
});
