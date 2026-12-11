import { useCallback, useEffect, useState } from "react";
import { message, type Permissions } from "../lib/api";
import {
  PERMISSION_KEYS, issueSummary, pdfNote, pinResetProblem, secondsLeft, tv, validAddress,
  type BackupFile, type ComplianceView, type FbrJob, type LanStatus, type CounterRow, type NarcoticsRow, type QuarantineRow, type RecallRow, type Report,
  type RestoreReport, type UserRow, type VerifierReport,
} from "../lib/tv";
import { useApp } from "../store/app";
import { useUnsaved } from "../lib/guard";
import { clockText } from "../lib/deck";
import { Confirm, Dialog, PinBox, btn, btnLight, input, mono, pickTab, type EntryProps, type ErrProps, ErrorBar } from "./ui";
import { COPY_MAX, loadCopy, resetCopy, saveCopy, type HomeCopy } from "../lib/copy";
import SettingsTab from "./Settings";
import { MONTH_HINT, fmtShop } from "../lib/shopday";
import { profileApi, PROFILE_FIELDS, profileProblems, type PharmacyProfile } from "../lib/profile";

const TABS = ["Rights", "Compliance", "Reports", "Verifier", "Backup vault", "LAN sync", "Pharmacy profile", "Screen text", "Settings"] as const;

/** TV01 — Compliance, Granular Rights, Verifier, Backup Vault + Disaster Recovery, LAN Sync Center, Pharmacy Profile, Settings (Owner only). */
export default function Tv01({ initialTab }: EntryProps = {}) {
  const isOwner = useApp((s) => s.status?.user?.role === "OWNER");
  const tab = pickTab(TABS, initialTab, "Rights");
  const [err, setErr] = useState("");
  const [ok, setOk] = useState("");
  if (!isOwner) return <p className="text-muted">TV01 is Owner-only.</p>;
  const props = { onError: (m: string) => { setOk(""); setErr(m); }, onOk: (m: string) => { setErr(""); setOk(m); } };
  return (
    <div className="mx-auto max-w-6xl">
      <ErrorBar text={err} />
      {ok && <p className="mb-2 tz-alert tz-alert-ok text-sm text-accent-text">{ok}</p>}
      {tab === "Rights" && <Rights {...props} />}
      {tab === "Compliance" && <ComplianceTab {...props} />}
      {tab === "Reports" && <Reports {...props} />}
      {tab === "Verifier" && <Verifier {...props} />}
      {tab === "Backup vault" && <Vault {...props} />}
      {tab === "LAN sync" && <Lan {...props} />}
      {tab === "Pharmacy profile" && <ProfileForm {...props} />}
      {tab === "Screen text" && <ScreenText />}
      {tab === "Settings" && <SettingsTab {...props} />}
    </div>
  );
}

type P = ErrProps & { onOk: (m: string) => void };

// ------------------------------------------------------------------ Rights

