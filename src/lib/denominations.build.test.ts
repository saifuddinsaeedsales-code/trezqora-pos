import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { DENOMINATIONS } from "./tf";

/** F6 (PRINCIPLES_GAP_REPORT section c, P1): the blind cash count's notes and coins live in Rust `shift::DENOMINATIONS`
 *  and are repeated in `tf.ts` (TF01 screen) and the DEMO preview (`mock.ts`). Rust recomputes the declared cash, so a
 *  drift cannot make a wrong total, but it could hide a note from the screen or get a count refused. */
const read = (rel: string) => readFileSync(new URL(rel, import.meta.url), "utf8");

/** The numbers inside the first `[...]` after `marker`. */
function listAfter(text: string, marker: string): number[] {
  const at = text.indexOf(marker);
  if (at < 0) throw new Error(`${marker} not found`);
  const open = text.indexOf("[", text.indexOf("=", at));
  const close = text.indexOf("]", open);
  return text.slice(open + 1, close).split(",").map((s) => s.trim()).filter(Boolean).map((s) => Number(s.replace(/_/g, "")));
}

describe("DENOMINATIONS are the same in Rust, the TF01 screen and the DEMO preview", () => {
  const rust = listAfter(read("../../src-tauri/core/src/shift.rs"), "pub const DENOMINATIONS");
  it("reads the Rust list", () => {
    expect(rust.length).toBeGreaterThan(0);
    expect(rust.every((n) => Number.isInteger(n) && n > 0)).toBe(true);
  });
  it("tf.ts equals Rust, in the same order", () => {
    expect([...DENOMINATIONS]).toEqual(rust);
  });
  it("the DEMO preview equals Rust", () => {
    expect(listAfter(read("./mock.ts"), "const DENOMS")).toEqual(rust);
  });
  it("the parser would see a drift", () => {
    expect(listAfter("pub const DENOMINATIONS: [i64; 3] = [5000, 1_000, 75];", "pub const DENOMINATIONS")).toEqual([5000, 1000, 75]);
    expect([...DENOMINATIONS]).not.toEqual([5000, 1000, 75]);
  });
});
