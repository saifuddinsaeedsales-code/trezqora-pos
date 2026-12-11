import { useCallback, useEffect, useState } from "react";
import { message } from "../lib/api";
import { reportCsv, reports, type InvoiceRow, type OutsideClosing, type SalesReport } from "../lib/reports";
import { BLANK_DAYS_HINT, fmtShopTime } from "../lib/shopday";
import { formatPaisa, saveTextFile } from "../lib/td";
import { ts, type Receipt } from "../lib/ts";
import { hasRight } from "../lib/tcodes";
import { useApp } from "../store/app";
import { goHome } from "../store/nav";
import ReceiptPreview from "./ReceiptPreview";
import { FlowButton } from "./DocFlow";
import { ErrorBar, FKeyBar, ListState, NoRight, btn, btnLight, input, mono, pickTab, type EntryProps } from "./ui";

const TABS = ["Invoices", "Sales report"] as const;

/** TS04 invoice list & reprint, TF04 sales / margin / tax report. Read-only; Rust checks every permission. */
export default function Reports({ initialTab }: EntryProps = {}) {
  const user = useApp((s) => s.status?.user);
  const tab = pickTab(TABS, initialTab, "Invoices");
  const [err, setErr] = useState("");
  if (tab === "Invoices" && !hasRight(user, "pos_sale")) return <NoRight />;
  if (tab === "Sales report" && !hasRight(user, "tx_view_sales")) return <NoRight />;
  return (
    <div className="flex min-h-0 flex-col gap-3">
      <ErrorBar text={err} />
      {tab === "Invoices" ? <Invoices onError={setErr} /> : <Sales onError={setErr} />}
      <FKeyBar keys={[{ k: "Enter", label: "search" }, { k: "Esc", label: "front page", run: () => goHome() }]} />
    </div>
  );
}

