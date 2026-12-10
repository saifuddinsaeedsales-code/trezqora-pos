import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";

const src = (p: string) => readFileSync(new URL(p, import.meta.url), "utf8");

describe("report date defaults come from Rust (shop timezone), never the PC or UTC", () => {
  it("TS04 and TF04 leave From/To blank and say what blank means", () => {
    const s = src("../screens/Reports.tsx");
    expect(s).not.toMatch(/useState\([^)]*localToday/);
    expect(s).toContain("BLANK_DAYS_HINT");
  });
  it("TV06 no longer builds its default dates from the UTC date", () => {
    const s = src("../screens/Tv01.tsx");
    expect(s).not.toMatch(/toISOString\(\)\.slice\(0, 10\)/);
    expect(s).toContain("MONTH_HINT");
  });
});
