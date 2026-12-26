// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

// CRLF-safe: Windows CI checks the files out with CRLF line ends.
const read = (p: string) => readFileSync(new URL(p, import.meta.url), "utf8").replace(/\r\n/g, "\n");

describe("EA-01: database key locked for the Windows user (Owner-approved plan)", () => {
  it("a locked key shows the start screen 'Enter your recovery code', which calls only the Rust unlock command", () => {
    expect(read("./api.ts")).toContain('boot: "NOT_SETUP" | "READY" | "HARDWARE_MISMATCH" | "KEY_LOCKED" | "FAILED";');
    const blocked = read("../screens/Blocked.tsx");
    expect(blocked).toContain('status.boot === "KEY_LOCKED"');
    expect(blocked).toContain("<UnlockKey />");
    expect(blocked).toContain("<RestoreFromBackup />");
    const rec = read("../screens/Recovery.tsx");
    const start = rec.indexOf("export function UnlockKey");
    const form = rec.slice(start, rec.indexOf("\n/**", start));
    expect(form).toContain("<b>Enter your recovery code</b>");
    expect(form).toContain("recovery.unlockKey(code.trim())");
    expect(form).not.toContain("licen"); // same PC: no licence key is asked for (Owner answer 3)
    expect(read("./reports.ts")).toContain('unlockKey: (recoveryCode: string) => invoke<void>("unlock_key_with_recovery_code", { recoveryCode }),');
    expect(read("./mock.ts")).toContain("unlock_key_with_recovery_code:");
  });
  it("the Rust command only runs while the start is blocked by a locked key, and is registered", () => {
    const rust = read("../../src-tauri/src/commands.rs");
    const at = rust.indexOf("pub async fn unlock_key_with_recovery_code");
    expect(at).toBeGreaterThan(0);
    expect(rust.slice(at, at + 600)).toContain("if g.boot != Boot::KeyLocked");
    expect(read("../../src-tauri/src/lib.rs")).toContain("commands::unlock_key_with_recovery_code,");
  });
  it("Settings says how the key is protected and when it is still hardware-only", () => {
    const s = read("../screens/Settings.tsx");
    expect(s).toContain("this Windows user");
    expect(s).toContain('keyProtection === "HARDWARE_ONLY"');
    expect(read("./api.ts")).toContain("keyProtection?: string | null;");
  });
  it("new surfaces use no amber and no icons", () => {
    for (const f of ["../screens/Blocked.tsx", "../screens/Recovery.tsx", "../screens/Settings.tsx"]) {
      const src = read(f);
      expect(src).not.toMatch(/amber/i);
      expect(src).not.toMatch(/lucide|Icon\b|<svg/);
    }
  });
});
