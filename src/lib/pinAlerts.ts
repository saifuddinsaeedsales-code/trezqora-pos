/** EA-33: one cashier PIN lockout the Owner has not marked as seen (from `tx01_summary`, Owner only). */
export interface PinLockAlert {
  username: string;
  fullName: string;
  /** UTC time of the lock. */
  at: string;
  /** "locked until ... UTC (level N)", as in the audit row. */
  details: string;
}

const SHOWN = 3;

/** The TX01 alert text, or null when there is nothing to show. `fmt` turns a UTC time into shop-local text. */
export function pinAlertText(alerts: PinLockAlert[] | undefined, fmt: (utc: string) => string): string | null {
  if (!alerts || alerts.length === 0) return null;
  const n = alerts.length;
  const names = alerts.slice(0, SHOWN).map((a) => `${a.username} (${a.fullName}) at ${fmt(a.at)}`).join("; ");
  const more = n > SHOWN ? ` and ${n - SHOWN} more` : "";
  return `${n} cashier ${n === 1 ? "lockout" : "lockouts"} after 5 wrong PINs: ${names}${more}.`;
}
