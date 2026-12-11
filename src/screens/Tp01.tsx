import { useCallback, useEffect, useState } from "react";
import { fmtShop } from "../lib/shopday";
import { message } from "../lib/api";
import { formatPaisa, td } from "../lib/td";
import { eaLabel, rupeesToPaisa, toEa, tp, type PendingShare, type Po, type PoInput, type Supplier, type SupplierInput } from "../lib/tp";
import { useApp } from "../store/app";
import { useUnsaved } from "../lib/guard";
import { FlowButton } from "./DocFlow";
import { whyBlocked } from "../lib/blocked";
import { MedPicker, Why, PinBox, btn, btnLight, input, mono, pickTab, type EntryProps, type ErrProps, ErrorBar } from "./ui";

const TABS = ["Purchase Orders", "Suppliers", "Share queue"] as const;

/** TP01 — Purchasing: suppliers, PO lifecycle, Owner-PIN approval, velocity Auto-PO, PDF + WhatsApp share queue. */
export default function Tp01({ initialTab, intent }: EntryProps = {}) {
  const isOwner = useApp((s) => s.status?.user?.role === "OWNER");
  const canPo = useApp((s) => s.status?.user?.role === "OWNER" || !!s.status?.user?.permissions?.tp_create_po);
  const tab = pickTab(TABS, initialTab, "Purchase Orders");
  const [err, setErr] = useState("");
  if (!canPo) return <p className="text-muted">TP01 needs the “Create PO” permission. Ask the Owner.</p>;
  return (
    <div className="mx-auto max-w-6xl">
      <ErrorBar text={err} />
      {tab === "Purchase Orders" && <Orders isOwner={isOwner} startNew={intent === "new"} onError={setErr} />}
      {tab === "Suppliers" && <Suppliers isOwner={isOwner} onError={setErr} />}
      {tab === "Share queue" && <ShareQueue onError={setErr} />}
    </div>
  );
}

const STATUS_FILTERS = ["OPEN", "DRAFT", "AUTO_DRAFT", "APPROVED_SENT", "PARTIAL", "COMPLETED_LOCKED", "CANCELLED", "ALL"] as const;
const OPEN = ["DRAFT", "AUTO_DRAFT", "APPROVED_SENT", "PARTIAL"];
const statusTone: Record<string, string> = {
  DRAFT: "bg-raised", AUTO_DRAFT: "bg-raised", APPROVED_SENT: "bg-cold-soft", PARTIAL: "bg-warn",
  COMPLETED_LOCKED: "bg-primary-soft", CANCELLED: "bg-danger-soft",
};

