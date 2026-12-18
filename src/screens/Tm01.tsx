import { useCallback, useEffect, useState } from "react";
import { fmtShop } from "../lib/shopday";
import { message } from "../lib/api";
import { formatPaisa, td } from "../lib/td";
import {
  eaLabel, expiryLooksValid, isColdChain, isRepeatInvoiceError, openQty, rupeesToPaisa, tm, toEa, tp,
  type Claim, type GrnResult, type GrnView, type Po, type RecalledBatch, type StockBatch, type Supplier,
} from "../lib/tp";
import { useApp } from "../store/app";
import { useUnsaved } from "../lib/guard";
import { FlowButton } from "./DocFlow";
import { whyBlocked } from "../lib/blocked";
import { NoRight, Why, MedPicker, PinBox, btn, btnLight, input, mono, pickTab, type EntryProps, type ErrProps, ErrorBar, StatusPill, AlertBar } from "./ui";

const TABS = ["Receive (GRN)", "Urgent receive", "Return to supplier", "Claims", "Write-off", "Recall"] as const;
type Tab = (typeof TABS)[number];

/** TM01 — Stock-in & stock-out: GRN against PO, urgent GRN, RET-GP returns, claim settlement, write-off, DRAP recall. */
export default function Tm01({ initialTab }: EntryProps = {}) {
  const user = useApp((s) => s.status?.user);
  const isOwner = user?.role === "OWNER";
  const can = (flag: string) => isOwner || !!user?.permissions?.[flag];
  const allowed: Record<Tab, boolean> = {
    "Receive (GRN)": can("tm_grn"), "Urgent receive": can("tm_grn"), "Return to supplier": can("tm_supplier_return"),
    Claims: isOwner, "Write-off": isOwner, Recall: can("ti_view_stock"),
  };
  const tabs = TABS.filter((t) => allowed[t]);
  const tab = pickTab(TABS, initialTab, TABS[0]);
  const [err, setErr] = useState("");
  if (!tabs.includes(tab)) return <NoRight />;
  return (
    <div className="mx-auto max-w-6xl">
      <ErrorBar text={err} />
      {tab === "Receive (GRN)" && <Receive onError={setErr} />}
      {tab === "Urgent receive" && <Urgent onError={setErr} />}
      {tab === "Return to supplier" && <ReturnOut onError={setErr} />}
      {tab === "Claims" && isOwner && <Claims onError={setErr} />}
      {tab === "Write-off" && isOwner && <WriteOff onError={setErr} />}
      {tab === "Recall" && <Recall isOwner={isOwner} onError={setErr} />}
    </div>
  );
}

/** One receipt row as typed. A PO item can be split across several rows (different batches). */
interface RecvRow { key: number; ref: number; batch: string; expiry: string; serial: string; boxes: string; loose: string; foc: string; cost: string; mrp: string }
let rowSeq = 1;
const blankRow = (ref: number): RecvRow => ({ key: rowSeq++, ref, batch: "", expiry: "", serial: "", boxes: "", loose: "", foc: "", cost: "", mrp: "" });

function parseRow(r: RecvRow, eaPerBox: number) {
  const paid = toEa(r.boxes, r.loose, eaPerBox);
  const foc = r.foc.trim() === "" ? 0 : toEa("0", r.foc, 1);
  const cost = rupeesToPaisa(r.cost);
  const mrp = rupeesToPaisa(r.mrp);
  const problems: string[] = [];
  if (!r.batch.trim()) problems.push("batch no.");
  if (!expiryLooksValid(r.expiry)) problems.push("expiry");
  if (paid === null || foc === null || (paid ?? 0) + (foc ?? 0) <= 0) problems.push("quantity");
  if (cost === null) problems.push("cost");
  if (mrp === null || mrp <= 0) problems.push("MRP");
  return { paid: paid ?? 0, foc: foc ?? 0, cost: cost ?? 0, mrp: mrp ?? 0, problems };
}

function RowCells({ r, set }: { r: RecvRow; set: (k: keyof RecvRow, v: string) => void }) {
  const cell = (k: keyof RecvRow, w: string, ph = "") => <td><input className={`${input} ${w}`} value={String(r[k])} placeholder={ph} onChange={(e) => set(k, e.target.value)} /></td>;
  return (
    <>
      {cell("batch", "w-24")}{cell("expiry", "w-20", "MM/YY")}{cell("serial", "w-20", "optional")}
      {cell("boxes", "w-14")}{cell("loose", "w-14")}{cell("foc", "w-14")}{cell("cost", "w-20", "Rs/EA")}{cell("mrp", "w-20", "Rs/EA")}
    </>
  );
}
/** Header cells only: the caller supplies the row. */
const RowHead = () => (
  <><th>Batch</th><th>Expiry</th><th>DRAP serial</th><th>Boxes</th><th>+EA</th><th>FOC EA</th><th>Cost/EA</th><th>MRP/EA</th><th /></>
);

