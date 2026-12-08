import { useCallback, useEffect, useState } from "react";
import { GlobeCross } from "../brand/TrezqoraLogo";
import { api, message, type UserDto } from "../lib/api";
import { COPY_MAX, loadCopy, resetCopy, saveCopy, type HomeCopy } from "../lib/copy";
import { clockText, ledgerFromChain } from "../lib/deck";
import { useEscLayer, useUnsaved } from "../lib/guard";
import { findTcode, hasRight } from "../lib/tcodes";
import { displayText } from "../lib/terms";
import { formatPaisa } from "../lib/td";
import { ti, type BatchRow, type StockRow } from "../lib/ti";
import { tm, tp } from "../lib/tp";
import { useApp } from "../store/app";
import { openTcode } from "../store/nav";
import CommandTree from "./CommandTree";
import { btn, btnLight, input, mono } from "./ui";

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
  const [copy, setCopy] = useState(loadCopy);
  const [editing, setEditing] = useState(false);
  useEffect(() => { void loadTx01(); }, [loadTx01]);
  useEffect(() => { setEditing(false); }, [homeTab]);
  if (!user) return null;
  const owner = user.role === "OWNER";
  const editButton = owner && <button className="text-xs text-mute underline" onClick={() => setEditing(true)}>Edit text</button>;
  return (
    <div className={homeTab === "front" ? "home" : "home home-full"}>
      {homeTab === "front" && <CommandTree user={user} />}
      <div className="home-main">
        {cart.length > 0 && (
          <button className="rounded-xl border-2 border-accent bg-panel px-3 py-1.5 text-left text-sm" onClick={() => openTcode("TS01")}>
            ● Bill in progress: <b className={mono}>{cart.length}</b> line(s) kept. Open the bill
          </button>
        )}
        {editing && <CopyEditor copy={copy} tab={homeTab} onClose={(c) => { if (c) setCopy(c); setEditing(false); }} />}
        {homeTab === "front" ? <Front copy={copy} edit={editButton} /> : <Dashboard user={user} copy={copy} edit={editButton} />}
      </div>
    </div>
  );
}

function Front({ copy, edit }: { copy: HomeCopy; edit: React.ReactNode }) {
  const pharmacy = useApp((s) => s.profile?.name);
  return (
    <section className="deck-card hero">
      <div className="min-w-0 flex-1">
        <p className="text-xs font-bold tracking-[0.25em] text-mute">{copy.frontKicker}</p>
        <h2 className="hero-title">{copy.frontLine1}<br /><span className="text-accent">{copy.frontLine2}</span></h2>
        <p className="text-sm text-mute">{copy.frontNote}</p>
        <div className="mt-3">{edit}</div>
      </div>
      <div className="flex shrink-0 flex-col items-center gap-3">
        <GlobeCross className="hero-art" label="Globe with pharmacy plus" />
        <p className="max-w-[18rem] text-center text-xl font-bold tracking-[0.3em] break-words">{(pharmacy || "PHARMACY").toUpperCase()}</p>
      </div>
    </section>
  );
}

const COPY_LABELS: Record<keyof HomeCopy, string> = {
  frontKicker: "Small heading", frontLine1: "Headline, first line", frontLine2: "Headline, second line", frontNote: "Note under headline",
  dashLine1: "Headline, first line", dashLine2: "Headline, second line", dashNote: "Note under headline",
};

