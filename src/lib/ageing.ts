/**
 * EA-11 FIFO matching, the same rule as Rust `ageing::fifo` (used by the DEMO mock; the app gets ageing from Rust).
 * Each bill is [amount, explicitly allocated]; `pool` is what was paid or credited and not allocated. A bill allocated
 * beyond its amount adds the excess to the pool; the pool settles the oldest open bills first. Returns each bill's
 * open amount and what is left unmatched (negative = paid or credited beyond the bills). Integer paisa only.
 */
export function ageFifo(bills: readonly (readonly [number, number])[], pool: number): [number[], number] {
  let left = pool;
  const open = bills.map(([amount, allocated]) => {
    const o = amount - allocated;
    if (o < 0) { left -= o; return 0; }
    return o;
  });
  for (let i = 0; i < open.length && left > 0; i++) {
    const take = Math.min(open[i], left);
    open[i] -= take;
    left -= take;
  }
  return [open, left === 0 ? 0 : -left];
}

/** Age buckets in days since the bill's shop day: 0-30, 31-60, 61-90, over 90 (same as Rust `ageing::BUCKETS`). */
export const AGE_BUCKETS = ["0-30", "31-60", "61-90", "over 90"] as const;
export function ageBucket(days: number): number {
  return days <= 30 ? 0 : days <= 60 ? 1 : days <= 90 ? 2 : 3;
}
