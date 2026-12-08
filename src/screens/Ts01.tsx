import { useCallback, useEffect, useRef, useState } from "react";
import { message } from "../lib/api";
import { isTauri } from "../lib/invoke";
import { formatPaisa, td, type MedicineHit } from "../lib/td";
import { rupeesToPaisa } from "../lib/tp";
import {
  CHANNELS, REFUND_MODES, changeDue, emptyPatient, errorTarget, fillPayments, looksLikeCode, toSaleInput, ts,
  type CartLine, type Channel, type Customer, type HeldBill, type InvoiceView, type PatientInput, type Quote, type Receipt, type SaleResult, type Shift,
} from "../lib/ts";
import { parseOmni } from "../lib/omnibar";
import { useEscLayer, useUnsaved } from "../lib/guard";
import { useApp } from "../store/app";
import { openTcode } from "../store/nav";
import ReceiptPreview from "./ReceiptPreview";
import { NoRight, PinBox, btn, btnLight, input, mono, pickTab, type EntryProps, type ErrProps } from "./ui";

const TABS = ["Counter sale", "Customer return"] as const;
let keySeq = 1;

/** TS01 — High-Speed POS & Returns. Ctrl+S posts and prints; F2 hold; F3 recall; F8 remove line. Rust re-checks all. */
export default function Ts01({ initialTab, intent }: EntryProps = {}) {
  const user = useApp((s) => s.status?.user);
  const isOwner = user?.role === "OWNER";
  const canSell = isOwner || !!user?.permissions?.pos_sale;
  const canReturn = canSell || !!user?.permissions?.pos_return;
  const tab = pickTab(TABS, initialTab, "Counter sale");
  const [shift, setShift] = useState<Shift | null | undefined>(undefined);
  const [err, setErr] = useState("");
  const load = useCallback(() => ts.shift().then(setShift).catch((e) => setErr(message(e))), []);
  useEffect(() => { void load(); }, [load]);
  const loadShift = useApp((s) => s.loadShift);
  if (!canReturn) return <p className="text-slate-600">TS01 needs the “POS sale” permission. Ask the Owner.</p>;
  if (tab === "Counter sale" && !canSell) return <NoRight />;
  if (shift === undefined) return <p>Loading…</p>;
  return (
    <div className="flex min-h-0 w-full flex-1 flex-col">
      {err && <p className="mb-2 rounded bg-red-100 px-3 py-2 text-sm text-red-800">{err}</p>}
      {shift === null ? (
        <OpenShift onOpened={(s) => { setShift(s); void loadShift(); }} onError={setErr} />
      ) : tab === "Counter sale" && intent === "held" ? (
        <HeldBills onError={setErr} />
      ) : tab === "Counter sale" ? (
        <Sale onError={setErr} />
      ) : (
        <CustomerReturn needsPin={isOwner || !user?.permissions?.pos_return} onError={setErr} />
      )}
    </div>
  );
}

function OpenShift({ onOpened, onError }: { onOpened: (s: Shift) => void } & ErrProps) {
  const [float, setFloat] = useState("0");
  const p = rupeesToPaisa(float);
  useUnsaved("opening float", float.trim() !== "0" && float.trim() !== "");
  return (
    <div className="max-w-md rounded border bg-panel p-4 text-sm">
      <b>Open your shift</b>
      <p className="mt-1 text-slate-600">Count the cash already in the drawer. Sales and returns belong to this shift until it is closed (TF01).</p>
      <div className="mt-3 flex gap-2">
        <input autoFocus className={`${input} w-40`} value={float} onChange={(e) => setFloat(e.target.value)} placeholder="Opening float (Rs)" />
        <button className={btn} disabled={p === null} onClick={() => ts.openShift(p ?? 0).then(onOpened).catch((e) => onError(message(e)))}>Open shift</button>
      </div>
    </div>
  );
}

/** Takes a held bill off the shelf (Rust removes it and audit-logs the recall) and appends it to the bill. */
async function recallInto(h: HeldBill, setCart: (f: (c: CartLine[]) => CartLine[]) => void) {
  const r = await ts.recall(h.id);
  const lines = JSON.parse(r.cartJson) as CartLine[];
  setCart((c) => [...c, ...lines.map((l) => ({ ...l, key: keySeq++ }))]);
}

