import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { DEFAULT_COPY, loadCopy, resetCopy, saveCopy } from "./copy";
import { profileProblems, type PharmacyProfile } from "./profile";

const ok: PharmacyProfile = { name: "Test Pharmacy", tagline: "", address: "", phone: "", drugLicenseNo: "", ntnStrn: "", footer: "" };

const store = new Map<string, string>();
beforeEach(() => {
  (globalThis as Record<string, unknown>).localStorage = {
    getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => void store.set(k, v), removeItem: (k: string) => void store.delete(k),
  };
});
afterEach(() => { store.clear(); delete (globalThis as Record<string, unknown>).localStorage; });

describe("pharmacy profile form", () => {
  it("needs a name, one-line English text and the length limits", () => {
    expect(profileProblems(ok)).toEqual([]);
    expect(profileProblems({ ...ok, name: "  " })).toHaveLength(1);
    expect(profileProblems({ ...ok, address: "line\nline" })).toHaveLength(1);
    expect(profileProblems({ ...ok, footer: "\u0634\u06a9\u0631\u06cc\u06c1" })).toHaveLength(1);
    expect(profileProblems({ ...ok, phone: "1".repeat(41) })).toHaveLength(1);
  });
});

describe("front page text", () => {
  it("is saved, reset, and falls back to defaults", () => {
    expect(loadCopy()).toEqual(DEFAULT_COPY);
    saveCopy({ ...DEFAULT_COPY, frontLine2: "next door." });
    expect(loadCopy().frontLine2).toBe("next door.");
    expect(resetCopy()).toEqual(DEFAULT_COPY);
    expect(loadCopy()).toEqual(DEFAULT_COPY);
    store.set("trezqora.home.copy", "{broken");
    expect(loadCopy()).toEqual(DEFAULT_COPY);
  });
});