function Rights({ onError, onOk }: P) {
  const refreshStatus = useApp((s) => s.refresh);
  const [users, setUsers] = useState<UserRow[]>([]);
  const [edit, setEdit] = useState<Record<number, Permissions>>({});
  const [pin, setPin] = useState("");
  const [nu, setNu] = useState({ username: "", fullName: "", pin: "" });
  const [resetFor, setResetFor] = useState<UserRow | null>(null);
  const load = useCallback(() => { tv.users().then((u) => { setUsers(u); setEdit({}); }).catch((e) => onError(message(e))); }, [onError]);
  useEffect(load, [load]);
  const run = (f: () => Promise<unknown>, done: string) => f().then(() => { onOk(done); load(); void refreshStatus(); }).catch((e) => onError(message(e)));
  const perms = (u: UserRow) => edit[u.id] ?? u.permissions;
  useUnsaved("user rights", Object.keys(edit).length > 0 || Object.values(nu).some((v) => v.trim() !== ""));
  return (
    <div className="space-y-4">
      <div className="flex items-center gap-2 text-sm"><span>Every change needs the Owner PIN and is audit-logged:</span><PinBox pin={pin} setPin={setPin} /></div>
      <table className="tz-table tz-card overflow-hidden">
        <thead><tr className="text-left"><th>User</th><th>Role</th>{PERMISSION_KEYS.map(([k, label]) => <th key={k} className="px-1 text-center align-bottom text-xs font-normal">{label}</th>)}<th /></tr></thead>
        <tbody>
          {users.map((u) => (
            <tr key={u.id} className={`border-t ${u.isActive ? "" : "text-muted"}`}>
              <td>{u.fullName} <span className="text-xs">({u.username})</span>{!u.isActive && <b className="ml-1 text-xs">INACTIVE</b>}</td>
              <td>{u.role}</td>
              {PERMISSION_KEYS.map(([k]) => (
                <td key={k} className="text-center">
                  <input type="checkbox" disabled={u.role === "OWNER" || !u.isActive} checked={u.role === "OWNER" || !!perms(u)[k]}
                    onChange={(e) => setEdit({ ...edit, [u.id]: { ...perms(u), [k]: e.target.checked } })} />
                </td>
              ))}
              <td className="space-x-1 whitespace-nowrap">
                {u.role === "CASHIER" && edit[u.id] && <button className={btn} onClick={() => void run(() => tv.setPermissions(pin, u.id, edit[u.id]), `Rights saved for ${u.username}`)}>Save</button>}
                {u.role === "CASHIER" && <button className={btnLight} onClick={() => void run(() => tv.setActive(pin, u.id, !u.isActive), u.isActive ? "User deactivated" : "User activated")}>{u.isActive ? "Deactivate" : "Activate"}</button>}
                {u.role === "CASHIER" && <button className={btnLight} onClick={() => setResetFor(u)}>Reset PIN</button>}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      {resetFor && <ResetPinDialog user={resetFor} onClose={() => setResetFor(null)} onSave={(p) => void run(() => tv.resetPin(pin, resetFor.id, p), "PIN reset")} />}
      <p className="text-xs text-muted">Cost, profit and blind-closing figures stay hidden from cashiers whatever is ticked. Changes apply to an open session at once.</p>
      <form className="flex flex-wrap items-end gap-2 tz-section text-sm" onSubmit={(e) => { e.preventDefault(); void run(() => tv.createUser(pin, { ...nu, permissions: { pos_sale: true } }), "Cashier created"); setNu({ username: "", fullName: "", pin: "" }); }}>
        <b className="w-full">New cashier</b>
        <input className={input} placeholder="username" value={nu.username} onChange={(e) => setNu({ ...nu, username: e.target.value })} />
        <input className={input} placeholder="Full name" value={nu.fullName} onChange={(e) => setNu({ ...nu, fullName: e.target.value })} />
        <input className={`${input} w-28`} type="password" placeholder="PIN 4-6" value={nu.pin} onChange={(e) => setNu({ ...nu, pin: e.target.value })} />
        <button className={btn}>Create</button>
      </form>
    </div>
  );
}

/** Cashier PIN reset: two masked boxes in the themed dialog (no browser prompt box). The core still checks the PIN rules and the Owner PIN. */
function ResetPinDialog({ user, onClose, onSave }: { user: UserRow; onClose: () => void; onSave: (pin: string) => void }) {
  const [pin, setPin] = useState("");
  const [again, setAgain] = useState("");
  const [err, setErr] = useState("");
  const close = () => { setPin(""); setAgain(""); setErr(""); onClose(); };
  const digits = (v: string) => v.replace(/\D/g, "");
  const save = () => {
    const problem = pinResetProblem(pin, again);
    if (problem) return setErr(problem);
    const p = pin;
    close();
    onSave(p);
  };
  return (
    <Dialog title={`Reset PIN for ${user.username}`} onClose={close}>
      <form className="space-y-2 text-sm" onSubmit={(e) => { e.preventDefault(); save(); }}>
        <label className="flex flex-col gap-1.5">New PIN (4-6 digits)<input autoFocus type="password" inputMode="numeric" autoComplete="off" maxLength={6} className={input} value={pin} onChange={(e) => { setErr(""); setPin(digits(e.target.value)); }} /></label>
        <label className="flex flex-col gap-1.5">Repeat new PIN<input type="password" inputMode="numeric" autoComplete="off" maxLength={6} className={input} value={again} onChange={(e) => { setErr(""); setAgain(digits(e.target.value)); }} /></label>
        {err && <p role="alert" className="tz-error">{err}</p>}
        <div className="flex flex-wrap justify-end gap-2">
          <button type="button" className={btnLight} onClick={close}>Cancel (Esc)</button>
          <button className={btn}>Reset PIN</button>
        </div>
      </form>
    </Dialog>
  );
} // end ResetPinDialog

// ------------------------------------------------------------------ Compliance

function ComplianceTab({ onError, onOk }: P) {
  const [view, setView] = useState<ComplianceView | null>(null);
  const [jobs, setJobs] = useState<FbrJob[]>([]);
  const [pin, setPin] = useState("");
  const load = useCallback(() => {
    tv.compliance().then(setView).catch((e) => onError(message(e)));
    tv.fbrQueue().then(setJobs).catch((e) => onError(message(e)));
  }, [onError]);
  useEffect(load, [load]);
  if (!view) return null;
  const s = view.switches;
  const toggle = (k: keyof typeof s) =>
    tv.setCompliance(pin, { ...s, [k]: !s[k] }).then((v) => { setView(v); onOk("Saved and audit-logged"); }).catch((e) => onError(message(e)));
  const row = (k: keyof typeof s, title: string, note: string) => (
    <div className="flex items-start gap-3 border-t py-2">
      <button className={s[k] ? btn : btnLight} onClick={() => void toggle(k)}>{s[k] ? "ON" : "OFF"}</button>
      <div><b>{title}</b><p className="text-xs text-muted">{note}</p></div>
    </div>
  );
  // FBR (11 Dec 2026): OFF to ON only when Rust says it can (licence module AND a connector; none exists yet).
  // While ON (older database) it can still be turned OFF.
  function fbrSwitch() {
    const title = "FBR Tier-1 POS";
    if (!s.fbrPosEnabled && !view?.fbrCanEnable) return (
      <div className="flex items-start gap-3 border-t py-2">
        <span className="rounded border px-2 py-1 text-xs text-muted">Not available</span>
        <div><b>{title}</b><p className="text-xs text-muted">{view?.fbrUnavailableReason}</p></div>
      </div>
    );
    return row("fbrPosEnabled", title, s.fbrPosEnabled && !view?.fbrCanEnable
      ? "ON from an older version. New sales are marked FBR PENDING and queued; nothing is sent. Turn OFF to stop this."
      : "New sales are marked FBR PENDING and queued.");
  } // end fbrSwitch
  return (
    <div className="space-y-4 text-sm">
      <div className="tz-section">
        <div className="mb-2 flex items-center gap-2"><span>Owner PIN for changes:</span><PinBox pin={pin} setPin={setPin} /></div>
        {row("drap2dEnabled", "DRAP 2D Track & Trace", "Blind verify of every pack is mandatory at the counter when ON.")}
        {fbrSwitch()}
        {row("srbTaxEnabled", "SRB / provincial tax slabs", "Records that provincial slabs apply. Tax always comes from each medicine's line-level tax_bp.")}
      </div>
      <div className="tz-section">
        <div className="mb-2 flex items-center gap-3">
          <b>FBR offline queue</b><span>{view.fbrPending} pending</span>
          <span className="rounded bg-warn px-2 text-xs">Transport: not configured (no live sending)</span>
          <button className={btnLight} onClick={() => void tv.fbrRetry().then((r) => { onOk(`Tried ${r.attempted}; still pending ${r.stillPending}`); load(); }).catch((e) => onError(message(e)))}>Retry now</button>
        </div>
        <table className="tz-table text-xs">
          <thead><tr className="text-left"><th>Invoice</th><th>Status</th><th>Attempts</th><th>Next try</th><th>Last error</th></tr></thead>
          <tbody>{jobs.map((j) => <tr key={j.id} className="border-t"><td className={mono}>{j.invoiceNumber}</td><td>{j.status}</td><td>{j.attempts}</td><td>{fmtShop(j.nextAttemptAt)}</td><td>{j.lastError}</td></tr>)}</tbody>
        </table>
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ Reports

function Reports({ onError }: P) {
  const [from, setFrom] = useState("");
  const [to, setTo] = useState("");
  const [narc, setNarc] = useState<Report<NarcoticsRow> | null>(null);
  const [rec, setRec] = useState<Report<RecallRow> | null>(null);
  const reveal = (p: string) => tv.reveal(p).catch((e) => onError(message(e)));
  return (
    <div className="space-y-4 text-sm">
      <div className="tz-section">
        <div className="mb-2 flex flex-wrap items-center gap-2">
          <b>Narcotics register</b>
          <input type="date" className={input} value={from} onChange={(e) => setFrom(e.target.value)} />
          <input type="date" className={input} value={to} onChange={(e) => setTo(e.target.value)} />
          <button className={btn} onClick={() => void tv.narcotics(from, to).then(setNarc).catch((e) => onError(message(e)))}>Build PDF</button>
          {narc?.pdfPath && <button className={btnLight} onClick={() => void reveal(narc.pdfPath)}>Show PDF</button>}
        </div>
        <p className="mb-2 text-xs text-muted">{MONTH_HINT}{pdfNote(narc) && ` ${pdfNote(narc)}`}</p>
        {narc && (
          <table className="tz-table text-xs">
            <thead><tr className="text-left"><th>Date</th><th>Medicine</th><th>Batch</th><th>Type</th><th>Ref</th><th className="text-right">In</th><th className="text-right">Out</th><th className="text-right">Balance</th><th>Patient / Doctor / Rx</th></tr></thead>
            <tbody>{narc.rows.map((r, i) => (
              <tr key={i} className="border-t"><td>{r.localDate}</td><td>{r.medicine}</td><td>{r.batchNumber}</td><td>{r.entryType}</td><td className={mono}>{r.refNumber}</td>
                <td className={`text-right ${mono}`}>{r.qtyInEa || ""}</td><td className={`text-right ${mono}`}>{r.qtyOutEa || ""}</td><td className={`text-right ${mono}`}>{r.runningBalanceEa}</td>
                <td>{r.patientName && `${r.patientName} / ${r.doctorName} / ${r.prescriptionRef}`}</td></tr>
            ))}</tbody>
          </table>
        )}
      </div>
      <div className="tz-section">
        <div className="mb-2 flex items-center gap-2">
          <b>DRAP recall report</b>
          <button className={btn} onClick={() => void tv.recalls().then(setRec).catch((e) => onError(message(e)))}>Build PDF</button>
          {rec?.pdfPath && <button className={btnLight} onClick={() => void reveal(rec.pdfPath)}>Show PDF</button>}
        </div>
        {pdfNote(rec) && <p className="mb-2 text-xs text-muted">{pdfNote(rec)}</p>}
        {rec && (
          <table className="tz-table text-xs">
            <thead><tr className="text-left"><th>Date</th><th>Recall</th><th>Medicine</th><th>Batch</th><th>Reason</th><th className="text-right">Stock left</th><th className="text-right">Sold</th><th className="text-right">Invoices</th></tr></thead>
            <tbody>{rec.rows.map((r) => (
              <tr key={r.recallRef} className="border-t"><td>{r.localDate}</td><td>{r.recallRef}</td><td>{r.medicine}</td><td>{r.batchNumber}</td><td>{r.reason}</td>
                <td className={`text-right ${mono}`}>{r.stockLeftEa}</td><td className={`text-right ${mono}`}>{r.soldEa}</td><td className={`text-right ${mono}`}>{r.invoices}</td></tr>
            ))}</tbody>
          </table>
        )}
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ Verifier

function Verifier({ onError }: P) {
  const [r, setR] = useState<VerifierReport | null>(null);
  const [busy, setBusy] = useState(false);
  const setLedger = useApp((s) => s.setLedger);
  // The front page shows the outcome of this real check too.
  const keep = (v: VerifierReport) => {
    setR(v);
    setLedger(v.ok && v.chainsChecked < 1 ? null : { ok: v.ok, at: clockText(), chains: v.chainsChecked, rows: v.rowsChecked, detail: v.ok ? "" : issueSummary(v.issues) });
  };
  return (
    <div className="space-y-3 text-sm">
      <button className={btn} disabled={busy} onClick={() => { setBusy(true); void tv.verify().then(keep).catch((e) => onError(message(e))).finally(() => setBusy(false)); }}>
        {busy ? "Verifying…" : "Verify everything now"}
      </button>
      <p className="text-xs text-muted">Checks every hash chain and items digest, payments = invoice totals, stock cache = movements, party balances = ledger, narcotics register = controlled stock. It never repairs anything.</p>
      {r && (r.ok ? (
        <p className="rounded bg-primary-soft p-3 text-accent-text">All checks pass: {r.chainsChecked} chains, {r.rowsChecked} rows.</p>
      ) : (
        <div className="rounded border-2 border-danger bg-danger-soft p-3">
          <b className="text-danger">RED TAMPER ALERT — {issueSummary(r.issues)}</b>
          <ul className="mt-2 list-disc pl-5 text-xs">{r.issues.slice(0, 200).map((i, n) => <li key={n}><b>{i.kind}</b> {i.detail}</li>)}</ul>
        </div>
      ))}
    </div>
  );
}

// ------------------------------------------------------------------ Backup vault + Disaster Recovery

function Checks({ r }: { r: RestoreReport }) {
  return (
    <ul className="mt-2 text-xs">
      {r.checks.map((c) => <li key={c.name} className={c.ok ? "text-accent-text" : "text-danger"}><b>{c.ok ? "PASS" : "FAIL"}</b> {c.name}: {c.detail}</li>)}
    </ul>
  );
}

function Vault({ onError, onOk }: P) {
  const refreshStatus = useApp((s) => s.refresh);
  const [ask, setAsk] = useState(false);
  const [files, setFiles] = useState<BackupFile[]>([]);
  const [path, setPath] = useState("");
  const [code, setCode] = useState("");
  const [pin, setPin] = useState("");
  const [check, setCheck] = useState<RestoreReport | null>(null);
  const [typed, setTyped] = useState("");
  // M3: the only failed check is the rollback check, so the Owner may accept the loss deliberately.
  const rollbackOnly = !!check && !check.ok && check.rollbackNeeded && check.checks.every((c) => c.ok || c.name === "rollback");
  const accepted = rollbackOnly && typed.trim() === "REMOVE";
  useEffect(() => { tv.backups().then(setFiles).catch((e) => onError(message(e))); }, [onError]);
  useUnsaved("recovery code", code.trim() !== "" && !check?.restored);
  return (
    <div className="space-y-4 text-sm">
      <div className="tz-section">
        <b>Backups found</b>
        <ul className="mt-2 max-h-60 overflow-auto text-xs">
          {files.map((f) => (
            <li key={f.path} className={`cursor-pointer border-t p-1 ${path === f.path ? "bg-raised" : ""}`} onClick={() => { setPath(f.path); setCheck(null); setTyped(""); }}>
              <span className={mono}>{f.name}</span> · {(f.sizeBytes / 1024).toFixed(0)} KB · {f.recordedSha ? "SHA-256 recorded" : "no SHA-256 record here"}
            </li>
          ))}
          {files.length === 0 && <li className="text-muted">No backup files in the configured folders.</li>}
        </ul>
      </div>
      <div className="space-y-2 tz-section">
        <b>1-Click Disaster Recovery</b>
        <input className={`${input} w-full`} placeholder="Backup file path" value={path} onChange={(e) => { setPath(e.target.value); setCheck(null); setTyped(""); }} />
        <input className={`${input} w-full`} placeholder="Owner recovery code" value={code} onChange={(e) => setCode(e.target.value)} />
        <div className="flex items-center gap-2">
          <button className={btnLight} disabled={!path || !code} onClick={() => void tv.restoreCheck(path, code).then(setCheck).catch((e) => onError(message(e)))}>Check backup</button>
          <PinBox pin={pin} setPin={setPin} />
          <button className={btn} disabled={!check?.ok && !accepted} onClick={() => setAsk(true)}>Restore</button>
          {ask && <Confirm title={accepted ? "Remove records and restore?" : "Replace the live database?"}
            text={accepted
              ? "Records posted after this backup will be removed from the live database. The current files are kept beside it."
              : "The backup replaces the live database. The current files are kept beside it."}
            yes="Restore now" onNo={() => setAsk(false)}
            onYes={() => { setAsk(false); void tv.restore(path, code, pin, accepted).then((r) => { setCheck(r); setTyped(""); if (r.restored) onOk("Restored. Sign in again."); void refreshStatus(); }).catch((e) => onError(message(e))); }} />}
        </div>
        {rollbackOnly && (
          <div role="alert" className="space-y-2 border border-danger p-2 text-xs">
            <p className="text-danger"><b>Warning: this backup is older than the data on this computer.</b></p>
            <p>Restoring it removes records posted after the backup was taken:</p>
            <ul>{check.dropped.map((d) => <li key={d.table}><span className={mono}>{d.table}</span>: {d.rows}</li>)}</ul>
            <p>The current files are kept beside the restored database. Only the Owner can accept this, with the Owner PIN.</p>
            <label className="flex items-center gap-2">Type REMOVE to accept:
              <input className={input} value={typed} onChange={(e) => setTyped(e.target.value)} />
            </label>
          </div>
        )}
        <p className="text-xs text-muted">The backup is checked first (SHA-256, recovery code, integrity, every hash chain and cross-check). Nothing is switched unless all pass.</p>
        {check && <Checks r={check} />}
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ LAN Sync Center

function Lan({ onError, onOk }: P) {
  const [st, setSt] = useState<LanStatus | null>(null);
  const [retire, setRetire] = useState<CounterRow | null>(null);
  const [pin, setPin] = useState("");
  const [code, setCode] = useState<{ code: string; expiresAt: string } | null>(null);
  const [left, setLeft] = useState(0);
  const [port, setPort] = useState("47815");
  const [addr, setAddr] = useState("");
  useUnsaved("counter address", addr.trim() !== "");
  const load = useCallback(() => { tv.lanStatus().then((s) => { setSt(s); setPort(String(s.local.lanPort)); }).catch((e) => onError(message(e))); }, [onError]);
  useEffect(load, [load]);
  useEffect(() => {
    if (!code) return;
    const h = setInterval(() => { setLeft(secondsLeft(code.expiresAt)); load(); }, 1000);
    return () => clearInterval(h);
  }, [code, load]);
  if (!st) return null;
  const primary = st.local.isPrimary;
  return (
    <div className="space-y-4 text-sm">
      <div className="tz-section">
        <p>This counter: <b>C{st.local.selfCounterId}</b> ({primary ? "main counter" : "secondary"}) · Sync {st.local.lanEnabled ? "on" : "off"}
          {primary && <> · Server {st.serverAddress ?? "starting…"}</>}
          {!primary && <> · Waiting to send: {st.pendingPush}</>}</p>
        {st.lastSync && <p className={st.lastSync.ok ? "text-accent-text" : "text-danger"}>Last sync {fmtShop(st.lastSync.at)}: {st.lastSync.ok ? `sent ${st.lastSync.pushed}, received ${st.lastSync.pulled}` : st.lastSync.error}</p>}
        <div className="mt-2 flex items-center gap-2"><span>Owner PIN:</span><PinBox pin={pin} setPin={setPin} /></div>
      </div>
      {primary ? (
        <>
          <div className="space-y-2 tz-section">
            <b>Network access</b>
            <p className="text-xs text-muted">OFF (default): the sync server listens on 127.0.0.1 only. Turn ON to let paired counters on this network connect. Every request is encrypted and signed.</p>
            <div className="flex items-center gap-2">
              <button className={st.local.listenLan ? btn : btnLight} onClick={() => void tv.setListen(pin, !st.local.listenLan, Number(port)).then(() => { onOk("Saved"); setTimeout(load, 1500); }).catch((e) => onError(message(e)))}>
                {st.local.listenLan ? "ON" : "OFF"}
              </button>
              <span>Port</span><input className={`${input} w-24`} value={port} onChange={(e) => setPort(e.target.value)} />
            </div>
          </div>
          <div className="space-y-2 tz-section">
            <b>Pair a new counter</b>
            {code && left > 0 && st.pairingOpen ? (
              <p>Type this code on the new counter: <span className="ml-2 rounded bg-raised px-3 py-1 text-2xl font-bold tracking-widest">{code.code}</span> <span className="ml-2 text-xs">{left}s left · wrong tries {st.pairingWrongAttempts}/5</span>
                <button className={`${btnLight} ml-3`} onClick={() => void tv.pairingCancel().then(() => setCode(null))}>Cancel</button></p>
            ) : (
              <button className={btn} onClick={() => void tv.pairingStart(pin).then((c) => { setCode(c); setLeft(secondsLeft(c.expiresAt)); load(); }).catch((e) => onError(message(e)))}>Show pairing code</button>
            )}
            {code && !st.pairingOpen && <p className="text-xs text-muted">Pairing window closed (used, expired, or 5 wrong codes).</p>}
          </div>
        </>
      ) : (
        <div className="space-y-2 tz-section">
          <b>Main counter address</b>
          <div className="flex items-center gap-2">
            <input className={`${input} w-56`} placeholder="192.168.1.10:47815" value={addr} onChange={(e) => setAddr(e.target.value)} />
            <button className={btnLight} disabled={!validAddress(addr)} onClick={() => void tv.setPrimaryAddress(addr).then(() => onOk("Saved")).catch((e) => onError(message(e)))}>Save</button>
            <button className={btn} onClick={() => void tv.syncNow().then((s) => { s.ok ? onOk(`Synced: sent ${s.pushed}, received ${s.pulled}`) : onError(s.error); load(); }).catch((e) => onError(message(e)))}>Sync now</button>
          </div>
        </div>
      )}
      <table className="tz-table tz-card overflow-hidden">
        <thead><tr className="text-left"><th>Counter</th><th>Name</th><th>Role</th><th>Paired</th><th>Last seen</th><th>Active</th><th /></tr></thead>
        <tbody>{st.counters.map((c) => (
          <tr key={c.id} className="border-t"><td className={mono}>{c.counterCode}</td><td>{c.counterName}</td><td>{c.isPrimary ? "Main" : "Secondary"}</td><td>{fmtShop(c.pairedAt)}</td><td>{fmtShop(c.lastSeenAt)}</td><td>{c.isActive ? "Yes" : "No"}</td>
            <td>{primary && !c.isPrimary && c.isActive && <button className={btnLight} onClick={() => setRetire(c)}>Retire</button>}</td></tr>
        ))}</tbody>
      </table>
      {retire && <Confirm title={`Retire ${retire.counterCode}?`} text="Its key stops working at once." yes="Retire counter" onNo={() => setRetire(null)}
        onYes={() => { const c = retire; setRetire(null); void tv.deactivateCounter(pin, c.id).then(load).catch((e) => onError(message(e))); }} />}
      <Quarantine onError={onError} />
    </div>
  );
}

/** Owner view of rows held by LAN sync (view only; resolving them is a later feature). */
function Quarantine({ onError }: { onError: (m: string) => void }) {
  const [rows, setRows] = useState<QuarantineRow[] | null>(null);
  useEffect(() => { tv.quarantine().then(setRows).catch((e) => onError(message(e))); }, [onError]);
  if (!rows) return null;
  return (
    <div className="space-y-1 tz-section">
      <b>Sync quarantine</b>
      {rows.length === 0 ? <p className="text-xs text-muted">Nothing held. Every row from other counters was applied.</p> : (
        <>
          <p className="text-xs text-muted">{rows.length} row(s) from other counters are held because they conflict with data here. They are kept exactly as received; nothing was discarded or merged.</p>
          <table className="tz-table text-xs">
            <thead><tr className="text-left"><th>From</th><th>Record</th><th>Change</th><th>Reason</th><th>Waits on</th><th>Held at</th></tr></thead>
            <tbody>{rows.map((r) => (
              <tr key={r.id} className="border-t"><td className={mono}>{r.originCounter}</td><td className={mono}>{r.entityTable} {r.entityId}</td><td>{r.operation}</td><td>{r.reason}</td><td className={mono}>{r.dependsOn}</td><td>{fmtShop(r.heldAt)}</td></tr>
            ))}</tbody>
          </table>
        </>
      )}
    </div>
  );
}

/** TV07: the pharmacy's own identity, used in the app header and at the top of every customer bill. */
function ProfileForm({ onError, onOk }: P) {
  const loadProfile = useApp((s) => s.loadProfile);
  const [saved, setSaved] = useState<PharmacyProfile | null>(null);
  const [form, setForm] = useState<PharmacyProfile | null>(null);
  const [pin, setPin] = useState("");
  useEffect(() => {
    profileApi.get().then((p) => { setSaved(p); setForm(p); }).catch((e) => onError(message(e)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const dirty = !!form && !!saved && PROFILE_FIELDS.some((f) => form[f.key] !== saved[f.key]);
  useUnsaved("pharmacy profile", dirty);
  if (!form) return <p>Loading…</p>;
  const problems = profileProblems(form);
  async function save() {
    if (!form) return;
    try {
      const p = await profileApi.set(pin, form);
      setSaved(p); setForm(p); setPin(""); onError(""); onOk("Pharmacy profile saved. New bills and reprints use it.");
      await loadProfile();
    } catch (e) { setPin(""); onOk(""); onError(message(e)); }
  }
  return (
    <div className="grid gap-3 text-sm md:grid-cols-[minmax(0,1fr)_minmax(0,20rem)]">
      <div className="space-y-2 tz-section">
        {PROFILE_FIELDS.map((f) => (
          <label key={f.key} className="block">
            {f.label}
            <input className={`${input} mt-1 w-full`} maxLength={f.max} value={form[f.key]} onChange={(e) => setForm({ ...form, [f.key]: e.target.value })} />
          </label>
        ))}
        {problems.map((p) => <p key={p} role="alert" className="text-danger">{p}</p>)}
        <div className="flex gap-2">
          <PinBox pin={pin} setPin={setPin} />
          <button className={btn} disabled={!dirty || !pin || problems.length > 0} onClick={() => void save()}>Save profile</button>
        </div>
      </div>
      <div>
        <p className="mb-1 text-xs text-muted">Top and bottom of a customer bill</p>
        <div className="thermal text-center break-words">
          <div className="font-bold">{form.name}</div>
          <div>{form.address}</div>
          <div>{form.phone}</div>
          {form.drugLicenseNo && <div>DRAP Lic: {form.drugLicenseNo}</div>}
          {form.ntnStrn && <div>NTN/STRN: {form.ntnStrn}</div>}
          <div>{form.tagline}</div>
          <div className="my-2 border-y border-dashed border-black py-2">items, totals, payment</div>
          <div>{form.footer}</div>
        </div>
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ Front page and dashboard wording (TV08)

const TEXT_GROUPS: { title: string; fields: [keyof HomeCopy, string][] }[] = [
  { title: "Front page", fields: [["frontKicker", "Small heading"], ["frontLine1", "Headline, first line"], ["frontLine2", "Headline, second line"], ["frontNote", "Note under headline"]] },
  { title: "Dashboard", fields: [["dashLine1", "Headline, first line"], ["dashLine2", "Headline, second line"], ["dashNote", "Note under headline"]] },
];

function ScreenText() {
  const [saved, setSaved] = useState(loadCopy);
  const [form, setForm] = useState(saved);
  const [note, setNote] = useState("");
  useUnsaved("screen text", (Object.keys(form) as (keyof HomeCopy)[]).some((k) => form[k] !== saved[k]));
  const apply = (next: HomeCopy, text: string) => { setSaved(next); setForm(next); setNote(text); };
  return (
    <div className="space-y-3 text-sm">
      <p className="text-muted">Saved on this computer. A line left empty shows the default text.</p>
      <div className="grid gap-3 md:grid-cols-2">
        {TEXT_GROUPS.map((g) => (
          <fieldset key={g.title} className="space-y-2 tz-section">
            <legend className="px-1 font-bold">{g.title}</legend>
            {g.fields.map(([k, label]) => (
              <label key={k} className="block">
                {g.title}: {label.toLowerCase()}
                <input className={`${input} mt-1 w-full`} maxLength={COPY_MAX} value={form[k]} onChange={(e) => { setForm({ ...form, [k]: e.target.value }); setNote(""); }} />
              </label>
            ))}
          </fieldset>
        ))}
      </div>
      <div className="flex items-center gap-2">
        <button className={btn} onClick={() => { saveCopy(form); apply(loadCopy(), "Saved."); }}>Save text</button>
        <button className={btnLight} onClick={() => apply(resetCopy(), "Default text restored.")}>Reset to default</button>
        {note && <span role="status" className="text-accent-text">{note}</span>}
      </div>
    </div>
  );
}
