// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import type { StatusDto } from "./api";
import { SHELL_BANNER_CLASS, shellBanner } from "./shellBanner";

// EA-38 (enterprise audit): the shell banner (posting blocked, clock warning, licence expiring) used the old amber
// `bg-warn` token. It now uses the Capsule palette like the backup banner: a failure is red, a reminder is Deep Navy
// with a Mint rule. The banner text is unchanged. Synthetic status values only.
const st = (over: Partial<StatusDto>): StatusDto => ({
  boot: "READY", error: null, machineId: null, vendorKeyConfigured: true, plan: null,
  licenseState: "ACTIVE", licenseDaysLeft: 99, clockState: "OK", postingAllowed: true, user: null, locked: false,
  ...over,
});

describe("shellBanner (EA-38)", () => {
  it("is silent when all is well or there is no status", () => {
    expect(shellBanner(null)).toBeNull();
    expect(shellBanner(st({}))).toBeNull();
  });

  it("shows blocked posting as a red failure, text unchanged", () => {
    expect(shellBanner(st({ postingAllowed: false, licenseState: "EXPIRED", clockState: "OK" }))).toEqual({
      tone: "danger", text: "Posting is blocked (license: EXPIRED, clock: OK).",
    });
  });

  it("shows a clock warning and an expiring licence as Navy reminders, text unchanged", () => {
    expect(shellBanner(st({ clockState: "WARNING" }))).toEqual({
      tone: "notice", text: "System clock looks wrong. Fix it before it locks posting.",
    });
    expect(shellBanner(st({ licenseState: "EXPIRING_SOON", licenseDaysLeft: 5 }))).toEqual({
      tone: "notice", text: "License expires in 5 day(s).",
    });
  });

  it("uses only Capsule tokens: red, Deep Navy and Mint, never the amber warn token", () => {
    expect(SHELL_BANNER_CLASS.danger).toContain("bg-danger");
    expect(SHELL_BANNER_CLASS.notice).toContain("bg-nav");
    expect(SHELL_BANNER_CLASS.notice).toContain("border-primary");
    for (const cls of Object.values(SHELL_BANNER_CLASS)) expect(cls).not.toMatch(/warn|amber|yellow|orange/);
  });
});

// The Shell must render the banner through these classes; checked on an LF and a CRLF copy (Windows CI is CRLF).
const shell = readFileSync(new URL("../screens/Shell.tsx", import.meta.url), "utf8").replace(/\r\n/g, "\n");
describe.each([["LF", shell], ["CRLF", shell.replace(/\n/g, "\r\n")]])("Shell banner source (%s)", (_eol, text) => {
  const src = text.replace(/\r\n/g, "\n");
  it("has no amber warn token left", () => {
    expect(src).not.toMatch(/\b(bg|text|border)-warn/);
  });
  it("draws the banner from shellBanner and SHELL_BANNER_CLASS", () => {
    expect(src).toContain("shellBanner(status)");
    expect(src).toContain("SHELL_BANNER_CLASS[banner.tone]");
  });
});
