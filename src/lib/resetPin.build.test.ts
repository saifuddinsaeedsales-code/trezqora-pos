import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";

/** Windows PC fix: the cashier PIN reset must never use window.prompt (clear text). It uses the themed Dialog. */
const src = readFileSync(new URL("../screens/Tv01.tsx", import.meta.url), "utf8");
const dlg = src.slice(src.indexOf("function ResetPinDialog"), src.indexOf("// end ResetPinDialog"));

describe("TV01 Reset PIN", () => {
  it("has no browser prompt anywhere in TV01", () => {
    expect(src).not.toMatch(/window\.prompt|\bprompt\(/);
  });
  it("uses the themed Dialog with two masked, numeric fields and autocomplete off", () => {
    expect(dlg.length).toBeGreaterThan(0);
    expect(dlg).toContain("<Dialog");
    const inputs = dlg.match(/<input[^>]*>/g) ?? [];
    expect(inputs).toHaveLength(2);
    for (const i of inputs) {
      expect(i).toContain('type="password"');
      expect(i).toContain('inputMode="numeric"');
      expect(i).toContain('autoComplete="off"');
    }
    expect(dlg).toContain("pinResetProblem");
  });
  it("clears both fields when the dialog closes", () => {
    const close = dlg.slice(dlg.indexOf("const close"), dlg.indexOf("const close") + 200);
    expect(close).toMatch(/setPin\(""\)/);
    expect(close).toMatch(/setAgain\(""\)/);
  });
});
