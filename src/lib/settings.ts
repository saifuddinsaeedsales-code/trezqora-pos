import { invoke } from "./invoke";

/** R1 Settings (Owner + Owner PIN). Same rules as Rust `settings::validate_*`; Rust is the authority. */
export interface HardwareSettings { printerName: string; printerConnection: "USB" | "COM" | "NETWORK"; printerAddress: string; paperWidthMm: 58 | 80 }
export interface BackupSettings { localDir: string; usbDrive: string; syncFolder: string }
export interface SettingsView {
  hardware: HardwareSettings; backup: BackupSettings; fbrPosId: string; fbrPosEnabled: boolean;
  /** Always false in this build: invoices are queued locally and never sent to FBR. */
  fbrConnected: boolean; counterCode: string; timezone: string; supportedTimezones: string[]; defaultBackupDir: string; dataDir: string;
  /** F4: a non-Owner's supplier return above this paid value (paisa) needs the Owner PIN. This counter only. */
  supplierReturnPinAbovePaisa: number;
  /** EA-24: true = the POS also refuses stock with 30 days or less to expiry. Default false. This counter only. */
  blockNearExpirySale: boolean;
}
export interface Probe { layer: string; dir: string; ok: boolean; error: string }
export interface BackupStatus {
  lastSuccessAt: string | null; ageMinutes: number | null; lastFailureAt: string | null; lastFailureError: string;
  failing: boolean; onlyOnDataDisk: boolean; nextSlotAt: string | null;
  /** Configured USB / synced folders that cannot be reached now, e.g. "USB folder E:\\TrezqoraBackups" (Rust `missing_folders`). */
  missingFolders?: string[];
  /** EA-16: the synced folder (off-site copy) has no recent good copy, e.g. "Synced folder D:\\OneDrive\\Trezqora: last good copy 30 h ago" (Rust `stale_folders`). */
  staleFolders?: string[];
}

export const settingsApi = {
  get: () => invoke<SettingsView>("settings_get"),
  setHardware: (ownerPin: string, input: HardwareSettings) => invoke<SettingsView>("settings_set_hardware", { ownerPin, input }),
  setBackup: (ownerPin: string, input: BackupSettings) => invoke<SettingsView>("settings_set_backup", { ownerPin, input }),
  setFbrPosId: (ownerPin: string, id: string) => invoke<SettingsView>("settings_set_fbr_pos_id", { ownerPin, id }),
  setSupplierReturnLimit: (ownerPin: string, paisa: number) => invoke<SettingsView>("settings_set_supplier_return_limit", { ownerPin, paisa }),
  setNearExpiryBlock: (ownerPin: string, on: boolean) => invoke<SettingsView>("settings_set_near_expiry_block", { ownerPin, on }),
  setTimezone: (ownerPin: string, timezone: string) => invoke<SettingsView>("settings_set_timezone", { ownerPin, timezone }),
  testBackup: () => invoke<Probe[]>("settings_test_backup"),
  testPrint: () => invoke<string>("settings_test_print"),
  backupStatus: () => invoke<BackupStatus>("backup_status"),
};

/** `host` or `host:port` (port 1-65535), as Rust `valid_net_address`. */
export function validNetAddress(a: string): boolean {
  const t = a.trim();
  const m = /^(.*):(\d+)$/.exec(t);
  const host = (m && !m[1].endsWith(":") ? m[1] : t).replace(/^\[|\]$/g, "");
  if (m && !m[1].endsWith(":")) {
    const port = Number(m[2]);
    if (!(port >= 1 && port <= 65535)) return false;
  }
  return host.length > 0 && host.length <= 100 && /^[A-Za-z0-9.:-]+$/.test(host);
}

