import { useState } from "react";
import { api, message } from "../lib/api";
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
      <div className="mx-auto mt-16 max-w-xl rounded border bg-white p-6">
        <h1 className="mb-2 text-xl font-bold">Recovery code</h1>
        <p className="mb-3 text-sm">Write this down and keep it safe, away from this computer. It is shown only once and is the only way to restore your data on a new computer.</p>
        <p className="mb-4 select-all rounded bg-slate-100 p-3 text-lg font-bold tracking-wider">{code}</p>
        <label className="mb-4 flex items-center gap-2 text-sm">
          <input type="checkbox" checked={saved} onChange={(e) => setSaved(e.target.checked)} /> I have written down the recovery code
        </label>
        <button disabled={!saved} onClick={() => void refresh()} className="rounded bg-[#0b1f3a] px-4 py-2 text-white disabled:opacity-50">Continue</button>
      </div>
    );
  }

  const field = (k: keyof typeof empty, label: string, type = "text") => (
    <label className="mb-3 block text-sm">
      {label}
      <input type={type} className="mt-1 w-full rounded border p-2" value={f[k]} onChange={set(k)} />
    </label>
  );

  return (
    <form onSubmit={submit} className="mx-auto my-8 max-w-xl rounded border bg-white p-6">
      <h1 className="mb-1 text-xl font-bold">TREZQORA — First-Time Setup</h1>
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
      <button className="rounded bg-[#0b1f3a] px-4 py-2 text-white">Finish setup</button>
    </form>
  );
}
