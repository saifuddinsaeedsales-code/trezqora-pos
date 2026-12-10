/**
 * Shop-day helpers for the browser preview (DEMO DATA). They mirror the Rust day cut (`expiry::local_date`,
 * `reports::resolve_days`): a day runs midnight to midnight in the SHOP timezone from Settings, whatever the PC's own zone is
 * and whatever the UTC date says. The real app never uses these; Rust decides there. Fixed offsets, no daylight saving.
 */
const ZONE_SECS: Record<string, number> = {
  "Asia/Karachi": 5 * 3600, UTC: 0, "Etc/UTC": 0, "Asia/Dubai": 4 * 3600, "Asia/Riyadh": 3 * 3600, "Asia/Kolkata": 5.5 * 3600, "Asia/Dhaka": 6 * 3600,
};
/** The zones the preview offers (same list and order the Settings screen shows). */
export const DEMO_ZONES = Object.keys(ZONE_SECS);

export const BLANK_DAYS_HINT = "Leave From and To blank = today (shop timezone).";
export const MONTH_HINT = "Blank From = the first of this month, blank To = today (shop timezone).";

const TS = /^(\d{4})-(\d{2})-(\d{2}) (\d{2}):(\d{2}):(\d{2})$/;
const DAY = /^\d{4}-\d{2}-\d{2}$/;

/** Shop-local `YYYY-MM-DD` of a UTC `YYYY-MM-DD HH:MM:SS` stamp. */
export function shopDate(utcText: string, tz: string): string {
  const off = ZONE_SECS[tz];
  if (off === undefined) throw new Error(`unsupported timezone: ${tz}`);
  const m = TS.exec(utcText);
  if (!m) throw new Error(`bad time: ${utcText}`);
  const ms = Date.UTC(+m[1], +m[2] - 1, +m[3], +m[4], +m[5], +m[6]) + off * 1000;
  return new Date(ms).toISOString().slice(0, 10);
}

export const shopToday = shopDate;

/** `date` moved by whole days (pure calendar arithmetic). */
export function addDaysTo(date: string, n: number): string {
  const [y, mo, d] = date.split("-").map(Number);
  return new Date(Date.UTC(y, mo - 1, d + n)).toISOString().slice(0, 10);
}

/** Blank To = shop today. Blank From = To, or the first of To's month when `monthStart`. Explicit values must be YYYY-MM-DD. */
export function resolveDays(from: string, to: string, nowUtc: string, tz: string, monthStart: boolean): { from: string; to: string } {
  const f = from.trim(), t = to.trim();
  for (const v of [f, t]) if (v && !DAY.test(v)) throw new Error(`date must be YYYY-MM-DD: ${v}`);
  const toD = t || shopToday(nowUtc, tz);
  const fromD = f || (monthStart ? `${toD.slice(0, 8)}01` : toD);
  return { from: fromD, to: toD };
}
