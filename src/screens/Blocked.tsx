import { useState } from "react";
import { message, type StatusDto } from "../lib/api";
import { tv, type RestoreReport } from "../lib/tv";
import { useApp } from "../store/app";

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
    <div className="mx-auto mt-24 max-w-xl rounded border border-red-300 bg-panel p-6">
      <h1 className="mb-2 text-xl font-bold">TREZQORA cannot start</h1>
      <p className="mb-4">{text}</p>
      {status.machineId && <p className="text-sm">Machine ID: <b>{status.machineId}</b></p>}
      <div className="mt-6 space-y-2 border-t pt-4 text-sm">
        <b>Disaster Recovery: restore a backup</b>
        <input className="w-full rounded border p-2" placeholder="Backup file path (.trezbackup)" value={path} onChange={(e) => setPath(e.target.value)} />
        <input className="w-full rounded border p-2" placeholder="Owner recovery code" value={code} onChange={(e) => setCode(e.target.value)} />
        <button
          className="rounded bg-accent px-3 py-1 font-bold text-onaccent disabled:opacity-50"
          disabled={!path || !code}
          onClick={() => { setErr(""); void tv.restoreFromBackup(path, code).then((x) => { setR(x); void refresh(); }).catch((e) => setErr(message(e))); }}
        >
          Check and restore
        </button>
        {err && <p className="text-red-700">{err}</p>}
        {r && (
          <ul className="text-xs">
            {r.checks.map((c) => <li key={c.name} className={c.ok ? "text-green-700" : "text-red-700"}>{c.ok ? "✓" : "✗"} {c.name}: {c.detail}</li>)}
          </ul>
        )}
      </div>
    </div>
  );
}
