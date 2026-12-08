/**
 * TS01 change moment (Capsule): after a posted sale a navy overlay shows "RETURN CHANGE · PKR x".
 * Rule: it must never delay or swallow input. The scan box keeps keyboard focus underneath the overlay (the overlay
 * has nothing focusable that takes focus), so a scanner's characters land in the new bill. The overlay only listens:
 * any key closes it and is passed through untouched; a click closes it. The close is deferred to the next task so the
 * key or scanned text reaches the scan box before the overlay re-renders (closing inside the event lost the text).
 */
export interface KeyLike { key: string; ctrlKey?: boolean; altKey?: boolean; metaKey?: boolean }

/** What the overlay does with a key: always close, never block. */
export function changeMomentKey(e: KeyLike): { close: true; preventDefault: false } {
  void e;
  return { close: true, preventDefault: false };
}

/** Animation budget (ms) for the overlay; CSS uses 180 ms fade + 320 ms pop, both under the 500 ms Capsule limit. */
export const CHANGE_MOMENT_ANIMATION_MS = 320;

/** The overlay closes itself after this long if nobody types (it never waits for input). */
export const CHANGE_MOMENT_AUTO_CLOSE_MS = 8000;

/**
 * Simulates a scanner typing into the scan box while the overlay is open: every key reaches the box,
 * and the overlay is closed after the first key. Used by the test of the no-input-lost rule.
 */
export function feedKeys(keys: string[], open: boolean): { text: string; open: boolean } {
  let text = "";
  for (const k of keys) {
    if (open) {
      const r = changeMomentKey({ key: k });
      open = !r.close;
      if (r.preventDefault) continue;
    }
    if (k.length === 1) text += k;
  }
  return { text, open };
}