function Orders({ isOwner, startNew, onError }: { isOwner: boolean; startNew: boolean } & ErrProps) {
  const [filter, setFilter] = useState<(typeof STATUS_FILTERS)[number]>("OPEN");
  const [pos, setPos] = useState<Po[]>([]);
  const [sel, setSel] = useState<Po | null>(null);
  const [editing, setEditing] = useState<Po | "new" | null>(startNew ? "new" : null);
  const [note, setNote] = useState("");

  const load = useCallback(async () => {
    try {
      const all = await tp.list(filter === "OPEN" || filter === "ALL" ? null : filter);
      setPos(filter === "OPEN" ? all.filter((p) => OPEN.includes(p.status)) : all);
    } catch (e) { onError(message(e)); }
  }, [filter, onError]);
  useEffect(() => { void load(); }, [load]);

  async function auto() {
    try {
      const r = await tp.autoGenerate();
      setNote(`Auto-PO: ${r.created.length} draft(s) created.` + (r.skippedNoSupplier.length ? ` No default supplier for: ${r.skippedNoSupplier.join(", ")}.` : ""));
      onError(""); await load();
    } catch (e) { onError(message(e)); }
  }

  function refreshed(p: Po) { setSel(p); setEditing(null); void load(); }

  return (
    <div className="grid grid-cols-5 gap-4">
      <div className="col-span-2">
        <div className="flex flex-wrap gap-2">
          <select className={input} value={filter} onChange={(e) => setFilter(e.target.value as typeof filter)}>
            {STATUS_FILTERS.map((s) => <option key={s}>{s}</option>)}
          </select>
          <button className={btn} onClick={() => { setSel(null); setEditing("new"); }}>New PO</button>
          <button className={btnLight} onClick={() => void auto()} title="Velocity rule: stock at or below minimum, or under 7 days of cover">Auto-PO</button>
        </div>
        {note && <p className="mt-2 rounded bg-raised px-2 py-1 text-xs">{note}</p>}
        <ul className="mt-2 max-h-[65vh] divide-y overflow-auto tz-card text-sm">
          {pos.length === 0 && <li className="p-3 text-muted">No purchase orders</li>}
          {pos.map((p) => (
            <li key={p.id} onClick={() => { setSel(p); setEditing(null); }} className={`cursor-pointer p-2 hover:bg-raised ${sel?.id === p.id ? "bg-raised" : ""}`}>
              <div className="flex justify-between"><b className={mono}>{p.poNumber}</b><span className={`rounded px-2 text-xs ${statusTone[p.status] ?? ""}`}>{p.status}</span></div>
              <div className="text-xs text-muted">{p.supplierName} · {p.items.length} item(s) · {p.poType} · {fmtShop(p.createdAt).slice(0, 10)}</div>
            </li>
          ))}
        </ul>
      </div>
      <div className="col-span-3">
        {editing ? (
          <PoEditor po={editing === "new" ? null : editing} onSaved={refreshed} onCancel={() => setEditing(null)} onError={onError} />
        ) : sel ? (
          <PoDetail po={sel} isOwner={isOwner} onChanged={refreshed} onEdit={() => setEditing(sel)} onError={onError} />
        ) : (
          <p className="text-muted">Select a PO, create one, or run Auto-PO.</p>
        )}
      </div>
    </div>
  );
}

interface DraftLine { medicineId: number; label: string; eaPerBox: number; boxes: string; loose: string; foc: string; cost: string }

