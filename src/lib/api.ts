import { localizeUtcText } from "./shopday";
import { invoke } from "./invoke";
import { displayText } from "./terms";
import type { PinLockAlert } from "./pinAlerts";

export interface Permissions { [k: string]: boolean }
export interface UserDto { id: number; username: string; fullName: string; role: string; permissions: Permissions }
/** R2-A: the signed licence profile (read-only). Absent/null = legacy licence (PK / PKR / INCLUSIVE, the seven original modules). */
export interface EntitlementDto {
  explicit: boolean; mode: string; currency: string; taxMode: string; timezone: string; maxBranches: number;
  modules: string[]; unknownModules: string[];
}
export interface StatusDto {
  boot: "NOT_SETUP" | "READY" | "HARDWARE_MISMATCH" | "KEY_LOCKED" | "FAILED";
  error: string | null;
  machineId: string | null;
  vendorKeyConfigured: boolean;
  plan: string | null;
  licenseState: string | null;
  licenseDaysLeft: number | null;
  clockState: string | null;
  counterCode?: string | null;
  /** The shop timezone (Settings); every time on screen is shown in it. */
  shopTimezone?: string | null;
  /** EA-01: WINDOWS_USER (key locked for this Windows user) or HARDWARE_ONLY (locked at the next start). */
  keyProtection?: string | null;
  entitlements?: EntitlementDto | null;
  postingAllowed: boolean;
  user: UserDto | null;
  locked: boolean;
}
export interface Tx01Dto {
  heldBills: number;
  expiryAlerts: number;
  owner: {
    backups: { layer: string; status: string; at: string; path: string }[];
    recentEvents: { eventType: string; at: string; referenceCode: string }[];
    /** EA-33: cashier PIN lockouts not yet marked seen. */
    pinLockAlerts: PinLockAlert[];
  } | null;
}
export interface ChainHealthDto { ok: boolean; chainsChecked: number; rowsChecked: number; issues: string[] }

/** Tauri rejects with the Rust error string. */
export function message(e: unknown): string {
  return localizeUtcText(displayText(typeof e === "string" ? e : e instanceof Error ? e.message : "Unexpected error"));
}

export const api = {
  status: () => invoke<StatusDto>("app_status"),
  wizard: (input: Record<string, unknown>) => invoke<{ recoveryCode: string; machineId: string }>("run_wizard", { input }),
  login: (username: string, pin: string) => invoke<UserDto>("login", { username, pin }),
  logout: () => invoke<void>("logout"),
  lock: () => invoke<void>("lock_session"),
  unlock: (pin: string) => invoke<void>("unlock_session", { pin }),
  tx01: () => invoke<Tx01Dto>("tx01_summary"),
  pinLockAlertsAck: () => invoke<number>("pin_lock_alerts_ack"),
  chainHealth: () => invoke<ChainHealthDto>("chain_health"),
  backupNow: () => invoke<{ layer: string; ok: boolean; path: string; error: string }[]>("run_backup_now"),
};
