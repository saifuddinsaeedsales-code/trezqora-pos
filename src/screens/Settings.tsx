import { useCallback, useEffect, useState } from "react";
import { api, message } from "../lib/api";
import { useApp } from "../store/app";
import {
  backupSummary, fbrPosIdProblem, folderProblem, hardwareProblem, settingsApi, timezoneChangeWarning,
  type BackupSettings, type BackupStatus, type HardwareSettings, type Probe, type SettingsView,
} from "../lib/settings";
import { useUnsaved } from "../lib/guard";
import { rupeesToPaisa } from "../lib/tp";
import { formatPaisa } from "../lib/td";
import { AlertBar, PinBox, btn, btnLight, input } from "./ui";

type P = { onError: (m: string) => void; onOk: (m: string) => void };

const lbl = "block text-xs font-semibold text-muted";

/** TV09 — Printer, paper, backup folders, FBR POS ID, test print and test backup (Owner + Owner PIN, audit-logged). */
export default function SettingsTab({ onError, onOk }: P) {
  const [view, setView] = useState<SettingsView | null>(null);
  const [status, setStatus] = useState<BackupStatus | null>(null);
  const [hw, setHw] = useState<HardwareSettings | null>(null);
  const [bk, setBk] = useState<BackupSettings | null>(null);
  const [fbr, setFbr] = useState("");
  const [tzv, setTzv] = useState("");
  const [tzAck, setTzAck] = useState(false);
  const [retLimit, setRetLimit] = useState("");
  const [pin, setPin] = useState("");
  const [probes, setProbes] = useState<Probe[]>([]);
  const [busy, setBusy] = useState("");
  const ent = useApp((x) => x.status?.entitlements ?? null);
  const keyProtection = useApp((x) => x.status?.keyProtection ?? null);

  const load = useCallback(() => {
    settingsApi.get().then((v) => { setView(v); setHw(v.hardware); setBk(v.backup); setFbr(v.fbrPosId); setTzv(v.timezone); setRetLimit(formatPaisa(v.supplierReturnPinAbovePaisa)); }).catch((e) => onError(message(e)));
    settingsApi.backupStatus().then(setStatus).catch(() => setStatus(null));
  }, [onError]);
  useEffect(load, [load]);

  const dirty = !!view && !!hw && !!bk && (JSON.stringify(hw) !== JSON.stringify(view.hardware) || JSON.stringify(bk) !== JSON.stringify(view.backup) || fbr !== view.fbrPosId || tzv !== view.timezone || rupeesToPaisa(retLimit) !== view.supplierReturnPinAbovePaisa);
  useUnsaved("settings", dirty);
  if (!view || !hw || !bk) return null;

  const saved = (v: SettingsView, what: string) => { void useApp.getState().refresh(); setView(v); setHw(v.hardware); setBk(v.backup); setFbr(v.fbrPosId); setTzv(v.timezone); setRetLimit(formatPaisa(v.supplierReturnPinAbovePaisa)); setTzAck(false); setPin(""); onOk(`${what} saved and audit-logged`); };
  const act = async (name: string, f: () => Promise<void>) => {
    setBusy(name);
    try { await f(); } catch (e) { onError(message(e)); } finally { setBusy(""); }
  };
  const summary = backupSummary(status);
  const hwProblem = hardwareProblem(hw);
  const bkProblem = folderProblem("Local folder", bk.localDir) || folderProblem("USB folder", bk.usbDrive) || folderProblem("Synced folder", bk.syncFolder);
  const fbrProblem = fbrPosIdProblem(fbr);
  const needPin = pin.trim() === "";
  const retPaisa = rupeesToPaisa(retLimit);

  return (
    <div className="space-y-4 text-sm">
      {ent && (
        <div className="tz-section" data-testid="licence-profile">
          <h3 className="text-sm font-bold text-tz-navy">Licence profile (read-only)</h3>
          <p className="mt-1 text-xs text-muted">Set by your TREZQORA vendor inside the signed licence; it cannot be edited here.
            {ent.explicit ? "" : " This licence predates licence profiles, so the original defaults apply."}</p>
          <dl className="mt-2 grid grid-cols-2 gap-x-4 gap-y-1 text-xs sm:grid-cols-3">
            <div><dt className="text-muted">Mode</dt><dd className="font-semibold">{ent.mode}</dd></div>
            <div><dt className="text-muted">Currency</dt><dd className="font-semibold">{ent.currency}</dd></div>
            <div><dt className="text-muted">Tax mode</dt><dd className="font-semibold">{ent.taxMode}</dd></div>
            <div><dt className="text-muted">Time zone</dt><dd className="font-semibold">{ent.timezone}</dd></div>
            <div><dt className="text-muted">Branches</dt><dd className="font-semibold">{ent.maxBranches}</dd></div>
            <div className="col-span-2 sm:col-span-3"><dt className="text-muted">Licensed modules</dt><dd className="font-semibold">{ent.modules.length ? ent.modules.join(", ") : "None"}</dd></div>
          </dl>
          <p className="mt-2 text-xs text-muted">A module that is not licensed hides its screens and refuses new entries; your data stays readable, exportable and backed up.</p>
        </div>
      )}
      <div className="tz-section">
        <AlertBar tone={summary.tone === "ok" ? "ok" : summary.tone === "warn" ? "notice" : "danger"} label="Backup">{summary.text}</AlertBar>
        <div className="mt-2 flex flex-wrap items-center gap-2">
          <button className={btn} disabled={busy !== ""} onClick={() => void act("backup", async () => {
            const r = await api.backupNow();
            const bad = r.filter((o) => !o.ok);
            const good = r.length - bad.length;
            if (bad.length) onError(`${good ? `Backup saved to ${good} place(s). ` : ""}Not saved to: ${bad.map((o) => `${o.layer} ${o.path} (${o.error})`).join("; ")}`); else onOk(`Backup saved to ${r.length} place(s)`);
            load();
          })}>{busy === "backup" ? "Backing up…" : "Back up now"}</button>
          <button className={btnLight} disabled={busy !== ""} onClick={() => void act("probe", async () => { setProbes(await settingsApi.testBackup()); })}>Test backup folders</button>
          <span className="text-xs text-muted">The counter keeps working while a backup is written. Automatic backups run about every 2 hours when something was posted, and at each shift close.</span>
        </div>
        {probes.length > 0 && (
          <ul className="mt-2 text-xs">
            {probes.map((p) => <li key={p.layer} className="border-t p-1"><b>{p.layer}</b> · {p.dir} · {p.ok ? "writable" : p.error === "folder not found" ? "NOT found: plug in the USB drive or check the folder" : `NOT writable: ${p.error}`}</li>)}
          </ul>
        )}
      </div>

      <div className="tz-section">
        <div className="flex items-center gap-2"><span>Owner PIN for every change on this page:</span><PinBox pin={pin} setPin={setPin} /></div>
        <p className="mt-1 text-xs text-muted">These settings belong to this counter ({view.counterCode}); they are not copied to other counters.</p>
      </div>

      <div className="space-y-2 tz-section">
        <b>Receipt printer</b>
        <div className="grid max-w-2xl grid-cols-2 gap-2">
          <label className="col-span-2"><span className={lbl}>Printer name (empty = the Windows default printer)</span>
            <input className={`${input} w-full`} value={hw.printerName} onChange={(e) => setHw({ ...hw, printerName: e.target.value })} /></label>
          <label><span className={lbl}>Connection</span>
            <select className={`${input} w-full`} value={hw.printerConnection} onChange={(e) => setHw({ ...hw, printerConnection: e.target.value as HardwareSettings["printerConnection"] })}>
              <option value="USB">USB (Windows printer)</option><option value="COM">COM / serial port</option><option value="NETWORK">Network (IP address)</option>
            </select></label>
          <label><span className={lbl}>Paper width</span>
            <select className={`${input} w-full`} value={hw.paperWidthMm} onChange={(e) => setHw({ ...hw, paperWidthMm: Number(e.target.value) as 58 | 80 })}>
              <option value={80}>80 mm</option><option value={58}>58 mm</option>
            </select></label>
          {hw.printerConnection !== "USB" && (
            <label className="col-span-2"><span className={lbl}>{hw.printerConnection === "NETWORK" ? "Printer address, e.g. 192.168.1.50 or 192.168.1.50:9100" : "Port, e.g. COM3"}</span>
              <input className={`${input} w-full`} value={hw.printerAddress} onChange={(e) => setHw({ ...hw, printerAddress: e.target.value })} /></label>
          )}
        </div>
        {hwProblem && <p role="alert" className="text-xs text-danger">{hwProblem}</p>}
        <div className="flex gap-2">
          <button className={btn} disabled={busy !== "" || !!hwProblem || needPin} onClick={() => void act("hw", async () => saved(await settingsApi.setHardware(pin, hw), "Printer settings"))}>Save printer</button>
          <button className={btnLight} disabled={busy !== ""} title="Sends a short test page to the SAVED printer" onClick={() => void act("print", async () => onOk(await settingsApi.testPrint()))}>Test print</button>
        </div>
        <p className="text-xs text-muted">Test print uses the saved settings: save first, then test.</p>
      </div>

      <div className="space-y-2 tz-section">
        <b>Backup folders</b>
        <div className="grid max-w-2xl gap-2">
          <label><span className={lbl}>Local folder (empty = {view.defaultBackupDir}, on this PC's data drive)</span>
            <input className={`${input} w-full`} value={bk.localDir} onChange={(e) => setBk({ ...bk, localDir: e.target.value })} /></label>
          <label><span className={lbl}>USB drive folder (used when the drive is plugged in), e.g. E:\TrezqoraBackups</span>
            <input className={`${input} w-full`} value={bk.usbDrive} onChange={(e) => setBk({ ...bk, usbDrive: e.target.value })} /></label>
          <label><span className={lbl}>Synced folder (OneDrive, Google Drive or a network share)</span>
            <input className={`${input} w-full`} value={bk.syncFolder} onChange={(e) => setBk({ ...bk, syncFolder: e.target.value })} /></label>
        </div>
        {bkProblem && <p role="alert" className="text-xs text-danger">{bkProblem}</p>}
        <div className="flex gap-2">
          <button className={btn} disabled={busy !== "" || !!bkProblem || needPin} onClick={() => void act("bk", async () => saved(await settingsApi.setBackup(pin, bk), "Backup folders"))}>Save backup folders</button>
        </div>
        <p className="text-xs text-muted">A copy on the same drive as the data does not survive a failed drive. Keep at least one copy on a USB drive or a synced folder.</p>
      </div>

      <div className="space-y-2 tz-section">
        <b>Shop timezone</b>
        <label className="block max-w-xs"><span className={lbl}>Timezone (applies to every counter; Owner PIN required)</span>
          <select className={`${input} w-full`} value={tzv} onChange={(e) => { setTzv(e.target.value); setTzAck(false); }}>
            {(view?.supportedTimezones ?? []).map((z) => <option key={z} value={z}>{z}</option>)}
          </select></label>
        {view && tzv !== view.timezone ? (
          <div className="space-y-2">
            <AlertBar tone="notice" label="Before you change the timezone" role="alert">{timezoneChangeWarning(view.timezone, tzv)}</AlertBar>
            <label className="flex items-center gap-2 text-sm font-semibold"><input type="checkbox" checked={tzAck} onChange={(e) => setTzAck(e.target.checked)} /> I understand and want to change the timezone to {tzv}</label>
          </div>
        ) : <p className="text-xs text-muted">Saved invoices and records keep their original times. Only the way days are cut changes. Close every open shift before changing it.</p>}
        <button className={btn} disabled={busy !== "" || needPin || !view || tzv === view.timezone || !tzAck} onClick={() => void act("tz", async () => saved(await settingsApi.setTimezone(pin, tzv), "Timezone"))}>Save timezone</button>
      </div>

      <div className="space-y-2 tz-section">
        <b>Supplier returns</b>
        <label className="block max-w-xs"><span className={lbl}>Owner PIN needed when a staff return is above (PKR)</span>
          <input className={`${input} w-full`} inputMode="decimal" value={retLimit} onChange={(e) => setRetLimit(e.target.value)} /></label>
        <p className="text-xs text-muted">Counts paid stock only (free goods are not counted). Applies to this counter. 0 means every paid return by staff needs the Owner PIN.</p>
        {retPaisa === null && <p role="alert" className="text-xs text-danger">Enter an amount like 5000 or 5000.00</p>}
        <button className={btn} disabled={busy !== "" || retPaisa === null || needPin || retPaisa === view.supplierReturnPinAbovePaisa} onClick={() => void act("ret", async () => saved(await settingsApi.setSupplierReturnLimit(pin, retPaisa ?? 0), "Supplier return limit"))}>Save limit</button>
      </div>

      <div className="space-y-2 tz-section">
        <b>Near-expiry sales</b>
        <p>Block the sale of stock with 30 days or less to expiry: <b>{view.blockNearExpirySale ? "ON" : "OFF"}</b></p>
        <p className="text-xs text-muted">Off by default. When on, this counter does not sell stock at the near-expiry warning level (30 days or less left) and sells the next batch instead. Expired, recalled and blocked stock is never sold, on or off. Applies to this counter.</p>
        <button className={btn} disabled={busy !== "" || needPin} onClick={() => void act("nexp", async () => saved(await settingsApi.setNearExpiryBlock(pin, !view.blockNearExpirySale), "Near-expiry sale setting"))}>{view.blockNearExpirySale ? "Turn off" : "Turn on"}</button>
      </div>

      <div className="space-y-2 tz-section">
        <b>FBR</b>
        <AlertBar tone="notice" label="FBR not connected">
          This version stores the invoices FBR needs but does not send them. Receipts for a shop with FBR switched on say "FBR PENDING" until a connection is built.
        </AlertBar>
        <label className="block max-w-xs"><span className={lbl}>FBR POS ID (stored for later; nothing is sent)</span>
          <input className={`${input} w-full`} value={fbr} onChange={(e) => setFbr(e.target.value)} /></label>
        {fbrProblem && <p role="alert" className="text-xs text-danger">{fbrProblem}</p>}
        <button className={btn} disabled={busy !== "" || !!fbrProblem || needPin} onClick={() => void act("fbr", async () => saved(await settingsApi.setFbrPosId(pin, fbr), "FBR POS ID"))}>Save FBR POS ID</button>
      </div>

      <div className="tz-section text-xs">
        <b className="text-sm">How your data is protected</b>
        <p className="mt-1">The database is encrypted (AES-256). Its key is kept on this PC, locked to this PC's hardware identity and to this Windows user (Windows data protection), so the files do not open on another computer or for another Windows user, and a copied backup is useless without your recovery code.</p>
        {keyProtection === "HARDWARE_ONLY" && <p role="status" className="mt-1 text-danger">The key is locked to this PC's hardware only for now. TREZQORA will lock it to this Windows user at the next start.</p>}
        <p className="mt-1">This protects against theft of files and backups, not against someone who can use this PC while you are signed in or who has administrator access to it. Give this Windows user a sign-in password (required); BitLocker drive encryption is recommended. If Windows is reinstalled, TREZQORA asks once for your recovery code. Keep the recovery code in a safe place, lock the counter (Ctrl+L) when you step away, and keep an off-site backup.</p>
      </div>
    </div>
  );
}
