import { describe, expect, it } from "vitest";
import { countEntries, expiryBand, packText } from "./ti";

describe("TI01 helpers", () => {
  it("formats pack breakdowns", () => {
    expect(packText({ boxes: 1, strips: 5, looseEa: 0 })).toBe("1 box 5 strip");
    expect(packText({ boxes: 0, strips: 0, looseEa: 0 })).toBe("0 EA");
    expect(packText({ boxes: 0, strips: 2, looseEa: 3 })).toBe("2 strip 3 EA");
  });
  it("bands expiry by days left", () => {
    expect([expiryBand(-1), expiryBand(0), expiryBand(30), expiryBand(55), expiryBand(90)]).toEqual(["EXPIRED", "30", "30", "60", "90"]);
  });
  it("parses blind count entries", () => {
    expect(countEntries({ 7: "47", 8: "", 9: "0" })).toEqual([{ itemId: 7, physicalEa: 47 }, { itemId: 9, physicalEa: 0 }]);
    expect(countEntries({ 7: "4.5" })).toBeNull();
  });
});
