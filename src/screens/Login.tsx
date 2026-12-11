import { useState } from "react";
import { api, message } from "../lib/api";
import TrezqoraLogo from "../brand/TrezqoraLogo";
import { useApp } from "../store/app";
import { ResetOwnerPin, UnlockClock } from "./Recovery";

export default function Login() {
  const refresh = useApp((s) => s.refresh);
  const [username, setUsername] = useState("");
  const [pin, setPin] = useState("");
  const [err, setErr] = useState("");
  const [busy, setBusy] = useState(false);
  const [forgot, setForgot] = useState(false);
  const clockLocked = useApp((s) => s.status?.clockState === "LOCKED");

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
    // Padding, not a top margin: the margin collapsed through #root onto <body> (height 100%) and added a scrollbar.
    // The page is exactly the window's height (h-full, padding inside) and scrolls inside itself only when the card
    // really is taller than the window (for example with "Forgot Owner PIN" open on a small screen), never <body>.
    <div className="h-full overflow-y-auto pt-[10vh] pb-6">
    <form onSubmit={submit} className="tz-card mx-auto w-96 max-w-[92vw] p-7 shadow-lg">
      <div className="mb-4 flex justify-center"><TrezqoraLogo size="lg" /></div>
      <h1 className="mb-4 text-center text-xl font-bold">Sign in</h1>
      <label htmlFor="login-user" className="mb-1 block text-sm font-semibold">Username</label>
      <input id="login-user" autoFocus className="tz-input mb-3 w-full" value={username} onChange={(e) => setUsername(e.target.value)} />
      <label htmlFor="login-pin" className="mb-1 block text-sm font-semibold">PIN</label>
      <input id="login-pin" className="tz-input mb-4 w-full" type="password" inputMode="numeric" value={pin} onChange={(e) => setPin(e.target.value)} />
      {err && <p role="alert" className="tz-error mb-3">{err}</p>}
      <button disabled={busy || !username || !pin} className="tz-btn tz-btn-primary w-full">Sign in</button>
      <button type="button" className="tz-link mt-3 block w-full text-center text-sm" aria-expanded={forgot} onClick={() => setForgot(!forgot)}>Forgot Owner PIN</button>
      {forgot && <div className="mt-3 border-t border-border pt-3"><ResetOwnerPin /></div>}
      {clockLocked && <div className="mt-3 border-t border-border pt-3 text-sm"><UnlockClock /></div>}
    </form>
    </div>
  );
}
