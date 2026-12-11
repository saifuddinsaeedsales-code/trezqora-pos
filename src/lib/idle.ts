/** SAP-grade item 8: lock the screen after 5 minutes with no key, mouse or touch (the same lock as Ctrl+L). */
export const IDLE_LOCK_MS = 5 * 60 * 1000;
export const ACTIVITY_EVENTS = ["keydown", "mousedown", "mousemove", "wheel", "touchstart"] as const;

export function idleTimer(onIdle: () => void, ms: number = IDLE_LOCK_MS) {
  let h: ReturnType<typeof setTimeout> | undefined;
  const stop = () => { if (h !== undefined) clearTimeout(h); h = undefined; };
  const reset = () => { stop(); h = setTimeout(() => { h = undefined; onIdle(); }, ms); };
  reset();
  return { reset, stop };
}
