import { useCallback, useEffect, useState } from "react";
import { fmtShop } from "../lib/shopday";
import { GlobeCross } from "../brand/TrezqoraLogo";
import { api, message, type UserDto } from "../lib/api";
import { loadCopy, type HomeCopy } from "../lib/copy";
import { clampNav, loadNavWidth, NAV_DEFAULT, saveNavWidth } from "../lib/navWidth";
import { clockText, ledgerFromChain } from "../lib/deck";
import { pinAlertText } from "../lib/pinAlerts";
import { findTcode, hasRight } from "../lib/tcodes";
import { displayText } from "../lib/terms";
import { formatPaisa } from "../lib/td";
import { ti, type BatchRow, type StockRow } from "../lib/ti";
import { tm, tp } from "../lib/tp";
import { paidPercent, reports, type DashboardKpis, type WeekDay } from "../lib/reports";
import { useApp } from "../store/app";
import { openTcode } from "../store/nav";
import CommandTree from "./CommandTree";
import { AlertBar, KpiCard, btnLight, mono } from "./ui";

/** Rust returns at most this many stock rows; a full page means a total could be incomplete. */
const STOCK_ROW_LIMIT = 5000;

/**
 * Front page (command tree beside the hero) and the full-width Dashboard. The file keeps its old name; TX01 is not a T-Code.
 * Every figure comes from an existing command; where none exists the card says "Not available".
 */
export default function Tx01() {
  const user = useApp((s) => s.status?.user);
  const homeTab = useApp((s) => s.homeTab);
  const cart = useApp((s) => s.cart);
  const loadTx01 = useApp((s) => s.loadTx01);
  const [copy] = useState(loadCopy);
  const [navWidth, setNavWidth] = useState(loadNavWidth);
  useEffect(() => { void loadTx01(); }, [loadTx01]);
  if (!user) return null;
  const front = homeTab === "front";
  return (
    <div className={front ? "home" : "home home-full"} style={{ "--nav": `${navWidth}rem` } as React.CSSProperties}>
      {front && <CommandTree user={user} />}
      {front && <Resizer width={navWidth} onChange={(w) => { setNavWidth(w); saveNavWidth(w); }} />}
      <div className="home-main">
        {user.role === "OWNER" && <PinLockAlerts />}
        {cart.length > 0 && (
          <button className="tz-alert tz-alert-ok text-left" onClick={() => openTcode("TS01")}>
            <b>BILL IN PROGRESS</b><span aria-hidden="true">·</span><span><b className={mono}>{cart.length}</b> line(s) kept. Open the bill</span>
          </button>
        )}
        {front ? <Front copy={copy} /> : <Dashboard user={user} copy={copy} />}
      </div>
    </div>
  );
}

/** Drag the edge of the command tree (or use the arrow keys) to size it; double-click restores the default. */
function Resizer({ width, onChange }: { width: number; onChange: (rem: number) => void }) {
  const drag = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
    const rem = parseFloat(getComputedStyle(document.documentElement).fontSize) || 16;
    const left = e.currentTarget.parentElement?.getBoundingClientRect().left ?? 0;
    onChange(clampNav((e.clientX - left) / rem));
  };
  return (
    <div
      role="separator" aria-orientation="vertical" aria-label="Resize navigation" aria-valuenow={Math.round(width)} tabIndex={0}
      title="Drag to resize. Double-click to reset." className="nav-resizer"
      onPointerDown={(e) => { e.preventDefault(); e.currentTarget.setPointerCapture(e.pointerId); }}
      onPointerMove={drag}
      onDoubleClick={() => onChange(NAV_DEFAULT)}
      onKeyDown={(e) => {
        if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
        e.preventDefault();
        onChange(clampNav(width + (e.key === "ArrowRight" ? 1 : -1)));
      }}
    />
  );
}

