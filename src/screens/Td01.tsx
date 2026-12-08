import { useEffect, useRef, useState } from "react";
import { message } from "../lib/api";
import {
  DOSAGE_FORMS, LIQUID_FORMS, STORAGE_TEMPS, bpToPercent, emptyMedicine, formatPaisa, medicineProblems, percentToBp, saveTextFile, td,
  type DiscountRule, type Kit, type Medicine, type MedicineHit, type MedicineInput, type Preview, type SaltPair,
} from "../lib/td";
import { useEscLayer, useUnsaved } from "../lib/guard";
import { useApp } from "../store/app";
import { guarded } from "../store/nav";
import { ALL_TCODES } from "../lib/tcodes";
import { pickTab, type EntryProps } from "./ui";

const TABS = ["Medicines", "Discounts", "Kits", "Salts", "Import"] as const;
type Tab = (typeof TABS)[number];
const OWNER_TABS: Tab[] = ["Discounts", "Import"];

const input = "rounded border px-2 py-1";
const btn = "rounded bg-accent px-3 py-1 font-bold text-onaccent disabled:opacity-40";
const mono = "font-mono tabular-nums";

/** TD01 — Drug Master, Kits & Standard Bulk Importer. Every rule is re-checked in Rust; the UI only hints. */
export default function Td01({ initialTab, intent }: EntryProps = {}) {
  const screen = useApp((s) => s.screen);
  const entry = ALL_TCODES.find((t) => t.code === screen);
  const isOwner = useApp((s) => s.status?.user?.role === "OWNER");
  const [tab, setTab] = useState<Tab>(pickTab(TABS.filter((t) => isOwner || !OWNER_TABS.includes(t)), initialTab, "Medicines"));
  const [err, setErr] = useState("");
  const tabs = TABS.filter((t) => isOwner || !OWNER_TABS.includes(t));
  return (
    <div className="mx-auto max-w-6xl">
      <div className="mb-3 flex gap-2">
        <h1 className="mr-3 self-center font-bold">{entry && <span className="mr-2 font-mono text-accent">{entry.code}</span>}{entry && entry.tab === tab ? entry.label : "Drug Master"}</h1>
        {tabs.map((t) => (
          <button key={t} onClick={() => { if (t !== tab) guarded(() => { setTab(t); setErr(""); }); }} className={`rounded px-3 py-1 text-sm ${tab === t ? "bg-accent font-bold text-onaccent" : "border bg-panel"}`}>{t}</button>
        ))}
      </div>
      {err && <p className="mb-2 rounded bg-red-100 px-3 py-2 text-sm text-red-800">{err}</p>}
      {tab === "Medicines" && <Medicines isOwner={isOwner} startNew={intent === "new"} onError={setErr} />}
      {tab === "Discounts" && isOwner && <Discounts onError={setErr} />}
      {tab === "Kits" && <Kits isOwner={isOwner} onError={setErr} />}
      {tab === "Salts" && <Salts isOwner={isOwner} onError={setErr} />}
      {tab === "Import" && isOwner && <Importer onError={setErr} />}
    </div>
  );
}

type ErrProps = { onError: (m: string) => void };

function useSearch(includeInactive: boolean, onError: (m: string) => void) {
  const [q, setQ] = useState("");
  const [hits, setHits] = useState<MedicineHit[]>([]);
  const [tick, setTick] = useState(0);
  useEffect(() => {
    let live = true;
    const h = setTimeout(() => {
      if (!q.trim()) return setHits([]);
      td.search(q, includeInactive).then((r) => live && setHits(r)).catch((e) => onError(message(e)));
    }, 120);
    return () => { live = false; clearTimeout(h); };
  }, [q, includeInactive, tick, onError]);
  return { q, setQ, hits, reload: () => setTick((t) => t + 1) };
}

