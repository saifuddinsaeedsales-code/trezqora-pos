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
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-page">
      <form onSubmit={submit} className="tz-card w-80 p-7 shadow-lg">
        <h2 className="mb-1 text-lg font-extrabold">Locked</h2>
        <p className="mb-3 text-sm text-muted">The bill in progress is kept. Enter your PIN to go on.</p>
        <input ref={ref} type="password" inputMode="numeric" aria-label="PIN" placeholder="PIN" className="tz-input mb-3 w-full" value={pin} onChange={(e) => setPin(e.target.value)} />
        {err && <p role="alert" className="tz-error mb-2">{err}</p>}
        <button className="tz-btn tz-btn-primary w-full">Unlock</button>
      </form>
    </div>
  );
}
