import { useCallback, useEffect, useState } from "react";
import { fmtShop } from "../lib/shopday";
import { displayText } from "../lib/terms";
import { message } from "../lib/api";
import { formatPaisa } from "../lib/td";
import { rupeesToPaisa, tp, type Supplier } from "../lib/tp";
import { ts, type Customer, type Shift } from "../lib/ts";
import {
  DENOMINATIONS, VOUCHER_CHANNELS, countedPaisa, expenseNeedsPin, statusColor, tf, toDenominations,
  type CloseResult, type ShiftReport, type ShiftSummary, type Statement, type Voucher, type VoucherInput,
} from "../lib/tf";
import { recovery } from "../lib/reports";
import { FlowButton } from "./DocFlow";
import { useApp } from "../store/app";
import { useUnsaved } from "../lib/guard";
import { whyBlocked } from "../lib/blocked";
import { NoRight, Why, PinBox, btn, btnLight, input, mono, pickTab, type EntryProps, type ErrProps, ErrorBar } from "./ui";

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
  const tab = pickTab(TABS, initialTab, TABS[0]);
  const [err, setErr] = useState("");
  if (!tabs.includes(tab)) return <NoRight />;
  return (
    <div className="mx-auto max-w-5xl">
      <ErrorBar text={err} />
      {tab === "Blind closing" && <Closing onError={setErr} />}
      {tab === "Customer Credit recovery" && <VoucherForm kind="CRV" isOwner={isOwner} onError={setErr} />}
      {tab === "Expense" && <VoucherForm kind="EXPENSE" isOwner={isOwner} onError={setErr} />}
      {tab === "Supplier payment" && isOwner && <VoucherForm kind="SPV" isOwner={isOwner} onError={setErr} />}
      {tab === "Statements" && <Statements isOwner={isOwner} suppliers={intent === "supplier" && isOwner} onError={setErr} />}
      {tab === "Shift reports" && isOwner && <Reports onError={setErr} />}
    </div>
  );
}

/** Cashier declares; nothing expected is shown. Ctrl+S locks the shift. With `forShift` (EA-09) the Owner counts the
 *  drawer of a cashier's abandoned shift and closes it for them with a reason and the Owner PIN (still blind). */