function Invoices({ onError }: { onError: (m: string) => void }) {
  const viewAll = useApp((s) => hasRight(s.status?.user, "tx_view_sales"));
  const [text, setText] = useState("");
  const [from, setFrom] = useState("");
  const [to, setTo] = useState("");
  const [rows, setRows] = useState<InvoiceRow[] | null>(null);
  const [receipt, setReceipt] = useState<Receipt | null>(null);
  const search = useCallback(() => {
    setRows(null);
    reports.invoices({ text, from, to }).then((r) => { setRows(r); onError(""); }).catch((e) => { setRows([]); onError(message(e)); });
  }, [text, from, to, onError]);
  useEffect(() => { search(); }, []); // eslint-disable-line react-hooks/exhaustive-deps
  const reprint = (n: string) => ts.reprint(n).then((r) => { setReceipt(r); search(); }).catch((e) => onError(message(e)));
  return (
    <>
      <form className="tz-section flex flex-wrap items-end gap-2" onSubmit={(e) => { e.preventDefault(); search(); }}>
        <label className="flex min-w-[16rem] flex-1 flex-col text-xs font-semibold text-muted">Invoice number, customer name or phone
          <input autoFocus className={`${input} text-sm text-ink`} value={text} onChange={(e) => setText(e.target.value)} placeholder="INV-000123, name or 03xx" />
        </label>
        <label className="flex flex-col text-xs font-semibold text-muted">From
          <input type="date" className={`${input} text-sm text-ink`} value={from} onChange={(e) => setFrom(e.target.value)} />
        </label>
        <label className="flex flex-col text-xs font-semibold text-muted">To
          <input type="date" className={`${input} text-sm text-ink`} value={to} onChange={(e) => setTo(e.target.value)} />
        </label>
        <button className={btn}>Search</button>
      </form>
      {viewAll ? <p className="text-xs text-muted">{BLANK_DAYS_HINT} Typing an invoice number or name searches every date.</p> : <p className="text-xs text-muted">Your role lists the bills of your own open shift only.</p>}
      <section className="tz-card tz-scroll px-4 py-2">
        <ListState rows={rows} empty="No bills match.">
          {(list) => (
            <table className="tz-table">
              <thead><tr><th>Invoice</th><th>Date</th><th>Time</th><th>Cashier</th><th>Customer</th><th>Paid by</th><th className="text-right">EA</th><th className="text-right">Total PKR</th><th>Status</th><th /></tr></thead>
              <tbody>
                {list.map((r) => (
                  <tr key={r.invoiceNumber}>
                    <td className={mono}>{r.invoiceNumber}</td><td className={mono}>{r.localDate}</td><td className={mono}>{fmtShopTime(r.createdAt)}</td>
                    <td>{r.cashierName}</td><td>{r.customerName || "Walk-in"}</td><td>{r.paymentMode}</td>
                    <td className="num">{r.itemsEa}</td><td className="num font-bold">{formatPaisa(r.grandTotalPaisa)}</td>
                    <td className="text-xs">{r.returnedEa > 0 ? (r.returnedEa >= r.itemsEa ? "Fully returned" : `Returned ${r.returnedEa} EA`) : "Sold"}{r.reprints > 0 && ` · reprinted ${r.reprints}x`}</td>
                    <td className="text-right"><FlowButton kind="INVOICE" number={r.invoiceNumber} /> <button className={btnLight} onClick={() => void reprint(r.invoiceNumber)}>Reprint</button></td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </ListState>
      </section>
      <p className="text-xs text-muted">A reprint is marked REPRINT on the slip and recorded in the audit log.</p>
      {receipt && <ReceiptPreview receipt={receipt} onClose={() => setReceipt(null)} />}
    </>
  );
}

function Sales({ onError }: { onError: (m: string) => void }) {
  const [from, setFrom] = useState("");
  const [to, setTo] = useState("");
  const [rep, setRep] = useState<SalesReport | null | undefined>(undefined);
  const owner = useApp((s) => s.status?.user?.role === "OWNER");
  const [outside, setOutside] = useState<OutsideClosing | null>(null);
  const run = useCallback(() => {
    setRep(null);
    setOutside(null);
    reports.sales(from, to).then((r) => { setRep(r); onError(""); }).catch((e) => { setRep(undefined); onError(message(e)); });
    if (owner) reports.outsideClosing(from, to).then(setOutside).catch((e) => onError(message(e)));
  }, [from, to, onError, owner]);
  useEffect(() => { run(); }, []); // eslint-disable-line react-hooks/exhaustive-deps
  const m = rep?.marginVisible;
  const cell = (p: number | null) => <td className="num">{p === null ? "" : formatPaisa(p)}</td>;
  return (
    <>
      <form className="tz-section flex flex-wrap items-end gap-2" onSubmit={(e) => { e.preventDefault(); run(); }}>
        <label className="flex flex-col text-xs font-semibold text-muted">From<input type="date" className={`${input} text-sm text-ink`} value={from} onChange={(e) => setFrom(e.target.value)} /></label>
        <label className="flex flex-col text-xs font-semibold text-muted">To<input type="date" className={`${input} text-sm text-ink`} value={to} onChange={(e) => setTo(e.target.value)} /></label>
        <button className={btn}>Show report</button>
        {rep && <button type="button" className={btnLight} onClick={() => saveTextFile(`trezqora_sales_${rep.from}_${rep.to}.csv`, reportCsv(rep))}>Save CSV</button>}
      </form>
      <p className="text-xs text-muted">{BLANK_DAYS_HINT}{rep ? ` Showing ${rep.from} to ${rep.to}.` : ""}</p>
      {rep === null && <p className="tz-empty">Loading…</p>}
      {rep && (
        <>
          <div className="dash-kpis">
            <Tile title="Sales" v={rep.total.salesPaisa} note={`${rep.total.bills} bill(s)`} />
            <Tile title="Refunds" v={rep.total.returnsPaisa} note={`${rep.total.returns} return(s)`} />
            <Tile title="Net sales" v={rep.total.netPaisa} note="Sales minus refunds" />
            <Tile title="Tax" v={rep.total.taxPaisa} note="Added + inside MRP" />
            <Tile title="Customer Credit" v={rep.total.creditPaisa} note="Credit legs" />
            {m ? <Tile title="Margin" v={rep.total.marginPaisa ?? 0} note="Owner only, at batch cost" /> : <Tile title="Discount" v={rep.total.discountPaisa} note="Rule discounts" />}
          </div>
          <section className="tz-card tz-scroll px-4 py-2">
            {rep.days.length === 0 ? <p className="tz-empty">No bills or returns in these days.</p> : (
              <table className="tz-table">
                <thead><tr><th>Day</th><th className="text-right">Bills</th><th className="text-right">Gross</th><th className="text-right">Discount</th><th className="text-right">Tax</th><th className="text-right">Rounding</th><th className="text-right">Sales</th><th className="text-right">Cash</th><th className="text-right">Card</th><th className="text-right">Bank online</th><th className="text-right">Credit</th><th className="text-right">Refunds</th><th className="text-right">Net</th>{m && <><th className="text-right">Cost</th><th className="text-right">FOC sales</th><th className="text-right">Margin</th></>}</tr></thead>
                <tbody>
                  {[...rep.days, { ...rep.total, date: "TOTAL" }].map((d) => (
                    <tr key={d.date} className={d.date === "TOTAL" ? "font-bold" : ""}>
                      <td className={mono}>{d.date}</td><td className="num">{d.bills}</td>{cell(d.grossPaisa)}{cell(d.discountPaisa)}{cell(d.taxPaisa)}{cell(d.roundingPaisa)}{cell(d.salesPaisa)}
                      {cell(d.cashPaisa)}{cell(d.cardPaisa)}{cell(d.bankOnlinePaisa)}{cell(d.creditPaisa)}{cell(d.returnsPaisa)}{cell(d.netPaisa)}
                      {m && <>{cell(d.costPaisa)}{cell(d.focSalesPaisa)}{cell(d.marginPaisa)}</>}
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </section>
          <p className="text-xs text-muted">Days are shop days (Pakistan time). Refunds count on the day of the return. {m ? "Cost uses each batch's cost; FOC stock costs 0." : "Cost and margin are shown to the Owner only."}</p>
          {outside && <OutsideClosingCard r={outside} />}
        </>
      )}
    </>
  );
}

/** A5: vouchers posted with no open shift are in no blind closing, so the Owner sees their total per day here. */
function OutsideClosingCard({ r }: { r: OutsideClosing }) {
  const kind = (t: string) => (t === "CRV_CUSTOMER_RECEIPT" ? "Customer receipt" : t === "SPV_SUPPLIER_PAYMENT" ? "Supplier payment" : "Expense");
  return (
    <section className="tz-card tz-scroll px-4 py-2">
      <h2 className="text-sm font-bold text-ink">Not in any closing: Rs {formatPaisa(r.totalPaisa)}</h2>
      <p className="text-xs text-muted">Vouchers posted with no open shift (bank or cheque). No shift closing counts them, so check them here.</p>
      {r.vouchers.length === 0 ? <p className="tz-empty">None in these days.</p> : (
        <table className="tz-table">
          <thead><tr><th>Day</th><th>Voucher</th><th>Type</th><th>Paid by</th><th className="text-right">Amount</th></tr></thead>
          <tbody>
            {r.vouchers.map((v) => (
              <tr key={v.voucherNumber}><td className={mono}>{v.localDate}</td><td className={mono}>{v.voucherNumber}</td><td>{kind(v.voucherType)}</td><td>{v.paymentChannel}</td><td className="num">{formatPaisa(v.amountPaisa)}</td></tr>
            ))}
            {r.days.map((d) => (
              <tr key={`day-${d.date}`} className="font-bold"><td className={mono}>{d.date}</td><td colSpan={3}>Day total ({d.count})</td><td className="num">{formatPaisa(d.totalPaisa)}</td></tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

function Tile({ title, v, note }: { title: string; v: number; note: string }) {
  return (
    <section className="tz-kpi">
      <h2>{title}</h2>
      <div className={`v ${mono}`}>Rs {formatPaisa(v)}</div>
      <div className="n">{note}</div>
    </section>
  );
}
