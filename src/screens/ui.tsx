import { useEffect, useState } from "react";
import { message } from "../lib/api";
import { td, type MedicineHit } from "../lib/td";

export const input = "rounded border px-2 py-1";
export const btn = "rounded bg-[#0b1f3a] px-3 py-1 text-white disabled:opacity-40";
export const btnLight = "rounded border bg-white px-3 py-1 disabled:opacity-40";
export const mono = "font-mono tabular-nums";

export type ErrProps = { onError: (m: string) => void };

export function PinBox({ pin, setPin }: { pin: string; setPin: (s: string) => void }) {
  return <input type="password" inputMode="numeric" autoComplete="off" className={`${input} w-32`} value={pin} onChange={(e) => setPin(e.target.value)} placeholder="Owner PIN" />;
}

export function Tabs<T extends string>({ title, tabs, tab, setTab }: { title: string; tabs: readonly T[]; tab: T; setTab: (t: T) => void }) {
  return (
    <div className="mb-3 flex flex-wrap gap-2">
      <b className="mr-3 self-center">{title}</b>
      {tabs.map((t) => (
        <button key={t} onClick={() => setTab(t)} className={`rounded px-3 py-1 text-sm ${tab === t ? "bg-[#0b1f3a] text-white" : "border bg-white"}`}>{t}</button>
      ))}
    </div>
  );
}

/** Medicine search box with a drop-down of hits; calls onPick and clears. */
export function MedPicker({ onPick, onError, placeholder }: { onPick: (h: MedicineHit) => void; placeholder?: string } & ErrProps) {
  const [q, setQ] = useState("");
  const [hits, setHits] = useState<MedicineHit[]>([]);
  useEffect(() => {
    let live = true;
    const h = setTimeout(() => {
      if (!q.trim()) return setHits([]);
      td.search(q).then((r) => live && setHits(r.slice(0, 12))).catch((e) => onError(message(e)));
    }, 120);
    return () => { live = false; clearTimeout(h); };
  }, [q, onError]);
  return (
    <div className="relative">
      <input value={q} onChange={(e) => setQ(e.target.value)} placeholder={placeholder ?? "Add medicine: name, formula, code or barcode"} className={`${input} w-full`} />
      {hits.length > 0 && (
        <ul className="absolute z-10 mt-1 max-h-72 w-full divide-y overflow-auto rounded border bg-white text-sm shadow">
          {hits.map((h) => (
            <li key={h.id} className="cursor-pointer p-2 hover:bg-slate-50" onClick={() => { onPick(h); setQ(""); setHits([]); }}>
              <b>{h.brandName} {h.strength}</b> <span className="text-xs text-slate-600">{h.genericFormula} · {h.packLabel} · {h.productCode}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
