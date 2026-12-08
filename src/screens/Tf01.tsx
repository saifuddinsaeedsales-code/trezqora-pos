import { useCallback, useEffect, useState } from "react";
import { displayText } from "../lib/terms";
import { message } from "../lib/api";
import { formatPaisa } from "../lib/td";
import { rupeesToPaisa, tp, type Supplier } from "../lib/tp";
import { ts, type Customer, type Shift } from "../lib/ts";
import {
  DENOMINATIONS, VOUCHER_CHANNELS, countedPaisa, statusColor, tf, toDenominations,
  type CloseResult, type ShiftReport, type ShiftSummary, type Statement, type Voucher, type VoucherInput,
} from "../lib/tf";
import { useApp } from "../store/app";
import { useUnsaved } from "../lib/guard";
import { Tabs, btn, btnLight, input, mono, pickTab, type EntryProps, type ErrProps } from "./ui";

const TABS = ["Blind closing", "Customer Credit recovery", "Expense", "Supplier payment", "Statements", "Shift reports"] as const;
type Tab = (typeof TABS)[number];

/** TF01 — Finance: 5-channel blind closing, Customer Credit recovery (CRV), expenses, supplier payments (SPV), statements. */
export default function Tf01({ initialTab, intent }: EntryProps = {}) {
  const user = useApp((s) => s.status?.user);
  const isOwner = user?.role === "OWNER";
  const can = (flag: string) => isOwner || !!user?.permissions?.[flag];
  const allowed: Record<Tab, boolean> = {
    "Blind closing": can("pos_sale") || can("pos_return"), "Customer Credit recovery": can("tf_khata_recovery"), Expense: can("pos_sale"),
    "Supplier payment": isOwner, Statements: can("tf_khata_recovery"), "Shift reports": isOwner,
  };
  const tabs = TABS.filter((t) => allowed[t]);
  const [tab, setTab] = useState<Tab>(pickTab(tabs, initialTab, tabs[0] ?? "Statements"));
  const [err, setErr] = useState("");
  if (tabs.length === 0) return <p className="text-slate-600">TF01 needs a sale or Customer Credit permission. Ask the Owner.</p>;
  return (
    <div className="mx-auto max-w-5xl">
      <Tabs title="Finance" tabs={tabs} tab={tab} setTab={(t) => { setTab(t); setErr(""); }} />
      {err && <p className="mb-2 rounded bg-red-100 px-3 py-2 text-sm text-red-800">{err}</p>}
      {tab === "Blind closing" && <Closing onError={setErr} />}
      {tab === "Customer Credit recovery" && <VoucherForm kind="CRV" onError={setErr} />}
      {tab === "Expense" && <VoucherForm kind="EXPENSE" onError={setErr} />}
      {tab === "Supplier payment" && isOwner && <VoucherForm kind="SPV" onError={setErr} />}
      {tab === "Statements" && <Statements isOwner={isOwner} suppliers={intent === "supplier" && isOwner} onError={setErr} />}
      {tab === "Shift reports" && isOwner && <Reports onError={setErr} />}
    </div>
  );
}

