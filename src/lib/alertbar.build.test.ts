import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";

const read = (p: string) => readFileSync(new URL(p, import.meta.url), "utf8");

// Structural check only: vitest runs in node with no layout engine, so it pins the markup and CSS that keep the
// label on the first line. The real wrap was checked once in Chromium (audit/LAST_RUN.md).
describe("AlertBar keeps label and long text together", () => {
  const ui = read("../screens/ui.tsx");
  const css = read("../index.css");
  it("renders the text in its own .tz-alert-text item", () => {
    const fn = ui.slice(ui.indexOf("export function AlertBar"), ui.indexOf("export type PillKind"));
    expect(fn).toMatch(/<span className="tz-alert-text font-semibold">\{children\}<\/span>/);
  });
  it(".tz-alert-text may shrink to zero width and wraps inside itself, so it never drops below the label", () => {
    const m = /\.tz-alert-text\s*\{([^}]*)\}/.exec(css);
    expect(m, "rule missing").not.toBeNull();
    const body = m![1];
    expect(body).toMatch(/flex:\s*1 1 0%/);
    expect(body).toMatch(/min-width:\s*0/);
    expect(body).toMatch(/overflow-wrap:\s*anywhere/);
  });
});
