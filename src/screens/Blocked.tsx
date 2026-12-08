import { useState } from "react";
import { message, type StatusDto } from "../lib/api";
import { tv, type RestoreReport } from "../lib/tv";
import { useApp } from "../store/app";
import { Rehost } from "./Recovery";
import { StatusPill } from "./ui";

export default function Blocked({ status }: { status: StatusDto }) {
  const refresh = useApp((s) => s.refresh);
  const [path, setPath] = useState("");
  const [code, setCode] = useState("");
  const [r, setR] = useState<RestoreReport | null>(null);
  const [err, setErr] = useState("");
  const text =
    status.boot === "HARDWARE_MISMATCH"
      ? "This computer does not match the installation. Use the recovery code and a license issued for this machine to move it."
      : status.error ?? "The system could not start.";
  return (
    <div className="mx-auto mt-24 max-w-xl tz-section border-danger">
      <h1 className="mb-2 text-xl font-bold">TREZQORA cannot start</h1>
      <p className="mb-4">{text}</p>
      {status.machineId && <p className="text-sm">Machine ID: <b>{status.machineId}</b></p>}
      {status.boot === "HARDWARE_MISMATCH" && <div className="mt-6 border-t border-border pt-4 text-sm"><Rehost /></div>}
      <div className="mt-6 space-y-2 border-t border-border pt-4 text-sm">
        <b>Disaster Recovery: restore a backup</b>
        <input className="tz-input w-full" placeholder="Backup file path (.trezbackup)" value={path} onChange={(e) => setPath(e.target.value)} />
        <input className="tz-input w-full" placeholder="Owner recovery code" value={code} onChange={(e) => setCode(e.target.value)} />
        <button
          className="tz-btn tz-btn-primary"
          disabled={!path || !code}
          onClick={() => { setErr(""); void tv.restoreFromBackup(path, code).then((x) => { setR(x); void refresh(); }).catch((e) => setErr(message(e))); }}
        >
          Check and restore
        </button>
        {err && <p role="alert" className="tz-error">{err}</p>}
        {r && (
          <ul className="text-xs">
            {r.checks.map((c) => <li key={c.name} className="flex gap-2 py-0.5"><StatusPill kind={c.ok ? "OK" : "Blocked"} text={c.ok ? "Passed" : "Failed"} /><span>{c.name}: {c.detail}</span></li>)}
          </ul>
        )}
      </div>
    </div>
  );
}
