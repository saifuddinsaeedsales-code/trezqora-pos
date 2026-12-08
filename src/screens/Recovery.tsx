import { useState } from "react";
import { message } from "../lib/api";
import { recovery, type Challenge } from "../lib/reports";
import { useApp } from "../store/app";
import { AlertBar, Button, PinBox, mono } from "./ui";

/**
 * Vendor-token recovery forms (CP-01..CP-04). Rust checks every token, PIN and licence; these forms only collect them.
 * Flow for a token: show the machine ID and a one-time nonce, the Owner reads them to the vendor, then pastes the token back.
 */
function useRun() {
  const refresh = useApp((s) => s.refresh);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const [done, setDone] = useState("");
  async function run(f: () => Promise<unknown>, ok: string) {
    setBusy(true); setErr(""); setDone("");
    try { await f(); setDone(ok); await refresh(); } catch (e) { setErr(message(e)); } finally { setBusy(false); }
  }
  return { busy, err, done, run };
}

function Result({ err, done }: { err: string; done: string }) {
  return (
    <>
      {err && <p role="alert" className="tz-error">{err}</p>}
      {done && <AlertBar tone="ok" label="Done">{done}</AlertBar>}
    </>
  );
}

function ChallengeBox({ purpose }: { purpose: "OWNER_PIN_RESET" | "CLOCK_UNLOCK" }) {
  const [c, setC] = useState<Challenge | null>(null);
  const [err, setErr] = useState("");
  return (
    <div className="space-y-1">
      <Button onClick={() => { setErr(""); void recovery.challenge(purpose).then(setC).catch((e) => setErr(message(e))); }}>Get code for vendor</Button>
      {c && <p className="text-sm">Machine ID <b className={mono}>{c.machineId}</b> · Code <b className={mono}>{c.nonce}</b></p>}
      {err && <p role="alert" className="tz-error">{err}</p>}
    </div>
  );
}

/** Owner: paste a renewal licence key from the vendor. */
export function RenewLicence() {
  const [key, setKey] = useState("");
  const { busy, err, done, run } = useRun();
  return (
    <div className="space-y-2">
      <b>Renew licence</b>
      <textarea aria-label="Renewal key" className="tz-input h-20 w-full font-mono text-xs" placeholder="Paste the renewal key from the vendor" value={key} onChange={(e) => setKey(e.target.value)} />
      <Button kind="primary" disabled={busy || !key.trim()} onClick={() => void run(() => recovery.renew(key.trim()), "Licence renewed.")}>Apply renewal</Button>
      <Result err={err} done={done} />
    </div>
  );
}

/** Clock lock: Owner PIN + a vendor token issued for this machine's code. */
export function UnlockClock() {
  const [pin, setPin] = useState("");
  const [token, setToken] = useState("");
  const { busy, err, done, run } = useRun();
  return (
    <div className="space-y-2">
      <b>Unlock clock</b>
      <p className="text-xs text-muted">The computer date went backwards, so posting is locked. Read the machine ID and code to the vendor, then paste their token.</p>
      <ChallengeBox purpose="CLOCK_UNLOCK" />
      <input aria-label="Unlock token" className="tz-input w-full font-mono text-xs" placeholder="Vendor token" value={token} onChange={(e) => setToken(e.target.value)} />
      <div className="flex flex-wrap items-center gap-2">
        <PinBox pin={pin} setPin={setPin} />
        <Button kind="primary" disabled={busy || !pin || !token.trim()} onClick={() => void run(() => recovery.unlockClock(pin, token.trim()).finally(() => setPin("")), "Clock unlocked. Posting is allowed again.")}>Unlock</Button>
      </div>
      <Result err={err} done={done} />
    </div>
  );
}

/** Forgotten Owner PIN: vendor token + new PIN (Rust enforces the PIN rules). */
export function ResetOwnerPin() {
  const [token, setToken] = useState("");
  const [pin, setPin] = useState("");
  const [again, setAgain] = useState("");
  const { busy, err, done, run } = useRun();
  const mismatch = again !== "" && pin !== again;
  return (
    <div className="space-y-2 text-left">
      <p className="text-xs text-muted">Read the machine ID and code to the vendor, then paste their token and choose a new Owner PIN.</p>
      <ChallengeBox purpose="OWNER_PIN_RESET" />
      <input aria-label="Reset token" className="tz-input w-full font-mono text-xs" placeholder="Vendor token" value={token} onChange={(e) => setToken(e.target.value)} />
      <div className="flex flex-wrap gap-2">
        <input aria-label="New Owner PIN" type="password" inputMode="numeric" autoComplete="off" className="tz-input w-36" placeholder="New PIN" value={pin} onChange={(e) => setPin(e.target.value)} />
        <input aria-label="New Owner PIN again" type="password" inputMode="numeric" autoComplete="off" className="tz-input w-36" placeholder="New PIN again" value={again} onChange={(e) => setAgain(e.target.value)} />
      </div>
      {mismatch && <p className="tz-error">The two PINs differ.</p>}
      <Button kind="primary" disabled={busy || !token.trim() || !pin || pin !== again} onClick={() => void run(() => recovery.resetOwnerPin(token.trim(), pin).finally(() => { setPin(""); setAgain(""); }), "Owner PIN changed. Sign in with the new PIN.")}>Reset Owner PIN</Button>
      <Result err={err} done={done} />
    </div>
  );
}

/** Hardware mismatch: recovery code + a licence issued for this machine. */
export function Rehost() {
  const [code, setCode] = useState("");
  const [key, setKey] = useState("");
  const { busy, err, done, run } = useRun();
  return (
    <div className="space-y-2">
      <b>Move the installation to this computer</b>
      <input aria-label="Owner recovery code" className="tz-input w-full" placeholder="Owner recovery code" value={code} onChange={(e) => setCode(e.target.value)} />
      <textarea aria-label="Licence key for this machine" className="tz-input h-20 w-full font-mono text-xs" placeholder="Licence key issued for this machine ID" value={key} onChange={(e) => setKey(e.target.value)} />
      <Button kind="primary" disabled={busy || !code.trim() || !key.trim()} onClick={() => void run(() => recovery.rehost(code.trim(), key.trim()), "Installation moved to this computer.")}>Move installation</Button>
      <Result err={err} done={done} />
    </div>
  );
}
