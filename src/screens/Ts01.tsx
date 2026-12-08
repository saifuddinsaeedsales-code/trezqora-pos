import { useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { message } from "../lib/api";
import { isTauri } from "../lib/invoke";
import { formatPaisa, td, type MedicineHit } from "../lib/td";
import { rupeesToPaisa } from "../lib/tp";
import {
  CHANNELS, REFUND_MODES, changeDue, emptyPatient, errorTarget, fillPayments, looksLikeCode, toSaleInput, ts, unitName,
  type CartLine, type Channel, type Customer, type HeldBill, type InvoiceView, type PatientInput, type Quote, type Receipt, type SaleResult, type Shift,
} from "../lib/ts";
import { parseOmni } from "../lib/omnibar";
import { useEscLayer, useUnsaved } from "../lib/guard";
import { useApp } from "../store/app";
import { goHome, openTcode } from "../store/nav";
import { findTcode } from "../lib/tcodes";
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
    setCart((c) => [...c, { key: keySeq++, medicineId, label: `${m.brandName} ${m.strength}`.trim(), formula: m.genericFormula, form: m.dosageForm, qtyEa: qty, dosePattern: "", durationCode: "", verify: [] }]);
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
  const user = useApp((s) => s.status?.user);
  const [slot] = useState(() => document.getElementById("pos-scan-slot"));
  const [heldCount, setHeldCount] = useState<number | null>(null);
  const [confirmClear, setConfirmClear] = useState(false);
  const refreshHeld = useCallback(() => { ts.held().then((h) => setHeldCount(h.length)).catch(() => setHeldCount(null)); }, []);
  useEffect(() => { refreshHeld(); }, [refreshHeld]);
  useEffect(() => {
    if (!confirmClear) return;
    const h = setTimeout(() => setConfirmClear(false), 4000);
    return () => clearTimeout(h);
  }, [confirmClear]);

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

  const holdBill = useCallback(() => {
    const c = useApp.getState().cart;
    if (!c.length) return;
    ts.hold(customer?.id ?? null, JSON.stringify(c)).then(() => { setCart(() => []); setCustomer(null); onError(""); refreshHeld(); }).catch((er) => onError(message(er)));
  }, [customer, setCart, onError, refreshHeld]);
  const showHeld = useCallback(() => { ts.held().then(setHeld).catch((er) => onError(message(er))); }, [onError]);
  const removeSelected = useCallback(() => removeLine(badLine ?? useApp.getState().cart.length - 1), [removeLine, badLine]);

  /** Second click confirms; every removed line is audit-logged like F8. */
  function clearCart() {
    if (!confirmClear) { setConfirmClear(true); return; }
    for (const l of useApp.getState().cart) void ts.lineCancel(l.medicineId, l.qtyEa).catch(() => undefined);
    setCart(() => []); setBadLine(null); setConfirmClear(false); scanRef.current?.focus();
  }

  // Locked key-map for this screen.
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (e.ctrlKey && e.key.toLowerCase() === "s") { e.preventDefault(); void post(); }
      else if (e.key === "F2") { e.preventDefault(); holdBill(); }
      else if (e.key === "F3") { e.preventDefault(); showHeld(); }
      else if (e.key === "F8") { e.preventDefault(); removeSelected(); }
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, [post, holdBill, showHeld, removeSelected]);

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
      refreshHeld();
      scanRef.current?.focus();
    } catch (e) { onError(message(e)); }
  }

  function setLine(i: number, patch: Partial<CartLine>) { setCart((c) => c.map((l, j) => (j === i ? { ...l, ...patch } : l))); }
  /** Dose + Days fill the quantity (Rust calculator). While typing it fills silently; on leaving the box (`report`) it only
   *  shows what is wrong and never writes Qty, so a hand-changed quantity is not overwritten. */
  async function autoQty(key: number, report: boolean) {
    const at = useApp.getState().cart.findIndex((x) => x.key === key);
    const l = useApp.getState().cart[at];
    if (!l || !l.dosePattern.trim() || !l.durationCode.trim()) return;
    const same = (x: CartLine) => x.key === key && x.dosePattern === l.dosePattern && x.durationCode === l.durationCode;
    try {
      const d = await ts.dose(l.medicineId, l.dosePattern, l.durationCode);
      if (report) onError("");
      else setCart((c) => c.map((x) => (same(x) ? { ...x, qtyEa: d.qtyEa } : x)));
    } catch (e) {
      if (report) { onError(`Line ${at + 1}: ${message(e)}`); setBadLine(at); }
    }
  }
  function setCourse(i: number, patch: Pick<Partial<CartLine>, "dosePattern" | "durationCode">) {
    const key = cart[i].key;
    setLine(i, patch);
    void autoQty(key, false);
  }
  const qLine = (i: number) => quote?.lines[i];
  const needsRefill = quote?.lines.some((l) => l.daysSupply >= 15) ?? false;

  const scanBox = (
    <div className="relative">
      <svg aria-hidden="true" viewBox="0 0 24 24" className="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-accent" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round"><path d="M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM20 20l-4-4" /></svg>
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
            placeholder="Scan barcode / KIT code, or type 2*panadol and Enter" className="pos-scan" />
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
  );
  const units = cart.reduce((a, l) => a + l.qtyEa, 0);
  const mode: Channel | "SPLIT" = !Object.values(legPaisa).some((v) => v) ? "CASH" : total > 0 && legPaisa.CARD === total ? "CARD" : total > 0 && legPaisa.BANK_ONLINE === total ? "BANK_ONLINE" : "SPLIT";
  const payAll = (c: "CASH" | "CARD" | "BANK_ONLINE") => setLegs(c === "CASH" || !total ? {} : { [c]: (total / 100).toFixed(2) });
  const canOpenCode = (code: string) => !!user && findTcode(user, code) !== null;

  return (
    <div className="pos text-sm" onMouseUp={(e) => { if (!(e.target as HTMLElement).closest("input,select,textarea,button,li,label,tr")) scanRef.current?.focus(); }}>
      {slot ? createPortal(scanBox, slot) : <div className="pos-fallback">{scanBox}</div>}
      <div className="pos-work">
        {quote && quote.saltAdvisories.length > 0 && (
          <div className="rounded bg-amber-100 px-3 py-2">⚠ Salt advisory: {quote.saltAdvisories.map((s) => `${s.saltA} + ${s.saltB} (${s.severity}) ${s.warningNote}`).join("; ")}</div>
        )}
        {quote && quote.coldChain.length > 0 && (
          <div className="rounded bg-blue-600 px-3 py-2 font-semibold text-white">❄ Cold chain: give an ice pack with {quote.coldChain.join(", ")}</div>
        )}
        <section className={`pos-box pos-cart ${flash ? "ring-4 ring-green-500" : ""}`}>
          <h2 className="pos-title">ACTIVE CART / BILLING TABLE</h2>
          <div className="pos-lines">
            <datalist id="dose-solid">{["1-0-1", "1-1-1", "1-0-0", "0-0-1", "0.5-0-0.5", "1-1-1-1", "OD", "BD", "TDS", "QID", "Q6H", "Q8H", "Q12H"].map((d) => <option key={d} value={d} />)}</datalist>
            <datalist id="dose-liquid">{["5ml 1-0-1", "5ml 1-1-1", "5ml 0-0-1", "2.5ml BD", "2.5ml TDS", "10ml TDS"].map((d) => <option key={d} value={d} />)}</datalist>
            <table className="pos-table">
              <thead>
                <tr><th>#</th><th>Item Name / Formula</th><th>Batch/Exp scan</th><th>Unit</th><th className="text-right">Price</th><th>Dose</th><th>Days</th><th className="text-center">Qty</th><th className="text-right">Total (Rs.)</th></tr>
              </thead>
              <tbody>
                {cart.length === 0 && <tr><td colSpan={9} className="text-mute">Empty bill. F3 recalls a held bill.</td></tr>}
                {cart.map((l, i) => {
                  const ql = qLine(i);
                  return (
                    <tr key={l.key} className={badLine === i ? "bg-red-100" : ""} onClick={() => setBadLine(i)}>
                      <td className={mono}>{badLine === i && <span title="Selected / check this line">▶ </span>}{i + 1}</td>
                      <td>
                        <b className="block">{l.label} {ql?.controlled && <span className="rounded bg-red-200 px-1 text-xs">CONTROLLED</span>} {ql?.coldChain && "❄"}</b>
                        {l.formula && <span className="block text-xs text-mute">Formula: {l.formula}</span>}
                        {ql?.schedule && <span className="block text-xs text-mute">{ql.schedule}</span>}
                      </td>
                      <td>
                        <input className={`${input} w-28`} aria-label={`Line ${i + 1} batch and expiry scan`} placeholder={ql ? `${l.verify.length}/${ql.verifyNeeded} scanned` : "scan pack"}
                          onKeyDown={(e) => {
                            if (e.key !== "Enter") return;
                            e.preventDefault();
                            const v = (e.target as HTMLInputElement).value.trim();
                            if (v) setLine(i, { verify: [...l.verify, v] });
                            (e.target as HTMLInputElement).value = "";
                          }} />
                        {l.verify.length > 0 && <button className="ml-1 text-xs underline" onClick={() => setLine(i, { verify: [] })}>clear {l.verify.length}</button>}
                      </td>
                      <td>{unitName(l.form)}</td>
                      <td className={`${mono} text-right`}>{ql && ql.qtyEa > 0 ? formatPaisa(Math.round(ql.grossPaisa / ql.qtyEa)) : "—"}</td>
                      <td>
                        <input className={`${input} w-28`} list={l.form === "SYRUP" || l.form === "DROPS" ? "dose-liquid" : "dose-solid"} aria-label={`Line ${i + 1} dose`} value={l.dosePattern} placeholder="select"
                          onChange={(e) => setCourse(i, { dosePattern: e.target.value })} onBlur={() => void autoQty(l.key, true)} />
                      </td>
                      <td>
                        <input className={`${input} w-14`} aria-label={`Line ${i + 1} duration`} value={l.durationCode} placeholder="days"
                          onChange={(e) => setCourse(i, { durationCode: e.target.value })} onBlur={() => void autoQty(l.key, true)} />
                      </td>
                      <td>
                        <div className="qty">
                          <button aria-label={`Line ${i + 1} less`} disabled={l.qtyEa <= 1} onClick={() => setLine(i, { qtyEa: l.qtyEa - 1 })}>−</button>
                          <input aria-label={`Line ${i + 1} quantity`} value={l.qtyEa} onChange={(e) => setLine(i, { qtyEa: Number(e.target.value.replace(/\D/g, "")) || 0 })} />
                          <button aria-label={`Line ${i + 1} more`} onClick={() => setLine(i, { qtyEa: l.qtyEa + 1 })}>+</button>
                        </div>
                      </td>
                      <td className={`${mono} text-right font-bold`}>{ql ? formatPaisa(ql.lineTotalPaisa) : "—"}</td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          <div className="pos-foot">
            <b>{cart.length} {cart.length === 1 ? "Item" : "Items"} <span className="px-2 text-edge">|</span> {units} Units Total</b>
            {done ? (
              <span className="text-green-700">
                <b className={mono}>{done.invoiceNumber}</b> posted · PKR {formatPaisa(done.grandTotalPaisa)}
                <button className="ml-2 underline" onClick={() => ts.reprint(done.invoiceNumber).then(setReceipt).catch((e) => onError(message(e)))}>Reprint &amp; preview</button>
              </span>
            ) : <span className="text-mute">New bill</span>}
          </div>
        </section>
        {quoteErr && <p className="text-xs text-red-700">⚠ {quoteErr}</p>}
        {done?.refillSkipped && <p className="text-xs text-amber-700">No phone given, so no refill reminder was registered.</p>}
        {printErr && <p className="rounded bg-amber-100 p-2 text-xs">⚠ Printer problem ({printErr}). The sale is saved; use Reprint.</p>}
        {held && (
          <div className="rounded-xl border-2 border-accent bg-panel p-2">
            <b>Held bills</b> <button className="ml-2 text-xs underline" onClick={() => setHeld(null)}>close</button>
            {held.length === 0 && <p className="text-slate-500">None</p>}
            {held.map((h) => <button key={h.id} className={`${btnLight} m-1`} onClick={() => void recall(h)}>{h.holdCode} · {h.createdAt.slice(11, 16)}</button>)}
          </div>
        )}
        <div className="pos-box pos-keys">
          <button onClick={holdBill}>[F2] Hold Bill</button>
          <button onClick={showHeld}>[F3] Recall{heldCount === null ? "" : ` (${heldCount})`}</button>
          <button onClick={removeSelected} disabled={!cart.length}>[F8] Remove Line</button>
          {canOpenCode("TS03") && <button onClick={() => openTcode("TS03")}>Sale Return</button>}
          <button onClick={clearCart} disabled={!cart.length} className={confirmClear ? "text-bad" : ""}>{confirmClear ? "Click again to clear" : "Clear Cart"}</button>
          {canOpenCode("TI01") && <button onClick={() => openTcode("TI01")}>Stock Query</button>}
          <button className="ml-auto" onClick={() => goHome()}>[Esc] Front Page</button>
        </div>
      </div>

      <div className="pos-side">
        <section className="pos-box pos-checkout">
          <h2 className="pos-title">CHECKOUT &amp; SUMMARY</h2>
          <div className="pos-checkout-body">
            <div className={`pos-card ${focusPart === "patient" ? "ring-2 ring-red-500" : ""}`}>
              <h3>Customer Details</h3>
              <CustomerPicker customer={customer} setCustomer={setCustomer} highlight={focusPart === "customer"} onError={onError} />
              <label className="mt-2 flex items-center gap-2">
                <span className="shrink-0">Ref/Doctor:</span>
                <input className={`${input} min-w-0 flex-1`} disabled={!quote?.needsPatient} placeholder={quote?.needsPatient ? "Doctor name" : "Only for controlled drugs"} value={patient.doctor} onChange={(e) => setPatient({ ...patient, doctor: e.target.value })} />
              </label>
              {quote?.needsPatient && (
                <div className="mt-2 grid grid-cols-2 gap-1">
                  <b className="col-span-2 text-red-800">Controlled drug: prescription details</b>
                  {([["name", "Patient name"], ["idPhone", "Phone or CNIC"], ["prescriptionRef", "Prescription ref"]] as const).map(([k, ph]) => (
                    <input key={k} className={`${input} w-full min-w-0`} placeholder={ph} value={patient[k]} onChange={(e) => setPatient({ ...patient, [k]: e.target.value })} />
                  ))}
                </div>
              )}
              {needsRefill && (
                <input className={`${input} mt-2 w-full`} aria-label="Refill reminder phone" placeholder={customer ? `Refill reminder phone (default ${customer.phone})` : "Refill reminder: patient phone"} value={refillPhone} onChange={(e) => setRefillPhone(e.target.value)} />
              )}
            </div>

            <div className="pos-card">
              <h3>Billing Summary</h3>
              <Row k="Subtotal:" v={quote?.subtotalPaisa} />
              <Row k="Discount (rules):" v={quote?.discountTotalPaisa} />
              <Row k="Tax / GST:" v={quote?.taxTotalPaisa} />
              {!!quote?.roundingDiffPaisa && <Row k="Rounding:" v={quote.roundingDiffPaisa} />}
            </div>

            <div className="pos-net">
              <b>NET PAYABLE</b>
              <span>Rs. <span data-testid="grand-total" className={`pos-total ${mono}`}>{formatPaisa(total)}</span></span>
            </div>

            <div className={`pos-card ${focusPart === "payment" ? "ring-2 ring-red-500" : ""}`}>
              <h3>Payment &amp; Change</h3>
              <div className="flex flex-wrap items-center justify-between gap-1">
                <span>Split Payment Mode:</span>
                <span className="flex gap-1">
                  {([["CASH", "Cash"], ["CARD", "Card"], ["BANK_ONLINE", "Online / JazzCash"]] as const).map(([c, label]) => (
                    <button key={c} aria-pressed={mode === c} className={`pos-chip ${mode === c ? "is-on" : ""}`} onClick={() => payAll(c)}>{label}</button>
                  ))}
                </span>
              </div>
              <div className="mt-2 grid grid-cols-3 gap-2">
                {(["CARD", "BANK_ONLINE", "CREDIT"] as const).map((c) => (
                  <label key={c} className="flex min-w-0 flex-col text-xs text-mute">
                    <span>{c.replace("_", " ")}:</span>
                    <input className={`${input} w-full min-w-0 text-right text-sm ${mono} ${legPaisa[c] === -1 ? "bg-red-50" : ""}`} value={legs[c] ?? ""} placeholder="0.00" onChange={(e) => setLegs({ ...legs, [c]: e.target.value })} disabled={c === "CREDIT" && !customer} />
                  </label>
                ))}
              </div>
              {!payments && <p className="mt-1 text-xs text-red-700">⚠ Card/bank/credit are more than the bill.</p>}
              {!legsOk && <p className="mt-1 text-xs text-red-700">⚠ One amount is not a valid number.</p>}
              <div className="mt-2 flex justify-between border-t border-edge/40 pt-2"><span>Cash Leg:</span><b className={mono}>Rs. {formatPaisa(cashLeg)}</b></div>
              <label className="mt-1 flex items-center justify-between gap-2"><span>Cash Received:</span><input className={`${input} w-36 text-right text-base ${mono}`} value={tendered} onChange={(e) => setTendered(e.target.value)} placeholder={formatPaisa(cashLeg)} /></label>
              <div className="mt-2 flex flex-wrap items-center justify-between gap-1">
                <span>Quick Cash:</span>
                <span className="flex gap-1">
                  <button className="pos-chip" onClick={() => setTendered("")}>Exact</button>
                  {["500", "1000", "5000"].map((v) => <button key={v} className="pos-chip" onClick={() => setTendered(v)}>{Number(v).toLocaleString("en-US")}</button>)}
                </span>
              </div>
              <div className={`pos-change ${change === null ? "is-short" : ""}`}><span>Change Return:</span><b className={mono}>{change === null ? "⚠ short" : `Rs. ${formatPaisa(change)}`}</b></div>
            </div>
          </div>
        </section>
        <button className="pos-post" disabled={!cart.length || !quote} onClick={() => void post()}>
          <span>PRINT &amp; SAVE BILL (&gt;&gt;&gt;)</span><small>(Ctrl+S)</small>
        </button>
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
      <div className={`rounded-lg ${highlight ? "ring-2 ring-red-500" : ""}`}>
        <div className="flex items-center justify-between gap-2">
          <b className="min-w-0 truncate">{customer.name}</b>
          <button className="pos-chip" onClick={() => setCustomer(null)}>Walk-in</button>
        </div>
        <span className="text-xs text-mute">Credit Account · {customer.customerCode} · {customer.phone}</span>
      </div>
    );
  }
  return (
    <div className={`rounded-lg ${highlight ? "ring-2 ring-red-500" : ""}`}>
      <b>Walk-in Customer</b>
      <div className="mt-1 flex gap-2">
        <input className={`${input} min-w-0 flex-1`} value={q} onChange={(e) => setQ(e.target.value)} aria-label="Customer name or phone" placeholder="Name or Phone..." />
        <button className="pos-chip shrink-0" onClick={() => setAdding(!adding)}>+ New Customer</button>
      </div>
      {list.map((c) => <button key={c.id} className="block w-full rounded p-1.5 text-left hover:bg-sel" onClick={() => { setCustomer(c); setQ(""); }}>{c.name} · {c.phone}</button>)}
      {adding && (
        <div className="mt-1 flex gap-1">
          <input className={`${input} min-w-0 flex-1`} value={phone} onChange={(e) => setPhone(e.target.value)} placeholder="Phone of the new customer" />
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