function Closing({ onError, forShift, onClosed }: ErrProps & { forShift?: ShiftSummary; onClosed?: () => void }) {
  const [shift, setShift] = useState<Shift | null | undefined>(forShift ? { id: forShift.id, cashierId: 0, openedAt: forShift.openedAt, openingFloatPaisa: 0 } : undefined);
  const [reason, setReason] = useState("");
  const [pin, setPin] = useState("");
  const [counts, setCounts] = useState<Record<string, string>>({});
  const [other, setOther] = useState({ credit: "", expenses: "", card: "", bank: "" });
  const [done, setDone] = useState<CloseResult | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => { if (!forShift) ts.shift().then(setShift).catch((e) => onError(message(e))); }, [forShift, onError]);
  const denoms = toDenominations(counts);
  const money = (t: string) => (t.trim() === "" ? 0 : rupeesToPaisa(t));
  const vals = { credit: money(other.credit), expenses: money(other.expenses), card: money(other.card), bank: money(other.bank) };
  const ready = denoms !== null && Object.values(vals).every((v) => v !== null) && (!forShift || (reason.trim() !== "" && pin !== ""));
  const why = ready ? "" : whyBlocked([
    [denoms === null, "A note or coin count is not a whole number."],
    [Object.values(vals).some((v) => v === null), "An amount is not a valid rupee amount."],
    [!!forShift && reason.trim() === "", "Enter the reason."],
    [!!forShift && pin === "", "Enter the Owner PIN."],
  ]);
  useUnsaved("shift closing count", !done && [...Object.values(counts), ...Object.values(other)].some((v) => v.trim() !== ""));
  const loadShift = useApp((s) => s.loadShift);
  const submit = useCallback(() => {
    if (!ready) { onError(why); return; }
    if (busy || !denoms) return;
    setBusy(true);
    const input = {
      denominations: denoms, declaredCreditPaisa: vals.credit ?? 0, declaredExpensesPaisa: vals.expenses ?? 0,
      declaredCardPaisa: vals.card ?? 0, declaredBankOnlinePaisa: vals.bank ?? 0,
    };
    (forShift ? tf.forceClose(forShift.id, input, reason.trim(), pin) : tf.close(input))
      .then((r) => { setDone(r); setShift(null); onError(""); if (forShift) onClosed?.(); else void loadShift(); })
      .catch((e) => { setPin(""); onError(message(e)); }).finally(() => setBusy(false));
  }, [ready, why, busy, denoms, vals.credit, vals.expenses, vals.card, vals.bank, forShift, reason, pin, onError, loadShift, onClosed]);
  useEffect(() => {
    const h = (e: KeyboardEvent) => { if (e.ctrlKey && e.key.toLowerCase() === "s") { e.preventDefault(); submit(); } };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, [submit]);
  if (done) {
    return (
      <div className="rounded border bg-primary-soft p-4 text-sm">
        <b>Shift {done.shiftId} closed and locked</b>{forShift ? ` for ${forShift.cashierName}` : ""} at {fmtShop(done.closedAt)}. {forShift ? "Cash counted" : "Your cash count"}: PKR <span className={mono}>{formatPaisa(done.declaredCashPaisa)}</span>.
        <p className="mt-1">Chain head (also on the closing slip): <span className={mono}>{done.headHash.slice(0, 16)}</span></p>
        <p className="mt-1 text-muted">{forShift ? "Open the shift report to see whether each channel is short, excess or balanced." : "The Owner sees whether each channel is short, excess or balanced."}</p>
      </div>
    );
  }
  if (shift === undefined) return <p>Loading…</p>;
  if (shift === null) return <p className="text-muted">You have no open shift on this counter. Open one in TS01.</p>;
  const field = (k: keyof typeof other, label: string) => (
    <label className="flex items-center justify-between gap-2">{label}
      <input className={`${input} w-32 text-right ${mono} ${vals[k] === null ? "border-danger" : ""}`} value={other[k]} placeholder="0.00" onChange={(e) => setOther({ ...other, [k]: e.target.value })} />
      {vals[k] === null && <b className="text-xs text-danger">Not a number</b>}
    </label>
  );
  return (
    <div className="grid gap-4 md:grid-cols-2">
      <div className="tz-section">
        <b>Cash in the drawer</b> <span className="text-xs text-muted">(count every note and coin)</span>
        <table className="mt-2 w-full text-sm">
          <tbody>
            {DENOMINATIONS.map((d) => (
              <tr key={d}><td className={mono}>Rs {d}</td><td>×</td>
                <td><input className={`${input} w-24 text-right ${mono}`} inputMode="numeric" value={counts[String(d)] ?? ""} onChange={(e) => setCounts({ ...counts, [String(d)]: e.target.value })} /></td>
              </tr>
            ))}
          </tbody>
        </table>
        {denoms === null && <p className="mt-1 text-xs font-bold text-danger">Warning: note counts must be whole numbers.</p>}
        <p className="mt-2 text-sm">Counted: PKR <b className={mono}>{denoms ? formatPaisa(countedPaisa(denoms)) : "—"}</b></p>
      </div>
      <div className="space-y-2 tz-section text-sm">
        <b>{forShift ? `Other channels (${forShift.cashierName}'s totals, from the bills and slips)` : "Other channels (your own totals)"}</b>
        {field("credit", "Credit sales (Customer Credit)")}
        {field("expenses", "Shift expenses")}
        {field("card", "Card total")}
        {field("bank", "Bank / online total")}
        <p className="text-xs text-muted">Shift {shift.id} opened {fmtShop(shift.openedAt)}. Expected totals are not shown (blind closing).</p>
        {forShift && (
          <>
            <label className="flex items-center justify-between gap-2">Reason
              <input aria-label="Reason for closing this shift" className={`${input} w-64`} maxLength={200} value={reason} placeholder="e.g. cashier left without closing" onChange={(e) => setReason(e.target.value)} />
            </label>
            <div className="flex items-center justify-between gap-2">Owner PIN <PinBox pin={pin} setPin={setPin} /></div>
          </>
        )}
        <Why text={why} />
        <button className={btn} disabled={!ready || busy} onClick={submit}>{forShift ? `Close shift for ${forShift.cashierName} (Ctrl+S)` : "Close & lock shift (Ctrl+S)"}</button>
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
      <ul className="mt-1 max-h-48 divide-y overflow-auto tz-card text-sm">
        {custs.map((c) => (
          <li key={c.id} className="cursor-pointer p-2 hover:bg-raised" onClick={() => onPick(c.id, c.name, c.currentBalancePaisa)}>
            {c.name} · {c.phone} · owes <span className={mono}>{formatPaisa(c.currentBalancePaisa)}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

function VoucherForm({ kind, isOwner, onError }: { kind: "CRV" | "SPV" | "EXPENSE"; isOwner: boolean } & ErrProps) {
  const [party, setParty] = useState<{ id: number; name: string; balance: number } | null>(null);
  const [channel, setChannel] = useState<string>("CASH");
  const [amount, setAmount] = useState("");
  const [category, setCategory] = useState("");
  const [notes, setNotes] = useState("");
  const [pin, setPin] = useState("");
  const [list, setList] = useState<Voucher[]>([]);
  const [last, setLast] = useState<Voucher | null>(null);
  const load = useCallback(() => tf.vouchers().then(setList).catch((e) => onError(message(e))), [onError]);
  useEffect(() => { void load(); }, [load]);
  const paisa = rupeesToPaisa(amount);
  const needsPin = expenseNeedsPin(kind, channel, isOwner);
  const ok = paisa !== null && paisa > 0 && (kind === "EXPENSE" ? category.trim() !== "" : party !== null) && (!needsPin || pin !== "");
  const why = ok ? "" : whyBlocked([
    [paisa === null || paisa <= 0, "Enter an amount above zero."],
    [kind === "EXPENSE" && category.trim() === "", "Enter the expense category."],
    [kind !== "EXPENSE" && party === null, "Choose the party."],
    [needsPin && pin === "", "Enter the Owner PIN."],
  ]);
  useUnsaved("voucher", party !== null || [amount, notes, category].some((v) => v.trim() !== ""));
  const post = () => {
    if (!ok) return;
    const input: VoucherInput = { kind, partyId: party?.id ?? null, expenseCategory: kind === "EXPENSE" ? category : "", paymentChannel: channel, amountPaisa: paisa ?? 0, notes, ownerPin: needsPin ? pin : "" };
    // The PIN is cleared after every attempt, so it is never left on screen or sent twice.
    tf.post(input).then((v) => { setLast(v); setAmount(""); setNotes(""); setCategory(""); setParty(null); setPin(""); onError(""); void load(); }).catch((e) => { setPin(""); setLast(null); onError(message(e)); });
  };
  const title = kind === "CRV" ? "Customer Credit recovery (CRV)" : kind === "SPV" ? "Supplier payment (SPV)" : "Shift expense";
  const type = kind === "CRV" ? "CRV_CUSTOMER_RECEIPT" : kind === "SPV" ? "SPV_SUPPLIER_PAYMENT" : "EXPENSE";
  return (
    <div className="space-y-3">
      <div className="space-y-2 tz-section text-sm">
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
          {needsPin && <PinBox pin={pin} setPin={setPin} />}
          <button className={btn} disabled={!ok} onClick={post}>Post</button>
          <Why text={why} />
        </div>
        <p className="text-xs text-muted">Cash vouchers and expenses belong to your open shift and are netted in its blind closing.</p>
        {kind === "EXPENSE" && <p className="text-xs text-muted">A cash expense cannot be more than the cash in the drawer.{needsPin ? " The Owner types the Owner PIN to approve it." : ""}</p>}
        {last && <p className="tz-alert tz-alert-ok">Posted <b className={mono}>{last.voucherNumber}</b> PKR {formatPaisa(last.amountPaisa)}.</p>}
      </div>
      <table className="tz-table tz-card overflow-hidden">
        <thead><tr className="text-left"><th>No.</th><th>Party / category</th><th>Channel</th><th className="text-right">Amount</th><th>At</th><th /></tr></thead>
        <tbody>
          {list.filter((v) => v.voucherType === type).map((v) => (
            <tr key={v.id} className="border-t"><td className={mono}>{v.voucherNumber}</td><td>{v.partyName || v.expenseCategory}</td><td>{v.paymentChannel}</td><td className={`text-right ${mono}`}>{formatPaisa(v.amountPaisa)}</td><td className={mono}>{fmtShop(v.createdAt)}</td><td className="text-right"><FlowButton kind="PAYMENT" number={v.voucherNumber} /></td></tr>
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
        <div className="tz-section text-sm">
          <b>{st.partyName}</b> · {st.partyType === "CUSTOMER" ? "receivable" : "payable"} <b className={mono}>{formatPaisa(st.closingBalancePaisa)}</b>
          {st.closingBalancePaisa !== st.cachedBalancePaisa && <span className="tz-pill tz-pill-danger ml-2">Balance cache differs from the ledger: run the chain check</span>}
          {isOwner && st.partyType === "CUSTOMER" && <CreditLimit key={st.partyId} id={st.partyId} name={st.partyName} onError={onError} />}
          <table className="tz-table mt-2">
            <thead><tr className="text-left"><th>At</th><th>Type</th><th>Ref</th><th className="text-right">Debit</th><th className="text-right">Credit</th><th className="text-right">Balance</th></tr></thead>
            <tbody>
              {st.rows.map((r) => (
                <tr key={r.id} className="border-t"><td className={mono}>{fmtShop(r.createdAt)}</td><td>{displayText(r.refType)}</td><td className={mono}>{r.refNumber}</td>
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

/** Owner sets the Customer Credit limit (CP-05). Rust re-checks Owner and the range; rupees are parsed as text, never floats. */
function CreditLimit({ id, name, onError }: { id: number; name: string } & ErrProps) {
  const [cur, setCur] = useState<number | null>(null);
  const [text, setText] = useState("");
  const [saved, setSaved] = useState("");
  useEffect(() => {
    void ts.customers(name).then((list) => setCur(list.find((c) => c.id === id)?.creditLimitPaisa ?? null)).catch(() => setCur(null));
  }, [id, name]);
  const paisa = rupeesToPaisa(text);
  return (
    <div className="mt-2 flex flex-wrap items-center gap-2">
      <span>Customer Credit limit: <b className={mono}>{cur === null ? "…" : `Rs ${formatPaisa(cur)}`}</b></span>
      <input aria-label="New credit limit in rupees" className={`${input} w-36`} placeholder="New limit (Rs)" value={text} onChange={(e) => { setText(e.target.value); setSaved(""); }} />
      <button className={btnLight} disabled={paisa === null} onClick={() => paisa !== null && void recovery.setCreditLimit(id, paisa).then(() => { setCur(paisa); setText(""); setSaved("Limit saved."); }).catch((e) => onError(message(e)))}>Set limit</button>
      {saved && <span role="status" className="text-accent-text">{saved}</span>}
    </div>
  );
}

function Reports({ onError }: ErrProps) {
  const [list, setList] = useState<ShiftSummary[]>([]);
  const [rep, setRep] = useState<ShiftReport | null>(null);
  // EA-09: the open shift the Owner is closing for its cashier.
  const [closing, setClosing] = useState<ShiftSummary | null>(null);
  const me = useApp((s) => s.status?.user?.fullName);
  const reload = useCallback(() => { tf.shifts().then(setList).catch((e) => onError(message(e))); }, [onError]);
  useEffect(() => { reload(); }, [reload]);
  if (closing) {
    return (
      <div className="space-y-2">
        <div className="flex items-center gap-2 text-sm"><b>Close shift {closing.id} for {closing.cashierName}</b>
          <span className="text-muted">Count the drawer of this counter. Use only when the cashier cannot close it.</span>
          <button className={`${btnLight} ml-auto`} onClick={() => { setClosing(null); reload(); }}>Back to shift reports</button>
        </div>
        <Closing key={closing.id} forShift={closing} onClosed={reload} onError={onError} />
      </div>
    );
  }
  return (
    <div className="grid gap-4 md:grid-cols-2">
      <table className="tz-table tz-card self-start overflow-hidden">
        <thead><tr className="text-left"><th>Shift</th><th>Cashier</th><th>Opened</th><th>Status</th><th /></tr></thead>
        <tbody>
          {list.map((s) => (
            <tr key={s.id} className="border-t">
              <td className={mono}>{s.id}</td><td>{s.cashierName}</td><td className={mono}>{fmtShop(s.openedAt)}</td><td>{displayText(s.status)}</td>
              <td>{s.status === "CLOSED_LOCKED" ? <button className="tz-link" onClick={() => void tf.report(s.id).then(setRep).catch((e) => onError(message(e)))}>View report</button>
                : s.cashierName !== me ? <button className="tz-link" onClick={() => { setRep(null); onError(""); setClosing(s); }}>Close for cashier</button> : <span className="text-muted">Open</span>}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {rep && (
        <div className="tz-section text-sm">
          <b>Shift {rep.shiftId}</b> · {rep.cashierName} · float <span className={mono}>{formatPaisa(rep.openingFloatPaisa)}</span>
          <table className="tz-table mt-2">
            <thead><tr className="text-left"><th>Channel</th><th className="text-right">Declared</th><th className="text-right">Expected</th><th className="text-right">Variance</th><th /></tr></thead>
            <tbody>
              {rep.channels.map((c) => (
                <tr key={c.channel} className="border-t"><td>{c.channel}</td><td className={`text-right ${mono}`}>{formatPaisa(c.declaredPaisa)}</td>
                  <td className={`text-right ${mono}`}>{formatPaisa(c.expectedPaisa)}</td><td className={`text-right ${mono}`}>{formatPaisa(c.variancePaisa)}</td>
                  <td className={`font-semibold ${statusColor(c.status)}`}>{c.status}</td></tr>
              ))}
            </tbody>
          </table>
          <p className="mt-2 text-xs text-muted">Chain head <span className={mono}>{rep.rowHash.slice(0, 16)}</span> (compare with the closing slip).</p>
        </div>
      )}
    </div>
  );
}
