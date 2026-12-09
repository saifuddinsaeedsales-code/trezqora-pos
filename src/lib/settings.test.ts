import { describe, expect, it } from "vitest";
import { mockInvoke } from "./mock";
import { backupSummary, timezoneChangeWarning, fbrPosIdProblem, folderProblem, hardwareProblem, validNetAddress, type BackupStatus, type HardwareSettings } from "./settings";

const hw = (o: Partial<HardwareSettings> = {}): HardwareSettings => ({ printerName: "", printerConnection: "USB", printerAddress: "", paperWidthMm: 80, ...o });
const st = (o: Partial<BackupStatus> = {}): BackupStatus => ({
  lastSuccessAt: "2026-12-07 10:00:00", ageMinutes: 30, lastFailureAt: null, lastFailureError: "", failing: false, onlyOnDataDisk: false, nextSlotAt: null, ...o,
});

describe("Settings helpers (same rules as Rust)", () => {
  it("validates network addresses", () => {
    for (const ok of ["192.168.1.50", "192.168.1.50:9100", "printer-1.lan:9100", "[::1]:9100"]) expect(validNetAddress(ok), ok).toBe(true);
    for (const bad of ["", "10.0.0.5:0", "10.0.0.5:70000", "10.0.0.5 evil", "http://x"]) expect(validNetAddress(bad), bad).toBe(false);
  });
  it("checks the hardware form", () => {
    expect(hardwareProblem(hw())).toBe("");
    expect(hardwareProblem(hw({ printerConnection: "NETWORK" }))).toMatch(/network printer/);
    expect(hardwareProblem(hw({ printerConnection: "NETWORK", printerAddress: "10.0.0.7" }))).toBe("");
    expect(hardwareProblem(hw({ printerConnection: "COM", printerAddress: "com3" }))).toBe("");
    expect(hardwareProblem(hw({ printerConnection: "COM", printerAddress: "LPT1" }))).toMatch(/COM/);
    expect(hardwareProblem(hw({ printerName: "x".repeat(121) }))).toMatch(/too long/);
  });
  it("checks backup folders", () => {
    expect(folderProblem("USB folder", "")).toBe("");
    expect(folderProblem("USB folder", "E:\\TrezqoraBackups")).toBe("");
    expect(folderProblem("USB folder", "\\\\server\\share\\bak")).toBe("");
    expect(folderProblem("USB folder", "backups")).toMatch(/full folder path/);
    expect(folderProblem("USB folder", "E:\\a\\..\\b")).toMatch(/\.\./);
  });
  it("checks the FBR POS ID", () => {
    expect(fbrPosIdProblem("")).toBe("");
    expect(fbrPosIdProblem("POS-1_a")).toBe("");
    expect(fbrPosIdProblem("has space")).not.toBe("");
  });
  it("summarises backup health in words, with the single-disk and failure warnings", () => {
    expect(backupSummary(null).tone).toBe("warn");
    expect(backupSummary(st({ lastSuccessAt: null, ageMinutes: null })).tone).toBe("danger");
    expect(backupSummary(st())).toEqual({ tone: "ok", text: "Last good backup: 30 min ago." });
    expect(backupSummary(st({ ageMinutes: 150 })).text).toContain("2 h ago");
    expect(backupSummary(st({ failing: true, lastFailureError: "disk full" })).tone).toBe("danger");
    expect(backupSummary(st({ onlyOnDataDisk: true })).tone).toBe("warn");
    expect(backupSummary(st({ ageMinutes: 3000 })).text).toContain("2 days ago");
  });
});

describe("Shop timezone (demo mock mirrors the Rust rules)", () => {
  it("needs the Owner PIN and accepts only listed IANA names", async () => {
    await expect(mockInvoke("settings_set_timezone", { ownerPin: "000000", timezone: "UTC" })).rejects.toThrow(/PIN/);
    await expect(mockInvoke("settings_set_timezone", { ownerPin: "111111", timezone: "Europe/London" })).rejects.toThrow(/supported/);
    await expect(mockInvoke("settings_set_timezone", { ownerPin: "111111", timezone: "asia/karachi" })).rejects.toThrow(/supported/);
    const v = (await mockInvoke("settings_set_timezone", { ownerPin: "111111", timezone: "Asia/Dubai" })) as { timezone: string };
    expect(v.timezone).toBe("Asia/Dubai");
    await mockInvoke("settings_set_timezone", { ownerPin: "111111", timezone: "Asia/Karachi" });
  });
});

describe("Timezone change warning", () => {
  it("names both zones and says past dates are re-cut and nothing stored is rewritten", () => {
    const w = timezoneChangeWarning("Asia/Karachi", "Asia/Riyadh");
    for (const part of ["Asia/Karachi", "Asia/Riyadh", "past dates", "keep their original times", "Close every open shift"]) expect(w).toContain(part);
  });
});
