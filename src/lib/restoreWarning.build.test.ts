// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const read = (p: string) => readFileSync(new URL(p, import.meta.url), "utf8");

// EA-30 (enterprise audit): the pre-login restore (recovery code only) replaces this computer's data. The form says
// so plainly and the button stays off until the Owner ticks that they understand. Rust adds a WARNING line to the
// report when this computer's data could not be compared (core/src/tests_ea30_prelogin_restore.rs).
describe("EA-30 pre-login restore warning", () => {
  const rec = read("../screens/Recovery.tsx");
  const form = rec.slice(rec.indexOf("export function RestoreFromBackup"));
  it("shows a warning that records posted after the backup may be lost", () => {
    expect(form).toContain('role="alert"');
    expect(form).toContain("replaces the data on this computer");
    expect(form).toContain("posted after this backup may be lost");
  });
  it("the restore button needs an explicit tick", () => {
    expect(form).toContain('aria-label="I understand the restore replaces this computer\'s data"');
    expect(form).toMatch(/disabled=\{busy \|\| !path\.trim\(\) \|\| !code\.trim\(\) \|\| !understood\}/);
  });
});
