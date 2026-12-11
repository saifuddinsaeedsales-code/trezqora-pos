import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { whyBlocked } from "./blocked";

const src = (f: string) => readFileSync(new URL(`../screens/${f}`, import.meta.url), "utf8");

// SAP-grade item 6: a blocked post (button or Ctrl+S) says what is missing.
describe("blocked post messages (item 6)", () => {
  it("names the first missing thing, or nothing when the form is complete", () => {
    expect(whyBlocked([[false, "Add a line"], [true, "Enter the Owner PIN"], [true, "Enter a reason"]])).toBe("Enter the Owner PIN");
    expect(whyBlocked([[false, "Add a line"]])).toBe("");
  });
  it("every posting button that can be disabled shows its reason next to it", () => {
    const counts: Record<string, number> = { "Ts01.tsx": 2, "Tm01.tsx": 4, "Tf01.tsx": 2, "Tp01.tsx": 2, "Ti01.tsx": 1 };
    for (const [f, n] of Object.entries(counts)) {
      const hints = src(f).match(/<Why text=/g)?.length ?? 0;
      expect(hints, f).toBeGreaterThanOrEqual(n);
    }
  });
  it("Ctrl+S on a blocked bill, return or closing shows the reason instead of doing nothing", () => {
    const ts = src("Ts01.tsx");
    expect(ts).toMatch(/if \(!cart\.length\) \{ onError\(/);
    expect(ts).toMatch(/if \(!inv \|\| !ok\) \{ onError\(why\)/);
    expect(src("Tf01.tsx")).toMatch(/if \(!ready\) \{ onError\(why\)/);
  });
});
