// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import ModuleBoundary, { boundaryText } from "../screens/ErrorBoundary";

describe("module error boundary (CP-18)", () => {
  it("turns any thrown value into readable text", () => {
    expect(boundaryText(new Error("boom"))).toBe("boom");
    expect(boundaryText("bad")).toBe("bad");
    expect(boundaryText({})).toBe("Unknown error");
    expect(boundaryText(null)).toBe("Unknown error");
  });
  it("catches render errors into state", () => {
    expect(ModuleBoundary.getDerivedStateFromError(new Error("x"))).toEqual({ error: new Error("x") });
  });
  it("wraps the front page, the Owner panel and every module screen in the Shell", () => {
    const shell = readFileSync(new URL("../screens/Shell.tsx", import.meta.url), "utf8");
    const main = shell.slice(shell.indexOf("<main"), shell.indexOf("</main>"));
    expect(main).toContain('<ModuleBoundary key="home"');
    expect(main).toContain('<ModuleBoundary key="owner"');
    expect(main).toMatch(/<ModuleBoundary key=\{`m-\$\{navKey\}`\}[^>]*><Screen /);
  });
});
