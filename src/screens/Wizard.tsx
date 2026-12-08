import { useState } from "react";
import { api, message } from "../lib/api";
import { tv, validAddress, validPairingCode, type Found } from "../lib/tv";
import TrezqoraLogo from "../brand/TrezqoraLogo";
import { useApp } from "../store/app";

const empty = {
  license_key: "", pharmacy_name: "", pharmacy_address: "", pharmacy_phone: "",
  owner_username: "owner", owner_full_name: "", owner_pin: "", owner_pin2: "",
  printer_name: "", receipt_header: "", receipt_footer: "", backup_local_dir: "",
};

export default function Wizard() {
  const refresh = useApp((s) => s.refresh);
  const status = useApp((s) => s.status);
  const [f, setF] = useState(empty);
  const [err, setErr] = useState("");
  const [code, setCode] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const [mode, setMode] = useState<"new" | "join">("new");
  const set = (k: keyof typeof empty) => (e: React.ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) => setF({ ...f, [k]: e.target.value });

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setErr("");
    if (f.owner_pin !== f.owner_pin2) return setErr("PINs do not match");
    const { owner_pin2: _ignored, ...input } = f;
    void _ignored;
    try {
      const r = await api.wizard(input);
      setCode(r.recoveryCode);
    } catch (x) {
      setErr(message(x));
    }
  }

  if (code) {
    return (
      <div className="mx-auto mt-16 max-w-xl rounded border bg-panel p-6">
        <div className="mb-3"><TrezqoraLogo /></div>
        <h1 className="mb-2 text-xl font-bold">Recovery code</h1>
        <p className="mb-3 text-sm">Write this down and keep it safe, away from this computer. It is shown only once and is the only way to restore your data on a new computer.</p>
        <p className="mb-4 select-all rounded bg-slate-100 p-3 text-lg font-bold tracking-wider">{code}</p>
        <label className="mb-4 flex items-center gap-2 text-sm">
          <input type="checkbox" checked={saved} onChange={(e) => setSaved(e.target.checked)} /> I have written down the recovery code
        </label>
        <button disabled={!saved} onClick={() => void refresh()} className="rounded bg-accent px-4 py-2 font-bold text-onaccent disabled:opacity-50">Continue</button>
      </div>
    );
  }

  const field = (k: keyof typeof empty, label: string, type = "text") => (
    <label className="mb-3 block text-sm">
      {label}
      <input type={type} className="mt-1 w-full rounded border p-2" value={f[k]} onChange={set(k)} />
    </label>
  );

  const switcher = (
    <div className="mx-auto mt-6 flex max-w-xl flex-wrap gap-2">
      <div className="mb-2 flex w-full justify-center"><TrezqoraLogo size="lg" /></div>
      <button type="button" onClick={() => setMode("new")} className={`rounded px-3 py-1 text-sm ${mode === "new" ? "bg-accent font-bold text-onaccent" : "border bg-panel"}`}>New shop</button>
      <button type="button" onClick={() => setMode("join")} className={`rounded px-3 py-1 text-sm ${mode === "join" ? "bg-accent font-bold text-onaccent" : "border bg-panel"}`}>Join an existing shop (extra counter)</button>
    </div>
  );
  if (mode === "join") return <>{switcher}<JoinShop onCode={setCode} machineId={status?.machineId ?? null} /></>;

  return (
    <>
    {switcher}
    <form onSubmit={submit} className="mx-auto my-4 max-w-xl rounded border bg-panel p-6">
      <h1 className="mb-1 text-xl font-bold">First-Time Setup</h1>
      {status?.machineId && <p className="mb-4 text-xs">Machine ID (send to the vendor to get your license): <b>{status.machineId}</b></p>}
      {!status?.vendorKeyConfigured && <p className="mb-4 rounded bg-amber-100 p-2 text-xs">This build has no vendor key configured, so no license can be verified.</p>}
      <label className="mb-3 block text-sm">
        License key
        <textarea className="mt-1 h-20 w-full rounded border p-2 text-xs" value={f.license_key} onChange={set("license_key")} />
      </label>
      {field("pharmacy_name", "Pharmacy name")}
      {field("pharmacy_address", "Address")}
      {field("pharmacy_phone", "Phone")}
      {field("owner_full_name", "Owner full name")}
      {field("owner_username", "Owner username")}
      {field("owner_pin", "Owner PIN (6+ digits)", "password")}
      {field("owner_pin2", "Repeat PIN", "password")}
      {field("printer_name", "Receipt printer (optional)")}
      {field("backup_local_dir", "Local backup folder (optional)")}
      {err && <p className="mb-3 text-sm text-red-700">{err}</p>}
      <button className="rounded bg-accent px-4 py-2 font-bold text-onaccent">Finish setup</button>
    </form>
    </>
  );
}

/** Extra counter: pair with the main counter's 6-digit code (SPAKE2), then set up with this PC's own license. */
function JoinShop({ onCode, machineId }: { onCode: (c: string) => void; machineId: string | null }) {
  const [f, setF] = useState({ address: "", code: "", licenseKey: "", counterName: "" });
  const [found, setFound] = useState<Found[]>([]);
  const [err, setErr] = useState("");
  const [busy, setBusy] = useState(false);
  const ok = validAddress(f.address) && validPairingCode(f.code) && f.licenseKey.trim() !== "";
  async function join(e: React.FormEvent) {
    e.preventDefault();
    setErr("");
    setBusy(true);
    try {
      const r = await tv.joinShop(f);
      if (!r.firstSync.ok) setErr(`Joined as ${r.counterCode}. First sync failed: ${r.firstSync.error}. It retries automatically.`);
      onCode(r.recoveryCode);
    } catch (x) {
      setErr(message(x));
    } finally {
      setBusy(false);
    }
  }
  return (
    <form onSubmit={join} className="mx-auto my-4 max-w-xl space-y-3 rounded border bg-panel p-6 text-sm">
      <h1 className="text-xl font-bold">Join an existing shop</h1>
      <p className="text-xs">On the main counter: TV01 → LAN sync → turn network access ON → Show pairing code. This computer needs its own license (Machine ID: <b>{machineId}</b>).</p>
      <div className="flex gap-2">
        <input className="flex-1 rounded border p-2" placeholder="Main counter address, e.g. 192.168.1.10:47815" value={f.address} onChange={(e) => setF({ ...f, address: e.target.value })} />
        <button type="button" className="rounded border px-3" onClick={() => void tv.discover().then(setFound).catch((x) => setErr(message(x)))}>Find</button>
      </div>
      {found.map((x) => (
        <button type="button" key={x.address} className="block w-full rounded border p-2 text-left text-xs" onClick={() => setF({ ...f, address: x.address })}>
          {x.address} {x.pairingAvailable ? "· pairing available" : "· pairing closed"}
        </button>
      ))}
      <input className="w-full rounded border p-2" placeholder="6-digit pairing code" inputMode="numeric" value={f.code} onChange={(e) => setF({ ...f, code: e.target.value })} />
      <input className="w-full rounded border p-2" placeholder="Counter name (e.g. Counter 2)" value={f.counterName} onChange={(e) => setF({ ...f, counterName: e.target.value })} />
      <textarea className="h-20 w-full rounded border p-2 text-xs" placeholder="This computer's license key" value={f.licenseKey} onChange={(e) => setF({ ...f, licenseKey: e.target.value })} />
      {err && <p className="text-red-700">{err}</p>}
      <button disabled={!ok || busy} className="rounded bg-accent px-4 py-2 font-bold text-onaccent disabled:opacity-50">{busy ? "Pairing…" : "Pair and join"}</button>
    </form>
  );
}
