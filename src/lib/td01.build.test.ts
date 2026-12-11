import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";

/** Windows PC fixes in TD01: no stray "·" when Company is empty; the focus ring does not cover the field labels. */
describe("TD01 screen uses dotJoin for the formula / company lines", () => {
  const src = readFileSync(new URL("../screens/Td01.tsx", import.meta.url), "utf8");
  it("has no hand-built ' · {…manufacturer}' that leaves a trailing dot", () => {
    expect(src).not.toMatch(/·\s*\{(h|med)\.manufacturer\}/);
    expect(src).toMatch(/dotJoin\(\[h\.genericFormula/);
    expect(src).toMatch(/dotJoin\(\[med\.genericFormula/);
  });
  it("keeps the focus ring off the field labels (MedicineForm; now one rule for every .tz-input, see pcfix2.build.test.ts)", () => {
    const form = src.slice(src.indexOf("function MedicineForm"), src.indexOf("function MedicineDetail"));
    expect(form.length).toBeGreaterThan(0);
    expect(form).toMatch(/className=\{input\}/);
    const css = readFileSync(new URL("../index.css", import.meta.url), "utf8");
    const rule = /\.tz-input:focus-visible\s*\{[^}]*outline-offset:\s*(-?\d*\.?\d+)px/.exec(css);
    expect(rule).not.toBeNull();
    expect(Number(rule![1])).toBeLessThanOrEqual(0);
  });
});