// ------------------------------------------------------------------ Held / parked bills (TS02)

function HeldBills({ onError }: ErrProps) {
  const setCart = useApp((s) => s.setCart);
  const inProgress = useApp((s) => s.cart.length);
  const [rows, setRows] = useState<HeldBill[] | null>(null);
  const busy = useRef(false);
  useEffect(() => { ts.held().then(setRows).catch((e) => { setRows([]); onError(message(e)); }); }, [onError]);
  async function recall(h: HeldBill) {
    if (busy.current) return;
    busy.current = true;
    try {
      await recallInto(h, setCart);
      openTcode("TS01");
    } catch (e) { onError(message(e)); } finally { busy.current = false; }
  }
  const count = (h: HeldBill) => {
    try { return (JSON.parse(h.cartJson) as CartLine[]).length; } catch { return "?"; }
  };
  return (
    <div className="rounded-xl border bg-panel p-3 text-sm">
      {inProgress > 0 && <p className="mb-2 rounded bg-amber-100 px-3 py-2">⚠ A bill with {inProgress} line(s) is in progress. A recalled bill is added to it.</p>}
      {rows === null ? <p>Loading…</p> : rows.length === 0 ? <p className="text-slate-500">No held bills.</p> : (
        <table className="w-full">
          <thead className="text-left text-xs text-slate-500"><tr><th className="py-1">Held bill</th><th>Held at (UTC)</th><th>Lines</th><th /></tr></thead>
          <tbody>
            {rows.map((h) => (
              <tr key={h.id} className="border-t">
                <td className={`py-2 ${mono}`}>{h.holdCode}</td><td className={mono}>{h.createdAt.slice(0, 16)}</td><td className={mono}>{count(h)}</td>
                <td className="text-right"><button className={btn} onClick={() => void recall(h)}>Recall</button></td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}

// ------------------------------------------------------------------ Counter sale

function Sale({ onError }: ErrProps) {
  const cart = useApp((s) => s.cart);
  const setCart = useApp((s) => s.setCart);
  const takePending = useApp((s) => s.takePending);
  const [text, setText] = useState("");
  const [hits, setHits] = useState<MedicineHit[]>([]);
  const [sel, setSel] = useState(0);
  const [quote, setQuote] = useState<Quote | null>(null);
  const [quoteErr, setQuoteErr] = useState("");
  const [customer, setCustomer] = useState<Customer | null>(null);
  const [legs, setLegs] = useState<Partial<Record<Channel, string>>>({});
  const [tendered, setTendered] = useState("");
  const [patient, setPatient] = useState<PatientInput>(emptyPatient());
  const [refillPhone, setRefillPhone] = useState("");
  const [badLine, setBadLine] = useState<number | null>(null);
  const [focusPart, setFocusPart] = useState<string>("");
  const [done, setDone] = useState<SaleResult | null>(null);
  const [flash, setFlash] = useState(false);
  const [held, setHeld] = useState<HeldBill[] | null>(null);
  const [printErr, setPrintErr] = useState("");
  const [receipt, setReceipt] = useState<Receipt | null>(null);
  const pendingCount = useApp((s) => s.pending.length);
  const setOnCounter = useApp((s) => s.setOnCounter);
  const scanRef = useRef<HTMLInputElement>(null);
  const busy = useRef(false);

  const addMedicine = useCallback(async (medicineId: number, qty: number) => {
    const m = await td.get(medicineId);
    setCart((c) => [...c, { key: keySeq++, medicineId, label: `${m.brandName} ${m.strength}`.trim(), qtyEa: qty, dosePattern: "", durationCode: "", verify: [] }]);
    setDone(null);
  }, [setCart]);

  /** Resolve "3*panadol" / barcode / KIT code. One search hit is added; several show the list. */
  const resolve = useCallback(async (raw: string) => {
    const cmd = parseOmni(raw);
    if (cmd.kind !== "item") return;
    try {
      const codeHits = await ts.scan(cmd.query);
      if (codeHits.length) {
        for (const h of codeHits) await addMedicine(h.medicineId, h.qtyEa * cmd.qty);
        setText(""); setHits([]);
        return;
      }
      const found = await td.search(cmd.query);
      if (found.length === 1) { await addMedicine(found[0].id, cmd.qty); setText(""); setHits([]); }
      else { setText(raw); setHits(found.slice(0, 12)); setSel(0); }
    } catch (e) { onError(message(e)); }
  }, [addMedicine, onError]);

  // Items typed in the Omni-Bar arrive here; focus goes back to the scan box so scanning works at once.
  useEffect(() => {
    for (const p of takePending()) void resolve(p.qty === 1 ? p.query : `${p.qty}*${p.query}`);
    scanRef.current?.focus();
  }, [takePending, resolve, pendingCount]);
  useEffect(() => { setOnCounter(true); return () => setOnCounter(false); }, [setOnCounter]);

  useUnsaved("TS01 bill", cart.length > 0 || customer !== null || Object.values(legs).some((v) => v?.trim()) || tendered.trim() !== "" || Object.values(patient).some((v) => v.trim()) || refillPhone.trim() !== "");
  useEscLayer(hits.length > 0, "dropdown", () => setHits([]));
  useEscLayer(held !== null, "modal", () => { setHeld(null); scanRef.current?.focus(); });

  // Barcode auto-trigger: a scanner types a code then pauses; fire on the pause without Enter.
  useEffect(() => {
    if (!looksLikeCode(text)) {
      const h = setTimeout(() => {
        const q = parseOmni(text);
        if (q.kind === "item" && q.query.length >= 2) td.search(q.query).then((r) => setHits(r.slice(0, 12))).catch(() => undefined);
        else setHits([]);
      }, 120);
      return () => clearTimeout(h);
    }
    const h = setTimeout(() => void resolve(text), 60);
    return () => clearTimeout(h);
  }, [text, resolve]);

  const legPaisa: Partial<Record<Channel, number>> = {};
  for (const c of CHANNELS) {
    const v = legs[c];
    if (c !== "CASH" && v && v.trim()) legPaisa[c] = rupeesToPaisa(v) ?? -1;
  }
  const legsOk = Object.values(legPaisa).every((v) => (v ?? 0) >= 0);
  const total = quote?.grandTotalPaisa ?? 0;
  const payments = legsOk ? fillPayments(total, legPaisa) : null;
  const cashLeg = payments?.find((p) => p.channel === "CASH")?.amountPaisa ?? 0;
  const tenderedPaisa = tendered.trim() ? rupeesToPaisa(tendered) : cashLeg;
  const change = tenderedPaisa === null ? null : changeDue(cashLeg, tenderedPaisa);
  const input0 = toSaleInput(cart, customer?.id ?? null, payments ?? [], patient, refillPhone);

  // Live totals (Rust prices every change; batches stay hidden).
  const quoteKey = JSON.stringify(input0.lines);
  useEffect(() => {
    if (!cart.length) { setQuote(null); setQuoteErr(""); return; }
    let live = true;
    const h = setTimeout(() => {
      ts.quote({ ...input0, payments: [] })
        .then((q) => { if (live) { setQuote(q); setQuoteErr(""); setBadLine(null); } })
        .catch((e) => {
          if (!live) return;
          const m = message(e);
          setQuoteErr(m);
          const t = errorTarget(m);
          setBadLine(t.kind === "line" ? t.index : null);
        });
    }, 80);
    return () => { live = false; clearTimeout(h); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [quoteKey]);

  const post = useCallback(async () => {
    if (busy.current || !cart.length) return;
    if (!payments) { setFocusPart("payment"); onError("Payment: card/bank/credit amounts are more than the bill"); return; }
    busy.current = true;
    try {
      const r = await ts.post(input0);
      setDone(r); setFlash(true); setTimeout(() => setFlash(false), 600);
      setCart(() => []); setCustomer(null); setLegs({}); setTendered(""); setPatient(emptyPatient()); setRefillPhone("");
      setBadLine(null); setFocusPart(""); onError("");
      scanRef.current?.focus();
    } catch (e) {
      const m = message(e);
      onError(m);
      const t = errorTarget(m);
      setBadLine(t.kind === "line" ? t.index : null);
      setFocusPart(t.kind);
    } finally {
      busy.current = false;
    }
  }, [cart.length, payments, input0, setCart, onError]);

  const removeLine = useCallback((i: number) => {
    const l = useApp.getState().cart[i];
    if (!l) return;
    void ts.lineCancel(l.medicineId, l.qtyEa).catch(() => undefined);
    setCart((c) => c.filter((_, j) => j !== i));
  }, [setCart]);

  // Locked key-map for this screen.
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (e.ctrlKey && e.key.toLowerCase() === "s") { e.preventDefault(); void post(); }
      else if (e.key === "F2") {
        e.preventDefault();
        const c = useApp.getState().cart;
        if (!c.length) return;
        ts.hold(customer?.id ?? null, JSON.stringify(c)).then(() => { setCart(() => []); setCustomer(null); onError(""); }).catch((er) => onError(message(er)));
      } else if (e.key === "F3") { e.preventDefault(); ts.held().then(setHeld).catch((er) => onError(message(er))); }
      else if (e.key === "F8") { e.preventDefault(); removeLine(badLine ?? useApp.getState().cart.length - 1); }
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, [post, removeLine, badLine, customer, setCart, onError]);

  // Printer problems arrive as an event after the sale has committed.
  useEffect(() => {
    if (!isTauri()) return;
    let off: (() => void) | undefined;
    void import("@tauri-apps/api/event").then(({ listen }) =>
      listen<{ invoiceNumber: string; error: string }>("print_failed", (ev) => setPrintErr(`${ev.payload.invoiceNumber}: ${ev.payload.error}`)).then((u) => { off = u; }),
    );
    return () => off?.();
  }, []);

  async function recall(h: HeldBill) {
    try {
      await recallInto(h, setCart);
      setHeld(null);
      scanRef.current?.focus();
    } catch (e) { onError(message(e)); }
  }

  function setLine(i: number, patch: Partial<CartLine>) { setCart((c) => c.map((l, j) => (j === i ? { ...l, ...patch } : l))); }
  async function calc(i: number) {
    const l = cart[i];
    try { const d = await ts.dose(l.medicineId, l.dosePattern, l.durationCode); setLine(i, { qtyEa: d.qtyEa }); onError(""); }
    catch (e) { onError(`Line ${i + 1}: ${message(e)}`); setBadLine(i); }
  }
  const qLine = (i: number) => quote?.lines[i];
  const needsRefill = quote?.lines.some((l) => l.daysSupply >= 15) ?? false;

  return (
    <div className="pos text-sm" onMouseUp={(e) => { if (!(e.target as HTMLElement).closest("input,select,textarea,button,li,label,tr")) scanRef.current?.focus(); }}>
      <div className="pos-work">
        <div className="relative">
          <input ref={scanRef} autoFocus aria-label="Medicine or barcode" value={text} onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "ArrowDown") { e.preventDefault(); setSel((s) => Math.min(s + 1, hits.length - 1)); }
              else if (e.key === "ArrowUp") { e.preventDefault(); setSel((s) => Math.max(s - 1, 0)); }
              else if (e.key === "Enter") {
                e.preventDefault();
                const q = parseOmni(text);
                if (hits[sel] && q.kind === "item") { void addMedicine(hits[sel].id, q.qty).then(() => { setText(""); setHits([]); }); }
                else void resolve(text);
              }
            }}
            placeholder="Scan barcode / KIT code, or type 2*panadol and Enter" className="w-full rounded-lg border-2 border-accent p-2 text-base" />
          {hits.length > 0 && (
            <ul className="absolute z-10 mt-1 max-h-72 w-full divide-y overflow-auto rounded border bg-panel shadow">
              {hits.map((h, i) => (
                <li key={h.id} onMouseDown={() => { const q = parseOmni(text); void addMedicine(h.id, q.kind === "item" ? q.qty : 1).then(() => { setText(""); setHits([]); }); }}
                  className={`cursor-pointer p-2 ${i === sel ? "bg-slate-100" : ""}`}>
                  <b>{h.brandName} {h.strength}</b> <span className="text-xs text-slate-600">{h.genericFormula} · {h.packLabel} {h.isControlledDrug && "· CONTROLLED"}</span>
                </li>
              ))}
            </ul>
          )}
        </div>
        {quote && quote.saltAdvisories.length > 0 && (
          <div className="rounded bg-amber-100 px-3 py-2">⚠ Salt advisory: {quote.saltAdvisories.map((s) => `${s.saltA} + ${s.saltB} (${s.severity}) ${s.warningNote}`).join("; ")}</div>
        )}
        {quote && quote.coldChain.length > 0 && (
          <div className="rounded bg-blue-600 px-3 py-2 font-semibold text-white">❄ Cold chain: give an ice pack with {quote.coldChain.join(", ")}</div>
        )}
        <div className={`pos-lines rounded-xl border bg-panel ${flash ? "ring-4 ring-green-500" : ""}`}>
        <table className="w-full">
          <thead className="sticky top-0 z-[1] bg-panel text-left text-xs text-slate-500">
            <tr><th className="p-2">#</th><th>Item</th><th>Qty EA</th><th>Dose</th><th>Days</th><th />{(quote?.verifyRequired || cart.length > 0) && <th>Verify scans</th>}<th className="pr-2 text-right">Amount</th></tr>
          </thead>
          <tbody>
            {cart.length === 0 && <tr><td colSpan={8} className="p-3 text-slate-500">Empty bill. F3 recalls a held bill.</td></tr>}
            {cart.map((l, i) => {
              const ql = qLine(i);
              return (
                <tr key={l.key} className={`border-t ${badLine === i ? "bg-red-100" : ""}`} onClick={() => setBadLine(i)}>
                  <td className={`p-2 ${mono}`}>{badLine === i && <span title="Selected / check this line">▶ </span>}{i + 1}</td>
                  <td>{l.label} {ql?.controlled && <span className="rounded bg-red-200 px-1 text-xs">CONTROLLED</span>} {ql?.coldChain && "❄"}
                    {ql?.schedule && <div className="text-xs text-slate-500">{ql.schedule}</div>}</td>
                  <td><input className={`${input} w-16`} value={l.qtyEa} onChange={(e) => setLine(i, { qtyEa: Number(e.target.value.replace(/\D/g, "")) || 0 })} /></td>
                  <td><input className={`${input} w-24`} value={l.dosePattern} placeholder="1-0-1" onChange={(e) => setLine(i, { dosePattern: e.target.value })} /></td>
                  <td><input className={`${input} w-14`} value={l.durationCode} placeholder="5D" onChange={(e) => setLine(i, { durationCode: e.target.value })} /></td>
                  <td><button className="text-xs underline disabled:opacity-40" disabled={!l.dosePattern || !l.durationCode} onClick={() => void calc(i)}>calc</button></td>
                  <td>
                    <input className={`${input} w-40`} placeholder={ql ? `${l.verify.length}/${ql.verifyNeeded} scanned` : "scan pack"}
                      onKeyDown={(e) => {
                        if (e.key !== "Enter") return;
                        e.preventDefault();
                        const v = (e.target as HTMLInputElement).value.trim();
                        if (v) setLine(i, { verify: [...l.verify, v] });
                        (e.target as HTMLInputElement).value = "";
                      }} />
                    {l.verify.length > 0 && <button className="ml-1 text-xs underline" onClick={() => setLine(i, { verify: [] })}>clear {l.verify.length}</button>}
                  </td>
                  <td className={`${mono} pr-2 text-right`}>{ql ? formatPaisa(ql.lineTotalPaisa) : "—"}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
        </div>
        {quoteErr && <p className="text-xs text-red-700">⚠ {quoteErr}</p>}
        {held && (
          <div className="rounded-xl border-2 border-accent bg-panel p-2">
            <b>Held bills</b> <button className="ml-2 text-xs underline" onClick={() => setHeld(null)}>close</button>
            {held.length === 0 && <p className="text-slate-500">None</p>}
            {held.map((h) => <button key={h.id} className={`${btnLight} m-1`} onClick={() => void recall(h)}>{h.holdCode} · {h.createdAt.slice(11, 16)}</button>)}
          </div>
        )}
        <p className="text-xs text-slate-500"><kbd>Ctrl+S</kbd> post &amp; print · <kbd>F2</kbd> hold · <kbd>F3</kbd> recall · <kbd>F8</kbd> remove line · <kbd>Esc</kbd> front page</p>
      </div>

      <div className="pos-side">
        <div className="pos-extras space-y-2">
        <CustomerPicker customer={customer} setCustomer={setCustomer} highlight={focusPart === "customer"} onError={onError} />
        <div className={`rounded border bg-panel p-3 ${focusPart === "payment" ? "ring-2 ring-red-500" : ""}`}>
          <b>Payment</b>
          <div className="mt-1 grid grid-cols-3 gap-1">
            {(["CARD", "BANK_ONLINE", "CREDIT"] as const).map((c) => (
              <label key={c} className="flex min-w-0 flex-col text-xs">
                <span>{c.replace("_", " ")}</span>
                <input className={`${input} w-full min-w-0 text-right text-sm ${mono} ${legPaisa[c] === -1 ? "bg-red-50" : ""}`} value={legs[c] ?? ""} placeholder="0" onChange={(e) => setLegs({ ...legs, [c]: e.target.value })} disabled={c === "CREDIT" && !customer} />
              </label>
            ))}
          </div>
          {!payments && <p className="mt-1 text-xs text-red-700">⚠ Card/bank/credit are more than the bill.</p>}
          {!legsOk && <p className="mt-1 text-xs text-red-700">⚠ One amount is not a valid number.</p>}
        </div>
        {quote?.needsPatient && (
          <div className={`grid grid-cols-2 gap-1 rounded border bg-panel p-2 ${focusPart === "patient" ? "ring-2 ring-red-500" : ""}`}>
            <b className="col-span-2 text-red-800">Controlled drug: prescription details</b>
            {([["name", "Patient name"], ["idPhone", "Phone or CNIC"], ["doctor", "Doctor"], ["prescriptionRef", "Prescription ref"]] as const).map(([k, ph]) => (
              <input key={k} className={`${input} w-full min-w-0`} placeholder={ph} value={patient[k]} onChange={(e) => setPatient({ ...patient, [k]: e.target.value })} />
            ))}
          </div>
        )}
        {needsRefill && (
          <div className="rounded border bg-panel p-3">
            <b>Refill reminder</b> <span className="text-xs text-slate-500">(course of 15+ days)</span>
            <input className={`${input} mt-1 w-full`} placeholder={customer ? `Phone (default ${customer.phone})` : "Patient phone"} value={refillPhone} onChange={(e) => setRefillPhone(e.target.value)} />
          </div>
        )}
        {done && (
          <div className="rounded bg-green-50 p-3">
            <b className={mono}>{done.invoiceNumber}</b> posted · PKR {formatPaisa(done.grandTotalPaisa)}
            {done.refillSkipped && <p className="text-xs text-amber-700">No phone given, so no refill reminder was registered.</p>}
            <button className={`${btnLight} mt-2`} onClick={() => ts.reprint(done.invoiceNumber).then(setReceipt).catch((e) => onError(message(e)))}>Reprint &amp; preview</button>
          </div>
        )}
        {printErr && <p className="rounded bg-amber-100 p-2 text-xs">⚠ Printer problem ({printErr}). The sale is saved; use Reprint.</p>}
        </div>

        <div className="pos-checkout rounded-xl border-2 border-accent bg-panel p-3">
          <Row k="Subtotal" v={quote?.subtotalPaisa} />
          {!!quote?.discountTotalPaisa && <Row k="Discount" v={-quote.discountTotalPaisa} />}
          {!!quote?.taxTotalPaisa && <Row k="Tax" v={quote.taxTotalPaisa} />}
          {!!quote?.roundingDiffPaisa && <Row k="Rounding" v={quote.roundingDiffPaisa} />}
          <div className="mt-1 border-t pt-1">
            <div className="text-xs font-bold tracking-wider text-mute">GRAND TOTAL · PKR</div>
            <div data-testid="grand-total" className={`pos-total text-right font-bold text-accent ${mono} break-all`}>{formatPaisa(total)}</div>
          </div>
          <div className={`flex justify-between ${mono}`}><span>Cash leg</span><b>{formatPaisa(cashLeg)}</b></div>
          <div className="mt-1 flex items-center justify-between"><span>Cash given</span><input className={`${input} w-32 text-right ${mono}`} value={tendered} onChange={(e) => setTendered(e.target.value)} placeholder={formatPaisa(cashLeg)} /></div>
          <div className={`mt-1 flex justify-between text-lg ${mono}`}><span>Change</span><b className={change === null ? "text-red-700" : ""}>{change === null ? "⚠ short" : formatPaisa(change)}</b></div>
          <button className={`${btn} mt-2 w-full py-3 text-base`} disabled={!cart.length || !quote} onClick={() => void post()}>Post &amp; print (Ctrl+S)</button>
        </div>
      </div>
      {receipt && <ReceiptPreview receipt={receipt} onClose={() => { setReceipt(null); scanRef.current?.focus(); }} />}
    </div>
  );
}

function Row({ k, v }: { k: string; v: number | undefined }) {
  return <div className={`flex justify-between ${mono}`}><span>{k}</span><span>{v === undefined ? "—" : formatPaisa(v)}</span></div>;
}

function CustomerPicker({ customer, setCustomer, highlight, onError }: { customer: Customer | null; setCustomer: (c: Customer | null) => void; highlight: boolean } & ErrProps) {
  const [q, setQ] = useState("");
  const [list, setList] = useState<Customer[]>([]);
  const [adding, setAdding] = useState(false);
  const [phone, setPhone] = useState("");
  useUnsaved("new customer", !customer && adding && (q.trim() !== "" || phone.trim() !== ""));
  useEscLayer(!customer && list.length > 0, "dropdown", () => setList([]));
  useEffect(() => {
    if (q.trim().length < 2) { setList([]); return; }
    const h = setTimeout(() => ts.customers(q).then(setList).catch((e) => onError(message(e))), 150);
    return () => clearTimeout(h);
  }, [q, onError]);
  if (customer) {
    return (
      <div className={`rounded border bg-panel p-3 ${highlight ? "ring-2 ring-red-500" : ""}`}>
        Credit Account: <b>{customer.name}</b> <span className="text-xs text-slate-500">{customer.customerCode} · {customer.phone}</span>
        <button className="ml-2 text-xs underline" onClick={() => setCustomer(null)}>remove</button>
      </div>
    );
  }
  return (
    <div className={`rounded border bg-panel p-3 ${highlight ? "ring-2 ring-red-500" : ""}`}>
      <input className={`${input} w-full`} value={q} onChange={(e) => setQ(e.target.value)} placeholder="Customer Credit customer (name or phone), optional" />
      {list.map((c) => <button key={c.id} className="block w-full p-1 text-left hover:bg-slate-50" onClick={() => { setCustomer(c); setQ(""); }}>{c.name} · {c.phone}</button>)}
      {!adding ? <button className="mt-1 text-xs underline" onClick={() => setAdding(true)}>New customer</button> : (
        <div className="mt-1 flex gap-1">
          <input className={`${input} w-28`} value={phone} onChange={(e) => setPhone(e.target.value)} placeholder="Phone" />
          <button className={btnLight} disabled={!q.trim() || !phone.trim()} onClick={() => ts.createCustomer({ name: q, phone, cnic: "", creditLimitPaisa: 0 }).then((c) => { setCustomer(c); setAdding(false); setQ(""); setPhone(""); }).catch((e) => onError(message(e)))}>Add</button>
        </div>
      )}
    </div>
  );
}

// ------------------------------------------------------------------ Customer return (RET-INV)

function CustomerReturn({ needsPin, onError }: { needsPin: boolean } & ErrProps) {
  const [ref, setRef] = useState("");
  const [inv, setInv] = useState<InvoiceView | null>(null);
  const [qty, setQty] = useState<Record<number, string>>({});
  const [mode, setMode] = useState<string>("CASH");
  const [pin, setPin] = useState("");
  const [note, setNote] = useState("");
  async function find() {
    try { setInv(await ts.lookupInvoice(ref)); setQty({}); setNote(""); onError(""); } catch (e) { setInv(null); onError(message(e)); }
  }
  const lines = inv?.items.map((it) => ({ it, n: Number(qty[it.salesItemId] || 0) })).filter((x) => x.n > 0) ?? [];
  const ok = lines.length > 0 && lines.every((x) => Number.isInteger(x.n) && x.n <= x.it.soldEa - x.it.returnedEa) && (!needsPin || pin !== "");
  useUnsaved("customer return", !!inv && Object.values(qty).some((v) => v.trim() !== ""));
  async function post() {
    if (!inv || !ok) return;
    try {
      const r = await ts.postReturn({ invoiceRef: inv.invoiceNumber, lines: lines.map((x) => ({ salesItemId: x.it.salesItemId, returnedEa: x.n })), refundMode: mode, ownerPin: pin });
      setNote(`${r.returnNumber}: refund PKR ${formatPaisa(r.refundAmountPaisa)} by ${r.refundMode}${r.fullReturn ? " (invoice fully returned)" : ""}.`);
      setPin(""); setInv(await ts.lookupInvoice(inv.invoiceNumber)); setQty({}); onError("");
    } catch (e) { setPin(""); onError(message(e)); }
  }
  useEffect(() => {
    const h = (e: KeyboardEvent) => { if (e.ctrlKey && e.key.toLowerCase() === "s") { e.preventDefault(); void post(); } };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  });
  return (
    <div className="rounded border bg-panel p-3 text-sm">
      <div className="flex gap-2">
        <input autoFocus className={`${input} w-96`} value={ref} onChange={(e) => setRef(e.target.value)} onKeyDown={(e) => e.key === "Enter" && void find()} placeholder="Invoice number (INV-000123) or scan the receipt QR" />
        <button className={btnLight} onClick={() => void find()}>Find</button>
      </div>
      {inv && (
        <>
          <p className="mt-2"><b className={mono}>{inv.invoiceNumber}</b> · {inv.createdAt.slice(0, 16)} · {inv.paymentMode} · PKR {formatPaisa(inv.grandTotalPaisa)} {inv.customerName && `· ${inv.customerName}`}</p>
          <table className="mt-2 w-full">
            <thead className="text-left text-xs text-slate-500"><tr><th>Item</th><th>Sold</th><th>Returned</th><th className="text-right">Line total</th><th>Return EA</th></tr></thead>
            <tbody>
              {inv.items.map((it) => {
                const left = it.soldEa - it.returnedEa;
                const v = qty[it.salesItemId] ?? "";
                const bad = v !== "" && (!/^\d+$/.test(v) || Number(v) > left);
                return (
                  <tr key={it.salesItemId} className={`border-t ${bad ? "bg-red-50" : ""}`}>
                    <td>{it.label}{bad && <b className="ml-1 text-xs text-red-700">⚠ check quantity</b>}</td><td>{it.soldEa}</td><td>{it.returnedEa}</td><td className={`${mono} text-right`}>{formatPaisa(it.lineTotalPaisa)}</td>
                    <td><input className={`${input} w-20`} disabled={left === 0} value={v} onChange={(e) => setQty({ ...qty, [it.salesItemId]: e.target.value })} placeholder={left ? `max ${left}` : "done"} /></td>
                  </tr>
                );
              })}
            </tbody>
          </table>
          <div className="mt-2 flex flex-wrap items-center gap-2">
            <select className={input} value={mode} onChange={(e) => setMode(e.target.value)}>
              {REFUND_MODES.filter((m) => m !== "CREDIT_ADJUST" || inv.customerId).map((m) => <option key={m}>{m}</option>)}
            </select>
            {needsPin && <PinBox pin={pin} setPin={setPin} />}
            <button className={btn} disabled={!ok} onClick={() => void post()}>Post return (Ctrl+S)</button>
          </div>
        </>
      )}
      {note && <p className="mt-2 rounded bg-green-50 px-3 py-2">{note}</p>}
    </div>
  );
}