function ResultNote({ r }: { r: GrnResult }) {
  return (
    <div className="mt-3 space-y-1">
      <p className="tz-alert tz-alert-ok text-sm">Posted <b className={mono}>{r.grnNumber}</b> against {r.poNumber} (now {r.poStatus}). Paid cost PKR {formatPaisa(r.totalCostPaisa)}, {r.batchIds.length} batch(es).</p>
      {r.coldChainItems.length > 0 && (
        <AlertBar tone="cold" label="COLD CHAIN">Put these in the fridge or freezer first: {r.coldChainItems.join(", ")}</AlertBar>
      )}
    </div>
  );
}

/**
 * EA-35: before posting, an MRP far from the medicine's last batch (more than 20 %) is shown as a warning. It never
 * blocks the GRN; Rust re-checks the right and works out the warnings.
 */
function MrpWarnings({ lines }: { lines: { medicineId: number; mrpPerEaPaisa: number }[] }) {
  const [warn, setWarn] = useState<string[]>([]);
  const key = JSON.stringify(lines.filter((l) => l.medicineId > 0 && l.mrpPerEaPaisa > 0));
  useEffect(() => {
    let live = true;
    const ls = JSON.parse(key) as { medicineId: number; mrpPerEaPaisa: number }[];
    if (!ls.length) { setWarn([]); return; }
    const h = setTimeout(() => { tm.mrpCheck(ls).then((w) => { if (live) setWarn(w); }).catch(() => { if (live) setWarn([]); }); }, 200);
    return () => { live = false; clearTimeout(h); };
  }, [key]);
  if (!warn.length) return null;
  return <div className="mt-2"><AlertBar tone="notice" label="Check MRP">{warn.join(" · ")}</AlertBar></div>;
}