function Front({ copy }: { copy: HomeCopy }) {
  const profile = useApp((s) => s.profile);
  return (
    <section className="hero">
      <div className="hero-text">
        <p className="hero-kicker">{copy.frontKicker}</p>
        <h2 className="hero-title">{copy.frontLine1}<br /><span className="hero-glow">{copy.frontLine2}</span></h2>
        <p className="text-muted">{copy.frontNote}</p>
      </div>
      <div className="hero-emblem">
        <div className="hero-rings"><GlobeCross className="hero-art" label="Globe with pharmacy plus" /></div>
        <p className="max-w-[20rem] text-center text-xl font-extrabold tracking-[0.28em] break-words">{(profile?.name || "PHARMACY").toUpperCase()}</p>
        {profile?.tagline && <p className="text-sm text-muted">{profile.tagline}</p>}
      </div>
    </section>
  );
}

// ------------------------------------------------------------------ Dashboard

/** undefined = loading, null = not allowed for this role, "error" = could not be read. */
type Load<T> = T | undefined | null | "error";

function useLoad<T>(allowed: boolean, run: () => Promise<T>): Load<T> {
  const [v, setV] = useState<Load<T>>(allowed ? undefined : null);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const load = useCallback(run, []);
  useEffect(() => {
    if (!allowed) return setV(null);
    let live = true;
    load().then((r) => live && setV(r)).catch(() => live && setV("error"));
    return () => { live = false; };
  }, [allowed, load]);
  return v;
}

const ready = <T,>(v: Load<T>): v is T => v !== undefined && v !== null && v !== "error";
const stateText = <T,>(v: Load<T>) => (v === undefined ? "…" : v === null ? "Not available" : "Error");
const countText = <T,>(v: Load<T[]>) => (ready(v) ? String(v.length) : stateText(v));

