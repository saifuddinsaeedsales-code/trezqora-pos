// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { mockInvoke } from "./mock";

// EA-08 + EA-09: one open shift per counter (one drawer, one shift); the Owner closes an abandoned shift for the
// cashier with the Owner PIN and a reason (Rust checks and audit-logs it; the DEMO mock follows the rule).
// Synthetic data only.
const login = (username: string, pin: string) => mockInvoke("login", { username, pin });
const count = { denominations: { "500": 1 }, declaredCreditPaisa: 0, declaredExpensesPaisa: 0, declaredCardPaisa: 0, declaredBankOnlinePaisa: 0 };

describe("shift control in the DEMO mock (EA-08, EA-09)", () => {
  it("allows one open shift per counter and lets the Owner close it for the cashier", async () => {
    await login("demo.cashier", "222222");
    const s = (await mockInvoke("shift_open", { openingFloatPaisa: 50_000 })) as { id: number };
    await login("demo.owner", "111111");
    await expect(mockInvoke("shift_open", { openingFloatPaisa: 0 })).rejects.toMatch(/still open on this counter/);
    const force = (reason: string, ownerPin: string) => mockInvoke("shift_force_close", { shiftId: s.id, input: count, reason, ownerPin });
    await expect(force("  ", "111111")).rejects.toMatch(/reason/);
    await expect(force("went home", "000000")).rejects.toBeTruthy();
    const r = (await force("went home", "111111")) as { shiftId: number; declaredCashPaisa: number };
    expect(r.shiftId).toBe(s.id);
    expect(r.declaredCashPaisa).toBe(50_000);
    expect(r).not.toHaveProperty("expectedCashPaisa");
    await expect(force("went home", "111111")).rejects.toMatch(/already closed/);
    await expect(mockInvoke("shift_open", { openingFloatPaisa: 0 })).resolves.toBeTruthy();
    await login("demo.cashier", "222222");
    await expect(mockInvoke("shift_force_close", { shiftId: s.id, input: count, reason: "x", ownerPin: "111111" })).rejects.toBeTruthy();
    await mockInvoke("logout", {});
  });
});

// The screens: tf.forceClose sends the Owner PIN and reason; TF01 offers it for open shifts and stays blind.
const read = (p: string) => readFileSync(new URL(p, import.meta.url), "utf8").replace(/\r\n/g, "\n");
const tfLib = read("./tf.ts");
const tf01 = read("../screens/Tf01.tsx");
describe.each([["LF", tf01], ["CRLF", tf01.replace(/\n/g, "\r\n")]])("TF01 close for cashier (%s)", (_eol, text) => {
  const src = text.replace(/\r\n/g, "\n");
  it("offers the Owner close for an open shift with a reason and the Owner PIN, without expected totals", () => {
    expect(tfLib).toContain('invoke<CloseResult>("shift_force_close", { shiftId, input, reason, ownerPin })');
    expect(src).toContain("tf.forceClose(");
    expect(src).toContain("Close for cashier");
    expect(src).toContain('[!!forShift && reason.trim() === "", "Enter the reason."]');
    expect(src).toContain('[!!forShift && pin === "", "Enter the Owner PIN."]');
    expect(src).toContain("tf.forceClose(forShift.id, input, reason.trim(), pin)");
    // Blind: the closing form never reads the expected totals.
    expect(src).not.toMatch(/expected(Cash|Credit|Card|BankOnline)Paisa/);
  });
});
