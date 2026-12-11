// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { START_CHECKS } from "../screens/StartScreen";

const read = (p: string) => readFileSync(new URL(p, import.meta.url), "utf8");

describe("start screen (SAP-grade item 2)", () => {
  it("index.html paints a start screen before any script runs, with no way to sign in", () => {
    const html = read("../../index.html");
    const root = html.slice(html.indexOf('<div id="root">'), html.indexOf("<script"));
    expect(root).toContain('id="tz-start"');
    expect(root).toContain("Starting TREZQORA");
    expect(root).toContain("Sign-in opens when every check has passed.");
    expect(root).toContain("position:fixed;inset:0"); // never makes the page scroll
    expect(root).not.toMatch(/<input|<form|<button/i);
    // The start screen comes before the app script, so it shows while the script loads.
    expect(html.indexOf('id="tz-start"')).toBeLessThan(html.indexOf("<script"));
  });

  it("the app shows the start screen until Rust answers, and sign-in only after every check passed", () => {
    const app = read("../App.tsx");
    const start = app.indexOf("if (!status) return");
    const ready = app.indexOf('if (status.boot !== "READY")');
    const login = app.indexOf("<Login />");
    expect(app.slice(start, ready)).toContain("<StartScreen");
    expect(app).not.toContain("Loading…");
    expect(start).toBeGreaterThan(-1);
    expect(ready).toBeGreaterThan(start);
    expect(login).toBeGreaterThan(ready);
  });

  it("the React start screen names the checks and has no sign-in field", () => {
    const s = read("../screens/StartScreen.tsx");
    expect(START_CHECKS).toEqual(["Licence", "This computer", "Clock", "Database"]);
    expect(s).not.toMatch(/<input|<form/);
    expect(s).toContain("Sign-in opens when every check has passed.");
  });
});
