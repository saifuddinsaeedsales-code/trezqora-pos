// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

// EA-15 (enterprise audit): the CI `cargo audit` step must not carry a stale or unrecorded security exception.
// RUSTSEC-2026-0620 is fixed (DECISIONS: ed25519-dalek 3.0.0 pulls curve25519-dalek 5.x), so ignoring it would only
// hide a regression. RUSTSEC-2026-0543 is an "unmaintained" warning for chrono; cargo audit reports it but does not
// fail on it, so no ignore is needed and the warning stays visible in the CI log.
// These read the files as text; every check runs on an LF and a CRLF copy (Windows CI checks out CRLF).
const raw = (p: string) => readFileSync(new URL(p, import.meta.url), "utf8").replace(/\r\n/g, "\n");
const variants = (p: string): [string, string][] => {
  const lf = raw(p);
  return [
    ["LF", lf],
    ["CRLF", lf.replace(/\n/g, "\r\n")],
  ];
};
const lf = (t: string) => t.replace(/\r\n/g, "\n");
const decisions = raw("../../DECISIONS.md");
const lock = raw("../../src-tauri/Cargo.lock");

describe.each(variants("../../.github/workflows/ci.yml"))("CI cargo audit exceptions, EA-15 (%s)", (_eol, text) => {
  const ci = lf(text);
  const auditLines = ci.split("\n").filter((l) => /^\s*cargo audit\b/.test(l));
  const ignored = auditLines.flatMap((l) => [...l.matchAll(/--ignore\s+(\S+)/g)].map((m) => m[1]));

  it("still runs cargo audit on the app lock file", () => {
    expect(auditLines).toHaveLength(1);
    expect(auditLines[0]).toContain("--file src-tauri/Cargo.lock");
  });

  it("does not ignore the fixed RUSTSEC-2026-0620 (the lock has no curve25519-dalek 4.x)", () => {
    expect(lock).not.toMatch(/name = "curve25519-dalek"\nversion = "4\./);
    expect(ignored).not.toContain("RUSTSEC-2026-0620");
  });

  // A new exception needs the Owner's approval and a DECISIONS.md line; then this list changes on purpose.
  it("carries no security exception at all", () => {
    expect(ignored).toEqual([]);
  });

  it("DECISIONS.md records that the CI audit has no exception (EA-15)", () => {
    expect(decisions.split("\n").some((l) => l.includes("EA-15") && l.includes("RUSTSEC-2026-0543"))).toBe(true);
  });
});
