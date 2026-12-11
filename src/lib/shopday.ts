/**
 * Shop-day helpers for the browser preview (DEMO DATA). They mirror the Rust day cut (`expiry::local_date`,
 * `reports::resolve_days`): a day runs midnight to midnight in the SHOP timezone from Settings, whatever the PC's own zone is
 * and whatever the UTC date says. Fixed offsets, no daylight saving.
 * In the real app Rust decides every day cut and report; the real app uses this file only to SHOW times in the shop
 * timezone (`fmtShop`, `fmtShopTime`, `localizeUtcText`, the zone set from Settings) and the date hints on the report
 * screens. The day-cut helpers (`shopDate`, `addDaysTo`, `resolveDays`) serve the DEMO preview only.
 */
const H = 3600;
/** The 26 fixed-offset (no daylight saving) zones of the Rust core (`expiry::FIXED_ZONES`); a test keeps the two lists equal. */
const ZONE_SECS: Record<string, number> = {
  "Asia/Karachi": 5 * H, UTC: 0, "Etc/UTC": 0, "Asia/Dubai": 4 * H, "Asia/Muscat": 4 * H, "Asia/Riyadh": 3 * H, "Asia/Kuwait": 3 * H,
  "Asia/Qatar": 3 * H, "Asia/Bahrain": 3 * H, "Asia/Baghdad": 3 * H, "Asia/Kabul": 4 * H + 1800, "Asia/Tashkent": 5 * H,
  "Asia/Kolkata": 5 * H + 1800, "Asia/Colombo": 5 * H + 1800, "Asia/Kathmandu": 5 * H + 2700, "Asia/Dhaka": 6 * H, "Asia/Bangkok": 7 * H,
  "Asia/Jakarta": 7 * H, "Asia/Singapore": 8 * H, "Asia/Kuala_Lumpur": 8 * H, "Asia/Manila": 8 * H, "Asia/Hong_Kong": 8 * H,
  "Asia/Shanghai": 8 * H, "Africa/Nairobi": 3 * H, "Africa/Lagos": H, "Africa/Johannesburg": 2 * H,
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

/** Shop-local `YYYY-MM-DD HH:MM` of a UTC stamp (what the receipts and the core show). */
export function shopDateTime(utcText: string, tz: string): string {
  const off = ZONE_SECS[tz];
  if (off === undefined) throw new Error(`unsupported timezone: ${tz}`);
  const m = TS.exec(utcText);
  if (!m) throw new Error(`bad time: ${utcText}`);
  return new Date(Date.UTC(+m[1], +m[2] - 1, +m[3], +m[4], +m[5], +m[6]) + off * 1000).toISOString().slice(0, 16).replace("T", " ");
}

/** Shop-local `HH:MM`. */
export function shopTime(utcText: string, tz: string): string {
  return shopDateTime(utcText, tz).slice(11);
}

let currentTz = "Asia/Karachi";
/** Set from the app status (the Owner-PIN-controlled Settings timezone). An unknown zone is ignored. */
export function setShopTimezone(tz: string | null | undefined): void {
  if (tz && ZONE_SECS[tz] !== undefined) currentTz = tz;
}
export const getShopTimezone = (): string => currentTz;

/** Display helpers for stored UTC stamps; anything that is not a stamp ("never", empty) is shown as it is. */
export function fmtShop(utc: string | null | undefined): string {
  if (!utc) return "";
  return TS.test(utc) ? shopDateTime(utc, currentTz) : utc;
}
export function fmtShopTime(utc: string | null | undefined): string {
  if (!utc) return "";
  return TS.test(utc) ? shopTime(utc, currentTz) : utc;
}

/** Backend messages may quote a UTC stamp ("... until 2026-12-09 19:30:00 UTC"); show it in the shop zone without the label. */
export function localizeUtcText(text: string, tz: string = currentTz): string {
  return text.replace(/(\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}) UTC/g, (_m, t: string) => {
    try { return `${shopDate(t, tz)} ${shopDateTime(t, tz).slice(11)}:${t.slice(17)}`; } catch { return t; }
  });
}
