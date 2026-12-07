import { describe, expect, it } from "vitest";
import { countedPaisa, toDenominations } from "./tf";

describe("blind cash count", () => {
  it("drops blanks and zeros and totals in paisa", () => {
    const d = toDenominations({ "500": "1", "20": "1", "2": "2", "5000": "0", "10": "" });
    expect(d).toEqual({ "500": 1, "20": 1, "2": 2 });
    expect(countedPaisa(d!)).toBe(52_400);
  });
  it("refuses non-whole counts", () => {
    expect(toDenominations({ "100": "1.5" })).toBeNull();
    expect(toDenominations({ "100": "-1" })).toBeNull();
  });
});
