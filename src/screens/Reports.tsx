import { useCallback, useEffect, useState } from "react";
import { message } from "../lib/api";
import { reportCsv, reports, type Ageing, type AgeingRow, type InvoiceRow, type OpenBill, type OutsideClosing, type PartyBills, type PurchaseReport, type PurchaseRow, type RefillRow, type SalesReport, type StockValue, type StockValueRow } from "../lib/reports";
import { AGE_BUCKETS } from "../lib/ageing";
import { BLANK_DAYS_HINT, fmtShopTime } from "../lib/shopday";
import { formatPaisa, saveTextFile } from "../lib/td";
import { ts, type Receipt } from "../lib/ts";
import { hasRight } from "../lib/tcodes";
import { useApp } from "../store/app";
import { goHome } from "../store/nav";
import ReceiptPreview from "./ReceiptPreview";
import { FlowButton } from "./DocFlow";
import DataTable from "./DataTable";
import type { Column } from "../lib/table";
import { ErrorBar, FKeyBar, ListState, NoRight, btn, btnLight, input, mono, pickTab, type EntryProps } from "./ui";

const TABS = ["Invoices", "Sales report", "Supplier ageing", "Customer Credit ageing", "Stock value", "Purchases", "Refills due"] as const;

const INVOICE_COLUMNS: Column<InvoiceRow>[] = [
  { key: "inv", label: "Invoice", value: (r) => r.invoiceNumber },
  { key: "date", label: "Date", value: (r) => r.localDate },
  { key: "time", label: "Time", value: (r) => fmtShopTime(r.createdAt) },
  { key: "cashier", label: "Cashier", value: (r) => r.cashierName },
  { key: "cust", label: "Customer", value: (r) => r.customerName || "Walk-in" },
  { key: "paid", label: "Paid by", value: (r) => r.paymentMode },
  { key: "ea", label: "EA", value: (r) => r.itemsEa, kind: "int", total: true },
  { key: "total", label: "Total PKR", value: (r) => r.grandTotalPaisa, kind: "paisa", total: true },
  { key: "status", label: "Status", value: (r) => `${r.returnedEa > 0 ? (r.returnedEa >= r.itemsEa ? "Fully returned" : `Returned ${r.returnedEa} EA`) : "Sold"}${r.reprints > 0 ? ` · reprinted ${r.reprints}x` : ""}` },
];

/**
 * TS04 invoice list & reprint, TF04 sales / margin / tax report, and the EA-11 reports: TF08 supplier ageing, TF09
 * Customer Credit ageing, TI08 stock value, TP05 purchases, TS05 refills due. Read-only; Rust checks every permission.
 */
