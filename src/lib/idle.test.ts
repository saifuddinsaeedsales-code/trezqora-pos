import { afterEach, describe, expect, it, vi } from "vitest";
import { IDLE_LOCK_MS, idleTimer } from "./idle";

// SAP-grade item 8: the screen locks itself after 5 idle minutes.
describe("idle auto-lock timer (item 8)", () => {
  afterEach(() => { vi.useRealTimers(); });
  it("is 5 minutes", () => { expect(IDLE_LOCK_MS).toBe(5 * 60 * 1000); });
  it("fires once after 5 idle minutes, and activity starts the wait again", () => {
    vi.useFakeTimers();
    const onIdle = vi.fn();
    const t = idleTimer(onIdle);
    vi.advanceTimersByTime(4 * 60 * 1000);
    t.reset(); // a key or mouse move
    vi.advanceTimersByTime(4 * 60 * 1000);
    expect(onIdle).not.toHaveBeenCalled();
    vi.advanceTimersByTime(60 * 1000);
    expect(onIdle).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(10 * 60 * 1000);
    expect(onIdle).toHaveBeenCalledTimes(1);
    t.stop();
  });
  it("stop cancels it", () => {
    vi.useFakeTimers();
    const onIdle = vi.fn();
    idleTimer(onIdle).stop();
    vi.advanceTimersByTime(IDLE_LOCK_MS * 2);
    expect(onIdle).not.toHaveBeenCalled();
  });
});