function CopyEditor({ copy, tab, onClose }: { copy: HomeCopy; tab: "front" | "dashboard"; onClose: (saved: HomeCopy | null) => void }) {
  const [form, setForm] = useState(copy);
  const keys = (Object.keys(COPY_LABELS) as (keyof HomeCopy)[]).filter((k) => k.startsWith(tab === "front" ? "front" : "dash"));
  useUnsaved("front page text", keys.some((k) => form[k] !== copy[k]));
  useEscLayer(true, "modal", () => onClose(null));
  return (
    <div className="deck-card space-y-2 p-3 text-sm">
      <b>Edit text (saved on this computer)</b>
      {keys.map((k) => (
        <label key={k} className="block">
          {COPY_LABELS[k]}
          <input className={`${input} mt-1 w-full`} maxLength={COPY_MAX} value={form[k]} onChange={(e) => setForm({ ...form, [k]: e.target.value })} />
        </label>
      ))}
      <div className="flex gap-2">
        <button className={btn} onClick={() => { saveCopy(form); onClose(loadCopy()); }}>Save</button>
        <button className={btnLight} onClick={() => onClose(resetCopy())}>Reset to default</button>
        <button className={btnLight} onClick={() => onClose(null)}>Cancel</button>
      </div>
    </div>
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

function Dashboard({ user, copy, edit }: { user: UserDto; copy: HomeCopy; edit: React.ReactNode }) {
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
  const sales = hasRight(user, "tx_view_sales") ? "Not available" : "Hidden";
  const money = owner ? "Not available" : "Hidden";

  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="border-l-4 border-accent pl-4">
          <h2 className="dash-title">{copy.dashLine1}<br /><span className="text-accent">{copy.dashLine2}</span></h2>
          <p className="text-sm text-mute">{copy.dashNote} {edit}</p>
        </div>
        <div className="insights">
          <div className="insight insight-1"><b className="text-xs">Today's Insight</b><span className="text-lg font-bold text-accent">{sales}</span><span className="text-xs text-mute">sales trend</span></div>
          <button className="insight insight-2" disabled={!canStock} onClick={() => openTcode("TI02")}><b>{near ? `${near.length} ${near.length === 1 ? "batch" : "batches"}` : stateText(expiring)}</b><span>near expiry</span></button>
          <button className="insight insight-3" disabled={!canStock} onClick={() => openTcode("TI01")}><b>{low === null ? stateText(stock) : `${low} ${low === 1 ? "product" : "products"}`}</b><span>low stock</span></button>
        </div>
      </div>

      <div className="dash-kpis">
        <Kpi title="Total Sales" icon="M6 18 18 6M9 6h9v9" value={sales} note="No sales total yet" />
        <Kpi title="Bills Today" icon="M3 4h3l2 11h10l2-8H7M10 20h.01M17 20h.01" value={sales} note="No bill count yet" />
        <Kpi title="Payment Status" icon="M6 3h12v18H6zM9 8h6M9 12h6" value={sales} note="Paid vs Credit not summed yet" />
        <Kpi title="Cash Position" icon="M3 7h18v10H3zM12 10v4" value="Hidden" note="Blind until shift count" />
        <Kpi title="Bank Position" icon="M4 10l8-6 8 6M6 11v7M12 11v7M18 11v7M4 20h16" value={money} note="No bank balance source" />
        <Kpi title="Stock Investment" icon="M12 3l8 4v10l-8 4-8-4V7zM4 7l8 4 8-4M12 11v10" value={investment} note="Sellable stock at cost" />
      </div>

      <div className="dash-row">
        <StockHealth stock={stock} />
        <section className="deck-card dash-wide flex flex-col">
          <h2 className="deck-title">SALES VS EXPENSES</h2>
          <div className="flex flex-1 flex-col items-center justify-center gap-1 p-4 text-center">
            <b className="text-lg text-mute">Not available</b>
            <p className="max-w-sm text-xs text-mute">No sales-summary data source exists in this build, so no curve or profit figure is drawn.</p>
          </div>
        </section>
        <section className="deck-card">
          <h2 className="deck-title">EXPIRY EXPOSURE</h2>
          <div className="px-3 pb-2">
            <Line badge="!" tone="text-bad" title="Expired" sub={`${expired ? expired.length : stateText(expiring)} batch(es)`} code="TI02" user={user} />
            <Line badge="!" tone="text-accent" title="Near expiry (30 days)" sub={`${near ? near.length : stateText(expiring)} batch(es)`} code="TI02" user={user} />
            <Line badge="⊘" tone="text-mute" title="Blocked / recalled / expired" sub={`${countText(blocked)} batch(es)`} code="TI05" user={user} />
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

function Icon({ d }: { d: string }) {
  return (
    <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg bg-sel">
      <svg aria-hidden="true" viewBox="0 0 24 24" className="h-4 w-4" fill="none" stroke="var(--color-accent)" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round"><path d={d} /></svg>
    </span>
  );
}

function Kpi({ title, icon, value, note }: { title: string; icon: string; value: string; note: string }) {
  const known = value.startsWith("Rs ");
  return (
    <section className="deck-card flex min-w-0 flex-col gap-1 p-3">
      <h2 className="flex items-center gap-2 text-xs font-bold"><Icon d={icon} />{title}</h2>
      <div className={`font-mono text-base font-bold break-words ${known ? "" : "text-mute"}`}>{value}</div>
      <div className="text-xs text-mute">{note}</div>
    </section>
  );
}

function StockHealth({ stock }: { stock: Load<StockRow[]> }) {
  const total = ready(stock) ? stock.length : 0;
  const ok = ready(stock) ? stock.filter((r) => !r.lowStock).length : 0;
  const pct = total ? Math.round((ok * 100) / total) : null;
  const C = 2 * Math.PI * 40;
  return (
    <section className="deck-card flex flex-col items-center gap-1 pb-3">
      <h2 className="deck-title">STOCK HEALTH</h2>
      <svg role="img" aria-label={pct === null ? "Stock health not available" : `Stock health ${pct} percent`} viewBox="0 0 100 100" className="h-32 w-32">
        <circle cx="50" cy="50" r="40" fill="none" stroke="var(--color-sel)" strokeWidth="10" />
        {pct !== null && <circle cx="50" cy="50" r="40" fill="none" stroke="var(--color-accent)" strokeWidth="10" strokeDasharray={`${(C * ok) / total} ${C}`} transform="rotate(-90 50 50)" />}
        <text x="50" y="57" textAnchor="middle" fontSize="20" fontWeight="700" fill="var(--color-ink)">{pct === null ? "—" : `${pct}%`}</text>
      </svg>
      <p className="px-2 text-center text-xs">{!ready(stock) ? stateText(stock) : total === 0 ? "No medicines yet" : `${ok} of ${total} products at or above minimum`}</p>
    </section>
  );
}

function Line({ badge, tone, title, sub, code, user }: { badge: string; tone: string; title: string; sub: string; code: string; user: UserDto }) {
  const allowed = findTcode(user, code) !== null;
  return (
    <button className="flex w-full items-center gap-3 border-t border-edge/40 py-2 text-left enabled:hover:bg-sel" disabled={!allowed} onClick={() => openTcode(code)}>
      <span aria-hidden="true" className={`flex h-7 w-7 shrink-0 items-center justify-center rounded-lg border text-xs font-bold ${tone}`}>{badge}</span>
      <span className="min-w-0 flex-1"><span className="block text-sm font-bold">{title}</span><span className="block text-xs text-mute">{sub}</span></span>
      {allowed && <span aria-hidden="true" className="text-mute">›</span>}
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
      <h2 className="deck-title">PENDING APPROVALS &amp; ALERTS</h2>
      <div className="px-3 pb-2">
        <Line badge="PO" tone="text-cold" title="Purchase order drafts" sub={`${countText(orders)} waiting`} code="TP02" user={user} />
        <Line badge="RC" tone="text-accent" title="Supplier claims" sub={`${countText(claims)} pending`} code="TM05" user={user} />
        <Line badge="CC" tone="text-green-700" title="Cycle counts" sub={`${countText(counts)} in progress`} code="TI03" user={user} />
        <Line badge="!" tone="text-bad" title="Stock discrepancies" sub={`${countText(gaps)} found`} code="TI07" user={user} />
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
  const row = "flex flex-wrap items-center justify-between gap-2 border-t border-edge/40 py-2 text-sm";
  return (
    <section className="deck-card">
      <h2 className="deck-title">BUSINESS SAFETY</h2>
      <div className="px-3 pb-2">
        <div className={row}><span>Shift</span><b>{shift === undefined ? "…" : shift === "error" ? "Error" : shift === null ? "No open shift" : `#${shift.id} open`}</b></div>
        <div className={row}><span>Held bills</span><b className={mono}>{held ?? "…"}</b></div>
        {owner && (
          <>
            <div className={row}>
              <span>Ledger hash health</span>
              <b className={ledger === null ? "" : ledger.ok ? "text-green-700" : "text-bad"}>{busy ? "Checking…" : ledger === null ? "○ NOT CHECKED" : ledger.ok ? "✓ VERIFIED" : "✗ FAILED"}</b>
              <button className={`${btnLight} text-xs`} disabled={busy} onClick={() => void check()}>Verify now</button>
            </div>
            {(note || (ledger && !ledger.ok)) && <p className="text-xs text-bad">{note || ledger?.detail}</p>}
            <div className={row}><span>Last backup</span><b className="text-right">{backup ? `${backup.status} · ${backup.at.slice(0, 16)}` : "Not available"}</b></div>
          </>
        )}
      </div>
    </section>
  );
}

function AuditTrail() {
  const events = useApp((s) => s.tx01?.owner?.recentEvents);
  return (
    <details className="deck-card">
      <summary className="deck-title cursor-pointer pb-2">RECENT ACTIVITY (AUDIT TRAIL)</summary>
      {!events || events.length === 0 ? <p className="px-3 pb-2 text-sm text-mute">{events ? "No audit events yet." : "Loading…"}</p> : (
        <div className="max-h-60 overflow-auto px-3 pb-2">
          <table className="w-full text-xs">
            <thead className="sticky top-0 bg-panel text-left text-mute"><tr><th className="py-1">Time (UTC)</th><th>Event</th><th>Reference</th></tr></thead>
            <tbody>
              {events.map((e, i) => (
                <tr key={i} className="border-t border-edge/40"><td className={`${mono} py-0.5`}>{e.at}</td><td>{displayText(e.eventType)}</td><td className={mono}>{displayText(e.referenceCode)}</td></tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </details>
  );
}
