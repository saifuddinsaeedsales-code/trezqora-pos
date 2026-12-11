import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";
import { readFileSync, readdirSync } from "node:fs";
import { DEMO_ZONES, fmtShop, fmtShopTime, getShopTimezone, localizeUtcText, setShopTimezone, shopDateTime, shopTime } from "./shopday";
import { mockInvoke } from "./mock";
import { useApp } from "../store/app";

const NIGHT = "2026-12-09 19:30:00"; // 00:30 on 10 Dec in Karachi, 23:30 on 9 Dec in Dubai

describe("times are shown in the shop timezone, never UTC", () => {
  it("Karachi: 19:30 UTC is 00:30 the next day", () => {
    expect(shopDateTime(NIGHT, "Asia/Karachi")).toBe("2026-12-10 00:30");
    expect(shopTime(NIGHT, "Asia/Karachi")).toBe("00:30");
    expect(shopDateTime("2026-12-31 19:00:00", "Asia/Karachi")).toBe("2027-01-01 00:00");
    expect(shopDateTime("2026-12-31 18:59:59", "Asia/Karachi")).toBe("2026-12-31 23:59");
  });
  it("Dubai: 19:30 UTC is 23:30 the same day", () => {
    expect(shopDateTime(NIGHT, "Asia/Dubai")).toBe("2026-12-09 23:30");
    expect(shopTime(NIGHT, "Asia/Dubai")).toBe("23:30");
    expect(shopDateTime("2026-12-09 20:00:00", "Asia/Dubai")).toBe("2026-12-10 00:00");
  });
  it("half-hour zones and UTC itself", () => {
    expect(shopDateTime(NIGHT, "Asia/Kolkata")).toBe("2026-12-10 01:00");
    expect(shopDateTime(NIGHT, "Asia/Kathmandu")).toBe("2026-12-10 01:15");
    expect(shopDateTime(NIGHT, "UTC")).toBe("2026-12-09 19:30");
  });
  it("the module formatter follows the current shop zone and never throws on odd input", () => {
    const old = getShopTimezone();
    try {
      setShopTimezone("Asia/Karachi");
      expect(fmtShop(NIGHT)).toBe("2026-12-10 00:30");
      expect(fmtShopTime(NIGHT)).toBe("00:30");
      setShopTimezone("Asia/Dubai");
      expect(fmtShop(NIGHT)).toBe("2026-12-09 23:30");
      expect(fmtShop(null)).toBe("");
      expect(fmtShop("never")).toBe("never");
      setShopTimezone("Not/AZone"); // refused: the previous zone stays
      expect(getShopTimezone()).toBe("Asia/Dubai");
    } finally { setShopTimezone(old); }
  });
  it("rewrites UTC stamps inside backend messages", () => {
    expect(localizeUtcText("this user is locked until 2026-12-09 19:30:00 UTC", "Asia/Karachi")).toBe("this user is locked until 2026-12-10 00:30:00");
    expect(localizeUtcText("clock behind the last posting (2026-12-09 19:30:00 UTC); correct it", "Asia/Dubai")).toBe("clock behind the last posting (2026-12-09 23:30:00); correct it");
    expect(localizeUtcText("nothing to change", "Asia/Dubai")).toBe("nothing to change");
  });
  it("the preview zone list is exactly the 26 zones of the Rust core", () => {
    const rs = readFileSync(new URL("../../src-tauri/core/src/expiry.rs", import.meta.url), "utf8");
    const block = rs.slice(rs.indexOf("pub const FIXED_ZONES"), rs.indexOf("];", rs.indexOf("pub const FIXED_ZONES")));
    const rust = [...block.matchAll(/\("([^"]+)", ([^)]+)\)/g)].map((m) => [m[1], new Function(`return ${m[2]}`)() as number]);
    expect(rust).toHaveLength(26);
    expect(DEMO_ZONES).toEqual(rust.map((r) => r[0]));
    for (const [z, secs] of rust) {
      // 12:00 UTC shown in each zone must equal 12:00 plus the Rust offset.
      const total = 12 * 3600 + (secs as number);
      const hh = String(Math.floor(total / 3600)).padStart(2, "0"), mm = String(Math.floor((total % 3600) / 60)).padStart(2, "0");
      expect(shopTime("2026-12-09 12:00:00", z as string), z as string).toBe(`${hh}:${mm}`);
    }
  });
});

describe("DEMO preview mirrors the core", () => {
  beforeAll(async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-12-09T19:30:00Z"));
    await mockInvoke("shift_open", { openingFloatPaisa: 0 });
    const input = { customerId: null, lines: [{ medicineId: 1, qtyEa: 1, dosePattern: "", durationCode: "" }], payments: [] as { channel: string; amountPaisa: number }[] };
    const q = (await mockInvoke("pos_quote", { input })) as { grandTotalPaisa: number };
    input.payments = [{ channel: "CASH", amountPaisa: q.grandTotalPaisa }];
    await mockInvoke("pos_post", { input });
  });
  afterAll(() => { vi.useRealTimers(); });

  it("reports the shop timezone in the status", async () => {
    expect(((await mockInvoke("app_status", {})) as { shopTimezone: string }).shopTimezone).toBe("Asia/Karachi");
  });
  it("the reprint slip shows shop time without a UTC label", async () => {
    const r = (await mockInvoke("pos_reprint", { invoiceNumber: "INV-DEMO-000001" })) as { lines: { text: string }[] };
    const text = r.lines.map((l) => l.text).join("\n");
    expect(text).toContain("Date 2026-12-10 00:30");
    expect(text).not.toContain("UTC");
  });
  it("a zone change reaches the screens through the status refresh (Karachi then Dubai)", async () => {
    await useApp.getState().refresh();
    expect(getShopTimezone()).toBe("Asia/Karachi");
    expect(fmtShopTime(NIGHT)).toBe("00:30");
    await mockInvoke("settings_set_timezone", { ownerPin: "111111", timezone: "Asia/Dubai" });
    await useApp.getState().refresh();
    expect(getShopTimezone()).toBe("Asia/Dubai");
    expect(fmtShopTime(NIGHT)).toBe("23:30");
    const r = (await mockInvoke("pos_reprint", { invoiceNumber: "INV-DEMO-000001" })) as { lines: { text: string }[] };
    expect(r.lines.map((l) => l.text).join("\n")).toContain("Date 2026-12-09 23:30");
    await mockInvoke("settings_set_timezone", { ownerPin: "111111", timezone: "Asia/Karachi" });
    await useApp.getState().refresh();
  });
});