/** Cashier declares; nothing expected is shown. Ctrl+S locks the shift. */
function Closing({ onError }: ErrProps) {
  const [shift, setShift] = useState<Shift | null | undefined>(undefined);
  const [counts, setCounts] = useState<Record<string, string>>({});
  const [other, setOther] = useState({ credit: "", expenses: "", card: "", bank: "" });
  const [done, setDone] = useState<CloseResult | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => { ts.shift().then(setShift).catch((e) => onError(message(e))); }, [onError]);
  const denoms = toDenominations(counts);
  const money = (t: string) => (t.trim() === "" ? 0 : rupeesToPaisa(t));
  const vals = { credit: money(other.credit), expenses: money(other.expenses), card: money(other.card), bank: money(other.bank) };
  const ready = denoms !== null && Object.values(vals).every((v) => v !== null);
  useUnsaved("shift closing count", !done && [...Object.values(counts), ...Object.values(other)].some((v) => v.trim() !== ""));
  const loadShift = useApp((s) => s.loadShift);
  const submit = useCallback(() => {
    if (!ready || busy || !denoms) return;
    setBusy(true);
    tf.close({
      denominations: denoms, declaredCreditPaisa: vals.credit ?? 0, declaredExpensesPaisa: vals.expenses ?? 0,
      declaredCardPaisa: vals.card ?? 0, declaredBankOnlinePaisa: vals.bank ?? 0,
    }).then((r) => { setDone(r); setShift(null); onError(""); void loadShift(); }).catch((e) => onError(message(e))).finally(() => setBusy(false));
  }, [ready, busy, denoms, vals.credit, vals.expenses, vals.card, vals.bank, onError, loadShift]);
  useEffect(() => {
    const h = (e: KeyboardEvent) => { if (e.ctrlKey && e.key.toLowerCase() === "s") { e.preventDefault(); submit(); } };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, [submit]);
  if (done) {
    return (
      <div className="rounded border bg-green-50 p-4 text-sm">
        <b>Shift {done.shiftId} closed and locked</b> at {done.closedAt} UTC. Your cash count: PKR <span className={mono}>{formatPaisa(done.declaredCashPaisa)}</span>.
        <p className="mt-1">Chain head (also on the closing slip): <span className={mono}>{done.headHash.slice(0, 16)}</span></p>
        <p className="mt-1 text-slate-600">The Owner sees whether each channel is short, excess or balanced.</p>
      </div>
    );
  }
  if (shift === undefined) return <p>Loading…</p>;
  if (shift === null) return <p className="text-slate-600">You have no open shift on this counter. Open one in TS01.</p>;
  const field = (k: keyof typeof other, label: string) => (
    <label className="flex items-center justify-between gap-2">{label}
      <input className={`${input} w-32 text-right ${mono} ${vals[k] === null ? "border-red-500" : ""}`} value={other[k]} placeholder="0.00" onChange={(e) => setOther({ ...other, [k]: e.target.value })} />
      {vals[k] === null && <b className="text-xs text-red-700">⚠ not a number</b>}
    </label>
  );
  return (
    <div className="grid gap-4 md:grid-cols-2">
      <div className="rounded border bg-panel p-3">
        <b>Cash in the drawer</b> <span className="text-xs text-slate-500">(count every note and coin)</span>
        <table className="mt-2 w-full text-sm">
          <tbody>
            {DENOMINATIONS.map((d) => (
              <tr key={d}><td className={mono}>Rs {d}</td><td>×</td>
                <td><input className={`${input} w-24 text-right ${mono}`} inputMode="numeric" value={counts[String(d)] ?? ""} onChange={(e) => setCounts({ ...counts, [String(d)]: e.target.value })} /></td>
              </tr>
            ))}
          </tbody>
        </table>
        {denoms === null && <p className="mt-1 text-xs font-bold text-red-700">⚠ Note counts must be whole numbers.</p>}
        <p className="mt-2 text-sm">Counted: PKR <b className={mono}>{denoms ? formatPaisa(countedPaisa(denoms)) : "—"}</b></p>
      </div>
      <div className="space-y-2 rounded border bg-panel p-3 text-sm">
        <b>Other channels (your own totals)</b>
        {field("credit", "Credit sales (Customer Credit)")}
        {field("expenses", "Shift expenses")}
        {field("card", "Card total")}
        {field("bank", "Bank / online total")}
        <p className="text-xs text-slate-500">Shift {shift.id} opened {shift.openedAt} UTC. Expected totals are not shown (blind closing).</p>
        <button className={btn} disabled={!ready || busy} onClick={submit}>Close &amp; lock shift (Ctrl+S)</button>
      </div>
    </div>
  );
}