function Medicines({ isOwner, startNew, onError }: { isOwner: boolean; startNew: boolean } & ErrProps) {
  const { q, setQ, hits, reload } = useSearch(isOwner, onError);
  const [sel, setSel] = useState<Medicine | null>(null);
  const [creating, setCreating] = useState(startNew && isOwner);
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => { if (!startNew) ref.current?.focus(); }, [startNew]);

  async function open(id: number) {
    try { setSel(await td.get(id)); setCreating(false); onError(""); } catch (e) { onError(message(e)); }
  }
  return (
    <div className="grid grid-cols-5 gap-4">
      <div className="col-span-2">
        <div className="flex gap-2">
          <input ref={ref} value={q} onChange={(e) => setQ(e.target.value)} placeholder="Search name, formula, company, code or barcode" className={`${input} flex-1`} />
          {isOwner && <button className={btn} onClick={() => { setSel(null); setCreating(true); }}>New</button>}
        </div>
        <ul className="mt-2 max-h-[65vh] divide-y overflow-auto rounded border bg-panel text-sm">
          {hits.length === 0 && <li className="p-3 text-slate-500">{q ? "No matches" : "Type to search (prefix match on every word)"}</li>}
          {hits.map((h) => (
            <li key={h.id} onClick={() => void open(h.id)} className={`cursor-pointer p-2 hover:bg-slate-50 ${sel?.id === h.id ? "bg-slate-100" : ""} ${h.isActive ? "" : "opacity-50"}`}>
              <div className="flex justify-between"><b>{h.brandName} {h.strength}{!h.isActive && " (INACTIVE)"}</b><span className={mono}>{h.productCode}</span></div>
              <div className="text-xs text-slate-600">{h.genericFormula} · {h.dosageForm} · {h.packLabel} · {h.manufacturer} {h.isControlledDrug ? "· CONTROLLED" : ""} {h.rackLocation && `· ${h.rackLocation}`}</div>
            </li>
          ))}
        </ul>
      </div>
      <div className="col-span-3">
        {creating && isOwner && <MedicineForm key="new" onSaved={(m) => { setSel(m); setCreating(false); reload(); }} onError={onError} />}
        {sel && !creating && <MedicineDetail key={`${sel.id}-${sel.entityVersion}`} med={sel} isOwner={isOwner} onChanged={(m) => { setSel(m); reload(); }} onError={onError} />}
      </div>
    </div>
  );
}