function PoEditor({ po, onSaved, onCancel, onError }: { po: Po | null; onSaved: (p: Po) => void; onCancel: () => void } & ErrProps) {
  const [suppliers, setSuppliers] = useState<Supplier[]>([]);
  const [supplierId, setSupplierId] = useState<number>(po?.supplierId ?? 0);
  const [lines, setLines] = useState<DraftLine[]>(
    po?.items.map((l) => ({
      medicineId: l.medicineId, label: `${l.brandName} ${l.strength}`, eaPerBox: l.eaPerBox, boxes: "", loose: String(l.orderedEa),
      foc: l.expectedFocEa ? String(l.expectedFocEa) : "", cost: l.expectedCostPerEaPaisa ? formatPaisa(l.expectedCostPerEaPaisa) : "",
    })) ?? [],
  );
  useEffect(() => { tp.suppliers().then(setSuppliers).catch((e) => onError(message(e))); }, [onError]);
  const [start] = useState(() => JSON.stringify([supplierId, lines]));
  useUnsaved("purchase order", JSON.stringify([supplierId, lines]) !== start);

  function set(i: number, k: keyof DraftLine, v: string) { setLines((ls) => ls.map((l, j) => (j === i ? { ...l, [k]: v } : l))); }
  async function add(id: number) {
    if (lines.some((l) => l.medicineId === id)) return onError("That medicine is already on this PO");
    try {
      const m = await td.get(id);
      setLines((ls) => [...ls, { medicineId: id, label: `${m.brandName} ${m.strength}`, eaPerBox: m.eaPerBox, boxes: "1", loose: "", foc: "", cost: "" }]);
      if (!supplierId && m.defaultSupplierId) setSupplierId(m.defaultSupplierId);
    } catch (e) { onError(message(e)); }
  }

  const parsed = lines.map((l) => ({
    ordered: toEa(l.boxes, l.loose, l.eaPerBox),
    foc: l.foc.trim() === "" ? 0 : toEa("0", l.foc, 1),
    cost: l.cost.trim() === "" ? 0 : rupeesToPaisa(l.cost),
  }));
  const ok = supplierId > 0 && lines.length > 0 && parsed.every((p) => p.ordered !== null && p.ordered > 0 && p.foc !== null && p.cost !== null);
  const why = ok ? "" : whyBlocked([
    [supplierId <= 0, "Choose a supplier."],
    [lines.length === 0, "Add at least one medicine."],
    [true, "Every line needs an ordered quantity above zero and valid FOC and cost."],
  ]);

  async function save() {
    const body: PoInput = {
      supplierId,
      items: lines.map((l, i) => ({ medicineId: l.medicineId, orderedEa: parsed[i].ordered ?? 0, expectedFocEa: parsed[i].foc ?? 0, expectedCostPerEaPaisa: parsed[i].cost ?? 0 })),
    };
    try { onSaved(po ? await tp.update(po.id, body) : await tp.create(body)); onError(""); } catch (e) { onError(message(e)); }
  }

  return (
    <div className="tz-section text-sm">
      <div className="mb-2 flex items-center gap-2">
        <b>{po ? `Edit ${po.poNumber}` : "New purchase order"}</b>
        <select className={`${input} ml-auto`} value={supplierId} onChange={(e) => setSupplierId(Number(e.target.value))}>
          <option value={0}>Choose supplier…</option>
          {suppliers.filter((s) => s.isActive).map((s) => <option key={s.id} value={s.id}>{s.name}</option>)}
        </select>
      </div>
      <MedPicker onPick={(h) => void add(h.id)} onError={onError} />
      <table className="tz-table mt-2">
        <thead><tr><th>Item</th><th>Boxes</th><th>+ loose EA</th><th>FOC EA</th><th>Cost/EA (Rs)</th><th /></tr></thead>
        <tbody>
          {lines.map((l, i) => (
            <tr key={l.medicineId} className={parsed[i].ordered === null || parsed[i].cost === null || parsed[i].foc === null ? "bg-danger-soft" : ""}>
              <td>{l.label} <span className="text-xs text-muted">({l.eaPerBox}/box)</span>{(parsed[i].ordered === null || parsed[i].cost === null || parsed[i].foc === null) && <b className="ml-1 text-xs text-danger">Check numbers</b>}</td>
              <td><input className={`${input} w-16`} value={l.boxes} onChange={(e) => set(i, "boxes", e.target.value)} /></td>
              <td><input className={`${input} w-16`} value={l.loose} onChange={(e) => set(i, "loose", e.target.value)} /></td>
              <td><input className={`${input} w-16`} value={l.foc} onChange={(e) => set(i, "foc", e.target.value)} /></td>
              <td><input className={`${input} w-24`} value={l.cost} onChange={(e) => set(i, "cost", e.target.value)} placeholder="optional" /></td>
              <td><button className="text-xs underline" onClick={() => setLines((ls) => ls.filter((_, j) => j !== i))}>remove</button></td>
            </tr>
          ))}
        </tbody>
      </table>
      <div className="mt-3 flex gap-2">
        <button className={btn} disabled={!ok} onClick={() => void save()}>Save draft</button>
        <Why text={why} />
        <button className={btnLight} onClick={onCancel}>Close</button>
      </div>
    </div>
  );
}

