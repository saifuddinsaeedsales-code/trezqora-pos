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
  it("leaves room for the focus ring between each label and its field (MedicineForm)", () => {
    const form = src.slice(src.indexOf("function MedicineForm"), src.indexOf("function MedicineDetail"));
    expect(form.length).toBeGreaterThan(0);
    expect(form).not.toMatch(/className="flex flex-col text-xs"/);
  });
});