function Dashboard({ user, copy }: { user: UserDto; copy: HomeCopy }) {
  const owner = user.role === "OWNER";
  const canStock = hasRight(user, "ti_view_stock");
  const stock = useLoad<StockRow[]>(canStock, () => ti.stock({ text: "", coldOnly: false, lowOnly: false }));
  const expiring = useLoad<BatchRow[]>(canStock, () => ti.expiry(30));
  const blocked = useLoad<BatchRow[]>(canStock, () => ti.blocked());
  const low = ready(stock) ? stock.filter((r) => r.lowStock).length : null;
  const expired = ready(expiring) ? expiring.filter((r) => r.daysLeft < 0) : null;
  const near = ready(expiring) ? expiring.filter((r) => r.daysLeft >= 0) : null;

  // Cost values are returned to the Owner only; a truncated list never produces a total.
  const investment = !owner ? "Hidden"
    : !ready(stock) ? stateText(stock)
    : stock.length >= STOCK_ROW_LIMIT ? "Not available"
    : `Rs ${formatPaisa(stock.reduce((a, r) => a + (r.costValuePaisa ?? 0), 0))}`;
  const canSales = hasRight(user, "tx_view_sales");
  const kpis = useLoad<DashboardKpis>(canSales, () => reports.dashboard());
  const hidden = (v: string) => (canSales ? v : "Hidden");
  const salesToday = hidden(ready(kpis) ? `Rs ${formatPaisa(kpis.salesTodayPaisa)}` : stateText(kpis));
  const billsToday = hidden(ready(kpis) ? String(kpis.billsToday) : stateText(kpis));
  const paid = ready(kpis) ? paidPercent(kpis.paidTodayPaisa, kpis.salesTodayPaisa) : null;
  const payStatus = hidden(!ready(kpis) ? stateText(kpis) : paid === null ? "No sales yet" : `${paid}% paid`);
  const trend = ready(kpis) ? `Rs ${formatPaisa(kpis.salesTodayPaisa)}` : hidden(stateText(kpis));
  const money = owner ? "Not available" : "Hidden";

  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="border-l-4 border-accent-text pl-4">
          <h2 className="dash-title">{copy.dashLine1}<br /><span className="text-accent-text">{copy.dashLine2}</span></h2>
          <p className="text-sm text-muted">{copy.dashNote}</p>
        </div>
        <div className="insights">
          <div className="insight insight-1"><b className="text-xs">Today's Insight</b><span className="text-lg font-bold text-primary">{trend}</span><span className="text-xs text-muted-on-nav">sales today</span></div>
          <button className="insight insight-2" disabled={!canStock} onClick={() => openTcode("TI02")}><b>{near ? `${near.length} ${near.length === 1 ? "batch" : "batches"}` : stateText(expiring)}</b><span>near expiry</span></button>
          <button className="insight insight-3" disabled={!canStock} onClick={() => openTcode("TI01")}><b>{low === null ? stateText(stock) : `${low} ${low === 1 ? "product" : "products"}`}</b><span>low stock</span></button>
        </div>
      </div>

      <div className="dash-kpis">
        <Kpi title="Total Sales" value={salesToday} note={ready(kpis) ? `Today ${kpis.today}, after returns Rs ${formatPaisa(kpis.salesTodayPaisa - kpis.returnsTodayPaisa)}` : "Today"} />
        <Kpi title="Bills Today" value={billsToday} note="Posted invoices" />
        <Kpi title="Payment Status" value={payStatus} note={ready(kpis) ? `Customer Credit Rs ${formatPaisa(kpis.creditTodayPaisa)}` : "Paid vs Customer Credit"} />
        <Kpi title="Cash Position" value="Hidden" note="Blind until shift count" />
        <Kpi title="Bank Position" value={money} note="No bank balance source" />
        <Kpi title="Stock Investment" value={investment} note="Sellable stock at cost" />
      </div>

      <div className="dash-row">
        <StockHealth stock={stock} />
        <section className="deck-card dash-wide flex flex-col">
          <h2 className="deck-title">Sales vs Expenses</h2>
          {ready(kpis) ? <WeekChart week={kpis.week} /> : (
            <div className="flex flex-1 flex-col items-center justify-center gap-1 p-4 text-center">
              <b className="text-lg text-muted">{canSales ? stateText(kpis) : "Hidden"}</b>
              <p className="max-w-sm text-xs text-muted">Needs the view-sales permission.</p>
            </div>
          )}
        </section>
        <section className="deck-card">
          <h2 className="deck-title">Expiry Exposure</h2>
          <div className="px-3 pb-2">
            <Line tone="text-danger" title="Expired" sub={`${expired ? expired.length : stateText(expiring)} batch(es)`} code="TI02" user={user} />
            <Line tone="text-warn-ink" title="Near expiry (30 days)" sub={`${near ? near.length : stateText(expiring)} batch(es)`} code="TI02" user={user} />
            <Line tone="" title="Blocked / recalled / expired" sub={`${countText(blocked)} batch(es)`} code="TI05" user={user} />
          </div>
        </section>
      </div>

      <div className="dash-row">
        <Approvals user={user} />
        <Safety user={user} />
      </div>
      {owner && <AuditTrail />}
    </>
  );
}

function Kpi({ title, value, note }: { title: string; value: string; note: string }) {
  return <KpiCard title={title} value={value} note={note} known={value.startsWith("Rs ") || /^\d/.test(value)} />;
}

/** Last 7 shop days: sales (navy) beside expenses (danger), integer paisa scaled to the largest bar. */
function WeekChart({ week }: { week: WeekDay[] }) {
  const max = Math.max(1, ...week.flatMap((d) => [d.salesPaisa, d.expensesPaisa]));
  const H = 100, bw = 14, gap = 44;
  const h = (p: number) => Math.round((p * H) / max);
  const label = week.map((d) => `${d.date}: sales Rs ${formatPaisa(d.salesPaisa)}, expenses Rs ${formatPaisa(d.expensesPaisa)}`).join("; ");
  return (
    <div className="flex flex-1 flex-col gap-2 px-3 pb-3">
      <svg role="img" aria-label={`Sales vs expenses, last 7 days. ${label}`} viewBox={`0 0 ${week.length * gap} ${H + 18}`} className="h-40 w-full">
        {week.map((d, i) => (
          <g key={d.date}>
            <rect x={i * gap + 6} y={H - h(d.salesPaisa)} width={bw} height={h(d.salesPaisa)} rx="3" fill="var(--color-primary)" />
            <rect x={i * gap + 6 + bw + 2} y={H - h(d.expensesPaisa)} width={bw} height={h(d.expensesPaisa)} rx="3" fill="var(--color-danger)" />
            <text x={i * gap + 6 + bw} y={H + 14} textAnchor="middle" fontSize="9" fill="var(--color-muted)">{d.date.slice(5)}</text>
          </g>
        ))}
      </svg>
      <p className="flex gap-4 text-xs"><span><b className="inline-block h-2 w-3 rounded-sm bg-primary" /> Sales</span><span><b className="inline-block h-2 w-3 rounded-sm bg-danger" /> Expenses</span>
        <span className="ml-auto text-muted">Week: sales Rs {formatPaisa(week.reduce((a, d) => a + d.salesPaisa, 0))} · expenses Rs {formatPaisa(week.reduce((a, d) => a + d.expensesPaisa, 0))}</span></p>
    </div>
  );
}