export default function Reports({ initialTab }: EntryProps = {}) {
  const user = useApp((s) => s.status?.user);
  const tab = pickTab(TABS, initialTab, "Invoices");
  const [err, setErr] = useState("");
  const owner = user?.role === "OWNER";
  const allowed: Record<(typeof TABS)[number], boolean> = {
    "Invoices": hasRight(user, "pos_sale"),
    "Sales report": hasRight(user, "tx_view_sales"),
    "Supplier ageing": owner,
    "Customer Credit ageing": hasRight(user, "tf_khata_recovery"),
    "Stock value": owner,
    "Purchases": owner,
    "Refills due": hasRight(user, "pos_sale"),
  };
  if (!allowed[tab]) return <NoRight />;
  return (
    <div className="flex min-h-0 flex-col gap-3">
      <ErrorBar text={err} />
      {tab === "Invoices" && <Invoices onError={setErr} />}
      {tab === "Sales report" && <Sales onError={setErr} />}
      {tab === "Supplier ageing" && <AgeingView kind="SUPPLIER" onError={setErr} />}
      {tab === "Customer Credit ageing" && <AgeingView kind="CUSTOMER" onError={setErr} />}
      {tab === "Stock value" && <StockValueView onError={setErr} />}
      {tab === "Purchases" && <Purchases onError={setErr} />}
      {tab === "Refills due" && <Refills onError={setErr} />}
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
            <DataTable name="invoices" rows={list} rowKey={(r) => r.invoiceNumber} columns={INVOICE_COLUMNS}
              actions={(r) => <><FlowButton kind="INVOICE" number={r.invoiceNumber} /> <button className={btnLight} onClick={() => void reprint(r.invoiceNumber)}>Reprint</button></>} />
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

// ------------------------------------------------------------------ EA-11 reports

const AGE_COLUMNS: Column<AgeingRow>[] = [
  { key: "name", label: "Name", value: (r) => r.partyName },
  ...AGE_BUCKETS.map((b, i): Column<AgeingRow> => ({ key: `b${i}`, label: `${b} days`, value: (r) => r.bucketsPaisa[i], kind: "paisa", total: true })),
  { key: "unmatched", label: "Not matched", value: (r) => r.unmatchedPaisa, kind: "paisa", total: true },
  { key: "total", label: "Total PKR", value: (r) => r.totalPaisa, kind: "paisa", total: true },
];

const BILL_COLUMNS: Column<OpenBill>[] = [
  { key: "ref", label: "Bill", value: (r) => r.refNumber },
  { key: "type", label: "Type", value: (r) => r.refType },
  { key: "date", label: "Date", value: (r) => r.localDate },
  { key: "age", label: "Age (days)", value: (r) => r.ageDays, kind: "int" },
  { key: "amount", label: "Bill PKR", value: (r) => r.amountPaisa, kind: "paisa", total: true },
  { key: "open", label: "Open PKR", value: (r) => r.openPaisa, kind: "paisa", total: true },
];

/** TF08 supplier ageing (Owner) / TF09 Customer Credit ageing: open bills by age; each total is the ledger balance. */
function AgeingView({ kind, onError }: { kind: "SUPPLIER" | "CUSTOMER"; onError: (m: string) => void }) {
  const [rep, setRep] = useState<Ageing | null | undefined>(undefined);
  const [bills, setBills] = useState<PartyBills | null>(null);
  const run = useCallback(() => {
    setRep(null);
    setBills(null);
    (kind === "SUPPLIER" ? reports.supplierAgeing() : reports.customerAgeing()).then((r) => { setRep(r); onError(""); }).catch((e) => { setRep(undefined); onError(message(e)); });
  }, [kind, onError]);
  useEffect(() => { run(); }, [run]);
  const open = (id: number) => reports.openBills(kind, id).then(setBills).catch((e) => onError(message(e)));
  const who = kind === "SUPPLIER" ? "supplier" : "customer";
  return (
    <>
      <div className="tz-section flex flex-wrap items-end gap-2">
        <button className={btn} onClick={run}>Refresh</button>
        {rep && <span className="text-xs text-muted">As of {rep.asOf} (shop day). Total Rs {formatPaisa(rep.totalPaisa)}.</span>}
      </div>
      <section className="tz-card tz-scroll px-4 py-2">
        <ListState rows={rep === undefined ? [] : rep === null ? null : rep.rows} empty={`No ${who} has an open balance.`}>
          {(list) => (
            <DataTable name={kind === "SUPPLIER" ? "supplier_ageing" : "customer_credit_ageing"} rows={list} rowKey={(r) => r.partyId} columns={AGE_COLUMNS}
              actions={(r) => <button className={btnLight} onClick={() => void open(r.partyId)}>Open bills</button>} />
          )}
        </ListState>
      </section>
      <p className="text-xs text-muted">
        {kind === "SUPPLIER" ? "Each supplier payment is matched to the oldest open GRNs when it is posted; credit notes go to the oldest open GRN." : "Receipts and returns are applied to the oldest credit bills first."}
        {" "}Not matched: paid or credited beyond the bills (minus). Each total equals the {who}&apos;s ledger balance.
      </p>
      {bills && (
        <section className="tz-card tz-scroll px-4 py-2">
          <h2 className="text-sm font-bold text-ink">{bills.partyName}: open bills, Rs {formatPaisa(bills.totalPaisa)}</h2>
          {bills.unmatchedPaisa !== 0 && <p className="text-xs text-muted">Not matched to a bill: Rs {formatPaisa(bills.unmatchedPaisa)}</p>}
          {bills.bills.length === 0 ? <p className="tz-empty">No open bills.</p> : (
            <DataTable name={`open_bills_${bills.partyId}`} rows={bills.bills} rowKey={(r) => `${r.refType}:${r.refNumber}`} columns={BILL_COLUMNS} />
          )}
        </section>
      )}
    </>
  );
}

const STOCK_COLUMNS: Column<StockValueRow>[] = [
  { key: "code", label: "Code", value: (r) => r.productCode },
  { key: "label", label: "Medicine", value: (r) => r.label },
  { key: "sea", label: "Sellable EA", value: (r) => r.sellableEa, kind: "int", total: true },
  { key: "scost", label: "Sellable cost PKR", value: (r) => r.sellableCostPaisa, kind: "paisa", total: true },
  { key: "smrp", label: "Sellable MRP PKR", value: (r) => r.sellableMrpPaisa, kind: "paisa", total: true },
  { key: "bea", label: "Blocked EA", value: (r) => r.blockedEa, kind: "int", total: true },
  { key: "bcost", label: "Blocked cost PKR", value: (r) => r.blockedCostPaisa, kind: "paisa", total: true },
];

/** TI08 stock value (Owner only: cost data). The totals equal the stock movement ledger. */
function StockValueView({ onError }: { onError: (m: string) => void }) {
  const [rep, setRep] = useState<StockValue | null | undefined>(undefined);
  const run = useCallback(() => {
    setRep(null);
    reports.stockValue().then((r) => { setRep(r); onError(""); }).catch((e) => { setRep(undefined); onError(message(e)); });
  }, [onError]);
  useEffect(() => { run(); }, [run]);
  return (
    <>
      <div className="tz-section flex flex-wrap items-end gap-2">
        <button className={btn} onClick={run}>Refresh</button>
        {rep && <span className="text-xs text-muted">As of {rep.asOf}. Sellable at cost Rs {formatPaisa(rep.total.sellableCostPaisa)}; blocked at cost Rs {formatPaisa(rep.total.blockedCostPaisa)}.</span>}
      </div>
      <section className="tz-card tz-scroll px-4 py-2">
        <ListState rows={rep === undefined ? [] : rep === null ? null : rep.rows} empty="No stock.">
          {(list) => <DataTable name="stock_value" rows={list} rowKey={(r) => r.medicineId} columns={STOCK_COLUMNS} />}
        </ListState>
      </section>
      <p className="text-xs text-muted">Sellable: active batches not past expiry. Blocked: held, recalled, blocked or expired stock. FOC stock costs 0.</p>
    </>
  );
}

const PURCHASE_COLUMNS: Column<PurchaseRow>[] = [
  { key: "date", label: "Date", value: (r) => r.localDate },
  { key: "grn", label: "GRN", value: (r) => r.grnNumber },
  { key: "sup", label: "Supplier", value: (r) => r.supplierName },
  { key: "inv", label: "Supplier invoice", value: (r) => r.supplierInvoiceNo },
  { key: "paid", label: "Paid EA", value: (r) => r.paidEa, kind: "int", total: true },
  { key: "foc", label: "FOC EA", value: (r) => r.focEa, kind: "int", total: true },
  { key: "cost", label: "Cost PKR", value: (r) => r.costPaisa, kind: "paisa", total: true },
];

/** TP05 purchases in shop days (Owner only): GRNs and supplier credit notes; totals equal the supplier ledger. */
function Purchases({ onError }: { onError: (m: string) => void }) {
  const [from, setFrom] = useState("");
  const [to, setTo] = useState("");
  const [rep, setRep] = useState<PurchaseReport | null | undefined>(undefined);
  const run = useCallback(() => {
    setRep(null);
    reports.purchases(from, to).then((r) => { setRep(r); onError(""); }).catch((e) => { setRep(undefined); onError(message(e)); });
  }, [from, to, onError]);
  useEffect(() => { run(); }, []); // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <>
      <form className="tz-section flex flex-wrap items-end gap-2" onSubmit={(e) => { e.preventDefault(); run(); }}>
        <label className="flex flex-col text-xs font-semibold text-muted">From<input type="date" className={`${input} text-sm text-ink`} value={from} onChange={(e) => setFrom(e.target.value)} /></label>
        <label className="flex flex-col text-xs font-semibold text-muted">To<input type="date" className={`${input} text-sm text-ink`} value={to} onChange={(e) => setTo(e.target.value)} /></label>
        <button className={btn}>Show report</button>
      </form>
      <p className="text-xs text-muted">Blank dates: this month to today (shop days).{rep ? ` Showing ${rep.from} to ${rep.to}.` : ""}</p>
      {rep === null && <p className="tz-empty">Loading…</p>}
      {rep && (
        <>
          <div className="dash-kpis">
            <Tile title="Purchases" v={rep.costPaisa} note={`${rep.grns.length} GRN(s), at cost`} />
            <Tile title="Credit notes" v={rep.creditNotesPaisa} note="Supplier claims settled" />
            <Tile title="Net" v={rep.costPaisa - rep.creditNotesPaisa} note="Purchases minus credit notes" />
          </div>
          <section className="tz-card tz-scroll px-4 py-2">
            {rep.suppliers.length > 0 && (
              <table className="tz-table">
                <thead><tr><th>Supplier</th><th className="text-right">GRNs</th><th className="text-right">Cost</th><th className="text-right">Credit notes</th></tr></thead>
                <tbody>
                  {rep.suppliers.map((x) => (
                    <tr key={x.supplierId}><td>{x.supplierName}</td><td className="num">{x.grns}</td><td className="num">{formatPaisa(x.costPaisa)}</td><td className="num">{formatPaisa(x.creditNotesPaisa)}</td></tr>
                  ))}
                </tbody>
              </table>
            )}
            {rep.grns.length === 0 ? <p className="tz-empty">No GRNs in these days.</p> : (
              <DataTable name={`purchases_${rep.from}_${rep.to}`} rows={rep.grns} rowKey={(r) => r.grnNumber} columns={PURCHASE_COLUMNS}
                actions={(r) => <FlowButton kind="GRN" number={r.grnNumber} />} />
            )}
          </section>
          <p className="text-xs text-muted">Opening stock from the importer is not a purchase and is not listed.</p>
        </>
      )}
    </>
  );
}

const REFILL_COLUMNS: Column<RefillRow>[] = [
  { key: "date", label: "Refill date", value: (r) => r.nextRefillDate },
  { key: "left", label: "Due", value: (r) => (r.daysLeft < 0 ? `${-r.daysLeft} day(s) late` : r.daysLeft === 0 ? "today" : `in ${r.daysLeft} day(s)`) },
  { key: "patient", label: "Patient", value: (r) => r.patientName },
  { key: "phone", label: "Phone", value: (r) => r.patientPhone },
  { key: "med", label: "Medicine", value: (r) => r.medicineLabel },
  { key: "days", label: "Course (days)", value: (r) => r.daysSupply, kind: "int" },
  { key: "inv", label: "Invoice", value: (r) => r.invoiceNumber },
];

/** TS05 refills due (pos_sale): courses of 15+ days whose refill date is near or up to 30 days past. Read-only. */
function Refills({ onError }: { onError: (m: string) => void }) {
  const [days, setDays] = useState(7);
  const [rows, setRows] = useState<RefillRow[] | null>(null);
  useEffect(() => {
    setRows(null);
    reports.refillsDue(days).then((r) => { setRows(r); onError(""); }).catch((e) => { setRows([]); onError(message(e)); });
  }, [days, onError]);
  return (
    <>
      <div className="tz-section flex flex-wrap items-end gap-2">
        <label className="flex flex-col text-xs font-semibold text-muted">Due within
          <select className={`${input} text-sm text-ink`} value={days} onChange={(e) => setDays(Number(e.target.value))}>
            {[0, 3, 7, 15, 30].map((d) => <option key={d} value={d}>{d === 0 ? "today" : `${d} days`}</option>)}
          </select>
        </label>
      </div>
      <section className="tz-card tz-scroll px-4 py-2">
        <ListState rows={rows} empty="No refills due.">
          {(list) => <DataTable name="refills_due" rows={list} rowKey={(r) => `${r.invoiceNumber}:${r.medicineLabel}:${r.nextRefillDate}`} columns={REFILL_COLUMNS} />}
        </ListState>
      </section>
      <p className="text-xs text-muted">Late refills stay listed for 30 days. A course drops off when the patient buys the same medicine again with the same phone.</p>
    </>
  );
}