function PoDetail({ po, isOwner, onChanged, onEdit, onError }: { po: Po; isOwner: boolean; onChanged: (p: Po) => void; onEdit: () => void } & ErrProps) {
  const [pin, setPin] = useState("");
  const [reason, setReason] = useState("");
  const [shareNote, setShareNote] = useState("");
  const draft = po.status === "DRAFT" || po.status === "AUTO_DRAFT";
  const received = po.items.some((l) => l.receivedEa > 0 || l.receivedFocEa > 0);
  const canCancel = !received && (draft || (isOwner && po.status === "APPROVED_SENT"));
  useUnsaved("PO cancel reason", reason.trim() !== "");
  const canShare = ["APPROVED_SENT", "PARTIAL", "COMPLETED_LOCKED"].includes(po.status);

  async function act(f: () => Promise<Po>) {
    try { onChanged(await f()); setPin(""); setReason(""); onError(""); } catch (e) { onError(message(e)); }
  }
  async function share() {
    try { const s = await tp.share(po.id); setShareNote(`WhatsApp opened for ${s.poNumber}. Attach the PDF from the folder that opened: ${s.pdfPath}`); onError(""); }
    catch (e) { onError(message(e)); }
  }

  return (
    <div className="tz-section text-sm">
      <div className="flex items-center gap-2">
        <b className={mono}>{po.poNumber}</b>
        <span className={`rounded px-2 text-xs ${statusTone[po.status] ?? ""}`}>{po.status}</span>
        <span className="ml-auto text-xs text-muted">{po.supplierName} · {po.poType}</span>
        <FlowButton kind="PO" number={po.poNumber} />
      </div>
      {po.cancelReason && <p className="mt-1 text-xs text-danger">Cancelled: {po.cancelReason}</p>}
      <table className="tz-table mt-2">
        <thead><tr><th>Item</th><th>Ordered</th><th>FOC</th><th>Received</th><th>FOC recv</th>{isOwner && <th className="text-right">Cost/EA</th>}</tr></thead>
        <tbody>
          {po.items.map((l) => (
            <tr key={l.id} className="border-t">
              <td>{l.brandName} {l.strength} <span className="text-xs text-muted">{l.productCode}</span></td>
              <td>{eaLabel(l.orderedEa, l.eaPerBox)}</td>
              <td>{l.expectedFocEa || "—"}</td>
              <td>{l.receivedEa}</td>
              <td>{l.receivedFocEa}</td>
              {isOwner && <td className={`${mono} text-right`}>{l.expectedCostPerEaPaisa ? formatPaisa(l.expectedCostPerEaPaisa) : "—"}</td>}
            </tr>
          ))}
        </tbody>
      </table>
      {isOwner && po.expectedTotalPaisa > 0 && <p className={`mt-1 text-right ${mono}`}>Expected total PKR {formatPaisa(po.expectedTotalPaisa)}</p>}

      <div className="mt-3 flex flex-wrap items-center gap-2 border-t pt-3">
        {draft && <button className={btnLight} onClick={onEdit}>Edit</button>}
        {draft && isOwner && (
          <>
            <PinBox pin={pin} setPin={setPin} />
            <button className={btn} disabled={!pin} onClick={() => void act(() => tp.approve(po.id, pin))}>Approve &amp; send</button>
            <Why text={pin ? "" : "Enter the Owner PIN to approve."} />
          </>
        )}
        {canShare && <button className={btnLight} onClick={() => void share()}>Share on WhatsApp</button>}
        {canCancel && (
          <>
            <input className={`${input} w-56`} value={reason} onChange={(e) => setReason(e.target.value)} placeholder="Cancel reason (required)" />
            <button className={btnLight} disabled={!reason.trim()} onClick={() => void act(() => tp.cancel(po.id, reason))}>Cancel PO</button>
          </>
        )}
      </div>
      {shareNote && <p className="mt-2 tz-alert tz-alert-ok text-xs">{shareNote}</p>}
    </div>
  );
}

const emptySupplier = (): SupplierInput => ({ name: "", whatsappPhone: "", address: "", isActive: true });