function StockHealth({ stock }: { stock: Load<StockRow[]> }) {
  const total = ready(stock) ? stock.length : 0;
  const ok = ready(stock) ? stock.filter((r) => !r.lowStock).length : 0;
  const pct = total ? Math.round((ok * 100) / total) : null;
  const C = 2 * Math.PI * 40;
  return (
    <section className="deck-card flex flex-col items-center gap-1 pb-3">
      <h2 className="deck-title">Stock Health</h2>
      <svg role="img" aria-label={pct === null ? "Stock health not available" : `Stock health ${pct} percent`} viewBox="0 0 100 100" className="h-32 w-32">
        <circle cx="50" cy="50" r="40" fill="none" stroke="var(--color-raised)" strokeWidth="10" />
        {pct !== null && <circle cx="50" cy="50" r="40" fill="none" stroke="var(--color-accent-text)" strokeWidth="10" strokeDasharray={`${(C * ok) / total} ${C}`} transform="rotate(-90 50 50)" />}
        <text x="50" y="57" textAnchor="middle" fontSize="20" fontWeight="700" fill="var(--color-ink)">{pct === null ? "—" : `${pct}%`}</text>
      </svg>
      <p className="px-2 text-center text-xs">{!ready(stock) ? stateText(stock) : total === 0 ? "No medicines yet" : `${ok} of ${total} products at or above minimum`}</p>
    </section>
  );
}

function Line({ tone, title, sub, code, user }: { tone: string; title: string; sub: string; code: string; user: UserDto }) {
  const allowed = findTcode(user, code) !== null;
  return (
    <button className="flex w-full items-center gap-3 border-t border-border py-2 text-left enabled:hover:bg-raised" disabled={!allowed} onClick={() => openTcode(code)}>
      <span className="min-w-0 flex-1"><span className={`block text-sm font-bold ${tone}`}>{title}</span><span className="block text-xs text-muted">{sub}</span></span>
      {allowed && <span className="tz-link text-xs">Review</span>}
    </button>
  );
}

/** Work waiting for a decision, each from an existing list command. */
function Approvals({ user }: { user: UserDto }) {
  const owner = user.role === "OWNER";
  const orders = useLoad(hasRight(user, "tp_create_po"), async () => (await tp.list()).filter((p) => p.status === "DRAFT" || p.status === "AUTO_DRAFT"));
  const claims = useLoad(owner, () => tm.claims(true));
  const counts = useLoad(hasRight(user, "ti_view_stock"), async () => (await ti.counts()).filter((c) => c.status === "IN_PROGRESS"));
  const gaps = useLoad(owner, () => ti.discrepancies());
  return (
    <section className="deck-card">
      <h2 className="deck-title">Pending Approvals &amp; Alerts</h2>
      <div className="px-3 pb-2">
        <Line tone="" title="Purchase order drafts" sub={`${countText(orders)} waiting`} code="TP02" user={user} />
        <Line tone="" title="Supplier claims" sub={`${countText(claims)} pending`} code="TM05" user={user} />
        <Line tone="" title="Cycle counts" sub={`${countText(counts)} in progress`} code="TI03" user={user} />
        <Line tone="text-danger" title="Stock discrepancies" sub={`${countText(gaps)} found`} code="TI07" user={user} />
      </div>
    </section>
  );
}

