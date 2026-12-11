// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const read = (p: string) => readFileSync(new URL(p, import.meta.url), "utf8");

describe("main window and sign-in page (SAP-grade item 3)", () => {
  it("the main window opens maximized and keeps its size limits", () => {
    const conf = JSON.parse(read("../../src-tauri/tauri.conf.json")) as { app: { windows: Record<string, unknown>[] } };
    expect(conf.app.windows).toHaveLength(1);
    const w = conf.app.windows[0];
    expect(w.maximized).toBe(true);
    expect(w.resizable).toBe(true);
    expect([w.minWidth, w.minHeight]).toEqual([1024, 640]);
  });

  it("the sign-in page is exactly the window's height and never makes <body> scroll", () => {
    const s = read("../screens/Login.tsx");
    const outer = s.slice(s.indexOf("return ("), s.indexOf("<form"));
    // h-full + padding inside (border-box) = the window's height; extra height scrolls inside the page only.
    expect(outer).toContain('className="h-full overflow-y-auto pt-[10vh] pb-6"');
    // No outer margin: a top margin collapses through #root onto <body> (height 100%) and adds a scrollbar.
    expect(outer).not.toMatch(/className="[^"]*\bm[ty]?-/);
  });
});