describe("no screen labels a time as UTC", () => {
  const dir = new URL("../screens/", import.meta.url);
  const files = readdirSync(dir).filter((f) => f.endsWith(".tsx"));
  it("has no '(UTC)' or ' UTC' text in any screen", () => {
    const bad: string[] = [];
    for (const f of files) readFileSync(new URL(f, dir), "utf8").split("\n").forEach((l, i) => { if (/\(UTC\)|\sUTC[\s.:<"'`]/.test(l)) bad.push(`${f}:${i + 1}`); });
    expect(bad).toEqual([]);
  });
  it("the invoice list column is plain 'Time' and formatted through the shop zone", () => {
    const s = readFileSync(new URL("Reports.tsx", dir), "utf8");
    // SAP-grade item 5: the list is a DataTable now, so the heading is the column label; still plain "Time" and
    // still formatted through the shop zone (the label and the formatter are checked together).
    expect(s).toContain('label: "Time", value: (r) => fmtShopTime(r.createdAt)');
    expect(s).not.toMatch(/Time \(UTC\)|UTC time/);
  });
  it("no screen slices a stored UTC stamp for display", () => {
    const bad: string[] = [];
    for (const f of files) readFileSync(new URL(f, dir), "utf8").split("\n").forEach((l, i) => { if (/(createdAt|closedAt|openedAt|updatedAt|nextAttemptAt|heldAt|lastSeenAt|pairedAt|lastSaleAt|\.at)\.slice\(/.test(l)) bad.push(`${f}:${i + 1}`); });
    expect(bad).toEqual([]);
  });
});
