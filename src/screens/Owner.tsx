import { useState } from "react";
import { api, message, type ChainHealthDto } from "../lib/api";
import { clockText, ledgerFromChain } from "../lib/deck";
import { useApp } from "../store/app";

export default function Owner() {
  const status = useApp((s) => s.status);
  const setLedger = useApp((s) => s.setLedger);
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
    <div className="mx-auto max-w-2xl space-y-4">
      <h1 className="text-lg font-bold">Licence &amp; backup</h1>
      <section className="rounded border bg-panel p-4 text-sm">
        <b>License</b>
        <p>Plan: {status?.plan} · State: {status?.licenseState} · Days left: {status?.licenseDaysLeft}</p>
        <p>Clock: {status?.clockState} · Machine: {status?.machineId}</p>
      </section>
      <section className="rounded border bg-panel p-4 text-sm">
        <button className="rounded bg-accent px-3 py-1 font-bold text-onaccent" onClick={() => void run(api.chainHealth, (r) => { setChain(r); setLedger(ledgerFromChain(r, clockText())); })}>Verify hash chain</button>
        {chain && (
          <p className={chain.ok ? "mt-2 text-green-700" : "mt-2 text-red-700"}>
            {chain.ok ? `OK — ${chain.chainsChecked} chains, ${chain.rowsChecked} rows` : chain.issues.join("; ")}
          </p>
        )}
      </section>
      <section className="rounded border bg-panel p-4 text-sm">
        <button
          className="rounded bg-accent px-3 py-1 font-bold text-onaccent"
          onClick={() => void run(api.backupNow, (r) => setOut(r.map((o) => `${o.layer}: ${o.ok ? "OK" : "FAILED " + o.error}`).join("\n")))}
        >
          Back up now
        </button>
        <pre className="mt-2 whitespace-pre-wrap">{out}</pre>
      </section>
    </div>
  );
}
