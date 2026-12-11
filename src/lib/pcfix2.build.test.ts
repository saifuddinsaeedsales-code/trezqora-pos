import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";

const read = (p: string) => readFileSync(new URL(p, import.meta.url), "utf8");

describe("Focus ring on .tz-input never covers the label above", () => {
  const css = read("../index.css");
  it("has one .tz-input:focus-visible rule with an outline that sits on or inside the field edge", () => {
    const m = /\.tz-input:focus-visible\s*\{([^}]*)\}/.exec(css);
    expect(m, "rule missing").not.toBeNull();
    const body = m![1];
    expect(body).toMatch(/outline:\s*3px solid var\(--color-cold\)/);
    const off = /outline-offset:\s*(-?\d*\.?\d+)px/.exec(body);
    expect(off).not.toBeNull();
    expect(Number(off![1])).toBeLessThanOrEqual(0);
  });
  it("replaces the TD01-only label gap", () => {
    const td = read("../screens/Td01.tsx");
    const form = td.slice(td.indexOf("function MedicineForm"), td.indexOf("function MedicineDetail"));
    expect(form).not.toMatch(/flex flex-col gap-1\.5 text-xs/);
  });
});

describe("Logo: the plus sits inside the globe, globe lines on top in navy", () => {
  const svg = read("../brand/TrezqoraLogo.tsx");
  const fav = read("../../public/favicon.svg");
  const T = "translate(50 50) scale(0.78) translate(-50 -52)";
  it("GlobeCross draws the scaled plus first, then the navy globe lines", () => {
    const plus = svg.indexOf(`transform="${T}"`);
    const globe = svg.indexOf('<g fill="none" stroke="var(--color-ink)" strokeWidth="2.4"');
    expect(plus).toBeGreaterThan(0);
    expect(globe).toBeGreaterThan(plus);
    expect(svg).not.toMatch(/opacity="0\.65"/);
    expect(svg).not.toMatch(/stroke="var\(--color-muted\)"/);
  });
  it("favicon matches, with a solid white circle behind the globe", () => {
    expect(fav).toMatch(/<circle cx="50" cy="50" r="47" fill="#fff(fff)?"\s*\/>/);
    const plus = fav.indexOf(`transform="${T}"`);
    const globe = fav.indexOf('stroke="#0b1f3a" stroke-width="2.4"');
    expect(plus).toBeGreaterThan(fav.indexOf('fill="#fff'));
    expect(globe).toBeGreaterThan(plus);
    expect(fav).not.toMatch(/opacity/);
  });
});

describe("TS01 new customer form has its own Name field", () => {
  const ts = read("../screens/Ts01.tsx");
  const picker = ts.slice(ts.indexOf("function CustomerPicker"), ts.indexOf("// ------------------------------------------------------------------ Customer return"));
  it("has a labelled Name input, prefilled from the search text, and Add uses it", () => {
    expect(picker).toMatch(/aria-label="Name of the new customer"/);
    expect(picker).toMatch(/setName\(q\)/);
    expect(picker).toMatch(/createCustomer\(\{ name: name\.trim\(\)/);
    expect(picker).toMatch(/disabled=\{!name\.trim\(\)/);
    expect(picker).toContain("Customer Credit");
  });
});

describe("BackupBanner screen uses backupBanner", () => {
  it("calls backupBanner(s)", () => {
    expect(read("../screens/BackupBanner.tsx")).toMatch(/backupBanner\(s\)/);
  });
});

describe("Settings screen lists an unreachable folder as not found", () => {
  const src = read("../screens/Settings.tsx");
  it("Back up now names the folders that were not saved and still counts the saved copies", () => {
    expect(src).toMatch(/Not saved to/);
  });
  it("Test backup folders shows 'not found' instead of a generic not-writable line", () => {
    expect(src).toMatch(/not found/);
  });
});

