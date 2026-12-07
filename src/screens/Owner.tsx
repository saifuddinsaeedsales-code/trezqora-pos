import { useState } from "react";
import { api, message, type ChainHealthDto } from "../lib/api";
import { useApp } from "../store/app";

export default function Owner() {
  const status = useApp((s) => s.status);
  const [chain, setChain] = useState<ChainHealthDto | null>(null);
  const [out, setOut] = useState("");

  async function run<T>(f: () => Promise<T>, show: (v: T) => void) {
    try {
      show(await f());
    } catch (e) {
      setOut(message(e));
    }
  }

  return (
    <div className="max-w-2xl space-y-4">
      <section className="rounded border bg-white p-4 text-sm">
        <b>License</b>
        <p>Plan: {status?.plan} · State: {status?.licenseState} · Days left: {status?.licenseDaysLeft}</p>
        <p>Clock: {status?.clockState} · Machine: {status?.machineId}</p>
      </section>
      <section className="rounded border bg-white p-4 text-sm">
        <button className="rounded bg-[#0b1f3a] px-3 py-1 text-white" onClick={() => void run(api.chainHealth, setChain)}>Verify hash chain</button>
        {chain && (
          <p className={chain.ok ? "mt-2 text-green-700" : "mt-2 text-red-700"}>
            {chain.ok ? `OK — ${chain.chainsChecked} chains, ${chain.rowsChecked} rows` : chain.issues.join("; ")}
          </p>
        )}
      </section>
      <section className="rounded border bg-white p-4 text-sm">
        <button
          className="rounded bg-[#0b1f3a] px-3 py-1 text-white"
          onClick={() => void run(api.backupNow, (r) => setOut(r.map((o) => `${o.layer}: ${o.ok ? "OK" : "FAILED " + o.error}`).join("\n")))}
        >
          Back up now
        </button>
        <pre className="mt-2 whitespace-pre-wrap">{out}</pre>
      </section>
    </div>
  );
}
