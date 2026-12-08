import { useEffect, useRef, useState } from "react";
import { api, message } from "../lib/api";
import { useApp } from "../store/app";

/** Covers the whole UI; the in-progress bill stays in the store underneath and is untouched. */
export default function LockShield() {
  const refresh = useApp((s) => s.refresh);
  const [pin, setPin] = useState("");
  const [err, setErr] = useState("");
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => ref.current?.focus(), []);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    try {
      await api.unlock(pin);
      setPin("");
      await refresh();
    } catch (x) {
      setErr(message(x));
      setPin("");
    }
  }

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-paper">
      <form onSubmit={submit} className="w-80 rounded-xl border bg-panel p-6">
        <h2 className="mb-3 text-lg font-bold">Locked</h2>
        <input ref={ref} type="password" inputMode="numeric" placeholder="PIN" className="mb-3 w-full rounded border p-2" value={pin} onChange={(e) => setPin(e.target.value)} />
        {err && <p className="mb-2 text-sm text-red-700">{err}</p>}
        <button className="w-full rounded bg-accent p-2 font-bold text-onaccent">Unlock</button>
      </form>
    </div>
  );
}
