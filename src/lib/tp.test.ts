import { describe, expect, it } from "vitest";
import { eaLabel, expiryLooksValid, isColdChain, openQty, rupeesToPaisa, toEa, type PoLine } from "./tp";

describe("rupeesToPaisa (string math, no floats)", () => {
  it("parses plain amounts", () => {
    expect(rupeesToPaisa("12")).toBe(1200);
    expect(rupeesToPaisa("12.5")).toBe(1250);
    expect(rupeesToPaisa("0.05")).toBe(5);
    expect(rupeesToPaisa("1,234.56")).toBe(123456);
    expect(rupeesToPaisa(".5")).toBe(50);
    expect(rupeesToPaisa("0.29")).toBe(29); // 0.29 * 100 is 28.999… in floats
  });
  it("rejects junk", () => {
    for (const bad of ["", ".", "-1", "1.234", "1e2", "abc", "Rs 5"]) expect(rupeesToPaisa(bad)).toBeNull();
  });
});

describe("toEa / eaLabel", () => {
  it("boxes and loose", () => {
    expect(toEa("2", "5", 10)).toBe(25);
    expect(toEa("", "7", 10)).toBe(7);
    expect(toEa("1.5", "", 10)).toBeNull();
    expect(toEa("-1", "", 10)).toBeNull();
    expect(eaLabel(25, 10)).toBe("2 box + 5");
    expect(eaLabel(20, 10)).toBe("2 box");
    expect(eaLabel(3, 10)).toBe("3 EA");
  });
});

describe("expiry and open qty hints", () => {
  it("expiry formats", () => {
    for (const ok of ["03/27", "12/2028", "2027-03-31"]) expect(expiryLooksValid(ok)).toBe(true);
    for (const bad of ["13/27", "3/27", "2027-3-31", "", "03-27"]) expect(expiryLooksValid(bad)).toBe(false);
  });
  it("paid and FOC caps are separate", () => {
    const l = { orderedEa: 100, receivedEa: 40, expectedFocEa: 10, receivedFocEa: 10 } as PoLine;
    expect(openQty(l)).toEqual({ paid: 60, foc: 0 });
    expect(isColdChain("FRIDGE_2_8C")).toBe(true);
    expect(isColdChain("ROOM_15_25C")).toBe(false);
  });
});