function MedicineForm({ initial, onSaved, onError }: { initial?: Medicine; onSaved: (m: Medicine) => void } & ErrProps) {
  const [m, setM] = useState<MedicineInput>(initial ? { ...initial } : emptyMedicine());
  const [tax, setTax] = useState(initial ? bpToPercent(initial.taxBp) : "0");
  const [barcode, setBarcode] = useState("");
  const [busy, setBusy] = useState(false);
  const set = <K extends keyof MedicineInput>(k: K, v: MedicineInput[K]) => setM((x) => ({ ...x, [k]: v }));
  const int = (s: string) => (/^\d+$/.test(s) ? Number.parseInt(s, 10) : Number.NaN);
  const taxBp = percentToBp(tax);
  const problems = [...medicineProblems(m), ...(taxBp === null ? ["Tax % must be 0 to 100"] : [])];
  const [start] = useState(() => JSON.stringify([m, tax]));
  useUnsaved("medicine form", JSON.stringify([m, tax]) !== start || barcode.trim() !== "");

  async function save() {
    if (problems.length || taxBp === null) return;
    setBusy(true);
    try {
      const body = { ...m, taxBp };
      const saved = initial ? await td.update(initial.id, initial.entityVersion, body) : await td.create(body, barcode.trim() ? [{ barcode: barcode.trim(), label: "UNIT" }] : []);
      onError("");
      onSaved(saved);
    } catch (e) {
      onError(message(e));
    } finally {
      setBusy(false);
    }
  }
  const text = (k: keyof MedicineInput, label: string) => (
    <label className="flex flex-col text-xs">{label}<input autoFocus={!initial && k === "brandName"} className={input} value={String(m[k] ?? "")} onChange={(e) => set(k, e.target.value as never)} /></label>
  );
  const num = (k: "stripsPerBox" | "eaPerStrip" | "mlPerBottle" | "minStockEa", label: string) => (
    <label className="flex flex-col text-xs">{label}<input className={`${input} ${mono}`} inputMode="numeric" value={Number.isNaN(m[k]) ? "" : String(m[k])} onChange={(e) => set(k, int(e.target.value))} /></label>
  );
  return (
    <form className="space-y-3 rounded border bg-panel p-4" onSubmit={(e) => { e.preventDefault(); void save(); }}
      onKeyDown={(e) => { if (e.ctrlKey && e.key.toLowerCase() === "s") { e.preventDefault(); void save(); } }}>
      <b>{initial ? `Edit ${initial.productCode}` : "New medicine (code is assigned on save)"}</b>
      <div className="grid grid-cols-3 gap-2">
        {text("brandName", "Brand name")}
        {text("genericFormula", "Generic formula (salts joined by +)")}
        {text("strength", "Strength")}
        {text("manufacturer", "Company")}
        <label className="flex flex-col text-xs">Dosage form
          <select className={input} value={m.dosageForm} onChange={(e) => set("dosageForm", e.target.value)}>{DOSAGE_FORMS.map((f) => <option key={f}>{f}</option>)}</select>
        </label>
        <label className="flex flex-col text-xs">Storage
          <select className={input} value={m.storageTemp} onChange={(e) => set("storageTemp", e.target.value)}>{STORAGE_TEMPS.map((f) => <option key={f}>{f}</option>)}</select>
        </label>
        {text("packLabel", "Pack label")}
        {num("stripsPerBox", "Strips per box")}
        {num("eaPerStrip", "EA per strip")}
        {LIQUID_FORMS.includes(m.dosageForm) || m.mlPerBottle > 0 ? num("mlPerBottle", "ml per bottle") : <span />}
        {text("rackLocation", "Rack")}
        {num("minStockEa", "Low-stock threshold (EA)")}
        <label className="flex flex-col text-xs">Tax %<input className={`${input} ${mono}`} value={tax} onChange={(e) => setTax(e.target.value)} /></label>
        <label className="flex items-center gap-2 text-xs"><input type="checkbox" checked={m.isControlledDrug} onChange={(e) => set("isControlledDrug", e.target.checked)} />Controlled drug</label>
        {!initial && <label className="flex flex-col text-xs">Unit barcode (optional)<input className={`${input} ${mono}`} value={barcode} onChange={(e) => setBarcode(e.target.value)} /></label>}
      </div>
      <p className={`text-xs ${mono}`}>1 box = {Number.isInteger(m.stripsPerBox * m.eaPerStrip) ? m.stripsPerBox * m.eaPerStrip : "?"} EA</p>
      {problems.length > 0 && <ul className="text-xs text-red-700">{problems.map((p) => <li key={p}>{p}</li>)}</ul>}
      <button className={btn} disabled={busy || problems.length > 0}>Save (Ctrl+S)</button>
    </form>
  );
}

