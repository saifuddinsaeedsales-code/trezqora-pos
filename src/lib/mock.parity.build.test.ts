// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { PARITY } from "./mock";

// EA-37 (enterprise audit): the DEMO mock re-implements some business rules for the browser preview. These cases are
// shared with Rust (src-tauri/core/src/tests_ea37_parity.rs checks the real rules on the same file), so a rule that
// changes on one side only fails a test. Synthetic data only.
const cases = JSON.parse(readFileSync(new URL("../../src-tauri/core/testdata/mock_parity.json", import.meta.url), "utf8")) as {
  rupeeRounding: [number, number][];
  formatPaisa: [number, string][];
  mrpWarning: { brand: string; cases: [number, number, string | null][] };
  requestId: [string, string | null][];
};

describe("EA-37 DEMO mock parity with Rust", () => {
  it("rounds to the rupee like money::rupee_rounding_diff", () => {
    for (const [p, d] of cases.rupeeRounding) expect(PARITY.roundingDiff(p), String(p)).toBe(d);
  });
  it("formats paisa like money::format_paisa", () => {
    for (const [p, s] of cases.formatPaisa) expect(PARITY.formatPaisa(p), String(p)).toBe(s);
  });
  it("warns about an MRP change like grn::mrp_check", () => {
    for (const [last, mrp, want] of cases.mrpWarning.cases) {
      expect(PARITY.mrpWarning(cases.mrpWarning.brand, mrp, last), `${last}->${mrp}`).toBe(want);
    }
  });
  it("checks the bill request id like pos::post_sale", () => {
    for (const [id, want] of cases.requestId) expect(PARITY.requestIdError(id), JSON.stringify(id)).toBe(want);
  });
});
