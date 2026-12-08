import { useState } from "react";
import { api, message } from "../lib/api";
import TrezqoraLogo from "../brand/TrezqoraLogo";
import { useApp } from "../store/app";

export default function Login() {
  const refresh = useApp((s) => s.refresh);
  const [username, setUsername] = useState("");
  const [pin, setPin] = useState("");
  const [err, setErr] = useState("");
  const [busy, setBusy] = useState(false);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    setErr("");
    try {
      await api.login(username, pin);
      setPin("");
      await refresh();
    } catch (x) {
      setErr(message(x));
      setPin("");
    } finally {
      setBusy(false);
    }
  }

  return (
    <form onSubmit={submit} className="mx-auto mt-[10vh] w-96 max-w-[92vw] rounded-xl border bg-panel p-6 shadow">
      <div className="mb-4 flex justify-center"><TrezqoraLogo size="lg" /></div>
      <h1 className="mb-4 text-center text-xl font-bold">Sign in</h1>
      <label className="mb-1 block text-sm">Username</label>
      <input autoFocus className="mb-3 w-full rounded border p-2" value={username} onChange={(e) => setUsername(e.target.value)} />
      <label className="mb-1 block text-sm">PIN</label>
      <input className="mb-3 w-full rounded border p-2" type="password" inputMode="numeric" value={pin} onChange={(e) => setPin(e.target.value)} />
      {err && <p role="alert" className="mb-3 text-sm text-red-700">⚠ {err}</p>}
      <button disabled={busy || !username || !pin} className="w-full rounded bg-accent p-2 font-bold text-onaccent disabled:opacity-50">Sign in</button>
    </form>
  );
}
