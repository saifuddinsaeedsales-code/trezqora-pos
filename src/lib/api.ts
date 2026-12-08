import { invoke } from "./invoke";
import { displayText } from "./terms";

export interface Permissions { [k: string]: boolean }
export interface UserDto { id: number; username: string; fullName: string; role: string; permissions: Permissions }
export interface StatusDto {
  boot: "NOT_SETUP" | "READY" | "HARDWARE_MISMATCH" | "FAILED";
  error: string | null;
  machineId: string | null;
  vendorKeyConfigured: boolean;
  plan: string | null;
  licenseState: string | null;
  licenseDaysLeft: number | null;
  clockState: string | null;
  counterCode?: string | null;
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
  } | null;
}
export interface ChainHealthDto { ok: boolean; chainsChecked: number; rowsChecked: number; issues: string[] }

/** Tauri rejects with the Rust error string. */
export function message(e: unknown): string {
  return displayText(typeof e === "string" ? e : e instanceof Error ? e.message : "Unexpected error");
}

export const api = {
  status: () => invoke<StatusDto>("app_status"),
  wizard: (input: Record<string, unknown>) => invoke<{ recoveryCode: string; machineId: string }>("run_wizard", { input }),
  login: (username: string, pin: string) => invoke<UserDto>("login", { username, pin }),
  logout: () => invoke<void>("logout"),
  lock: () => invoke<void>("lock_session"),
  unlock: (pin: string) => invoke<void>("unlock_session", { pin }),
  tx01: () => invoke<Tx01Dto>("tx01_summary"),
  chainHealth: () => invoke<ChainHealthDto>("chain_health"),
  backupNow: () => invoke<{ layer: string; ok: boolean; path: string; error: string }[]>("run_backup_now"),
};
