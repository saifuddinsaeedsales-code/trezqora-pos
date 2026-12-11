import { existsSync, readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const read = (p: string) => readFileSync(new URL(p, import.meta.url), "utf8");

describe("auto-lock keeps the open bill (item 8)", () => {
  it("App locks through the same store lock as Ctrl+L, only for a signed-in, unlocked user", () => {
    const app = read("../App.tsx");
    expect(app).toMatch(/idleTimer\(/);
    expect(app).toMatch(/if \(!signedIn \|\| locked\) return;/);
    expect(app).toMatch(/draftQueue\.flush\(\)[\s\S]*lock\(\)/);
  });
  it("locking never clears the bill or its saved draft (the Lock Shield sits over the mounted screens)", () => {
    const store = read("../store/app.ts");
    const lockBody = store.slice(store.indexOf("  lock: async () => {"), store.indexOf("  logout: async"));
    expect(lockBody).not.toMatch(/clearCart|cart:|discard|logout/);
    expect(read("../App.tsx")).toMatch(/<Shell \/>\s*\{status\.locked \? <LockShield \/>/);
  });
  it("the unused moduleIcon.tsx is gone", () => {
    expect(existsSync(new URL("../screens/moduleIcon.tsx", import.meta.url))).toBe(false);
  });
});
