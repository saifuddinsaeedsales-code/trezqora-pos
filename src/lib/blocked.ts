/**
 * SAP-grade item 6: when a post (button or Ctrl+S) is blocked, the screen says what is missing. Each need is
 * [isMissing, short message]; the first missing one is shown. Display only: Rust still checks everything.
 */
export type Need = readonly [boolean, string];

export function whyBlocked(needs: readonly Need[]): string {
  for (const [missing, msg] of needs) if (missing) return msg;
  return "";
}
