import { useCallback, useEffect, useState } from "react";
import { fmtShop } from "../lib/shopday";
import { message } from "../lib/api";
import { formatPaisa } from "../lib/td";
import {
  countEntries, expiryBand, packText, ti,
  type BatchRow, type CountSummary, type CycleCount, type DeadStockRow, type Discrepancy, type StockRow,
} from "../lib/ti";
import { useApp } from "../store/app";
import { useUnsaved } from "../lib/guard";
import { MedPicker, PinBox, btn, btnLight, input, mono, pickTab, type EntryProps, type ErrProps, ErrorBar, StatusPill } from "./ui";

const TABS = ["Stock", "Expiry radar", "Blocked / recalled", "Dead stock", "Discrepancies", "Cycle count"] as const;
const MAX_SHOWN = 500;

/** TI01 — Inventory & Batch Radar. Cost and system quantities are Owner-only (Rust returns them only to the Owner). */
export default function Ti01({ initialTab }: EntryProps = {}) {
  const user = useApp((s) => s.status?.user);
  const isOwner = user?.role === "OWNER";
  const tab = pickTab(TABS, initialTab, "Stock");
  const [err, setErr] = useState("");
  if (!(isOwner || user?.permissions?.ti_view_stock)) return <p className="text-muted">TI01 needs the ti_view_stock permission. Ask the Owner.</p>;
  return (
    <div className="mx-auto max-w-6xl">
      <ErrorBar text={err} />
      {tab === "Stock" && <Stock isOwner={isOwner} onError={setErr} />}
      {tab === "Expiry radar" && <Expiry isOwner={isOwner} onError={setErr} />}
      {tab === "Blocked / recalled" && <Blocked isOwner={isOwner} onError={setErr} />}
      {tab === "Dead stock" && <Dead isOwner={isOwner} onError={setErr} />}
      {tab === "Discrepancies" && <Discrepancies onError={setErr} />}
      {tab === "Cycle count" && <Count isOwner={isOwner} onError={setErr} />}
    </div>
  );
}