/** The first problem with the hardware form, or "" when it can be sent. */
export function hardwareProblem(h: HardwareSettings): string {
  if (h.printerName.length > 120) return "Printer name is too long (120 characters).";
  if (h.paperWidthMm !== 58 && h.paperWidthMm !== 80) return "Paper width must be 58 or 80 mm.";
  if (h.printerConnection === "NETWORK" && !validNetAddress(h.printerAddress)) return "A network printer needs an address like 192.168.1.50 or 192.168.1.50:9100.";
  if (h.printerConnection === "COM" && !/^COM\d{1,3}$/i.test(h.printerAddress.trim())) return "A COM printer needs a port name like COM3.";
  return "";
}

/** A folder is empty (default) or a full Windows/UNC/Unix path without "..". */
export function folderProblem(label: string, v: string): string {
  const t = v.trim();
  if (!t) return "";
  if (!/^([A-Za-z]:[\\/]|\\\\|\/)/.test(t)) return `${label}: enter the full folder path, for example E:\\TrezqoraBackups.`;
  if (t.split(/[\\/]/).includes("..")) return `${label}: the path must not contain "..".`;
  return "";
}

/** Shown before the Owner can save a different timezone (retroactive day cut, nothing stored is rewritten). */
export function timezoneChangeWarning(from: string, to: string): string {
  return `Changing the shop timezone from ${from} to ${to} moves where each day starts and ends. Saved invoices and records keep their original times, but reports, day-end figures, the dashboard day and expiry dates are cut with the new zone from now on, including when you look at past dates (the same sale can appear on a different day). Every counter follows the change. Close every open shift first.`;
}

export function fbrPosIdProblem(id: string): string {
  const t = id.trim();
  return t.length <= 40 && /^[A-Za-z0-9_-]*$/.test(t) ? "" : "FBR POS ID: letters, digits, - and _ only (40 characters at most).";
}

export type BackupTone = "ok" | "warn" | "danger";

/** One line for the Owner: how fresh the last good backup is and whether anything needs attention. Never colour alone. */
export function backupSummary(s: BackupStatus | null): { tone: BackupTone; text: string } {
  if (!s) return { tone: "warn", text: "Backup status unknown." };
  if (s.lastSuccessAt === null) return { tone: "danger", text: "No backup has been taken yet. The first one runs shortly after the app starts, or press Back up now." };
  const age = s.ageMinutes ?? 0;
  const ago = age < 1 ? "just now" : age < 60 ? `${age} min ago` : age < 2880 ? `${Math.floor(age / 60)} h ago` : `${Math.floor(age / 1440)} days ago`;
  if (s.failing) return { tone: "danger", text: `The last backup attempt failed (${s.lastFailureError || "unknown reason"}). Last good backup: ${ago}.` };
  if (age > 24 * 60) return { tone: "warn", text: `Last good backup was ${ago}. Open the app on a working PC or press Back up now.` };
  if (s.missingFolders?.length) return { tone: "warn", text: `Last good backup: ${ago}. Not found: ${s.missingFolders.join(", ")}. Plug in the USB drive or check the folder; only the local copy was made.` };
  if (s.staleFolders?.length) return { tone: "warn", text: `Last good backup: ${ago}. ${s.staleFolders.join("; ")}. Check that the folder still exists and its cloud app (OneDrive or Google Drive) is signed in and syncing, then press Back up now.` };
  if (s.onlyOnDataDisk) return { tone: "warn", text: `Last good backup: ${ago}. All copies are on this PC's data drive; add a USB or synced folder in Settings.` };
  return { tone: "ok", text: `Last good backup: ${ago}.` };
}

/** The top banner: the same summary, but silent when the only issue is that every copy is on this PC's data drive
 *  (that reminder stays on the Settings screen). A failed or missing backup, one older than 24 h, or an unreachable
 *  USB / synced folder still shows. */
export function backupBanner(s: BackupStatus | null): { tone: BackupTone; text: string } | null {
  const sum = backupSummary(s);
  if (sum.tone === "ok") return null;
  if (s?.onlyOnDataDisk && backupSummary({ ...s, onlyOnDataDisk: false }).tone === "ok") return null;
  return sum;
}