function MedicineDetail({ med, isOwner, onChanged, onError }: { med: Medicine; isOwner: boolean; onChanged: (m: Medicine) => void } & ErrProps) {
  const [editing, setEditing] = useState(false);
  const [bc, setBc] = useState("");
  const [label, setLabel] = useState("UNIT");
  const act = (f: () => Promise<Medicine>) => f().then((m) => { onError(""); onChanged(m); }).catch((e) => onError(message(e)));
  useUnsaved("new barcode", bc.trim() !== "");
  if (editing) return <MedicineForm initial={med} onSaved={(m) => { setEditing(false); onChanged(m); }} onError={onError} />;
  return (
    <div className="space-y-3 rounded border bg-panel p-4 text-sm">
      <div className="flex items-center justify-between">
        <b>{med.brandName} {med.strength} <span className={`${mono} text-slate-500`}>{med.productCode}</span></b>
        {isOwner && (
          <div className="flex gap-2">
            <button className={btn} onClick={() => setEditing(true)}>Edit</button>
            <button className="rounded border px-3 py-1" onClick={() => void act(() => td.setActive(med.id, !med.isActive))}>{med.isActive ? "Deactivate" : "Activate"}</button>
          </div>
        )}
      </div>
      <p>{med.genericFormula} · {med.dosageForm} · {med.storageTemp} · {med.manufacturer}</p>
      <p className={mono}>Pack {med.packLabel}: {med.stripsPerBox} strip(s) × {med.eaPerStrip} EA = {med.eaPerBox} EA/box{med.mlPerBottle > 0 ? ` · ${med.mlPerBottle} ml/bottle` : ""}</p>
      <p className={mono}>Rack {med.rackLocation || "—"} · Low stock {med.minStockEa} EA · Tax {bpToPercent(med.taxBp)}% {med.isControlledDrug ? "· CONTROLLED" : ""} {med.isActive ? "" : "· INACTIVE"}</p>
      <div>
        <b>Barcodes</b>
        <ul className={mono}>
          {med.barcodes.length === 0 && <li className="text-slate-500">None</li>}
          {med.barcodes.map((b) => (
            <li key={b.id} className="flex items-center gap-3">{b.barcode} · {b.label} · ×{b.packMultiplierEa} EA
              {isOwner && <button className="text-xs text-red-700" onClick={() => void act(() => td.removeBarcode(b.id))}>remove</button>}
            </li>
          ))}
        </ul>
        {isOwner && (
          <div className="mt-2 flex gap-2">
            <input className={`${input} ${mono}`} value={bc} onChange={(e) => setBc(e.target.value)} placeholder="Scan barcode" />
            <select className={input} value={label} onChange={(e) => setLabel(e.target.value)}><option>UNIT</option><option>STRIP</option><option>BOX</option></select>
            <button className={btn} disabled={!bc.trim()} onClick={() => void act(() => td.addBarcode(med.id, bc, label)).then(() => setBc(""))}>Add</button>
          </div>
        )}
      </div>
    </div>
  );
}

function PinBox({ pin, setPin }: { pin: string; setPin: (s: string) => void }) {
  return <input type="password" inputMode="numeric" autoComplete="off" className={`${input} w-32`} value={pin} onChange={(e) => setPin(e.target.value)} placeholder="Owner PIN" />;
}