function Suppliers({ isOwner, onError }: { isOwner: boolean } & ErrProps) {
  const [list, setList] = useState<Supplier[]>([]);
  const [sel, setSel] = useState<Supplier | null>(null);
  const [form, setForm] = useState<SupplierInput>(emptySupplier());
  const saved = sel ? { name: sel.name, whatsappPhone: sel.whatsappPhone, address: sel.address, isActive: sel.isActive } : emptySupplier();
  useUnsaved("supplier", isOwner && JSON.stringify(form) !== JSON.stringify(saved));
  const load = useCallback(() => tp.suppliers(isOwner).then(setList).catch((e) => onError(message(e))), [isOwner, onError]);
  useEffect(() => { void load(); }, [load]);

  async function save() {
    try {
      const s = sel ? await tp.updateSupplier(sel.id, sel.entityVersion, form) : await tp.createSupplier(form);
      setSel(s); setForm({ name: s.name, whatsappPhone: s.whatsappPhone, address: s.address, isActive: s.isActive }); onError(""); await load();
    } catch (e) { onError(message(e)); }
  }
  return (
    <div className="grid grid-cols-5 gap-4 text-sm">
      <div className="col-span-3">
        <table className="tz-table tz-card overflow-hidden">
          <thead><tr><th className="p-2">Code</th><th>Name</th><th>WhatsApp</th>{isOwner && <th className="text-right">Payable (PKR)</th>}</tr></thead>
          <tbody>
            {list.map((s) => (
              <tr key={s.id} onClick={() => { if (!isOwner) return; setSel(s); setForm({ name: s.name, whatsappPhone: s.whatsappPhone, address: s.address, isActive: s.isActive }); }}
                className={`border-t ${isOwner ? "cursor-pointer hover:bg-raised" : ""} ${s.isActive ? "" : "opacity-50"}`}>
                <td className={`p-2 ${mono}`}>{s.supplierCode}</td><td>{s.name}{!s.isActive && " (inactive)"}</td><td className={mono}>{s.whatsappPhone}</td>
                {isOwner && <td className={`${mono} text-right`}>{formatPaisa(s.currentBalancePaisa)}</td>}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {isOwner && (
        <div className="col-span-2 space-y-2 tz-section">
          <b>{sel ? `Edit ${sel.supplierCode}` : "New supplier"}</b>
          <input className={`${input} w-full`} value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} placeholder="Name" />
          <input className={`${input} w-full`} value={form.whatsappPhone} onChange={(e) => setForm({ ...form, whatsappPhone: e.target.value })} placeholder="WhatsApp e.g. 0300 1234567" />
          <input className={`${input} w-full`} value={form.address} onChange={(e) => setForm({ ...form, address: e.target.value })} placeholder="Address" />
          <label className="flex items-center gap-2"><input type="checkbox" checked={form.isActive} onChange={(e) => setForm({ ...form, isActive: e.target.checked })} /> Active</label>
          <div className="flex gap-2">
            <button className={btn} disabled={!form.name.trim()} onClick={() => void save()}>Save</button>
            {sel && <button className={btnLight} onClick={() => { setSel(null); setForm(emptySupplier()); }}>New</button>}
          </div>
        </div>
      )}
    </div>
  );
}

function ShareQueue({ onError }: ErrProps) {
  const [jobs, setJobs] = useState<PendingShare[]>([]);
  const load = useCallback(() => tp.pendingShares().then(setJobs).catch((e) => onError(message(e))), [onError]);
  useEffect(() => { void load(); }, [load]);
  async function send(j: PendingShare) {
    try { await tp.share(j.poId); onError(""); } catch (e) { onError(message(e)); }
    await load();
  }
  return (
    <div className="text-sm">
      <p className="mb-2 text-muted">Approved POs waiting to be sent on WhatsApp. Failed attempts are retried here.</p>
      <ul className="divide-y tz-card">
        {jobs.length === 0 && <li className="p-3 text-muted">Nothing waiting</li>}
        {jobs.map((j) => (
          <li key={j.jobId} className="flex items-center gap-3 p-2">
            <b className={mono}>{j.poNumber}</b>
            <span className="text-xs text-muted">attempts {j.attempts}{j.lastError && ` · ${j.lastError}`}</span>
            <button className={`${btnLight} ml-auto`} onClick={() => void send(j)}>Send now</button>
          </li>
        ))}
      </ul>
    </div>
  );
}