/** Shift, held bills, hash-chain health and last backup (Blueprint TX01 Owner view). */
function Safety({ user }: { user: UserDto }) {
  const owner = user.role === "OWNER";
  const shift = useApp((s) => s.shift);
  const held = useApp((s) => s.tx01?.heldBills);
  const backup = useApp((s) => s.tx01?.owner?.backups[0]);
  const ledger = useApp((s) => s.ledger);
  const setLedger = useApp((s) => s.setLedger);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState("");
  async function check() {
    setBusy(true);
    setNote("");
    try {
      const result = ledgerFromChain(await api.chainHealth(), clockText());
      setLedger(result);
      if (!result) setNote("Nothing could be verified.");
    } catch (e) {
      setLedger(null);
      setNote(message(e));
    } finally {
      setBusy(false);
    }
  }
  const row = "flex flex-wrap items-center justify-between gap-2 border-t border-border py-2 text-sm";
  return (
    <section className="deck-card">
      <h2 className="deck-title">Business Safety</h2>
      <div className="px-3 pb-2">
        <div className={row}><span>Shift</span><b>{shift === undefined ? "…" : shift === "error" ? "Error" : shift === null ? "No open shift" : `#${shift.id} open`}</b></div>
        <div className={row}><span>Held bills</span><b className={mono}>{held ?? "…"}</b></div>
        {owner && (
          <>
            <div className={row}>
              <span>Ledger hash health</span>
              <b className={ledger === null ? "" : ledger.ok ? "text-accent-text" : "text-danger"}>{busy ? "Checking…" : ledger === null ? "NOT CHECKED" : ledger.ok ? "VERIFIED" : "FAILED"}</b>
              <button className={`${btnLight} text-xs`} disabled={busy} onClick={() => void check()}>Verify now</button>
            </div>
            {(note || (ledger && !ledger.ok)) && <p className="text-xs text-danger">{note || ledger?.detail}</p>}
            <div className={row}><span>Last backup</span><b className="text-right">{backup ? `${backup.status} · ${fmtShop(backup.at)}` : "Not available"}</b></div>
          </>
        )}
      </div>
    </section>
  );
}

/** EA-33: cashier PIN lockouts the Owner has not marked as seen (red Capsule alert); "Mark as seen" writes an audit row. */
function PinLockAlerts() {
  const alerts = useApp((s) => s.tx01?.owner?.pinLockAlerts);
  const loadTx01 = useApp((s) => s.loadTx01);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState("");
  const text = pinAlertText(alerts, fmtShop);
  if (!text) return null;
  async function seen() {
    setBusy(true);
    setNote("");
    try {
      await api.pinLockAlertsAck();
      await loadTx01();
    } catch (e) {
      setNote(message(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <div className="flex flex-col gap-1">
      <AlertBar tone="danger" label="PIN lockout">
        {text}{" "}
        <button className={`${btnLight} text-xs`} disabled={busy} onClick={() => void seen()}>Mark as seen</button>
      </AlertBar>
      {note && <p className="text-xs text-danger">{note}</p>}
    </div>
  );
}

function AuditTrail() {
  const events = useApp((s) => s.tx01?.owner?.recentEvents);
  return (
    <details className="deck-card">
      <summary className="deck-title cursor-pointer pb-2">Recent activity (audit trail)</summary>
      {!events || events.length === 0 ? <p className="px-3 pb-2 text-sm text-muted">{events ? "No audit events yet." : "Loading…"}</p> : (
        <div className="max-h-60 overflow-auto px-3 pb-2">
          <table className="w-full text-xs">
            <thead className="sticky top-0 bg-card text-left text-muted"><tr><th className="py-1">Time</th><th>Event</th><th>Reference</th></tr></thead>
            <tbody>
              {events.map((e, i) => (
                <tr key={i} className="border-t border-border"><td className={`${mono} py-0.5`}>{fmtShop(e.at)}</td><td>{displayText(e.eventType)}</td><td className={mono}>{displayText(e.referenceCode)}</td></tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </details>
  );
}
