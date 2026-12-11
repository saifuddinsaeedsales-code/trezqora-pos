import { describe, expect, it } from "vitest";
import { mockInvoke } from "./mock";
import { backupBanner, backupSummary, type BackupStatus } from "./settings";

const st = (o: Partial<BackupStatus> = {}): BackupStatus => ({
  lastSuccessAt: "2026-12-07 10:00:00", ageMinutes: 30, lastFailureAt: null, lastFailureError: "", failing: false, onlyOnDataDisk: false, missingFolders: [], nextSlotAt: null, ...o,
});

describe("Top backup banner (Owner)", () => {
  it("is hidden when the only issue is that every copy is on this PC's data drive", () => {
    expect(backupBanner(st({ onlyOnDataDisk: true }))).toBeNull();
    expect(backupBanner(st())).toBeNull();
  });
  it("stays for a failed backup, no backup yet, a backup older than 24 h, or unknown status", () => {
    expect(backupBanner(st({ onlyOnDataDisk: true, failing: true, lastFailureError: "disk full" }))?.tone).toBe("danger");
    expect(backupBanner(st({ onlyOnDataDisk: true, lastSuccessAt: null, ageMinutes: null }))?.tone).toBe("danger");
    expect(backupBanner(st({ onlyOnDataDisk: true, ageMinutes: 24 * 60 + 1 }))?.text).toContain("Last good backup was 24 h ago");
    expect(backupBanner(null)?.tone).toBe("warn");
  });
  it("stays while a configured USB or synced folder cannot be reached, even with every copy on the data drive", () => {
    const b = backupBanner(st({ onlyOnDataDisk: false, missingFolders: ["USB folder E:\\TrezqoraBackups"] }));
    expect(b?.tone).toBe("warn");
    expect(b?.text).toContain("USB folder E:\\TrezqoraBackups");
    expect(b?.text).toMatch(/Not found/);
    expect(backupBanner(st({ onlyOnDataDisk: true, missingFolders: ["Synced folder D:\\OneDrive\\Bk"] }))?.text).toContain("Synced folder D:\\OneDrive\\Bk");
  });
  it("leaves backupSummary's existing texts unchanged (Settings screen)", () => {
    expect(backupSummary(st({ onlyOnDataDisk: true })).text).toBe("Last good backup: 30 min ago. All copies are on this PC's data drive; add a USB or synced folder in Settings.");
    expect(backupSummary(st())).toEqual({ tone: "ok", text: "Last good backup: 30 min ago." });
  });
  it("names an unreachable folder in the Settings summary too, and still reports a failure first", () => {
    const s = backupSummary(st({ missingFolders: ["USB folder E:\\TrezqoraBackups"] }));
    expect(s.tone).toBe("warn");
    expect(s.text).toBe("Last good backup: 30 min ago. Not found: USB folder E:\\TrezqoraBackups. Plug in the USB drive or check the folder; only the local copy was made.");
    expect(backupSummary(st({ failing: true, missingFolders: ["USB folder E:\\X"] })).tone).toBe("danger");
  });
});

describe("Preview mock mirrors an unreachable USB folder (the browser cannot reach any folder)", () => {
  it("lists a configured USB folder as not found in status, folder test and Back up now", async () => {
    await mockInvoke("login", { username: "demo.owner", pin: "111111" });
    const v = (await mockInvoke("settings_get", {})) as { backup: { localDir: string; usbDrive: string; syncFolder: string } };
    await mockInvoke("settings_set_backup", { ownerPin: "111111", input: { ...v.backup, usbDrive: "E:\\TrezqoraBackups" } });
    const s = (await mockInvoke("backup_status", {})) as BackupStatus;
    expect(s.missingFolders).toEqual(["USB folder E:\\TrezqoraBackups"]);
    expect(backupBanner(s)?.text).toMatch(/Not found: USB folder E:/);
    const p = (await mockInvoke("settings_test_backup", {})) as { layer: string; ok: boolean; error: string }[];
    expect(p.map((x) => [x.layer, x.ok, x.error])).toEqual([["L2_LOCAL", true, ""], ["L2_USB", false, "folder not found"]]);
    const r = (await mockInvoke("run_backup_now", {})) as { layer: string; ok: boolean; error: string }[];
    expect(r.map((x) => [x.layer, x.ok])).toEqual([["L2_LOCAL", true], ["L2_USB", false]]);
    await mockInvoke("settings_set_backup", { ownerPin: "111111", input: v.backup });
    expect(((await mockInvoke("backup_status", {})) as BackupStatus).missingFolders).toEqual([]);
  });
});
