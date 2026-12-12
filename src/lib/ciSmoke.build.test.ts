// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const read = (p: string) => readFileSync(new URL(p, import.meta.url), "utf8");

// CI installer smoke check audit (roadmap item 3). These read the workflow and the smoke script as text; the real
// proof is the Windows installer job on main. Synthetic marker text only, no shop data.
describe("CI workflow permissions", () => {
  const ci = read("../../.github/workflows/ci.yml");
  const jobs = ci.slice(ci.indexOf("\njobs:"));

  it("is read-only by default", () => {
    expect(ci.slice(0, ci.indexOf("\njobs:"))).toMatch(/\npermissions:\n\s+contents: read\n/);
  });

  it("never leaves the job token in the git config of a checkout", () => {
    const checkouts = jobs.split("uses: actions/checkout@").slice(1);
    expect(checkouts.length).toBe(3);
    for (const c of checkouts) expect(c.slice(0, 120)).toMatch(/^v\d+\n\s+with:\n\s+persist-credentials: false\n/);
  });

  it("raises contents to write only in the installer job (release upload on v* tags)", () => {
    const writes = jobs.match(/contents: write/g) ?? [];
    expect(writes.length).toBe(1);
    const installer = jobs.slice(jobs.indexOf("\n  installer:"));
    expect(installer).toContain("contents: write");
    expect(jobs.slice(0, jobs.indexOf("\n  installer:"))).not.toContain("contents: write");
  });
});

describe("installer smoke script", () => {
  const ps = read("../../.github/scripts/installer-smoke.ps1");
  const afterUninstall = ps.slice(ps.indexOf("# 5. Silent uninstall"));

  it("puts a marker in the shop data folder before uninstalling", () => {
    const before = ps.slice(0, ps.indexOf("# 5. Silent uninstall"));
    expect(before).toMatch(/\$DataMarker = Join-Path \$DataDir /);
    expect(before).toMatch(/Set-Content -LiteralPath \$DataMarker/);
  });

  it("fails when uninstall removed the shop data folder", () => {
    expect(afterUninstall).toMatch(/if \(-not \(Test-Path -LiteralPath \$DataMarker -PathType Leaf\)\) \{ Fail 'uninstall removed the shop data folder/);
    expect(afterUninstall.indexOf("$DataMarker")).toBeLessThan(afterUninstall.indexOf("Step 'PASS:"));
  });
});
