import { useCallback, useEffect, useRef, useState } from "react";
import { fmtShop, fmtShopTime } from "../lib/shopday";
import { createPortal } from "react-dom";
import { message } from "../lib/api";
import { isTauri } from "../lib/invoke";
import { formatPaisa, td, type MedicineHit } from "../lib/td";
import { rupeesToPaisa } from "../lib/tp";
import {
  CHANNELS, cancelLogged, changeDue, refundModesFor, emptyPatient, errorTarget, fillPayments, looksLikeCode, newRequestId, toSaleInput, ts, unitName,
  type CartLine, type Channel, type Customer, type HeldBill, type InvoiceView, type PatientInput, type Quote, type Receipt, type SaleResult, type Shift,
} from "../lib/ts";
import { parseOmni } from "../lib/omnibar";
import { useEscLayer, useUnsaved } from "../lib/guard";
import { useApp } from "../store/app";
import { goHome, openTcode } from "../store/nav";
import { findTcode } from "../lib/tcodes";
import ReceiptPreview from "./ReceiptPreview";
import { whyBlocked } from "../lib/blocked";
import { AlertBar, Why, FKeyBar, ListState, NoRight, PinBox, StatusPill, btn, btnLight, input, mono, pickTab, type EntryProps, type ErrProps, ErrorBar } from "./ui";
import { CHANGE_MOMENT_AUTO_CLOSE_MS, changeMomentKey } from "../lib/changeMoment";
import { draftQueue, resumedText, toDraft } from "../lib/draft";
import { FlowButton } from "./DocFlow";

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
  if (!canReturn) return <p className="text-muted">TS01 needs the “POS sale” permission. Ask the Owner.</p>;
  if (tab === "Counter sale" && !canSell) return <NoRight />;
  if (shift === undefined) return <p>Loading…</p>;
  return (
    <div className="flex min-h-0 w-full flex-1 flex-col">
      <ErrorBar text={err} />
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
    <div className="max-w-md tz-section text-sm">
      <b>Open your shift</b>
      <p className="mt-1 text-muted">Count the cash already in the drawer. Sales and returns belong to this shift until it is closed (TF01).</p>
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
    <div className="flex min-h-0 flex-1 flex-col gap-2">
      {inProgress > 0 && <AlertBar tone="warn" label="BILL IN PROGRESS">{inProgress} line(s) are on the counter. A recalled bill is added to them.</AlertBar>}
      <section className="pos-box tz-scroll flex-1 px-4 py-2 text-sm" aria-label="Held bills">
        <ListState rows={rows} empty="No held bills. F2 on the POS parks a bill here.">
          {(list) => (
            <table className="tz-table">
              <thead><tr><th>Held bill</th><th>Held at</th><th>Customer</th><th className="text-right">Items</th><th /></tr></thead>
              <tbody>
                {list.map((h) => (
                  <tr key={h.id}>
                    <td className={mono}>{h.holdCode}</td><td className={mono}>{fmtShop(h.createdAt)}</td><td>{h.customerId ? "Customer Credit account" : "Walk-in"}</td><td className="num">{count(h)}</td>
                    <td className="text-right"><button className={btn} onClick={() => void recall(h)}>Recall</button></td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </ListState>
      </section>
      <FKeyBar keys={[{ k: "Esc", label: "front page", run: () => goHome() }]} />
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
  // CP-30: a resumed bill brings back its Customer Credit account (read again on resume).
  const [customer, setCustomer] = useState<Customer | null>(() => useApp.getState().resumed?.customer ?? null);
  const [legs, setLegs] = useState<Partial<Record<Channel, string>>>({});
  const [tendered, setTendered] = useState("");
  const [patient, setPatient] = useState<PatientInput>(emptyPatient());
  const [refillPhone, setRefillPhone] = useState("");
  const [badLine, setBadLine] = useState<number | null>(null);
  const [focusPart, setFocusPart] = useState<string>("");
  const [done, setDone] = useState<SaleResult | null>(null);
  const [flash, setFlash] = useState(false);
  const [moment, setMoment] = useState<{ changePaisa: number; totalPaisa: number; invoice: string } | null>(null);
  const [held, setHeld] = useState<HeldBill[] | null>(null);
  const [printErr, setPrintErr] = useState("");
  const [receipt, setReceipt] = useState<Receipt | null>(null);
  const pendingCount = useApp((s) => s.pending.length);
  const setOnCounter = useApp((s) => s.setOnCounter);
  const scanRef = useRef<HTMLInputElement>(null);
  const busy = useRef(false);
  // EA-07: one request id per bill, kept across retries of the same bill and dropped once the bill is posted or emptied.
  const requestId = useRef<string | null>(null);
  useEffect(() => { if (cart.length === 0) requestId.current = null; }, [cart.length]);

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

  // CP-30: auto-save the open bill after every change (core-owned draft, not browser storage). Only once this
  // user's Resume/Discard question is settled, and never while locked; the core re-checks the session anyway.
  const draftGate = useApp((s) => s.draftGate);
  const uid = useApp((s) => s.status?.user?.id);
  const locked = useApp((s) => s.status?.locked ?? true);
  const resumed = useApp((s) => s.resumed);
  useEffect(() => {
    if (uid === undefined || draftGate !== uid || locked) return;
    draftQueue.push(toDraft(cart, customer));
  }, [cart, customer, draftGate, uid, locked]);
  useEffect(() => { if (!cart.length && resumed) useApp.getState().setResumed(null); }, [cart.length, resumed]);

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
    if (busy.current) return;
    if (!cart.length) { onError("Add at least one medicine before posting."); return; }
    if (!payments) { setFocusPart("payment"); onError("Payment: card/bank/credit amounts are more than the bill"); return; }
    busy.current = true;
    try {
      await draftQueue.flush(); // CP-30: no older save may land after the sale has deleted the draft
      requestId.current ??= newRequestId();
      const r = await ts.post({ ...input0, requestId: requestId.current });
      requestId.current = null;
      setDone(r); setFlash(true); setTimeout(() => setFlash(false), 600);
      setMoment({ changePaisa: change ?? 0, totalPaisa: r.grandTotalPaisa, invoice: r.invoiceNumber });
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
  }, [cart.length, payments, input0, setCart, onError, change]);

  // EA-22: the line leaves the bill only after its audit row is written; otherwise it stays and the error is shown.
  const removeLine = useCallback(async (i: number) => {
    const l = useApp.getState().cart[i];
    if (!l) return;
    const r = await cancelLogged([l], ts.lineCancel);
    setCart((c) => c.filter((x) => !r.removed.has(x.key)));
    if (r.error) onError(r.error);
  }, [setCart, onError]);

  const holdBill = useCallback(() => {
    const c = useApp.getState().cart;
    if (!c.length) return;
    draftQueue.flush().then(() => ts.hold(customer?.id ?? null, JSON.stringify(c))).then(() => { setCart(() => []); setCustomer(null); onError(""); refreshHeld(); }).catch((er) => onError(message(er)));
  }, [customer, setCart, onError, refreshHeld]);
  const showHeld = useCallback(() => { ts.held().then(setHeld).catch((er) => onError(message(er))); }, [onError]);
  const removeSelected = useCallback(() => { void removeLine(badLine ?? useApp.getState().cart.length - 1); }, [removeLine, badLine]);

  /** Second click confirms; every removed line is audit-logged like F8. */
  async function clearCart() {
    if (!confirmClear) { setConfirmClear(true); return; }
    setConfirmClear(false);
    const r = await cancelLogged(useApp.getState().cart, ts.lineCancel); // EA-22: unlogged lines stay on the bill
    setCart((c) => c.filter((x) => !r.removed.has(x.key))); setBadLine(null); if (r.error) onError(r.error); scanRef.current?.focus();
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
      <input ref={scanRef} autoFocus aria-label="Scan barcode or type medicine" value={text} onChange={(e) => setText(e.target.value)}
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
        <ul className="absolute z-10 mt-1 max-h-72 w-full divide-y overflow-auto rounded-2xl border bg-card shadow-lg">
          {hits.map((h, i) => (
            <li key={h.id} onMouseDown={() => { const q = parseOmni(text); void addMedicine(h.id, q.kind === "item" ? q.qty : 1).then(() => { setText(""); setHits([]); }); }}
              className={`cursor-pointer px-4 py-2 ${i === sel ? "bg-raised" : ""}`}>
              <b>{h.brandName} {h.strength}</b> <span className="text-xs text-muted">{h.genericFormula} · {h.packLabel}</span>
              {h.isControlledDrug && <> <StatusPill kind="CONTROLLED" /></>}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
  const units = cart.reduce((a, l) => a + l.qtyEa, 0);
  const mode: Channel | "SPLIT" = !Object.values(legPaisa).some((v) => v) ? "CASH" : total > 0 && legPaisa.CARD === total ? "CARD" : total > 0 && legPaisa.BANK_ONLINE === total ? "BANK_ONLINE" : "SPLIT";
  // Whole-bill amount as rupee text, from integer paisa (no float).
  const payAll = (c: "CASH" | "CARD" | "BANK_ONLINE") => setLegs(c === "CASH" || !total ? {} : { [c]: formatPaisa(total).replace(/,/g, "") });
  const canOpenCode = (code: string) => !!user && findTcode(user, code) !== null;
  /** Unit price for display only: line gross / qty, rounded half up in integer paisa. */
  const unitPrice = (gross: number, qty: number) => Math.floor((2 * gross + qty) / (2 * qty));

  return (
    <div className="pos text-sm" onMouseUp={(e) => { if (!(e.target as HTMLElement).closest("input,select,textarea,button,li,label,tr")) scanRef.current?.focus(); }}>
      {slot ? createPortal(scanBox, slot) : <div className="pos-fallback">{scanBox}</div>}
      <div className="pos-work">
        {resumed && <AlertBar tone={resumed.changes.length ? "warn" : "info"} label="RESUMED BILL">{resumedText(resumed.changes)}</AlertBar>}
        {quote && quote.coldChain.length > 0 && <AlertBar tone="cold" label="COLD CHAIN">Give an ice pack with {quote.coldChain.join(", ")}</AlertBar>}
        {quote && quote.lines.some((l) => l.controlled) && <AlertBar tone="danger" label="CONTROLLED">Prescription details are needed before posting.</AlertBar>}
        {quote && quote.saltAdvisories.length > 0 && (
          <AlertBar tone="warn" label="SALT ADVISORY">{quote.saltAdvisories.map((s) => `${s.saltA} + ${s.saltB} (${s.severity}) ${s.warningNote}`).join("; ")}</AlertBar>
        )}
        <section className={`pos-box pos-cart ${flash ? "pos-flash" : ""}`} aria-label="Bill">
          <div className="pos-lines">
            <datalist id="dose-solid">{["1-0-1", "1-1-1", "1-0-0", "0-0-1", "0.5-0-0.5", "1-1-1-1", "OD", "BD", "TDS", "QID", "Q6H", "Q8H", "Q12H"].map((d) => <option key={d} value={d} />)}</datalist>
            <datalist id="dose-liquid">{["5ml 1-0-1", "5ml 1-1-1", "5ml 0-0-1", "2.5ml BD", "2.5ml TDS", "10ml TDS"].map((d) => <option key={d} value={d} />)}</datalist>
            <table className="pos-table">
              <thead>
                <tr><th>#</th><th>Item</th><th>Verify pack</th><th>Unit</th><th className="text-right">Price</th><th>Dose</th><th>Days</th><th className="text-center">Qty EA</th><th className="text-right">Amount</th></tr>
              </thead>
              <tbody>
                {cart.length === 0 && <tr><td colSpan={9} className="py-10 text-center text-base font-bold text-muted">Next customer, please<br /><span className="text-xs font-normal">Scan to start · F3 recalls a held bill</span></td></tr>}
                {cart.map((l, i) => {
                  const ql = qLine(i);
                  return (
                    <tr key={l.key} className={badLine === i ? "is-bad is-sel" : ""} onClick={() => setBadLine(i)} aria-selected={badLine === i}>
                      <td className={mono}>{i + 1}</td>
                      <td>
                        <b className="block">{l.label}</b>
                        {l.formula && <span className="text-xs text-muted">{l.formula}</span>}
                        {(ql?.controlled || ql?.coldChain) && <span className="ml-1 inline-flex gap-1 align-middle">{ql?.controlled && <StatusPill kind="CONTROLLED" />}{ql?.coldChain && <StatusPill kind="COLD CHAIN" />}</span>}
                        {ql?.schedule && <span className="block text-xs text-muted">{ql.schedule}</span>}
                      </td>
                      <td>
                        <input className={`${input} w-32 text-xs`} aria-label={`Line ${i + 1} verify pack scan`} placeholder={ql ? `Verify pack ${l.verify.length}/${ql.verifyNeeded}` : "Verify pack"}
                          onKeyDown={(e) => {
                            if (e.key !== "Enter") return;
                            e.preventDefault();
                            const v = (e.target as HTMLInputElement).value.trim();
                            if (v) setLine(i, { verify: [...l.verify, v] });
                            (e.target as HTMLInputElement).value = "";
                          }} />
                        {l.verify.length > 0 && <button className="ml-1 text-xs underline" onClick={() => setLine(i, { verify: [] })}>Clear {l.verify.length}</button>}
                      </td>
                      <td>{unitName(l.form)}</td>
                      <td className={`${mono} text-right`}>{ql && ql.qtyEa > 0 ? formatPaisa(unitPrice(ql.grossPaisa, ql.qtyEa)) : "-"}</td>
                      <td>
                        <input className={`${input} w-28`} list={l.form === "SYRUP" || l.form === "DROPS" ? "dose-liquid" : "dose-solid"} aria-label={`Line ${i + 1} dose`} value={l.dosePattern} placeholder="1-0-1"
                          onChange={(e) => setCourse(i, { dosePattern: e.target.value })} onBlur={() => void autoQty(l.key, true)} />
                      </td>
                      <td>
                        <input className={`${input} w-20`} aria-label={`Line ${i + 1} duration`} value={l.durationCode} placeholder="5D / 1M"
                          onChange={(e) => setCourse(i, { durationCode: e.target.value })} onBlur={() => void autoQty(l.key, true)} />
                      </td>
                      <td className="text-center">
                        <div className="qty">
                          <button aria-label={`Line ${i + 1} less`} disabled={l.qtyEa <= 1} onClick={() => setLine(i, { qtyEa: l.qtyEa - 1 })}>-</button>
                          <input aria-label={`Line ${i + 1} quantity`} value={l.qtyEa} onChange={(e) => setLine(i, { qtyEa: Number(e.target.value.replace(/\D/g, "")) || 0 })} />
                          <button aria-label={`Line ${i + 1} more`} onClick={() => setLine(i, { qtyEa: l.qtyEa + 1 })}>+</button>
                        </div>
                      </td>
                      <td className={`${mono} text-right font-bold`}>{ql ? formatPaisa(ql.lineTotalPaisa) : "-"}</td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          <div className="pos-foot">
            <b>{cart.length} {cart.length === 1 ? "item" : "items"} · {units} EA</b>
            {done ? (
              <span className="text-accent-text">
                <b className={mono}>{done.invoiceNumber}</b> posted · PKR {formatPaisa(done.grandTotalPaisa)}
                <button className="ml-2 underline" onClick={() => ts.reprint(done.invoiceNumber).then(setReceipt).catch((e) => onError(message(e)))}>Reprint &amp; preview</button>
              </span>
            ) : <span className="text-muted">New bill</span>}
          </div>
        </section>
        {quoteErr && <p role="alert" className="tz-error text-xs">{quoteErr}</p>}
        {done?.refillSkipped && <p className="text-xs text-warn-ink">No phone given, so no refill reminder was registered.</p>}
        {printErr && <AlertBar tone="warn" label="PRINTER" role="alert">Printer problem ({printErr}). The sale is saved; use Reprint.</AlertBar>}
        {held && (
          <div className="tz-section border-2 border-ink p-3">
            <div className="mb-1 flex items-center justify-between"><b>Held bills</b><button className="text-xs underline" onClick={() => setHeld(null)}>Close</button></div>
            {held.length === 0 && <p className="text-muted">None</p>}
            {held.map((h) => <button key={h.id} className={`${btnLight} m-1`} onClick={() => void recall(h)}>{h.holdCode} · {fmtShopTime(h.createdAt)}</button>)}
          </div>
        )}
        <div className="pos-keys">
          <button onClick={holdBill} disabled={!cart.length}>F2 Hold</button>
          <button onClick={showHeld}>F3 Recall{heldCount === null ? "" : ` (${heldCount})`}</button>
          <button onClick={removeSelected} disabled={!cart.length}>F8 Remove line</button>
          {canOpenCode("TS03") && <button onClick={() => openTcode("TS03")}>Sale return</button>}
          <button onClick={() => void clearCart()} disabled={!cart.length} className={confirmClear ? "text-danger" : ""}>{confirmClear ? "Click again to clear" : "Clear bill"}</button>
          {canOpenCode("TI01") && <button onClick={() => openTcode("TI01")}>Stock query</button>}
        </div>
        <FKeyBar keys={[{ k: "Ctrl+S", label: "post & print" }, { k: "F2", label: "hold" }, { k: "F3", label: "held bills" }, { k: "F8", label: "remove line" }, { k: "Ctrl+L", label: "lock" }, { k: "Esc", label: "front page", run: () => goHome() }]} />
      </div>

      <div className="pos-side">
        <section className="pos-box pos-checkout" aria-label="Checkout">
          <div className="pos-checkout-body">
            <div className={`pos-card ${focusPart === "patient" || focusPart === "customer" ? "ring-2 ring-danger" : ""}`}>
              <CustomerPicker customer={customer} setCustomer={setCustomer} highlight={focusPart === "customer"} onError={onError} />
              <label className="mt-2 flex items-center gap-2">
                <span className="shrink-0 text-xs text-muted">Doctor</span>
                <input className={`${input} min-w-0 flex-1`} disabled={!quote?.needsPatient} placeholder={quote?.needsPatient ? "Doctor name" : "Only for controlled drugs"} value={patient.doctor} onChange={(e) => setPatient({ ...patient, doctor: e.target.value })} />
              </label>
              {quote?.needsPatient && (
                <div className="mt-2 grid grid-cols-2 gap-1">
                  <b className="col-span-2 text-danger">CONTROLLED · prescription details</b>
                  {([["name", "Patient name"], ["idPhone", "Phone or CNIC"], ["prescriptionRef", "Prescription ref"]] as const).map(([k, ph]) => (
                    <input key={k} aria-label={ph} className={`${input} w-full min-w-0`} placeholder={ph} value={patient[k]} onChange={(e) => setPatient({ ...patient, [k]: e.target.value })} />
                  ))}
                </div>
              )}
              {needsRefill && (
                <input className={`${input} mt-2 w-full`} aria-label="Refill reminder phone" placeholder={customer ? `Refill reminder phone (default ${customer.phone})` : "Refill reminder: patient phone"} value={refillPhone} onChange={(e) => setRefillPhone(e.target.value)} />
              )}
            </div>

            <div className={`pos-card ${focusPart === "payment" ? "ring-2 ring-danger" : ""}`}>
              <div className="flex flex-wrap items-center justify-between gap-1">
                <h3>Payment</h3>
                <span className="flex gap-1" aria-label="Pay the whole bill by">
                  {([["CASH", "Cash"], ["CARD", "Card"], ["BANK_ONLINE", "Bank online"]] as const).map(([c, label]) => (
                    <button key={c} aria-pressed={mode === c} className={`pos-chip ${mode === c ? "is-on" : ""}`} onClick={() => payAll(c)}>{label}</button>
                  ))}
                </span>
              </div>
              <div className="mt-1 grid grid-cols-3 gap-2">
                {(["CARD", "BANK_ONLINE", "CREDIT"] as const).map((c) => (
                  <label key={c} className="flex min-w-0 flex-col text-[0.7rem] font-semibold text-muted">
                    <span>{c === "BANK_ONLINE" ? "BANK ONLINE" : c}</span>
                    <input className={`${input} w-full min-w-0 text-right text-sm ${mono} ${legPaisa[c] === -1 ? "border-danger bg-danger-soft" : ""}`} value={legs[c] ?? ""} placeholder="0" onChange={(e) => setLegs({ ...legs, [c]: e.target.value })} disabled={c === "CREDIT" && !customer} />
                  </label>
                ))}
              </div>
              {!payments && <p role="alert" className="mt-1 text-xs font-bold text-danger">Card, bank and credit are more than the bill.</p>}
              {!legsOk && <p role="alert" className="mt-1 text-xs font-bold text-danger">One amount is not a valid number.</p>}
              <label className="mt-2 flex items-center justify-between gap-2 text-xs font-semibold text-muted">
                <span>Cash given</span>
                <span className="flex items-center gap-2">
                  <button className="text-xs text-ink underline" onClick={() => setTendered("")}>Exact</button>
                  <input aria-label="Cash given" className={`${input} w-36 text-right text-base text-ink ${mono}`} value={tendered} onChange={(e) => setTendered(e.target.value)} placeholder={formatPaisa(cashLeg)} />
                </span>
              </label>
            </div>
          </div>
        </section>
        <section className="tz-total" aria-label="Total">
          <div className="row text-sm"><span>Subtotal</span><b>{quote ? formatPaisa(quote.subtotalPaisa) : "0.00"}</b></div>
          {!!quote?.discountTotalPaisa && <div className="row text-sm"><span>Discount (rules)</span><b>-{formatPaisa(quote.discountTotalPaisa)}</b></div>}
          {!!quote?.taxTotalPaisa && <div className="row text-sm"><span>Tax included</span><b>{formatPaisa(quote.taxTotalPaisa)}</b></div>}
          {!!quote?.roundingDiffPaisa && <div className="row text-sm"><span>Rounding</span><b>{formatPaisa(quote.roundingDiffPaisa)}</b></div>}
          <div className="cap mt-1">GRAND TOTAL · PKR</div>
          <div data-testid="grand-total" className="fig">{formatPaisa(total)}</div>
          <div className="row"><span>Cash leg</span><b>{formatPaisa(cashLeg)}</b></div>
          <div className="row"><span>Cash given</span><b>{tenderedPaisa === null ? "-" : formatPaisa(tenderedPaisa)}</b></div>
          <div className="row" aria-live="polite"><span>Change</span>{change === null ? <b className="short">SHORT</b> : <b>{formatPaisa(change)}</b>}</div>
          <Why text={whyBlocked([[!cart.length, "Add at least one medicine to post."], [!quote, "Wait for the bill total, or fix the line marked in red."]])} />
          <button className="pos-post mt-3" disabled={!cart.length || !quote} onClick={() => void post()}>
            <span>Post &amp; print</span><small>Ctrl+S</small>
          </button>
        </section>
      </div>
      {receipt && <ReceiptPreview receipt={receipt} onClose={() => { setReceipt(null); scanRef.current?.focus(); }} />}
      {moment && <ChangeMoment {...moment} onClose={() => setMoment(null)} />}
    </div>
  );
}

/**
 * Capsule change moment. Never takes focus: the scan box underneath keeps it, so a scan typed now goes into the new bill.
 * Any key or click closes it; it also closes by itself after a few seconds.
 */
function ChangeMoment({ changePaisa, totalPaisa, invoice, onClose }: { changePaisa: number; totalPaisa: number; invoice: string; onClose: () => void }) {
  useEffect(() => {
    // Close after the key has been delivered: closing inside the same event re-renders the scan box first and
    // React would restore its old (empty) value, losing the scanned characters.
    const later = () => setTimeout(onClose, 0);
    const h = (e: KeyboardEvent) => { if (changeMomentKey(e).close) later(); };
    const typed = () => later();
    window.addEventListener("keydown", h, true);
    window.addEventListener("input", typed, true);
    const t = setTimeout(onClose, CHANGE_MOMENT_AUTO_CLOSE_MS);
    return () => { window.removeEventListener("keydown", h, true); window.removeEventListener("input", typed, true); clearTimeout(t); };
  }, [onClose]);
  return (
    <div role="status" aria-live="assertive" className="change-moment" onMouseDown={onClose}>
      <div className="cap">RETURN CHANGE · PKR</div>
      <div className="fig">{formatPaisa(changePaisa)}</div>
      <div>Sale saved · bill PKR <span className={mono}>{formatPaisa(totalPaisa)}</span> · {invoice}</div>
      <button type="button" tabIndex={-1} onMouseDown={onClose}>Next customer</button>
    </div>
  );
}
// end ChangeMoment


function CustomerPicker({ customer, setCustomer, highlight, onError }: { customer: Customer | null; setCustomer: (c: Customer | null) => void; highlight: boolean } & ErrProps) {
  const isOwner = useApp((s) => s.status?.user?.role === "OWNER");
  const [q, setQ] = useState("");
  const [list, setList] = useState<Customer[]>([]);
  const [adding, setAdding] = useState(false);
  const [name, setName] = useState("");
  const [phone, setPhone] = useState("");
  const [limit, setLimit] = useState("");
  useUnsaved("new customer", !customer && adding && (name.trim() !== "" || phone.trim() !== ""));
  useEscLayer(!customer && list.length > 0, "dropdown", () => setList([]));
  useEffect(() => {
    if (q.trim().length < 2) { setList([]); return; }
    const h = setTimeout(() => ts.customers(q).then(setList).catch((e) => onError(message(e))), 150);
    return () => clearTimeout(h);
  }, [q, onError]);
  const limitPaisa = limit.trim() ? rupeesToPaisa(limit) : 0;
  if (customer) {
    return (
      <div className={`rounded-2xl ${highlight ? "ring-2 ring-danger" : ""}`}>
        <div className="flex items-center justify-between gap-2">
          <b className="min-w-0 truncate">{customer.name}</b>
          <button className="pos-chip" onClick={() => setCustomer(null)}>Walk-in</button>
        </div>
        <span className="text-xs text-muted">Credit Account · {customer.customerCode} · {customer.phone} · limit <span className={mono}>{formatPaisa(customer.creditLimitPaisa)}</span>, owes <span className={mono}>{formatPaisa(customer.currentBalancePaisa)}</span></span>
      </div>
    );
  }
  return (
    <div className={`rounded-2xl ${highlight ? "ring-2 ring-danger" : ""}`}>
      <input className={`${input} w-full`} value={q} onChange={(e) => setQ(e.target.value)} aria-label="Customer Credit customer, name or phone" placeholder="Customer Credit customer (name or phone), or Walk-in" />
      <button className="tz-link mt-1 text-xs" onClick={() => { if (!adding) setName(q); setAdding(!adding); }}>{adding ? "Cancel new customer" : "New customer"}</button>
      {list.map((c) => <button key={c.id} className="block w-full rounded-full px-3 py-1.5 text-left hover:bg-raised" onClick={() => { setCustomer(c); setQ(""); }}>{c.name} · {c.phone}</button>)}
      {adding && (
        <div className="mt-1 flex flex-wrap gap-1">
          <label className="flex w-full flex-col text-xs font-semibold">New customer name
            <input className={`${input} w-full text-sm font-normal`} aria-label="Name of the new customer" value={name} onChange={(e) => setName(e.target.value)} placeholder="Full name" /></label>
          <input className={`${input} min-w-0 flex-1`} aria-label="Phone of the new customer" value={phone} onChange={(e) => setPhone(e.target.value)} placeholder="Phone of the new customer" />
          {isOwner && <input className={`${input} w-28 text-right ${mono}`} aria-label="Credit limit PKR (Owner)" value={limit} onChange={(e) => setLimit(e.target.value)} placeholder="Limit PKR" />}
          <button className={btnLight} disabled={!name.trim() || !phone.trim() || limitPaisa === null}
            onClick={() => ts.createCustomer({ name: name.trim(), phone, cnic: "", creditLimitPaisa: limitPaisa ?? 0 }).then((c) => { setCustomer(c); setAdding(false); setQ(""); setName(""); setPhone(""); setLimit(""); }).catch((e) => onError(message(e)))}>Add</button>
          {!isOwner && <p className="w-full text-xs text-muted">The Owner sets the credit limit in TF02 before a Credit sale.</p>}
        </div>
      )}
    </div>
  );
}

// ------------------------------------------------------------------ Customer return (RET-INV)

/** Display estimate of a line refund (Rust computes the real one): half up, the last return of a line takes the remainder. */
function refundEstimate(it: InvoiceView["items"][number], n: number): number {
  if (n <= 0) return 0;
  if (n === it.soldEa - it.returnedEa) return it.lineTotalPaisa - it.refundedPaisa;
  return Math.floor((2 * it.lineTotalPaisa * n + it.soldEa) / (2 * it.soldEa));
}

function CustomerReturn({ needsPin: basePin, onError }: { needsPin: boolean } & ErrProps) {
  const me = useApp((s) => s.status?.user);
  const [ref, setRef] = useState("");
  const [inv, setInv] = useState<InvoiceView | null>(null);
  const [qty, setQty] = useState<Record<number, string>>({});
  const [mode, setMode] = useState<string>("CASH");
  const [pin, setPin] = useState("");
  const [note, setNote] = useState("");
  async function find() {
    try {
      const v = await ts.lookupInvoice(ref);
      setInv(v); setQty({}); setNote(""); onError("");
      setMode(refundModesFor(v)[0]);
    } catch (e) { setInv(null); onError(message(e)); }
  }
  // F1: a non-Owner's cash refund on a bill they made needs the Owner PIN (Rust checks it again).
  const needsPin = basePin || (me?.role !== "OWNER" && mode === "CASH" && !!inv && inv.cashierId === me?.id);
  const lines = inv?.items.map((it) => ({ it, n: Number(qty[it.salesItemId] || 0) })).filter((x) => x.n > 0) ?? [];
  const ok = lines.length > 0 && lines.every((x) => Number.isInteger(x.n) && x.n <= x.it.soldEa - x.it.returnedEa) && (!needsPin || pin !== "");
  const why = ok ? "" : whyBlocked([
    [!inv, "Find the bill first."],
    [lines.length === 0, "Enter a return quantity on at least one line."],
    [!lines.every((x) => Number.isInteger(x.n) && x.n <= x.it.soldEa - x.it.returnedEa), "A return quantity is not a whole number or is more than is left to return."],
    [needsPin && pin === "", "Enter the Owner PIN."],
  ]);
  const estimate = lines.reduce((a, x) => a + refundEstimate(x.it, x.n), 0);
  useUnsaved("customer return", !!inv && Object.values(qty).some((v) => v.trim() !== ""));
  async function post() {
    if (!inv || !ok) { onError(why); return; }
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
    <div className="pos text-sm">
      <div className="pos-work">
        <input autoFocus className="pos-scan" aria-label="Original bill number" value={ref} onChange={(e) => setRef(e.target.value)} onKeyDown={(e) => e.key === "Enter" && void find()} placeholder="Scan or type the original bill number (INV-000123) and Enter" />
        <section className="pos-box pos-cart" aria-label="Invoice lines">
          <div className="pos-lines">
            {!inv ? <p className="tz-empty">Find a bill to return items from it.</p> : (
              <>
                <p className="py-2"><b className={mono}>{inv.invoiceNumber}</b> · {fmtShop(inv.createdAt)} · {inv.paymentMode} · PKR <span className={mono}>{formatPaisa(inv.grandTotalPaisa)}</span>{inv.customerName && ` · ${inv.customerName}`} <FlowButton kind="INVOICE" number={inv.invoiceNumber} /></p>
                <table className="tz-table">
                  <thead><tr><th>Item</th><th className="text-right">Sold</th><th className="text-right">Returned</th><th className="text-right">Line total</th><th>Return qty</th><th className="text-right">Amount</th></tr></thead>
                  <tbody>
                    {inv.items.map((it) => {
                      const left = it.soldEa - it.returnedEa;
                      const v = qty[it.salesItemId] ?? "";
                      const bad = v !== "" && (!/^\d+$/.test(v) || Number(v) > left);
                      return (
                        <tr key={it.salesItemId} className={bad ? "bg-danger-soft" : ""}>
                          <td>{it.label}{bad && <b role="alert" className="ml-1 text-xs text-danger">Check quantity</b>}</td><td className="num">{it.soldEa}</td><td className="num">{it.returnedEa}</td><td className="num">{formatPaisa(it.lineTotalPaisa)}</td>
                          <td><input className={`${input} w-24 text-right ${mono}`} aria-label={`Return quantity for ${it.label}`} disabled={left === 0} value={v} onChange={(e) => setQty({ ...qty, [it.salesItemId]: e.target.value })} placeholder={left ? `max ${left}` : "done"} /></td>
                          <td className="num">{bad ? "-" : formatPaisa(refundEstimate(it, Number(v || 0)))}</td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </>
            )}
          </div>
        </section>
        {note && <AlertBar tone="ok" label="POSTED">{note}</AlertBar>}
        <FKeyBar keys={[{ k: "Enter", label: "find bill" }, { k: "Ctrl+S", label: "post return" }, { k: "Esc", label: "front page", run: () => goHome() }]} />
      </div>
      <div className="pos-side">
        <section className="tz-total" aria-label="Return total">
          <div className="cap">RETURN TOTAL · PKR</div>
          <div className="fig">{formatPaisa(estimate)}</div>
          <p className="text-xs text-muted-on-nav">Estimate; the rounding difference is refunded only on a full return.</p>
          {inv && (
            <div className="mt-3 flex flex-col gap-2">
              <label className="flex items-center justify-between gap-2 text-sm">Refund by
                <select className={`${input} text-ink`} value={mode} onChange={(e) => setMode(e.target.value)}>
                  {refundModesFor(inv).map((m) => <option key={m}>{m}</option>)}
                </select>
              </label>
              {inv.paymentMode === "CREDIT" && <p className="text-xs text-muted-on-nav">Credit bill: the refund goes back to the Credit Account.</p>}
              {needsPin && <div className="text-ink"><PinBox pin={pin} setPin={setPin} /></div>}
            </div>
          )}
          <Why text={why} />
          <button className="pos-post mt-3" disabled={!ok} onClick={() => void post()}>Post return <small>Ctrl+S</small></button>
        </section>
      </div>
    </div>
  );
}
