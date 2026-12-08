// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { CHANGE_MOMENT_ANIMATION_MS, changeMomentKey, feedKeys } from "./changeMoment";

describe("TS01 change moment", () => {
  it("never blocks a key: every key closes it and passes through", () => {
    for (const key of ["8", "a", "Enter", "Escape", "F2", "s"]) expect(changeMomentKey({ key, ctrlKey: key === "s" })).toEqual({ close: true, preventDefault: false });
  });
  it("loses no input: a barcode scanned while it is open lands complete in the new bill", () => {
    const r = feedKeys([..."8964000123456"], true);
    expect(r).toEqual({ text: "8964000123456", open: false });
  });
  it("animates under 0.5 s and respects reduced motion", () => {
    expect(CHANGE_MOMENT_ANIMATION_MS).toBeLessThan(500);
    const css = readFileSync(new URL("../index.css", import.meta.url), "utf8");
    for (const m of css.matchAll(/\.change-moment[^{]*\{[^}]*animation:[^;]*?([\d.]+)s/g)) expect(Number(m[1])).toBeLessThan(0.5);
    expect(css).toMatch(/prefers-reduced-motion: reduce/);
  });
  it("does not take focus from the scan box (no autoFocus inside the overlay)", () => {
    const src = readFileSync(new URL("../screens/Ts01.tsx", import.meta.url), "utf8");
    const block = src.slice(src.indexOf("function ChangeMoment"), src.indexOf("// end ChangeMoment"));
    expect(block.length).toBeGreaterThan(50);
    expect(block).not.toMatch(/autoFocus|\.focus\(/);
    expect(block).toMatch(/tabIndex=\{-1\}/);
    // the close is deferred, so the scanned characters reach the scan box first (live check: reports/STAGE-04.md)
    expect(block).toMatch(/setTimeout\(onClose, 0\)/);
  });
});