function PartyPicker({ kind, onPick, onError }: { kind: "CRV" | "SPV"; onPick: (id: number, name: string, balance: number) => void } & ErrProps) {
  const [text, setText] = useState("");
  const [custs, setCusts] = useState<Customer[]>([]);
  const [sups, setSups] = useState<Supplier[]>([]);
  useEffect(() => {
    if (kind === "SPV") tp.suppliers().then((s) => setSups(s.filter((x) => x.supplierCode !== "SYS-OPENING"))).catch((e) => onError(message(e)));
  }, [kind, onError]);
  useEffect(() => {
    if (kind !== "CRV") return;
    const h = setTimeout(() => { ts.customers(text).then(setCusts).catch((e) => onError(message(e))); }, 150);
    return () => clearTimeout(h);
  }, [kind, text, onError]);
  if (kind === "SPV") {
    return (
      <select className={input} defaultValue="" onChange={(e) => { const s = sups.find((x) => x.id === Number(e.target.value)); if (s) onPick(s.id, s.name, s.currentBalancePaisa); }}>
        <option value="" disabled>Choose supplier</option>
        {sups.map((s) => <option key={s.id} value={s.id}>{s.name} · payable {formatPaisa(s.currentBalancePaisa)}</option>)}
      </select>
    );
  }
  return (
    <div>
      <input className={`${input} w-full`} value={text} placeholder="Customer name or phone" onChange={(e) => setText(e.target.value)} />
      <ul className="mt-1 max-h-48 divide-y overflow-auto rounded border bg-panel text-sm">
        {custs.map((c) => (
          <li key={c.id} className="cursor-pointer p-2 hover:bg-slate-50" onClick={() => onPick(c.id, c.name, c.currentBalancePaisa)}>
            {c.name} · {c.phone} · owes <span className={mono}>{formatPaisa(c.currentBalancePaisa)}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

function VoucherForm({ kind, onError }: { kind: "CRV" | "SPV" | "EXPENSE" } & ErrProps) {
  const [party, setParty] = useState<{ id: number; name: string; balance: number } | null>(null);
  const [channel, setChannel] = useState<string>("CASH");
  const [amount, setAmount] = useState("");
  const [category, setCategory] = useState("");
  const [notes, setNotes] = useState("");
  const [list, setList] = useState<Voucher[]>([]);
  const [last, setLast] = useState<Voucher | null>(null);
  const load = useCallback(() => tf.vouchers().then(setList).catch((e) => onError(message(e))), [onError]);
  useEffect(() => { void load(); }, [load]);
  const paisa = rupeesToPaisa(amount);
  const ok = paisa !== null && paisa > 0 && (kind === "EXPENSE" ? category.trim() !== "" : party !== null);
  useUnsaved("voucher", party !== null || [amount, notes, category].some((v) => v.trim() !== ""));
  const post = () => {
    if (!ok) return;
    const input: VoucherInput = { kind, partyId: party?.id ?? null, expenseCategory: kind === "EXPENSE" ? category : "", paymentChannel: channel, amountPaisa: paisa ?? 0, notes };
    tf.post(input).then((v) => { setLast(v); setAmount(""); setNotes(""); setParty(null); onError(""); void load(); }).catch((e) => onError(message(e)));
  };
  const title = kind === "CRV" ? "Customer Credit recovery (CRV)" : kind === "SPV" ? "Supplier payment (SPV)" : "Shift expense";
  const type = kind === "CRV" ? "CRV_CUSTOMER_RECEIPT" : kind === "SPV" ? "SPV_SUPPLIER_PAYMENT" : "EXPENSE";
  return (
    <div className="space-y-3">
      <div className="space-y-2 rounded border bg-panel p-3 text-sm">
        <b>{title}</b>
        {kind !== "EXPENSE" && (party ? (
          <p>{party.name} · balance <span className={mono}>{formatPaisa(party.balance)}</span> <button className={btnLight} onClick={() => setParty(null)}>Change</button></p>
        ) : <PartyPicker kind={kind} onPick={(id, name, balance) => setParty({ id, name, balance })} onError={onError} />)}
        {kind === "EXPENSE" && <input className={`${input} w-full`} value={category} placeholder="Category (e.g. Tea, Electricity)" onChange={(e) => setCategory(e.target.value)} />}
        <div className="flex flex-wrap items-center gap-2">
          <select className={input} value={channel} onChange={(e) => setChannel(e.target.value)}>
            {VOUCHER_CHANNELS.map((c) => <option key={c}>{c}</option>)}
          </select>
          <input className={`${input} w-32 text-right ${mono}`} value={amount} placeholder="Amount PKR" onChange={(e) => setAmount(e.target.value)} />
          <input className={`${input} flex-1`} value={notes} placeholder="Notes (optional)" onChange={(e) => setNotes(e.target.value)} />
          <button className={btn} disabled={!ok} onClick={post}>Post</button>
        </div>
        <p className="text-xs text-slate-500">Cash vouchers and expenses belong to your open shift and are netted in its blind closing.</p>
        {last && <p className="rounded bg-green-50 px-2 py-1">Posted <b className={mono}>{last.voucherNumber}</b> PKR {formatPaisa(last.amountPaisa)}.</p>}
      </div>
      <table className="w-full rounded border bg-panel text-sm">
        <thead><tr className="text-left"><th>No.</th><th>Party / category</th><th>Channel</th><th className="text-right">Amount</th><th>At (UTC)</th></tr></thead>
        <tbody>
          {list.filter((v) => v.voucherType === type).map((v) => (
            <tr key={v.id} className="border-t"><td className={mono}>{v.voucherNumber}</td><td>{v.partyName || v.expenseCategory}</td><td>{v.paymentChannel}</td><td className={`text-right ${mono}`}>{formatPaisa(v.amountPaisa)}</td><td className={mono}>{v.createdAt}</td></tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Statements({ isOwner, suppliers, onError }: { isOwner: boolean; suppliers: boolean } & ErrProps) {
  const [kind, setKind] = useState<"CRV" | "SPV">(suppliers ? "SPV" : "CRV");
  const [st, setSt] = useState<Statement | null>(null);
  const pick = (id: number) => tf.statement(kind === "CRV" ? "CUSTOMER" : "SUPPLIER", id).then(setSt).catch((e) => onError(message(e)));
  return (
    <div className="space-y-3">
      <div className="flex gap-2">
        <button className={kind === "CRV" ? btn : btnLight} onClick={() => { setKind("CRV"); setSt(null); }}>Customers</button>
        {isOwner && <button className={kind === "SPV" ? btn : btnLight} onClick={() => { setKind("SPV"); setSt(null); }}>Suppliers</button>}
      </div>
      <PartyPicker key={kind} kind={kind} onPick={(id) => void pick(id)} onError={onError} />
      {st && (
        <div className="rounded border bg-panel p-3 text-sm">
          <b>{st.partyName}</b> · {st.partyType === "CUSTOMER" ? "receivable" : "payable"} <b className={mono}>{formatPaisa(st.closingBalancePaisa)}</b>
          {st.closingBalancePaisa !== st.cachedBalancePaisa && <span className="ml-2 rounded bg-red-600 px-2 text-white">Balance cache differs from the ledger: run the chain check</span>}
          <table className="mt-2 w-full">
            <thead><tr className="text-left"><th>At (UTC)</th><th>Type</th><th>Ref</th><th className="text-right">Debit</th><th className="text-right">Credit</th><th className="text-right">Balance</th></tr></thead>
            <tbody>
              {st.rows.map((r) => (
                <tr key={r.id} className="border-t"><td className={mono}>{r.createdAt}</td><td>{displayText(r.refType)}</td><td className={mono}>{r.refNumber}</td>
                  <td className={`text-right ${mono}`}>{r.debitPaisa ? formatPaisa(r.debitPaisa) : ""}</td><td className={`text-right ${mono}`}>{r.creditPaisa ? formatPaisa(r.creditPaisa) : ""}</td>
                  <td className={`text-right ${mono}`}>{formatPaisa(r.runningBalancePaisa)}</td></tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}

function Reports({ onError }: ErrProps) {
  const [list, setList] = useState<ShiftSummary[]>([]);
  const [rep, setRep] = useState<ShiftReport | null>(null);
  useEffect(() => { tf.shifts().then(setList).catch((e) => onError(message(e))); }, [onError]);
  return (
    <div className="grid gap-4 md:grid-cols-2">
      <table className="rounded border bg-panel text-sm">
        <thead><tr className="text-left"><th>Shift</th><th>Cashier</th><th>Opened (UTC)</th><th>Status</th></tr></thead>
        <tbody>
          {list.map((s) => (
            <tr key={s.id} className="cursor-pointer border-t hover:bg-slate-50" onClick={() => s.status === "CLOSED_LOCKED" ? tf.report(s.id).then(setRep).catch((e) => onError(message(e))) : onError("This shift is still open")}>
              <td className={mono}>{s.id}</td><td>{s.cashierName}</td><td className={mono}>{s.openedAt}</td><td>{s.status}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {rep && (
        <div className="rounded border bg-panel p-3 text-sm">
          <b>Shift {rep.shiftId}</b> · {rep.cashierName} · float <span className={mono}>{formatPaisa(rep.openingFloatPaisa)}</span>
          <table className="mt-2 w-full">
            <thead><tr className="text-left"><th>Channel</th><th className="text-right">Declared</th><th className="text-right">Expected</th><th className="text-right">Variance</th><th /></tr></thead>
            <tbody>
              {rep.channels.map((c) => (
                <tr key={c.channel} className="border-t"><td>{c.channel}</td><td className={`text-right ${mono}`}>{formatPaisa(c.declaredPaisa)}</td>
                  <td className={`text-right ${mono}`}>{formatPaisa(c.expectedPaisa)}</td><td className={`text-right ${mono}`}>{formatPaisa(c.variancePaisa)}</td>
                  <td className={`font-semibold ${statusColor(c.status)}`}>{c.status}</td></tr>
              ))}
            </tbody>
          </table>
          <p className="mt-2 text-xs text-slate-500">Chain head <span className={mono}>{rep.rowHash.slice(0, 16)}</span> (compare with the closing slip).</p>
        </div>
      )}
    </div>
  );
}
