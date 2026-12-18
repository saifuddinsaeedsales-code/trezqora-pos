// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { mockInvoke } from "./mock";
import { backupBanner, backupSummary, type BackupStatus } from "./settings";

// EA-16: the synced folder (OneDrive / Google Drive desktop folder) is the off-site copy. When it has no recent good
// copy the Owner is told, even while the local copy is fine. Synthetic data only.
const st = (o: Partial<BackupStatus> = {}): BackupStatus => ({
  lastSuccessAt: "2026-12-07 10:00:00", ageMinutes: 30, lastFailureAt: null, lastFailureError: "", failing: false, onlyOnDataDisk: false,
  missingFolders: [], staleFolders: [], nextSlotAt: null, ...o,
});
const STALE = "Synced folder D:\\OneDrive\\Trezqora: last good copy 30 h ago";

describe("synced folder warning (EA-16)", () => {
  it("warns in Settings and in the top banner when the synced folder has no recent good copy", () => {
    const sum = backupSummary(st({ staleFolders: [STALE] }));
    expect(sum.tone).toBe("warn");
    expect(sum.text).toContain(STALE);
    expect(sum.text).toContain("cloud app");
    expect(backupBanner(st({ staleFolders: [STALE] }))?.text).toContain(STALE);
    // A failed or missing backup still comes first; nothing to say when the folder is fine.
    expect(backupSummary(st({ staleFolders: [STALE], failing: true, lastFailureError: "disk full" })).tone).toBe("danger");
    expect(backupSummary(st()).tone).toBe("ok");
    expect(backupSummary(st({ staleFolders: undefined })).tone).toBe("ok");
  });
  it("is part of the DEMO status", async () => {
    await mockInvoke("login", { username: "demo.owner", pin: "111111" });
    const s = (await mockInvoke("backup_status", {})) as BackupStatus;
    expect(Array.isArray(s.staleFolders)).toBe(true);
    await mockInvoke("logout", {});
  });
});

// The Owner note: how to use the synced folder safely (no paid service, no new network code in the app).
const doc = readFileSync(new URL("../../docs/BACKUP_SYNC_FOLDER.md", import.meta.url), "utf8").replace(/\r\n/g, "\n");
describe.each([["LF", doc], ["CRLF", doc.replace(/\n/g, "\r\n")]])("Owner note on the synced folder (%s)", (_eol, text) => {
  it("covers set-up, the warning, the recovery code and a restore check", () => {
    for (const must of ["OneDrive", "Google Drive", "Test backup folders", "Back up now", "recovery code", "Synced folder", "TV04"]) {
      expect(text).toContain(must);
    }
  });
});
