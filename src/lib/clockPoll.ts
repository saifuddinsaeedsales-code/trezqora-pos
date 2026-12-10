import type { StatusDto } from "./api";

/** M2: how often the open app re-reads the clock/posting status (the core re-evaluates it for "now" each time). */
export const STATUS_POLL_MS = 60_000;

/**
 * Takes only the live clock, licence and posting flags from a fresh status and keeps everything else (user, lock,
 * entitlements) as it was, so a background poll cannot sign anyone out or reset a screen. Returns `current` itself
 * when nothing changed, so the store does not re-render for nothing.
 */
export function mergeLiveStatus(current: StatusDto | null, fresh: StatusDto): StatusDto | null {
  if (!current || current.boot !== "READY" || fresh.boot !== "READY") return current;
  if (
    current.clockState === fresh.clockState &&
    current.postingAllowed === fresh.postingAllowed &&
    current.licenseState === fresh.licenseState &&
    current.licenseDaysLeft === fresh.licenseDaysLeft
  ) {
    return current;
  }
  return {
    ...current,
    clockState: fresh.clockState,
    postingAllowed: fresh.postingAllowed,
    licenseState: fresh.licenseState,
    licenseDaysLeft: fresh.licenseDaysLeft,
  };
}
