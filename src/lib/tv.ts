import { invoke } from "./invoke";
import type { Permissions } from "./api";

/** The eight granular cashier rights (Blueprint TV01). Keys must match Rust `auth::Permissions`. */
export const PERMISSION_KEYS = [
  ["pos_sale", "Sell (TS01)"],
  ["pos_return", "Customer returns without Owner PIN"],
  ["tm_grn", "Receive stock (GRN)"],
  ["tm_supplier_return", "Supplier returns"],
  ["tp_create_po", "Create purchase orders"],
  ["ti_view_stock", "View stock (TI01)"],
  ["tf_khata_recovery", "Customer Credit recovery (CRV)"],
  ["tx_view_sales", "View sales on front page"],
] as const;

export interface UserRow {
  id: number; username: string; fullName: string; role: string; permissions: Permissions; isActive: boolean;
  lockedUntil: string | null; entityVersion: number;
}
export interface NewCashier { username: string; fullName: string; pin: string; permissions: Permissions }
export interface Compliance { drap2dEnabled: boolean; fbrPosEnabled: boolean; srbTaxEnabled: boolean }
export interface ComplianceView { switches: Compliance; fbrPending: number; fbrLastError: string; fbrTransportConfigured: boolean;
  /** False unless the licence has FBR AND an FBR connector exists (never in this version). */
  fbrCanEnable: boolean; fbrUnavailableReason: string }
export interface FbrJob { id: number; invoiceNumber: string; status: string; attempts: number; nextAttemptAt: string; lastError: string }
export interface FbrRun { attempted: number; submitted: number; stillPending: number }
export interface NarcoticsRow {
  localDate: string; medicine: string; batchNumber: string; entryType: string; refNumber: string; qtyInEa: number; qtyOutEa: number;
  runningBalanceEa: number; patientName: string; doctorName: string; prescriptionRef: string;
}
export interface RecallRow {
  recallRef: string; localDate: string; medicine: string; batchNumber: string; reason: string; stockLeftEa: number; soldEa: number; invoices: number;
}
export interface Report<T> { rows: T[]; pdfPath: string }
export interface Issue { kind: string; detail: string }
export interface VerifierReport { ok: boolean; chainsChecked: number; rowsChecked: number; issues: Issue[] }
export interface BackupFile { path: string; name: string; sizeBytes: number; recordedSha: string | null }
export interface Check { name: string; ok: boolean; detail: string }
export interface Dropped { table: string; rows: number }
export interface RestoreReport { ok: boolean; checks: Check[]; restored: boolean; previousDb: string; rollbackNeeded: boolean; dropped: Dropped[] }
export interface LanLocal { selfCounterId: number; lanEnabled: boolean; listenLan: boolean; lanPort: number; isPrimary: boolean }
export interface CounterRow { id: number; counterCode: string; counterName: string; isPrimary: boolean; isActive: boolean; pairedAt: string | null; lastSeenAt: string }
export interface SyncStatus { at: string; ok: boolean; pushed: number; pulled: number; error: string }
export interface LanStatus {
  local: LanLocal; counters: CounterRow[]; serverAddress: string | null; pairingOpen: boolean; pairingWrongAttempts: number;
  lastSync: SyncStatus | null; pendingPush: number;
}
/** A row from another counter held in quarantine (view only; nothing is discarded or merged automatically). */
export interface QuarantineRow {
  id: number; originCounter: string; entityTable: string; entityId: number; operation: string; reason: string; dependsOn: string;
  heldAt: string; payloadJson: string;
}
export interface Found { address: string; counterCode: string; pairingAvailable: boolean; verified: boolean }
export interface JoinShopInput { address: string; code: string; licenseKey: string; counterName: string }
export interface JoinResult { recoveryCode: string; machineId: string; counterCode: string; firstSync: SyncStatus }

