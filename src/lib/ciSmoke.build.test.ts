// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

// CI installer smoke check audit (roadmap item 3). These read the workflow and the smoke script as text; the real
// proof is the Windows installer job on main. Every check runs on an LF and a CRLF copy, because the Windows CI
// checkout turns line ends into CRLF. Synthetic marker text only, no shop data.
const raw = (p: string) => readFileSync(new URL(p, import.meta.url), "utf8").replace(/\r\n/g, "\n");
const variants = (p: string): [string, string][] => {
  const lf = raw(p);
  return [
    ["LF", lf],
    ["CRLF", lf.replace(/\n/g, "\r\n")],
  ];
};
const lf = (t: string) => t.replace(/\r\n/g, "\n");

describe.each(variants("../../.github/workflows/ci.yml"))("CI workflow permissions (%s)", (_eol, text) => {
  const ci = lf(text);
  const head = ci.slice(0, ci.indexOf("\njobs:"));
  const jobs = ci.slice(ci.indexOf("\njobs:"));
  const installerAt = jobs.indexOf("\n  installer:");

  it("is read-only by default", () => {
    expect(head).toMatch(/\npermissions:\n\s+contents: read\n/);
  });

  it("never leaves the job token in the git config of a checkout", () => {
    const checkouts = jobs.split("uses: actions/checkout@").slice(1);
    expect(checkouts.length).toBe(3);
    for (const c of checkouts) expect(c).toMatch(/^v\d+\n\s+with:\n\s+persist-credentials: false\n/);
  });

  it("raises contents to write only in the installer job (draft release upload on v* tags)", () => {
    expect(installerAt).toBeGreaterThan(0);
    expect(jobs.match(/contents: write/g) ?? []).toHaveLength(1);
    expect(jobs.slice(installerAt)).toContain("contents: write");
    // The token reaches tauri-action only on a v* tag.
    expect(jobs).toContain("GITHUB_TOKEN: ${{ startsWith(github.ref, 'refs/tags/v') && secrets.GITHUB_TOKEN || '' }}");
  });
});

describe.each(variants("../../.github/scripts/installer-smoke.ps1"))("installer smoke script (%s)", (_eol, text) => {
  const ps = lf(text);
  const uninstallAt = ps.indexOf("# 6. Silent uninstall");
  const before = ps.slice(0, uninstallAt);
  const after = ps.slice(uninstallAt);

  it("puts a synthetic marker in the shop Data and Backups folders before uninstalling", () => {
    expect(uninstallAt).toBeGreaterThan(0);
    // src-tauri/src/state.rs resolve_paths: %LOCALAPPDATA%\TREZQORA\Data and ...\Backups.
    expect(before).toMatch(/\$KeepDirs = @\(\(Join-Path \$DefaultDir 'Data'\), \(Join-Path \$DefaultDir 'Backups'\)\)/);
    expect(before).toMatch(/Set-Content -LiteralPath \(Join-Path \$d \$MarkerName\)/);
  });

  it("fails when uninstall removed a shop folder, before it can report PASS", () => {
    const check = after.indexOf("Fail \"uninstall removed shop data: $d");
    expect(check).toBeGreaterThan(0);
    expect(check).toBeLessThan(after.indexOf("Step 'PASS:"));
  });

  it("removes only its own marker at the end", () => {
    const fin = ps.slice(ps.lastIndexOf("finally {"));
    expect(fin).toMatch(/Remove-Item -LiteralPath \(Join-Path \$d \$MarkerName\)/);
    expect(fin).not.toMatch(/Remove-Item[^\n]*-Recurse/);
  });
});
