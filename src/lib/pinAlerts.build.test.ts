// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { mockInvoke } from "./mock";
import { pinAlertText, type PinLockAlert } from "./pinAlerts";

// EA-33: the Owner sees cashier PIN lockouts on TX01 (red Capsule alert, no amber) until marked seen.
// Synthetic users only.
const a = (username: string, at: string): PinLockAlert => ({
  username, fullName: `Name ${username}`, at, details: "locked until 2026-12-07 10:01:00 UTC (level 1)",
});
const fmt = (utc: string) => `shop ${utc}`;

describe("pinAlertText (EA-33)", () => {
  it("is silent without alerts", () => {
    expect(pinAlertText(undefined, fmt)).toBeNull();
    expect(pinAlertText([], fmt)).toBeNull();
  });
  it("names the cashier and the shop-local time", () => {
    expect(pinAlertText([a("cash1", "2026-12-07 10:00:00")], fmt)).toBe(
      "1 cashier lockout after 5 wrong PINs: cash1 (Name cash1) at shop 2026-12-07 10:00:00.",
    );
  });
  it("lists at most three and counts the rest", () => {
    const list = ["c1", "c2", "c3", "c4", "c5"].map((u, i) => a(u, `2026-12-07 10:0${i}:00`));
    const t = pinAlertText(list, fmt) ?? "";
    expect(t.startsWith("5 cashier lockouts after 5 wrong PINs: c1 ")).toBe(true);
    expect(t).toContain("c3 (Name c3)");
    expect(t).not.toContain("c4 (Name c4)");
    expect(t.endsWith("and 2 more.")).toBe(true);
  });
});

describe("DEMO mock (EA-33)", () => {
  it("returns no alerts and lets only the Owner mark them seen", async () => {
    await mockInvoke("login", { username: "demo.cashier", pin: "222222" });
    await expect(mockInvoke("pin_lock_alerts_ack", {})).rejects.toBeTruthy();
    await mockInvoke("logout", {});
    await mockInvoke("login", { username: "demo.owner", pin: "111111" });
    const s = (await mockInvoke("tx01_summary", {})) as { owner: { pinLockAlerts: unknown[] } };
    expect(s.owner.pinLockAlerts).toEqual([]);
    await expect(mockInvoke("pin_lock_alerts_ack", {})).resolves.toBe(0);
    await mockInvoke("logout", {});
  });
});

// TX01 renders the alert for the Owner; checked on an LF and a CRLF copy (Windows CI is CRLF).
const tx = readFileSync(new URL("../screens/Tx01.tsx", import.meta.url), "utf8").replace(/\r\n/g, "\n");
describe.each([["LF", tx], ["CRLF", tx.replace(/\n/g, "\r\n")]])("TX01 PIN lockout alert source (%s)", (_eol, text) => {
  const src = text.replace(/\r\n/g, "\n");
  const block = src.slice(src.indexOf("function PinLockAlerts"), src.indexOf("function PinLockAlerts") + 1200);
  it("shows a red alert with a Mark as seen action, only for the Owner", () => {
    // Front page and dashboard both: the alert sits above either tab.
    expect(src).toContain('{user.role === "OWNER" && <PinLockAlerts />}');
    expect(block).toContain("pinAlertText(");
    expect(block).toContain('tone="danger"');
    expect(block).toContain("api.pinLockAlertsAck()");
    expect(block).toContain("Mark as seen");
    expect(block).not.toMatch(/warn|amber/);
  });
});
