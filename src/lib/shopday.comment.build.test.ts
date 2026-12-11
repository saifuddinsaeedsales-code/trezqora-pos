import { describe, expect, it } from "vitest";
import { readFileSync, readdirSync } from "node:fs";

/** F7 (PRINCIPLES_GAP_REPORT section c): the header of `shopday.ts` must not claim the real app never uses it while
 *  production screens import its display helpers (`fmtShop`, `fmtShopTime`, ...). */
describe("shopday.ts says truthfully where it is used", () => {
  const text = readFileSync(new URL("./shopday.ts", import.meta.url), "utf8");
  const header = text.slice(0, text.indexOf("*/"));
  const dir = new URL("../screens/", import.meta.url);
  const users = readdirSync(dir).filter((f) => f.endsWith(".tsx") && /from "\.\.\/lib\/shopday"/.test(readFileSync(new URL(f, dir), "utf8")));
  it("production screens do use it", () => {
    expect(users.length).toBeGreaterThan(0);
  });
  it("the header does not say the real app never uses it", () => {
    expect(header).not.toMatch(/never uses/i);
    expect(header).toMatch(/real app/i);
  });
});