function Receive({ onError }: ErrProps) {
  const [pos, setPos] = useState<Po[]>([]);
  const [po, setPo] = useState<Po | null>(null);
  const [invoice, setInvoice] = useState("");
  // EA-10: set when Rust refused a repeated supplier invoice number; only then is the Owner PIN asked for.
  const [repeat, setRepeat] = useState(false);
  const [repeatPin, setRepeatPin] = useState("");
  const [rows, setRows] = useState<RecvRow[]>([]);
  const [done, setDone] = useState<GrnResult | null>(null);
  const load = useCallback(async () => {
    try { setPos((await tp.list(null)).filter((p) => p.status === "APPROVED_SENT" || p.status === "PARTIAL")); } catch (e) { onError(message(e)); }
  }, [onError]);
  useEffect(() => { void load(); }, [load]);

  function pick(p: Po) { setPo(p); setInvoice(""); setRepeat(false); setRepeatPin(""); setDone(null); setRows(p.items.filter((l) => openQty(l).paid + openQty(l).foc > 0).map((l) => blankRow(l.id))); }
  const item = (ref: number) => po?.items.find((l) => l.id === ref);
  const set = (key: number) => (k: keyof RecvRow, v: string) => setRows((rs) => rs.map((r) => (r.key === key ? { ...r, [k]: v } : r)));
  const filled = rows.filter((r) => r.batch || r.boxes || r.loose || r.foc);
  const parsed = filled.map((r) => parseRow(r, item(r.ref)?.eaPerBox ?? 1));
  // Client cap hint per PO item (Rust enforces it again).
  const over = po?.items.filter((l) => {
    const mine = filled.map((r, i) => ({ r, p: parsed[i] })).filter((x) => x.r.ref === l.id);
    const o = openQty(l);
    return mine.reduce((a, x) => a + x.p.paid, 0) > o.paid || mine.reduce((a, x) => a + x.p.foc, 0) > o.foc;
  }) ?? [];
  const ok = !!po && invoice.trim() !== "" && filled.length > 0 && parsed.every((p) => p.problems.length === 0) && over.length === 0 && (!repeat || repeatPin !== "");
  const why = ok ? "" : whyBlocked([
    [!po, "Choose an approved PO."],
    [invoice.trim() === "", "Enter the supplier invoice number."],
    [filled.length === 0, "Fill at least one row."],
    [parsed.some((p) => p.problems.length > 0), `Fix the row: ${parsed.flatMap((p) => p.problems)[0] ?? ""}`],
    [over.length > 0, "A row is more than the open quantity."],
    [repeat && repeatPin === "", "This invoice number is already on a GRN: check the bill, or the Owner enters the PIN."],
  ]);
  useUnsaved("GRN", !!po && (invoice.trim() !== "" || rows.some((r) => [r.batch, r.expiry, r.serial, r.boxes, r.loose, r.foc, r.cost, r.mrp].some((v) => v !== ""))));

  async function post() {
    if (!po) return;
    try {
      const r = await tm.post({
        poId: po.id, supplierInvoiceNo: invoice,
        lines: filled.map((row, i) => ({
          poItemId: row.ref, batchNumber: row.batch.trim(), expiry: row.expiry.trim(), drapSerial: row.serial.trim(),
          receivedEa: parsed[i].paid, receivedFocEa: parsed[i].foc, costPerEaPaisa: parsed[i].cost, mrpPerEaPaisa: parsed[i].mrp,
        })),
      }, repeat ? repeatPin : "");
      setDone(r); setPo(null); setRows([]); setRepeat(false); setRepeatPin(""); onError(""); await load();
    } catch (e) { const msg = message(e); if (isRepeatInvoiceError(msg)) setRepeat(true); setRepeatPin(""); onError(msg); }
  }

  return (
    <div className="grid grid-cols-6 gap-4 text-sm">
      <ul className="col-span-1 max-h-[70vh] divide-y overflow-auto tz-card">
        {pos.length === 0 && <li className="p-2 text-muted">No approved POs to receive</li>}
        {pos.map((p) => (
          <li key={p.id} onClick={() => pick(p)} className={`cursor-pointer p-2 hover:bg-raised ${po?.id === p.id ? "bg-raised" : ""}`}>
            <b className={mono}>{p.poNumber}</b><div className="text-xs text-muted">{p.supplierName} · {p.status}</div>
          </li>
        ))}
      </ul>
      <div className="col-span-5">
        {done && <ResultNote r={done} />}
        {po && (
          <div className="tz-section">
            <div className="mb-2 flex items-center gap-2">
              <b>Receive {po.poNumber}</b> <span className="text-muted">{po.supplierName}</span>
              <input className={`${input} ml-auto w-48`} value={invoice} onChange={(e) => { setInvoice(e.target.value); setRepeat(false); setRepeatPin(""); }} placeholder="Supplier invoice no." aria-label="Supplier invoice no." />
            </div>
            <table className="tz-table">
              <thead><tr><th>Item / open qty</th>{<RowHead />}</tr></thead>
              <tbody>
                {rows.map((r) => {
                  const l = item(r.ref);
                  if (!l) return null;
                  const o = openQty(l);
                  const bad = (r.batch || r.boxes || r.loose || r.foc) && parseRow(r, l.eaPerBox).problems.length > 0;
                  return (
                    <tr key={r.key} className={`border-t ${bad || over.includes(l) ? "bg-danger-soft" : isColdChain(l.storageTemp) ? "bg-cold-soft" : ""}`}>
                      <td>
                        {isColdChain(l.storageTemp) && <><StatusPill kind="COLD CHAIN" />{" "}</>}{l.brandName} {l.strength}
                        <div className="text-xs text-muted">open {eaLabel(o.paid, l.eaPerBox)}{o.foc ? ` + FOC ${o.foc}` : ""}</div>
                        {bad && <div className="text-xs font-bold text-danger">Check {parseRow(r, l.eaPerBox).problems.join(", ")}</div>}
                      </td>
                      <RowCells r={r} set={set(r.key)} />
                      <td><button className="text-xs underline" title="Second batch for this item" onClick={() => setRows((rs) => { const i = rs.findIndex((x) => x.key === r.key); return [...rs.slice(0, i + 1), blankRow(r.ref), ...rs.slice(i + 1)]; })}>+batch</button></td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
            {over.length > 0 && <p className="mt-2 text-xs text-danger">More than the open quantity for: {over.map((l) => l.brandName).join(", ")}</p>}
            <p className="mt-2 text-xs text-muted">Leave a row empty to skip it. FOC goes into its own zero-cost batch. A different cost or MRP makes a new batch.</p>
            <MrpWarnings lines={filled.map((r, i) => ({ medicineId: item(r.ref)?.medicineId ?? 0, mrpPerEaPaisa: parsed[i].mrp }))} />
            {repeat && <div className="mt-2 flex items-center gap-2"><span className="text-xs">Owner PIN to accept this repeated invoice</span><PinBox pin={repeatPin} setPin={setRepeatPin} /></div>}
            <Why text={why} />
            <button className={`${btn} mt-2`} disabled={!ok} onClick={() => void post()}>Post GRN</button>
          </div>
        )}
      </div>
    </div>
  );
}

interface UrgentRow extends RecvRow { medicineId: number; label: string; eaPerBox: number }

function Urgent({ onError }: ErrProps) {
  const [suppliers, setSuppliers] = useState<Supplier[]>([]);
  const [supplierId, setSupplierId] = useState(0);
  const [invoice, setInvoice] = useState("");
  const [repeat, setRepeat] = useState(false);
  const [repeatPin, setRepeatPin] = useState("");
  const [rows, setRows] = useState<UrgentRow[]>([]);
  const [done, setDone] = useState<GrnResult | null>(null);
  const isOwner = useApp((s) => s.status?.user?.role === "OWNER");
  const [pin, setPin] = useState("");
  useEffect(() => { tp.suppliers().then(setSuppliers).catch((e) => onError(message(e))); }, [onError]);
  async function add(id: number) {
    try { const m = await td.get(id); setRows((rs) => [...rs, { ...blankRow(0), medicineId: id, label: `${m.brandName} ${m.strength}`, eaPerBox: m.eaPerBox }]); }
    catch (e) { onError(message(e)); }
  }
  const parsed = rows.map((r) => parseRow(r, r.eaPerBox));
  const ok = supplierId > 0 && invoice.trim() !== "" && rows.length > 0 && parsed.every((p) => p.problems.length === 0) && (isOwner || pin !== "") && (!repeat || repeatPin !== "");
  const why = ok ? "" : whyBlocked([
    [supplierId <= 0, "Choose a supplier."],
    [invoice.trim() === "", "Enter the supplier invoice number."],
    [rows.length === 0, "Add at least one medicine."],
    [parsed.some((p) => p.problems.length > 0), `Fix the row: ${parsed.flatMap((p) => p.problems)[0] ?? ""}`],
    [!isOwner && pin === "", "Enter the Owner PIN."],
    [repeat && repeatPin === "", "This invoice number is already on a GRN: check the bill, or the Owner enters the PIN."],
  ]);
  useUnsaved("urgent GRN", rows.length > 0 || invoice.trim() !== "");
  async function post() {
    try {
      const r = await tm.postUrgent({
        supplierId, supplierInvoiceNo: invoice,
        lines: rows.map((row, i) => ({
          medicineId: row.medicineId, batchNumber: row.batch.trim(), expiry: row.expiry.trim(), drapSerial: row.serial.trim(),
          receivedEa: parsed[i].paid, receivedFocEa: parsed[i].foc, costPerEaPaisa: parsed[i].cost, mrpPerEaPaisa: parsed[i].mrp,
        })),
        ownerPin: isOwner ? "" : pin,
      }, repeat ? repeatPin : "");
      setDone(r); setRows([]); setInvoice(""); setPin(""); setRepeat(false); setRepeatPin(""); onError("");
    } catch (e) { const msg = message(e); if (isRepeatInvoiceError(msg)) setRepeat(true); setPin(""); setRepeatPin(""); onError(msg); }
  }
  return (
    <div className="tz-section text-sm">
      <p className="mb-2 text-muted">{isOwner ? "For stock that arrives without a PO. An URGENT PO is created and approved in your name, then received. It is recorded in the audit log." : "For stock that arrives without a PO. An URGENT PO is created, approved with the Owner PIN, then received. It is recorded in the audit log."}</p>
      <div className="mb-2 flex gap-2">
        <select className={input} value={supplierId} onChange={(e) => { setSupplierId(Number(e.target.value)); setRepeat(false); setRepeatPin(""); }}>
          <option value={0}>Choose supplier…</option>
          {suppliers.filter((s) => s.isActive).map((s) => <option key={s.id} value={s.id}>{s.name}</option>)}
        </select>
        <input className={`${input} w-48`} value={invoice} onChange={(e) => { setInvoice(e.target.value); setRepeat(false); setRepeatPin(""); }} placeholder="Supplier invoice no." aria-label="Supplier invoice no." />
        <div className="flex-1"><MedPicker onPick={(h) => void add(h.id)} onError={onError} /></div>
      </div>
      <table className="tz-table">
        <thead><tr><th>Item</th><RowHead /></tr></thead>
        <tbody>
          {rows.map((r, i) => (
            <tr key={r.key} className={`border-t ${parsed[i].problems.length ? "bg-danger-soft" : ""}`}>
              <td>{r.label} <span className="text-xs text-muted">({r.eaPerBox}/box)</span>{parsed[i].problems.length > 0 && <div className="text-xs font-bold text-danger">Check {parsed[i].problems.join(", ")}</div>}</td>
              <RowCells r={r} set={(k, v) => setRows((rs) => rs.map((x) => (x.key === r.key ? { ...x, [k]: v } : x)))} />
              <td><button className="text-xs underline" onClick={() => setRows((rs) => rs.filter((x) => x.key !== r.key))}>remove</button></td>
            </tr>
          ))}
        </tbody>
      </table>
      <MrpWarnings lines={rows.map((r, i) => ({ medicineId: r.medicineId, mrpPerEaPaisa: parsed[i].mrp }))} />
      <div className="mt-2 flex items-center gap-2">
        {!isOwner && <PinBox pin={pin} setPin={setPin} />}
        {repeat && <><span className="text-xs">Owner PIN to accept this repeated invoice</span><PinBox pin={repeatPin} setPin={setRepeatPin} /></>}
        <button className={btn} disabled={!ok} onClick={() => void post()}>Post urgent GRN</button>
        <Why text={why} />
      </div>
      {done && <ResultNote r={done} />}
    </div>
  );
}

function ReturnOut({ onError }: ErrProps) {
  const [number, setNumber] = useState("");
  const [grn, setGrn] = useState<GrnView | null>(null);
  const [qty, setQty] = useState<Record<number, string>>({});
  const [note, setNote] = useState("");
  const [pin, setPin] = useState("");
  const isOwner = useApp((s) => s.status?.user?.role === "OWNER");
  async function find() {
    try { setGrn(await tm.get(number.trim().toUpperCase())); setQty({}); setNote(""); onError(""); } catch (e) { setGrn(null); onError(message(e)); }
  }
  const lines = grn?.batches.map((b) => ({ b, n: qty[b.batchId]?.trim() ? Number(qty[b.batchId]) : 0 })).filter((x) => x.n !== 0) ?? [];
  const ok = lines.length > 0 && lines.every((x) => Number.isInteger(x.n) && x.n > 0 && x.n <= x.b.remainingEa);
  const why = ok ? "" : whyBlocked([
    [lines.length === 0, "Enter a return quantity on at least one batch."],
    [true, "A return quantity is not a whole number above zero or is more than the batch has left."],
  ]);
  useUnsaved("supplier return", Object.values(qty).some((v) => v.trim() !== ""));
  async function post() {
    if (!grn) return;
    try {
      const r = await tm.returnToSupplier(grn.grnNumber, lines.map((x) => ({ batchId: x.b.batchId, returnedEa: x.n })), isOwner ? "" : pin);
      setPin("");
      setNote(`Gate pass ${r.gatePassNumber}: ${r.paidEa} paid EA + ${r.focEa} FOC EA returned. Claim value PKR ${formatPaisa(r.totalPaidCostPaisa)} is pending settlement by the Owner.`);
      setGrn(await tm.get(grn.grnNumber)); setQty({}); onError("");
    } catch (e) { onError(message(e)); }
  }
  return (
    <div className="tz-section text-sm">
      <div className="flex gap-2">
        <input className={`${input} w-56`} value={number} onChange={(e) => setNumber(e.target.value)} onKeyDown={(e) => e.key === "Enter" && void find()} placeholder="GRN number e.g. GRN-000012" />
        <button className={btnLight} onClick={() => void find()}>Find</button>
      </div>
      {grn && (
        <>
          <p className="mt-2"><b className={mono}>{grn.grnNumber}</b> · {grn.supplierName} · {grn.poNumber} · {fmtShop(grn.createdAt).slice(0, 10)} <FlowButton kind="GRN" number={grn.grnNumber} /></p>
          <table className="tz-table mt-2">
            <thead><tr><th>Item</th><th>Batch</th><th>Expiry</th><th>Type</th><th>Remaining</th><th>Return EA</th></tr></thead>
            <tbody>
              {grn.batches.map((b) => {
                const v = qty[b.batchId] ?? "";
                const n = v.trim() ? Number(v) : 0;
                const bad = v.trim() !== "" && (!Number.isInteger(n) || n < 0 || n > b.remainingEa);
                return (
                  <tr key={b.batchId} className={`border-t ${bad ? "bg-danger-soft" : ""}`}>
                    <td>{b.brandName}{bad && <b className="ml-1 text-xs text-danger">Check quantity</b>}</td><td className={mono}>{b.batchNumber}</td><td>{b.expiryDate}</td><td>{b.isFoc ? "FOC" : "Paid"}{b.batchStatus !== "ACTIVE" && ` · ${b.batchStatus}`}</td>
                    <td>{b.remainingEa}</td>
                    <td><input className={`${input} w-20`} disabled={b.remainingEa === 0} value={v} onChange={(e) => setQty({ ...qty, [b.batchId]: e.target.value })} /></td>
                  </tr>
                );
              })}
            </tbody>
          </table>
          <div className="mt-2 flex items-center gap-2">
            {!isOwner && <><PinBox pin={pin} setPin={setPin} /><span className="text-xs text-muted">Owner PIN is needed when the return is above the Owner's limit.</span></>}
            <button className={btn} disabled={!ok} onClick={() => void post()}>Post return (RET-GP)</button>
            <Why text={why} />
          </div>
        </>
      )}
      {note && <p className="mt-2 tz-alert tz-alert-ok">{note}</p>}
    </div>
  );
}

function Claims({ onError }: ErrProps) {
  const [pendingOnly, setPendingOnly] = useState(true);
  const [claims, setClaims] = useState<Claim[]>([]);
  const [sel, setSel] = useState<Claim | null>(null);
  const [type, setType] = useState<"CREDIT_NOTE" | "REPLACEMENT">("CREDIT_NOTE");
  const [amount, setAmount] = useState("");
  const [grnNo, setGrnNo] = useState("");
  const [notes, setNotes] = useState("");
  const load = useCallback(() => tm.claims(pendingOnly).then(setClaims).catch((e) => onError(message(e))), [pendingOnly, onError]);
  useEffect(() => { void load(); }, [load]);
  const paisa = rupeesToPaisa(amount);
  useUnsaved("claim settlement", !!sel && (notes.trim() !== "" || grnNo.trim() !== ""));
  async function settle() {
    if (!sel) return;
    try {
      let replacementGrnId: number | null = null;
      if (type === "REPLACEMENT") replacementGrnId = (await tm.get(grnNo.trim().toUpperCase())).grnId;
      await tm.settle({ returnId: sel.returnId, settlementType: type, creditAmountPaisa: type === "CREDIT_NOTE" ? paisa ?? 0 : 0, replacementGrnId, notes });
      setSel(null); setAmount(""); setGrnNo(""); setNotes(""); onError(""); await load();
    } catch (e) { onError(message(e)); }
  }
  return (
    <div className="grid grid-cols-5 gap-4 text-sm">
      <div className="col-span-3">
        <label className="mb-2 flex items-center gap-2"><input type="checkbox" checked={pendingOnly} onChange={(e) => setPendingOnly(e.target.checked)} /> Pending only</label>
        <table className="tz-table tz-card overflow-hidden">
          <thead><tr><th className="p-2">Gate pass</th><th>Supplier</th><th className="text-right">Paid cost</th><th>Status</th><th className="text-right">Credit</th><th /></tr></thead>
          <tbody>
            {claims.map((c) => (
              <tr key={c.returnId} onClick={() => { setSel(c); setAmount(formatPaisa(c.totalPaidCostPaisa)); }} className={`cursor-pointer border-t hover:bg-raised ${sel?.returnId === c.returnId ? "bg-raised" : ""}`}>
                <td className={`p-2 ${mono}`}>{c.gatePassNumber}</td><td>{c.supplierName}</td><td className={`${mono} text-right`}>{formatPaisa(c.totalPaidCostPaisa)}</td>
                <td>{c.claimStatus}</td><td className={`${mono} text-right`}>{c.settledCreditPaisa ? formatPaisa(c.settledCreditPaisa) : "—"}</td>
                <td className="text-right"><FlowButton kind="SUPPLIER_RETURN" number={c.gatePassNumber} /></td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {sel && sel.claimStatus === "PENDING" && (
        <div className="col-span-2 space-y-2 tz-section">
          <b>Settle {sel.gatePassNumber}</b>
          <select className={`${input} w-full`} value={type} onChange={(e) => setType(e.target.value as typeof type)}>
            <option value="CREDIT_NOTE">Credit note (reduces what we owe)</option>
            <option value="REPLACEMENT">Replacement stock (link a GRN)</option>
          </select>
          {type === "CREDIT_NOTE"
            ? <input className={`${input} w-full ${paisa === null ? "bg-danger-soft" : ""}`} value={amount} onChange={(e) => setAmount(e.target.value)} placeholder="Credit amount (Rs)" />
            : <input className={`${input} w-full`} value={grnNo} onChange={(e) => setGrnNo(e.target.value)} placeholder="Replacement GRN number" />}
          <input className={`${input} w-full`} value={notes} onChange={(e) => setNotes(e.target.value)} placeholder="Notes" />
          <button className={btn} disabled={type === "CREDIT_NOTE" ? !paisa : !grnNo.trim()} onClick={() => void settle()}>Settle</button>
        </div>
      )}
    </div>
  );
}

function WriteOff({ onError }: ErrProps) {
  const [med, setMed] = useState<{ id: number; label: string } | null>(null);
  const [batches, setBatches] = useState<StockBatch[]>([]);
  const [batchId, setBatchId] = useState(0);
  const [qty, setQty] = useState("");
  const [reason, setReason] = useState("");
  const [pin, setPin] = useState("");
  const [note, setNote] = useState("");
  async function pick(id: number, label: string) {
    try { setMed({ id, label }); setBatches(await tm.batches(id)); setBatchId(0); onError(""); } catch (e) { onError(message(e)); }
  }
  const b = batches.find((x) => x.batchId === batchId);
  useUnsaved("write-off", qty.trim() !== "" || reason.trim() !== "");
  const n = Number(qty);
  const ok = !!b && Number.isInteger(n) && n > 0 && n <= b.remainingEa && reason.trim() !== "" && pin !== "";
  const why = ok ? "" : whyBlocked([
    [!b, "Choose a batch."],
    [!(Number.isInteger(n) && n > 0 && !!b && n <= b.remainingEa), "Enter a whole EA quantity above zero, not more than the batch has left."],
    [reason.trim() === "", "Enter a reason."],
    [pin === "", "Enter the Owner PIN."],
  ]);
  // EA-12: hold (never sold) or release the chosen batch; reason and Owner PIN as for a write-off.
  const holdOk = !!b && (b.batchStatus === "ACTIVE" || b.batchStatus === "QUARANTINE") && reason.trim() !== "" && pin !== "";
  async function setHold(hold: boolean) {
    if (!b) return;
    try {
      await tm.holdBatch(pin, b.batchId, reason.trim(), hold);
      setNote(hold ? `Batch ${b.batchNumber} is on hold: it is not sold until you release it.` : `Batch ${b.batchNumber} is released and can be sold again.`);
      setPin(""); setReason(""); onError("");
      if (med) setBatches(await tm.batches(med.id));
    } catch (e) { setPin(""); onError(message(e)); }
  }
  async function post() {
    try {
      const r = await tm.writeOff(pin, { batchId, qtyEa: n, reason });
      setNote(`${r.writeoffNumber}: ${n} EA written off, cost PKR ${formatPaisa(r.costValuePaisa)}.`);
      setPin(""); setQty(""); setReason(""); onError("");
      if (med) setBatches(await tm.batches(med.id));
    } catch (e) { setPin(""); onError(message(e)); }
  }
  return (
    <div className="space-y-2 tz-section text-sm">
      <MedPicker onPick={(h) => void pick(h.id, `${h.brandName} ${h.strength}`)} onError={onError} placeholder="Medicine to write off" />
      {med && (
        <>
          <b>{med.label}</b>
          <select className={`${input} w-full`} value={batchId} onChange={(e) => setBatchId(Number(e.target.value))}>
            <option value={0}>Choose batch…</option>
            {batches.map((x) => (
              <option key={x.batchId} value={x.batchId}>{x.batchNumber} · exp {x.expiryDate} · {x.isFoc ? "FOC" : `Rs ${formatPaisa(x.costPerEaPaisa)}/EA`} · {x.remainingEa} EA · {x.batchStatus} · {x.grnNumber}</option>
            ))}
          </select>
          <div className="flex flex-wrap gap-2">
            <input className={`${input} w-24`} value={qty} onChange={(e) => setQty(e.target.value)} placeholder="EA" />
            <input className={`${input} flex-1`} value={reason} onChange={(e) => setReason(e.target.value)} placeholder="Reason (expired, damaged, …)" />
            <PinBox pin={pin} setPin={setPin} />
            <button className={btn} disabled={!ok} onClick={() => void post()}>Write off</button>
            <Why text={why} />
          </div>
          {b && b.batchStatus === "ACTIVE" && <button className={btnLight} disabled={!holdOk} onClick={() => void setHold(true)}>Hold batch (never sold)</button>}
          {b && b.batchStatus === "QUARANTINE" && <button className={btnLight} disabled={!holdOk} onClick={() => void setHold(false)}>Release hold</button>}
          {b && (b.batchStatus === "ACTIVE" || b.batchStatus === "QUARANTINE") && <p className="text-xs text-muted">Hold or release uses the reason and Owner PIN above; no quantity is needed. A held batch stays in stock and in reports.</p>}
        </>
      )}
      {note && <p className="tz-alert tz-alert-ok">{note}</p>}
    </div>
  );
}

function Recall({ isOwner, onError }: { isOwner: boolean } & ErrProps) {
  const [radar, setRadar] = useState<RecalledBatch[]>([]);
  const [med, setMed] = useState<{ id: number; label: string } | null>(null);
  const [ref, setRef] = useState("");
  const [batch, setBatch] = useState("");
  const [reason, setReason] = useState("");
  // EA-12: release of a withdrawn recall.
  const [relRef, setRelRef] = useState("");
  const [relReason, setRelReason] = useState("");
  const [relPin, setRelPin] = useState("");
  useUnsaved("recall", med !== null || [ref, batch, reason, relRef, relReason].some((v) => v.trim() !== ""));
  const load = useCallback(() => tm.radar().then(setRadar).catch((e) => onError(message(e))), [onError]);
  useEffect(() => { void load(); }, [load]);
  async function record() {
    if (!med) return;
    try {
      await tm.recordRecall({ recallRef: ref.trim(), medicineId: med.id, batchNumber: batch.trim(), reason: reason.trim() });
      setRef(""); setBatch(""); setReason(""); setMed(null); onError(""); await load();
    } catch (e) { onError(message(e)); }
  }
  async function release() {
    try {
      setRadar(await tm.releaseRecall(relPin, relRef.trim(), relReason.trim()));
      setRelRef(""); setRelReason(""); setRelPin(""); onError("");
    } catch (e) { setRelPin(""); onError(message(e)); }
  }
  return (
    <div className="space-y-3 text-sm">
      {isOwner && (
        <div className="space-y-2 tz-section">
          <b>Record a DRAP recall</b>
          <MedPicker onPick={(h) => setMed({ id: h.id, label: `${h.brandName} ${h.strength}` })} onError={onError} placeholder="Recalled medicine" />
          {med && <p>Medicine: <b>{med.label}</b></p>}
          <div className="flex flex-wrap gap-2">
            <input className={`${input} w-40`} value={ref} onChange={(e) => setRef(e.target.value)} placeholder="DRAP recall ref" />
            <input className={`${input} w-32`} value={batch} onChange={(e) => setBatch(e.target.value)} placeholder="Batch no." />
            <input className={`${input} flex-1`} value={reason} onChange={(e) => setReason(e.target.value)} placeholder="Reason" />
            <button className={btn} disabled={!med || !ref.trim() || !batch.trim() || !reason.trim()} onClick={() => void record()}>Record recall</button>
          </div>
          <p className="text-xs text-muted">Matching batches in stock are blocked from sale now. Future GRNs of that batch arrive blocked too.</p>
        </div>
      )}
      {isOwner && (
        <div className="space-y-2 tz-section">
          <b>Release a withdrawn recall</b>
          <div className="flex flex-wrap gap-2">
            <input className={`${input} w-40`} value={relRef} onChange={(e) => setRelRef(e.target.value)} placeholder="DRAP recall ref" aria-label="Recall ref to release" />
            <input className={`${input} flex-1`} value={relReason} onChange={(e) => setRelReason(e.target.value)} placeholder="Reason (e.g. DRAP letter withdrawing the recall)" aria-label="Reason for the release" />
            <PinBox pin={relPin} setPin={setRelPin} />
            <button className={btnLight} disabled={!relRef.trim() || !relReason.trim() || relPin === ""} onClick={() => void release()}>Release recall</button>
          </div>
          <p className="text-xs text-muted">Only when DRAP has withdrawn the recall. Its batches can be sold again (a batch you had on hold stays on hold), and new GRNs of that batch arrive normal. The recall record stays.</p>
        </div>
      )}
      <div className="tz-section">
        <b>Recall radar</b> <span className="text-xs text-muted">(recalled batches still holding stock: return or write off)</span>
        <table className="tz-table mt-2">
          <thead><tr><th>Item</th><th>Batch</th><th>Expiry</th><th>Type</th><th>Remaining</th><th>Recall ref</th></tr></thead>
          <tbody>
            {radar.length === 0 && <tr><td colSpan={6} className="p-2 text-muted">No recalled stock on hand</td></tr>}
            {radar.map((r) => (
              <tr key={r.batchId} className="border-t bg-danger-soft">
                <td>{r.brandName}</td><td className={mono}>{r.batchNumber}</td><td>{r.expiryDate}</td><td>{r.isFoc ? "FOC" : "Paid"}</td><td>{r.remainingEa}</td><td className={mono}>{r.recallRef}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}