function Stock({ isOwner, onError }: { isOwner: boolean } & ErrProps) {
  const [text, setText] = useState("");
  const [coldOnly, setCold] = useState(false);
  const [lowOnly, setLow] = useState(false);
  const [rows, setRows] = useState<StockRow[]>([]);
  useEffect(() => {
    const h = setTimeout(() => { ti.stock({ text, coldOnly, lowOnly }).then(setRows).catch((e) => onError(message(e))); }, 150);
    return () => clearTimeout(h);
  }, [text, coldOnly, lowOnly, onError]);
  return (
    <div>
      <div className="mb-2 flex flex-wrap items-center gap-3 text-sm">
        <input className={`${input} w-72`} value={text} placeholder="Search name, formula or code" onChange={(e) => setText(e.target.value)} />
        <label><input type="checkbox" checked={coldOnly} onChange={(e) => setCold(e.target.checked)} /> Cold chain only</label>
        <label><input type="checkbox" checked={lowOnly} onChange={(e) => setLow(e.target.checked)} /> Low stock only</label>
        <span className="text-muted">{rows.length} item(s){rows.length > MAX_SHOWN ? `, first ${MAX_SHOWN} shown` : ""}</span>
      </div>
      <table className="tz-table tz-card overflow-hidden">
        <thead><tr className="text-left"><th>Code</th><th>Medicine</th><th>Rack</th><th className="text-right">Regular EA</th><th className="text-right">[FOC] EA</th><th>Box / strip</th><th className="text-right">Blocked</th>{isOwner && <th className="text-right">Cost value</th>}</tr></thead>
        <tbody>
          {rows.slice(0, MAX_SHOWN).map((r) => (
            <tr key={r.medicineId} className={`border-t ${r.lowStock ? "bg-warn" : ""}`}>
              <td className={mono}>{r.productCode}</td><td>{r.coldChain && <><StatusPill kind="COLD CHAIN" />{" "}</>}{r.label} <span className="text-xs text-muted">{r.packLabel}</span>{r.lowStock && <> <StatusPill kind="Low stock" /></>}</td>
              <td>{r.rackLocation}</td><td className={`text-right ${mono}`}>{r.regularEa}</td><td className={`text-right ${mono}`}>{r.focEa}</td>
              <td className={mono}>{packText(r)}</td><td className={`text-right ${mono}`}>{r.blockedEa || ""}</td>
              {isOwner && <td className={`text-right ${mono}`}>{formatPaisa(r.costValuePaisa ?? 0)}</td>}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Batches({ rows, isOwner }: { rows: BatchRow[]; isOwner: boolean }) {
  const band = { EXPIRED: "bg-danger-soft", "30": "bg-danger-soft", "60": "bg-warn", "90": "" };
  return (
    <table className="tz-table tz-card overflow-hidden">
      <thead><tr className="text-left"><th>Medicine</th><th>Batch</th><th>Expiry</th><th className="text-right">Days</th><th>Status</th><th className="text-right">EA</th>{isOwner && <th className="text-right">Cost value</th>}</tr></thead>
      <tbody>
        {rows.slice(0, MAX_SHOWN).map((r) => (
          <tr key={r.batchId} className={`border-t ${band[expiryBand(r.daysLeft)]}`}>
            <td>{r.coldChain && <><StatusPill kind="COLD CHAIN" />{" "}</>}{r.label}{r.isFoc && " [FOC]"}</td><td className={mono}>{r.batchNumber}</td>
            <td className={mono}>{r.expiryDate}</td><td className={`text-right ${mono}`}>{r.daysLeft < 0 ? `EXPIRED ${r.daysLeft}` : r.daysLeft}</td><td>{r.batchStatus}</td>
            <td className={`text-right ${mono}`}>{r.remainingEa}</td>{isOwner && <td className={`text-right ${mono}`}>{formatPaisa(r.costValuePaisa ?? 0)}</td>}
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function Expiry({ isOwner, onError }: { isOwner: boolean } & ErrProps) {
  const [days, setDays] = useState<30 | 60 | 90>(30);
  const [rows, setRows] = useState<BatchRow[]>([]);
  useEffect(() => { ti.expiry(days).then(setRows).catch((e) => onError(message(e))); }, [days, onError]);
  return (
    <div>
      <div className="mb-2 flex gap-2">{([30, 60, 90] as const).map((d) => <button key={d} className={d === days ? btn : btnLight} onClick={() => setDays(d)}>{d} days</button>)}</div>
      <p className="mb-2 text-xs text-muted">Batches expiring within {days} days of today (local date), plus stock already past expiry.</p>
      <Batches rows={rows} isOwner={isOwner} />
    </div>
  );
}

function Blocked({ isOwner, onError }: { isOwner: boolean } & ErrProps) {
  const [rows, setRows] = useState<BatchRow[]>([]);
  useEffect(() => { ti.blocked().then(setRows).catch((e) => onError(message(e))); }, [onError]);
  return <div><p className="mb-2 text-xs text-muted">Recalled, quarantined, blocked or expired stock. FEFO never sells these; pull them back or write them off (TM01).</p><Batches rows={rows} isOwner={isOwner} /></div>;
}

function Dead({ isOwner, onError }: { isOwner: boolean } & ErrProps) {
  const [days, setDays] = useState(90);
  const [rows, setRows] = useState<DeadStockRow[]>([]);
  useEffect(() => { ti.deadStock(days).then(setRows).catch((e) => onError(message(e))); }, [days, onError]);
  return (
    <div>
      <div className="mb-2 flex gap-2">{[30, 90, 180, 365].map((d) => <button key={d} className={d === days ? btn : btnLight} onClick={() => setDays(d)}>No sale in {d} days</button>)}</div>
      <table className="tz-table tz-card overflow-hidden">
        <thead><tr className="text-left"><th>Medicine</th><th className="text-right">EA</th><th>Last sale</th>{isOwner && <th className="text-right">Cost value</th>}</tr></thead>
        <tbody>{rows.slice(0, MAX_SHOWN).map((r) => (
          <tr key={r.medicineId} className="border-t"><td>{r.label}</td><td className={`text-right ${mono}`}>{r.totalEa}</td><td className={mono}>{r.lastSaleAt ? fmtShop(r.lastSaleAt) : "never"}</td>{isOwner && <td className={`text-right ${mono}`}>{formatPaisa(r.costValuePaisa ?? 0)}</td>}</tr>
        ))}</tbody>
      </table>
    </div>
  );
}

function Discrepancies({ onError }: ErrProps) {
  const [rows, setRows] = useState<Discrepancy[] | null>(null);
  useEffect(() => { ti.discrepancies().then(setRows).catch((e) => onError(message(e))); }, [onError]);
  if (rows === null) return <p>Loading…</p>;
  if (rows.length === 0) return <p className="tz-alert tz-alert-ok text-sm">No discrepancies: every batch matches its stock movements.</p>;
  return (
    <table className="tz-table tz-card overflow-hidden">
      <thead><tr className="text-left"><th>Medicine</th><th>Batch</th><th className="text-right">Batch shows</th><th className="text-right">Movements say</th></tr></thead>
      <tbody>{rows.map((r) => <tr key={r.batchId} className="border-t bg-danger-soft"><td>{r.label}</td><td className={mono}>{r.batchNumber}</td><td className={`text-right ${mono}`}>{r.cachedEa}</td><td className={`text-right ${mono}`}>{r.movementSumEa}</td></tr>)}</tbody>
    </table>
  );
}

/** Blind cycle count: counters type what they find; only the Owner sees system quantities and approves (Owner PIN). */
function Count({ isOwner, onError }: { isOwner: boolean } & ErrProps) {
  const [list, setList] = useState<CountSummary[]>([]);
  const [picked, setPicked] = useState<{ id: number; label: string }[]>([]);
  const [cc, setCc] = useState<CycleCount | null>(null);
  const [typed, setTyped] = useState<Record<number, string>>({});
  const [pin, setPin] = useState("");
  const [note, setNote] = useState("");
  const load = useCallback(() => ti.counts().then(setList).catch((e) => onError(message(e))), [onError]);
  useEffect(() => { void load(); }, [load]);
  const open = (c: CycleCount) => { setCc(c); setTyped({}); setNote(""); onError(""); void load(); };
  const entries = countEntries(typed);
  useUnsaved("stock count", picked.length > 0 || Object.values(typed).some((v) => v.trim() !== ""));
  if (!cc) {
    return (
      <div className="grid gap-4 md:grid-cols-2">
        <div className="space-y-2 tz-section text-sm">
          <b>Start a count</b>
          <MedPicker onError={onError} onPick={(h) => setPicked((p) => (p.some((x) => x.id === h.id) ? p : [...p, { id: h.id, label: `${h.brandName} ${h.strength}` }]))} />
          <ul>{picked.map((p) => <li key={p.id}>{p.label} <button className="text-danger" onClick={() => setPicked(picked.filter((x) => x.id !== p.id))}>Remove</button></li>)}</ul>
          <button className={btn} disabled={picked.length === 0} onClick={() => ti.startCount(picked.map((p) => p.id)).then((c) => { setPicked([]); open(c); }).catch((e) => onError(message(e)))}>Start blind count</button>
        </div>
        <table className="tz-table tz-card self-start overflow-hidden">
          <thead><tr className="text-left"><th>Count</th><th>Status</th><th>Counted</th><th>Started</th></tr></thead>
          <tbody>{list.map((c) => (
            <tr key={c.id} className="cursor-pointer border-t hover:bg-raised" onClick={() => ti.getCount(c.id).then(open).catch((e) => onError(message(e)))}>
              <td className={mono}>{c.countNumber}</td><td>{c.status}</td><td className={mono}>{c.counted}/{c.lines}</td><td className={mono}>{fmtShop(c.createdAt)}</td>
            </tr>
          ))}</tbody>
        </table>
      </div>
    );
  }
  const locked = cc.status !== "IN_PROGRESS";
  return (
    <div className="space-y-2 text-sm">
      <div className="flex items-center gap-2">
        <button className={btnLight} onClick={() => { setCc(null); void load(); }}>Back to counts</button>
        <b className={mono}>{cc.countNumber}</b> <span>{cc.status}</span>
      </div>
      <table className="tz-table tz-card overflow-hidden">
        <thead><tr className="text-left"><th>Medicine</th><th>Batch</th><th>Expiry</th><th className="text-right">Counted EA</th>{isOwner && <><th className="text-right">System</th><th className="text-right">Variance</th></>}</tr></thead>
        <tbody>{cc.lines.map((l) => (
          <tr key={l.itemId} className="border-t">
            <td>{l.label}{l.isFoc && " [FOC]"}</td><td className={mono}>{l.batchNumber}</td><td className={mono}>{l.expiryDate}</td>
            <td className="text-right">{locked ? <span className={mono}>{l.physicalCountedEa}</span> : (
              <input className={`${input} w-24 text-right ${mono}`} inputMode="numeric" placeholder={l.physicalCountedEa === null ? "" : String(l.physicalCountedEa)} value={typed[l.itemId] ?? ""} onChange={(e) => setTyped({ ...typed, [l.itemId]: e.target.value })} />
            )}</td>
            {isOwner && <><td className={`text-right ${mono}`}>{l.systemEa}</td><td className={`text-right ${mono} ${(l.varianceEa ?? 0) < 0 ? "text-danger" : ""}`}>{l.varianceEa ?? ""}</td></>}
          </tr>
        ))}</tbody>
      </table>
      {!locked && (
        <div className="flex flex-wrap items-center gap-2">
          <button className={btn} disabled={!entries || entries.length === 0} onClick={() => entries && ti.record(cc.id, entries).then(open).catch((e) => onError(message(e)))}>Save counts</button>
          {isOwner && (
            <>
              <PinBox pin={pin} setPin={setPin} />
              <button className={btn} disabled={pin.length < 6} onClick={() => ti.approve(cc.id, pin).then((r) => { setPin(""); setNote(`${r.countNumber} approved: ${r.adjustments} adjustment(s), net ${r.netVarianceEa} EA.`); return ti.getCount(cc.id); }).then((c) => { setCc(c); void load(); }).catch((e) => { setPin(""); onError(message(e)); })}>Approve &amp; lock</button>
              <button className={btnLight} onClick={() => ti.refresh(cc.id).then(open).catch((e) => onError(message(e)))}>Refresh moved lines</button>
            </>
          )}
        </div>
      )}
      {note && <p className="tz-alert tz-alert-ok">{note}</p>}
    </div>
  );
}
