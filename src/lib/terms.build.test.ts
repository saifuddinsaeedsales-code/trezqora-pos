// @vitest-environment node
// Source and docs scans (Node file access); kept out of `tsc` like the other *.build.test.ts files.
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

/** The retired word, built from parts so this file does not contain it either. */
const OLD = ["kh", "ata"].join("");
const OLD_URDU = "\u06A9\u06BE\u0627\u062A";
/** Stored keys that keep the old spelling on purpose (DB/IPC/sync compatibility). */
const KEPT_KEYS = ["tf_" + OLD + "_recovery"];

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((n) => {
    const p = join(dir, n);
    return statSync(p).isDirectory() ? files(p) : [p];
  });
}

describe("Customer Credit terminology scans (audit fix 4)", () => {
  it("has a glossary that defines Customer Credit", () => {
    const g = readFileSync(join(__dirname, "../../docs/GLOSSARY.md"), "utf8");
    expect(g).toContain("Customer Credit");
    expect(g).toContain("amount owed by the customer to the pharmacy");
  });

  it("no user-facing source text uses the retired word", () => {
    const root = join(__dirname, "..");
    const bad: string[] = [];
    for (const f of files(root)) {
      if (!/\.(ts|tsx|css|html)$/.test(f) || f.endsWith(".test.ts") || f.endsWith(".test.tsx") || f.endsWith("terms.ts")) continue;
      readFileSync(f, "utf8").split("\n").forEach((line, i) => {
        let l = line;
        for (const k of KEPT_KEYS) l = l.split(k).join("");
        if (l.toLowerCase().includes(OLD) || l.includes(OLD_URDU)) bad.push(`${f}:${i + 1}`);
      });
    }
    expect(bad).toEqual([]);
  });
});