function Discounts({ onError }: ErrProps) {
  const [rules, setRules] = useState<DiscountRule[]>([]);
  const [scope, setScope] = useState("CATEGORY");
  const [target, setTarget] = useState("TABLET");
  const [pct, setPct] = useState("");
  const [pin, setPin] = useState("");
  const { q, setQ, hits } = useSearch(false, onError);
  const [medId, setMedId] = useState<number | null>(null);
  const load = () => td.listDiscounts().then(setRules).catch((e) => onError(message(e)));
  useEffect(() => { void load(); }, []);
  const bp = percentToBp(pct);
  useUnsaved("discount rule", pct.trim() !== "");
  useEscLayer(scope === "ITEM" && !medId && hits.length > 0, "dropdown", () => setQ(""));
  async function save(active = true, r?: DiscountRule) {
    const body = r ? { ...r, isActive: active } : { scopeType: scope, medicineId: scope === "ITEM" ? medId : null, targetValue: scope === "ITEM" ? "" : target, discountBp: bp ?? -1, isActive: true };
    try { await td.saveDiscount(pin, body); setPin(""); onError(""); await load(); } catch (e) { onError(message(e)); }
  }
  return (
    <div className="space-y-3 text-sm">
      <p className="text-slate-600">Precedence: ITEM &gt; BRAND (company) &gt; CATEGORY (dosage form). Most specific wins; discounts never stack. Every change needs the Owner PIN and is audit-logged.</p>
      <div className="flex flex-wrap items-end gap-2 rounded border bg-panel p-3">
        <select className={input} value={scope} onChange={(e) => setScope(e.target.value)}><option>ITEM</option><option>BRAND</option><option>CATEGORY</option></select>
        {scope === "CATEGORY" && <select className={input} value={target} onChange={(e) => setTarget(e.target.value)}>{DOSAGE_FORMS.map((f) => <option key={f}>{f}</option>)}</select>}
        {scope === "BRAND" && <input className={input} value={target} onChange={(e) => setTarget(e.target.value)} placeholder="Company name" />}
        {scope === "ITEM" && (
          <div className="relative">
            <input className={input} value={q} onChange={(e) => { setQ(e.target.value); setMedId(null); }} placeholder="Find medicine" />
            {!medId && hits.length > 0 && (
              <ul className="absolute z-10 w-72 rounded border bg-panel shadow">{hits.slice(0, 8).map((h) => <li key={h.id} className="cursor-pointer p-1 hover:bg-slate-100" onClick={() => { setMedId(h.id); setQ(`${h.brandName} ${h.strength}`); }}>{h.brandName} {h.strength} <span className={mono}>{h.productCode}</span></li>)}</ul>
            )}
          </div>
        )}
        <input className={`${input} w-24 ${mono}`} value={pct} onChange={(e) => setPct(e.target.value)} placeholder="%" />
        <PinBox pin={pin} setPin={setPin} />
        <button className={btn} disabled={bp === null || !pin || (scope === "ITEM" && !medId)} onClick={() => void save()}>Save rule</button>
      </div>
      <table className="w-full rounded border bg-panel">
        <thead><tr className="text-left"><th className="p-2">Scope</th><th>Target</th><th>Discount</th><th>Status</th><th /></tr></thead>
        <tbody>
          {rules.map((r) => (
            <tr key={r.id} className="border-t">
              <td className="p-2">{r.scopeType}</td><td>{r.scopeType === "ITEM" ? `medicine #${r.medicineId}` : r.targetValue}</td>
              <td className={mono}>{bpToPercent(r.discountBp)}%</td><td>{r.isActive ? "Active" : "Off"}</td>
              <td><button className="text-xs underline disabled:opacity-40" disabled={!pin} onClick={() => void save(!r.isActive, r)}>{r.isActive ? "Turn off" : "Turn on"} (needs PIN)</button></td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Kits({ isOwner, onError }: { isOwner: boolean } & ErrProps) {
  const [kits, setKits] = useState<Kit[]>([]);
  const [name, setName] = useState("");
  const [items, setItems] = useState<{ medicineId: number; qtyEa: number; label: string }[]>([]);
  const [editId, setEditId] = useState<number | null>(null);
  const { q, setQ, hits } = useSearch(false, onError);
  const load = () => td.listKits().then(setKits).catch((e) => onError(message(e)));
  useUnsaved("kit", name.trim() !== "" || items.length > 0);
  useEscLayer(q !== "" && hits.length > 0, "dropdown", () => setQ(""));
  useEffect(() => { void load(); }, []);
  async function save() {
    try {
      await td.saveKit({ id: editId, kitName: name, items: items.map(({ medicineId, qtyEa }) => ({ medicineId, qtyEa })), isActive: true });
      setName(""); setItems([]); setEditId(null); onError(""); await load();
    } catch (e) { onError(message(e)); }
  }
  return (
    <div className="grid grid-cols-2 gap-4 text-sm">
      <ul className="divide-y rounded border bg-panel">
        {kits.length === 0 && <li className="p-3 text-slate-500">No kits yet.</li>}
        {kits.map((k) => (
          <li key={k.id} className="p-2">
            <b className={mono}>{k.kitCode}</b> {k.kitName} {k.isActive ? "" : "(off)"} · {k.items.length} item(s)
            {isOwner && <button className="ml-2 text-xs underline" onClick={() => { setEditId(k.id); setName(k.kitName); setItems(k.items.map((i) => ({ ...i, label: `#${i.medicineId}` }))); }}>edit</button>}
          </li>
        ))}
      </ul>
      {isOwner && (
        <div className="space-y-2 rounded border bg-panel p-3">
          <b>{editId ? "Edit kit" : "New kit"}</b>
          <input className={`${input} w-full`} value={name} onChange={(e) => setName(e.target.value)} placeholder="Kit name" />
          <input className={`${input} w-full`} value={q} onChange={(e) => setQ(e.target.value)} placeholder="Add medicine…" />
          {hits.slice(0, 6).map((h) => (
            <button key={h.id} className="block text-left text-xs underline" onClick={() => { setItems((x) => (x.some((i) => i.medicineId === h.id) ? x : [...x, { medicineId: h.id, qtyEa: 1, label: `${h.brandName} ${h.strength}` }])); setQ(""); }}>
              + {h.brandName} {h.strength} ({h.productCode})
            </button>
          ))}
          {items.map((it, i) => (
            <div key={it.medicineId} className="flex items-center gap-2">
              <span className="flex-1">{it.label}</span>
              <input className={`${input} w-20 ${mono}`} value={it.qtyEa} onChange={(e) => { const v = /^\d+$/.test(e.target.value) ? Number.parseInt(e.target.value, 10) : 0; setItems((x) => x.map((y, j) => (j === i ? { ...y, qtyEa: v } : y))); }} /> EA
              <button className="text-xs text-red-700" onClick={() => setItems((x) => x.filter((_, j) => j !== i))}>×</button>
            </div>
          ))}
          <button className={btn} disabled={!name.trim() || items.length === 0} onClick={() => void save()}>Save kit</button>
        </div>
      )}
    </div>
  );
}

function Salts({ isOwner, onError }: { isOwner: boolean } & ErrProps) {
  const [pairs, setPairs] = useState<SaltPair[]>([]);
  const [p, setP] = useState<SaltPair>({ id: 0, saltA: "", saltB: "", severity: "MODERATE", warningNote: "" });
  const load = () => td.listSalts().then(setPairs).catch((e) => onError(message(e)));
  useUnsaved("salt pair", [p.saltA, p.saltB, p.warningNote].some((v) => v.trim() !== ""));
  useEffect(() => { void load(); }, []);
  const run = (f: () => Promise<unknown>) => f().then(() => { onError(""); return load(); }).catch((e) => onError(message(e)));
  return (
    <div className="space-y-3 text-sm">
      <p className="text-slate-600">Advisories show in amber at the counter and never block a sale. Clinical source and review of this list is an Owner item.</p>
      {isOwner && (
        <div className="flex flex-wrap gap-2 rounded border bg-panel p-3">
          <input className={input} value={p.saltA} onChange={(e) => setP({ ...p, saltA: e.target.value })} placeholder="Salt A" />
          <input className={input} value={p.saltB} onChange={(e) => setP({ ...p, saltB: e.target.value })} placeholder="Salt B" />
          <select className={input} value={p.severity} onChange={(e) => setP({ ...p, severity: e.target.value })}><option>MODERATE</option><option>SEVERE</option></select>
          <input className={`${input} flex-1`} value={p.warningNote} onChange={(e) => setP({ ...p, warningNote: e.target.value })} placeholder="Warning shown to the cashier" />
          <button className={btn} onClick={() => void run(() => td.saveSalt(p)).then(() => setP({ ...p, saltA: "", saltB: "", warningNote: "" }))}>Save pair</button>
        </div>
      )}
      <ul className="divide-y rounded border bg-panel">
        {pairs.length === 0 && <li className="p-3 text-slate-500">No pairs yet.</li>}
        {pairs.map((x) => (
          <li key={x.id} className="flex items-center gap-3 p-2">
            <b>{x.saltA} + {x.saltB}</b><span className={x.severity === "SEVERE" ? "text-red-700" : "text-amber-700"}>{x.severity}</span><span className="flex-1">{x.warningNote}</span>
            {isOwner && <button className="text-xs text-red-700" onClick={() => void run(() => td.removeSalt(x.id))}>remove</button>}
          </li>
        ))}
      </ul>
    </div>
  );
}

function Importer({ onError }: ErrProps) {
  const [file, setFile] = useState<{ name: string; bytes: number[] } | null>(null);
  const [pv, setPv] = useState<Preview | null>(null);
  const [pin, setPin] = useState("");
  const [done, setDone] = useState("");
  const [busy, setBusy] = useState(false);
  useUnsaved("import file", file !== null);

  async function pick(f: File | undefined) {
    setPv(null); setDone("");
    if (!f) return;
    try {
      const bytes = Array.from(new Uint8Array(await f.arrayBuffer()));
      setFile({ name: f.name, bytes });
      setBusy(true);
      setPv(await td.preview(f.name, bytes));
      onError("");
    } catch (e) { onError(message(e)); } finally { setBusy(false); }
  }
  async function commit() {
    if (!file || !pv) return;
    setBusy(true);
    try {
      const r = await td.commit(pin, file.name, file.bytes, pv.fileDigest);
      setDone(`Imported ${r.medicinesCreated} medicine(s), ${r.barcodesCreated} barcode(s)${r.grnNumber ? `, opening stock ${r.grnNumber} (${r.openingBatches} batches, ${r.poNumber})` : ""}.`);
      setPv(null); setFile(null); setPin(""); onError("");
    } catch (e) { onError(message(e)); } finally { setBusy(false); }
  }
  return (
    <div className="space-y-3 text-sm">
      <div className="flex items-center gap-3 rounded border bg-panel p-3">
        <button className="rounded border px-3 py-1" onClick={() => void td.template().then((t) => saveTextFile("trezqora_import_template.csv", t)).catch((e) => onError(message(e)))}>Download template</button>
        <input type="file" accept=".csv,.xlsx,.xlsm,.xls,.ods" onChange={(e) => void pick(e.target.files?.[0])} />
        {busy && <span>Working…</span>}
      </div>
      <p className="text-slate-600">Costs and MRP are PKR per EA. Expiry accepts YYYY-MM-DD or MM/YY (stored as the month's last day). The whole file imports or nothing does.</p>
      {done && <p className="rounded bg-green-100 px-3 py-2 text-green-800">{done}</p>}
      {pv && (
        <div className="space-y-2 rounded border bg-panel p-3">
          <p className={mono}>
            Rows {pv.totalRows} · <span className="text-green-700">green {pv.validRows}</span> · <span className="text-red-700">red {pv.invalidRows}</span> · opening batches {pv.openingRows} ({pv.openingQtyEa} EA, PKR {formatPaisa(pv.openingCostPaisa)})
          </p>
          {pv.fileErrors.map((e) => <p key={e} className="text-red-700">{e}</p>)}
          <div className="max-h-[45vh] overflow-auto">
            <table className="w-full">
              <thead><tr className="text-left"><th className="p-1">Row</th><th>Brand</th><th>Formula</th><th>Opening</th><th>Problems</th></tr></thead>
              <tbody>
                {pv.rows.map((r) => (
                  <tr key={r.rowNo} className={r.ok ? "bg-green-50" : "bg-red-50"}>
                    <td className={`p-1 ${mono}`}>{r.ok ? "✓" : "✗"} {r.rowNo}</td><td>{r.brandName}</td><td>{r.genericFormula}</td><td>{r.hasOpening ? "yes" : ""}</td><td className="text-red-800">{r.errors.join("; ")}</td>
                  </tr>
                ))}
              </tbody>
            </table>
            {pv.rowsTruncated && <p className="text-xs text-slate-500">Showing every red row and the first green rows.</p>}
          </div>
          <div className="flex items-center gap-2">
            <PinBox pin={pin} setPin={setPin} />
            <button className={btn} disabled={!pv.canImport || !pin || busy} onClick={() => void commit()}>Import all {pv.validRows} rows</button>
            {!pv.canImport && <span className="text-red-700">Fix every red row, then choose the file again.</span>}
          </div>
        </div>
      )}
    </div>
  );
}