/** Every call is re-checked in Rust (Owner role, Owner PIN, primary counter). */
export const tv = {
  users: () => invoke<UserRow[]>("tv_users"),
  createUser: (ownerPin: string, input: NewCashier) => invoke<UserRow>("tv_user_create", { ownerPin, input }),
  setPermissions: (ownerPin: string, userId: number, permissions: Permissions) => invoke<UserRow>("tv_user_permissions", { ownerPin, userId, permissions }),
  setActive: (ownerPin: string, userId: number, active: boolean) => invoke<UserRow>("tv_user_active", { ownerPin, userId, active }),
  resetPin: (ownerPin: string, userId: number, newPin: string) => invoke<void>("tv_user_reset_pin", { ownerPin, userId, newPin }),
  compliance: () => invoke<ComplianceView>("tv_compliance"),
  setCompliance: (ownerPin: string, switches: Compliance) => invoke<ComplianceView>("tv_compliance_set", { ownerPin, switches }),
  fbrQueue: () => invoke<FbrJob[]>("tv_fbr_queue"),
  fbrRetry: () => invoke<FbrRun>("tv_fbr_retry"),
  narcotics: (from: string, to: string) => invoke<Report<NarcoticsRow>>("tv_narcotics_report", { from, to }),
  recalls: () => invoke<Report<RecallRow>>("tv_recall_report"),
  reveal: (path: string) => invoke<void>("tv_reveal_report", { path }),
  verify: () => invoke<VerifierReport>("tv_verify"),
  backups: () => invoke<BackupFile[]>("tv_backups"),
  restoreCheck: (path: string, recoveryCode: string) => invoke<RestoreReport>("tv_restore_check", { path, recoveryCode }),
  restore: (path: string, recoveryCode: string, ownerPin: string, acceptRollback = false) =>
    invoke<RestoreReport>("tv_restore", { path, recoveryCode, ownerPin, acceptRollback }),
  restoreFromBackup: (path: string, recoveryCode: string) => invoke<RestoreReport>("restore_from_backup", { path, recoveryCode }),
  lanStatus: () => invoke<LanStatus>("lan_status"),
  quarantine: () => invoke<QuarantineRow[]>("lan_quarantine"),
  pairingStart: (ownerPin: string) => invoke<{ code: string; expiresAt: string }>("lan_pairing_start", { ownerPin }),
  pairingCancel: () => invoke<void>("lan_pairing_cancel"),
  setListen: (ownerPin: string, on: boolean, port: number) => invoke<void>("lan_set_listen", { ownerPin, on, port }),
  deactivateCounter: (ownerPin: string, counterId: number) => invoke<void>("lan_counter_deactivate", { ownerPin, counterId }),
  setPrimaryAddress: (address: string) => invoke<void>("lan_set_primary_address", { address }),
  syncNow: () => invoke<SyncStatus>("lan_sync_now"),
  discover: () => invoke<Found[]>("lan_discover"),
  joinShop: (input: JoinShopInput) => invoke<JoinResult>("join_shop", { input }),
};

/** Same rule as Rust `tv_cmd::parse_address`: IPv4/IPv6 address plus a port 1024-65535. */
export function validAddress(s: string): boolean {
  const m = /^(.+):(\d{1,5})$/.exec(s.trim());
  if (!m) return false;
  const port = Number(m[2]);
  const ip = m[1].replace(/^\[|\]$/g, "");
  const v4 = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(ip);
  const okIp = v4 ? v4.slice(1).every((x) => Number(x) <= 255) : ip.includes(":");
  return okIp && port >= 1024 && port <= 65535;
}

/** Six digits, nothing else (the SPAKE2 password). */
export function validPairingCode(s: string): boolean {
  return /^\d{6}$/.test(s.trim());
}

/** Reset PIN dialog: both boxes filled and equal. The 4-6 digit rule stays in the core (auth::validate_pin). */
export function pinResetProblem(pin: string, again: string): string {
  if (!pin) return "Type the new PIN";
  if (!again) return "Type the new PIN again";
  return pin === again ? "" : "The two PINs do not match";
}

/** Seconds left on a pairing code (UTC "YYYY-MM-DD HH:MM:SS"), never negative. */
export function secondsLeft(expiresAtUtc: string, now: Date = new Date()): number {
  const t = Date.parse(expiresAtUtc.replace(" ", "T") + "Z");
  return Number.isNaN(t) ? 0 : Math.max(0, Math.floor((t - now.getTime()) / 1000));
}

/** Groups verifier issues by kind for the Red Tamper Alert ("CHAIN: 2, STOCK: 1"). */
export function issueSummary(issues: Issue[]): string {
  const counts = new Map<string, number>();
  for (const i of issues) counts.set(i.kind, (counts.get(i.kind) ?? 0) + 1);
  return [...counts.entries()].map(([k, n]) => `${k}: ${n}`).join(", ");
}

/** The browser preview has no PDF writer (the mock returns an empty path); say so instead of staying silent. Never fake a PDF. */
export const PDF_PREVIEW_NOTE = "PDF is built in the desktop app. This preview shows the rows only.";
export function pdfNote(r: { pdfPath: string } | null | undefined): string {
  return r && !r.pdfPath ? PDF_PREVIEW_NOTE : "";
}
