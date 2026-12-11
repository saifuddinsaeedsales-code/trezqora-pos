// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const read = (p: string) => readFileSync(new URL(p, import.meta.url), "utf8");

describe("disaster recovery on a new PC (item 7, Blueprint 1.9)", () => {
  it("first-run setup offers Restore from backup, using the same restore form as the start screen", () => {
    const app = read("../App.tsx");
    expect(app).toContain('if (status.boot === "NOT_SETUP") return <>{banner}<Wizard /></>;');
    const wiz = read("../screens/Wizard.tsx");
    expect(wiz).toContain('setMode("restore")');
    expect(wiz).toContain(">Restore from backup</button>");
    expect(wiz.slice(wiz.indexOf('if (mode === "restore")'))).toContain("<RestoreFromBackup />");
    expect(read("../screens/Blocked.tsx")).toContain("<RestoreFromBackup />");
  });
  it("the restore form calls only the Rust restore command, which refuses a running installation", () => {
    const rec = read("../screens/Recovery.tsx");
    const form = rec.slice(rec.indexOf("export function RestoreFromBackup"));
    expect(form).toContain("tv.restoreFromBackup(path.trim(), code.trim())");
    const rust = read("../../src-tauri/src/tv_cmd.rs");
    const cmd = rust.slice(rust.indexOf("pub async fn restore_from_backup"), rust.indexOf("pub async fn restore_from_backup") + 500);
    expect(cmd).toContain("if g.boot == Boot::Ready");
  });
});
