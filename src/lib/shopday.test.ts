import { describe, expect, it } from "vitest";
import { BLANK_DAYS_HINT, MONTH_HINT, resolveDays, shopDate, shopToday } from "./shopday";
import { localToday } from "./reports";

describe("shop-day helpers (the preview mirrors the Rust day cut)", () => {
  it("cuts the day by the shop timezone: 19:51 UTC is 10 Dec in Karachi", () => {
    expect(shopDate("2026-12-09 19:51:00", "Asia/Karachi")).toBe("2026-12-10");
    expect(shopDate("2026-12-09 18:59:59", "Asia/Karachi")).toBe("2026-12-09");
    expect(shopDate("2026-12-09 19:00:00", "Asia/Karachi")).toBe("2026-12-10");
    expect(shopDate("2026-12-09 19:51:00", "UTC")).toBe("2026-12-09");
  });
  it("a shop zone different from Karachi moves the cut (Dubai +4, Riyadh +3, Kolkata +5:30)", () => {
    expect(shopDate("2026-12-09 19:51:00", "Asia/Dubai")).toBe("2026-12-09");
    expect(shopDate("2026-12-09 20:00:00", "Asia/Dubai")).toBe("2026-12-10");
    expect(shopDate("2026-12-09 20:59:59", "Asia/Riyadh")).toBe("2026-12-09");
    expect(shopDate("2026-12-09 18:30:00", "Asia/Kolkata")).toBe("2026-12-10");
  });
  it("refuses an unknown zone and malformed time instead of guessing", () => {
    expect(() => shopDate("2026-12-09 19:51:00", "Europe/London")).toThrow();
    expect(() => shopDate("not a time", "Asia/Karachi")).toThrow();
  });
  it("blank To = the shop's today; blank From = To (or the first of that month in month mode)", () => {
    const now = "2026-12-09 19:55:00";
    expect(resolveDays("", "", now, "Asia/Karachi", false)).toEqual({ from: "2026-12-10", to: "2026-12-10" });
    expect(resolveDays("", "", now, "Asia/Karachi", true)).toEqual({ from: "2026-12-01", to: "2026-12-10" });
    expect(resolveDays("2026-12-02", "", now, "Asia/Karachi", false)).toEqual({ from: "2026-12-02", to: "2026-12-10" });
    expect(resolveDays("", "2026-11-20", now, "Asia/Karachi", true)).toEqual({ from: "2026-11-01", to: "2026-11-20" });
    expect(resolveDays("2026-11-15", "2026-11-20", now, "Asia/Karachi", true)).toEqual({ from: "2026-11-15", to: "2026-11-20" });
  });
  it("first of the month and year end: 18:59:59 UTC on 31 Dec is still 31 Dec, one second later it is 1 Jan", () => {
    expect(resolveDays("", "", "2026-12-31 18:59:59", "Asia/Karachi", true)).toEqual({ from: "2026-12-01", to: "2026-12-31" });
    expect(resolveDays("", "", "2026-12-31 19:00:00", "Asia/Karachi", true)).toEqual({ from: "2027-01-01", to: "2027-01-01" });
  });
  it("the shop's today does not depend on the PC's time zone", () => {
    const env = (globalThis as unknown as { process: { env: Record<string, string | undefined> } }).process.env;
    const old = env.TZ;
    try {
      const at = new Date("2026-12-09T19:55:00Z");
      env.TZ = "America/Los_Angeles"; // PC: 9 Dec 11:55
      expect(localToday(at)).toBe("2026-12-09");
      expect(shopToday("2026-12-09 19:55:00", "Asia/Karachi")).toBe("2026-12-10");
      env.TZ = "Pacific/Auckland"; // PC: 10 Dec 08:55 (UTC+13)
      expect(localToday(at)).toBe("2026-12-10");
      expect(shopToday("2026-12-09 19:55:00", "Asia/Dubai")).toBe("2026-12-09"); // shop zone differs from the PC zone
    } finally {
      if (old === undefined) delete env.TZ; else env.TZ = old;
    }
  });
  it("tells the user what blank means", () => {
    expect(BLANK_DAYS_HINT).toBe("Leave From and To blank = today (shop timezone).");
    expect(MONTH_HINT).toBe("Blank From = the first of this month, blank To = today (shop timezone).");
  });
});
