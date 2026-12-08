import { describe, expect, it, vi } from "vitest";

// The hooks run outside React here: effects fire immediately and refs are plain objects.
const cleanups: (() => void)[] = [];
vi.mock("react", () => ({
  useRef: <T,>(v: T) => ({ current: v }),
  useEffect: (f: () => void | (() => void)) => { const c = f(); if (c) cleanups.push(c); },
}));

import { closeTopLayer, unsavedLabels, useEscLayer, useUnsaved } from "./guard";

describe("Esc order and unsaved work", () => {
  it("closes a dropdown before a modal, then reports nothing left", () => {
    const closed: string[] = [];
    useEscLayer(true, "dropdown", () => closed.push("dropdown"));
    const dropDone = cleanups[cleanups.length - 1];
    useEscLayer(true, "modal", () => closed.push("modal"));
    const modalDone = cleanups[cleanups.length - 1];
    expect(closeTopLayer()).toBe(true);
    dropDone();
    expect(closeTopLayer()).toBe(true);
    modalDone();
    expect(closeTopLayer()).toBe(false);
    expect(closed).toEqual(["dropdown", "modal"]);
  });
  it("lists only the forms that hold entries", () => {
    useUnsaved("GRN", true);
    const done = cleanups[cleanups.length - 1];
    useUnsaved("voucher", false);
    expect(unsavedLabels()).toEqual(["GRN"]);
    done();
    expect(unsavedLabels()).toEqual([]);
  });
});
