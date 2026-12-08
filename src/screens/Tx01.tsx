import { useCallback, useEffect, useState } from "react";
import { api, message, type UserDto } from "../lib/api";
import { clockText, ledgerFromChain } from "../lib/deck";
import { displayText } from "../lib/terms";
import { hasRight } from "../lib/tcodes";
import { ti, type BatchRow } from "../lib/ti";
import { tv } from "../lib/tv";
import { useApp } from "../store/app";
import { openTcode } from "../store/nav";
import CommandTree from "./CommandTree";
import { btnLight, mono } from "./ui";

/**
 * Front page ("Executive Bento Command Deck"; the file keeps its old name, TX01 is no longer a T-Code).
 * Every figure comes from an existing command; where none exists the card says "Not available".
 */
export default function Tx01() {
  const user = useApp((s) => s.status?.user);
  const cart = useApp((s) => s.cart);
  if (!user) return null;
  return (
    <div className="deck">
      <CommandTree user={user} />
      <div className="deck-main">
        <div className="deck-kpis">
          <SalesToday user={user} />
          <ShiftCard user={user} />
          <ExpiryCount />
          <LedgerHealth user={user} />
        </div>
        {cart.length > 0 && (
          <button className="rounded-xl border-2 border-accent bg-panel px-3 py-1.5 text-left text-sm" onClick={() => openTcode("TS01")}>
            ● Bill in progress: <b className={mono}>{cart.length}</b> line(s) kept. Open TS01
          </button>
        )}
        <div className="deck-mid">
          <section className="deck-card flex min-h-0 flex-col">
            <h2 className="deck-title">SALES &amp; TRANSACTIONS</h2>
            <NotAvailable>No sales-summary data source exists in this build, so no curve is drawn.</NotAvailable>
          </section>
          <CriticalExpiry user={user} />
        </div>
        <AuditTrail user={user} />
      </div>
    </div>
  );
}

function NotAvailable({ children }: { children: React.ReactNode }) {
  return (
    <div className="flex flex-1 flex-col items-center justify-center gap-1 p-3 text-center">
      <b className="text-lg text-mute">Not available</b>
      <p className="max-w-sm text-xs text-mute">{children}</p>
    </div>
  );
}

function Kpi({ title, value, note, tone, children }: { title: string; value: React.ReactNode; note?: React.ReactNode; tone?: "bad" | "good"; children?: React.ReactNode }) {
  return (
    <section className={`deck-card flex min-w-0 flex-col gap-0.5 p-3 ${tone === "bad" ? "border-bad border-2" : ""}`}>
      <h2 className="text-[0.7rem] font-bold tracking-wider text-mute">{title}</h2>
      <div className={`font-mono text-xl font-bold leading-tight ${tone === "bad" ? "text-bad" : tone === "good" ? "text-green-700" : ""}`}>{value}</div>
      {note && <div className="text-xs text-mute">{note}</div>}
      {children}
    </section>
  );
}

function SalesToday({ user }: { user: UserDto }) {
  return hasRight(user, "tx_view_sales")
    ? <Kpi title="TODAY'S SALES (PKR)" value={<span className="text-mute">Not available</span>} note="No sales-total command exists yet." />
    : <Kpi title="TODAY'S SALES (PKR)" value={<span className="text-mute">Hidden</span>} note="Sales totals are not shown for your role." />;
}

function ShiftCard({ user }: { user: UserDto }) {
  const shift = useApp((s) => s.shift);
  const held = useApp((s) => s.tx01?.heldBills);
  const owner = user.role === "OWNER";
  const [counter, setCounter] = useState<string>(owner ? "…" : "Not available");
  useEffect(() => {
    if (!owner) return;
    let live = true;
    tv.lanStatus()
      .then((s) => live && setCounter(s.counters.find((c) => c.id === s.local.selfCounterId)?.counterCode ?? "Not available"))
      .catch(() => live && setCounter("Not available"));
    return () => { live = false; };
  }, [owner]);
  const value = shift === undefined ? "Loading…" : shift === "error" ? "Error" : shift === null ? "No open shift" : `Shift #${shift.id} open`;
  return (
    <Kpi title="ACTIVE SHIFT & COUNTER" value={value} tone={shift === "error" ? "bad" : undefined}
      note={<>Counter: <b className={mono}>{counter}</b>{held !== undefined && <> · Held bills: <b className={mono}>{held}</b></>}
        {shift && shift !== "error" && <div className={mono}>since {shift.openedAt.slice(0, 16)} UTC</div>}</>} />
  );
}

function ExpiryCount() {
  const tx01 = useApp((s) => s.tx01);
  const loadTx01 = useApp((s) => s.loadTx01);
  const error = useApp((s) => s.error);
  useEffect(() => { void loadTx01(); }, [loadTx01]);
  const n = tx01?.expiryAlerts;
  return (
    <Kpi title="EXPIRING <30d BATCHES"
      value={n === undefined ? (error ? "Error" : "Loading…") : n}
      tone={n === undefined ? (error ? "bad" : undefined) : n > 0 ? "bad" : "good"}
      note={n === undefined ? error : n > 0 ? "⚠ Action needed (includes already expired)" : "✓ None in stock"} />
  );
}

function LedgerHealth({ user }: { user: UserDto }) {
  const ledger = useApp((s) => s.ledger);
  const setLedger = useApp((s) => s.setLedger);
  const backup = useApp((s) => s.tx01?.owner?.backups[0]);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState("");
  if (user.role !== "OWNER") return <Kpi title="LEDGER HASH HEALTH" value={<span className="text-mute">Not available</span>} note="Chain checks are Owner-only." />;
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
  return (
    <Kpi title="LEDGER HASH HEALTH"
      value={busy ? "Checking…" : ledger === null ? "○ NOT CHECKED" : ledger.ok ? "✓ VERIFIED" : "✗ FAILED"}
      tone={busy || ledger === null ? undefined : ledger.ok ? "good" : "bad"}
      note={<>
        {ledger?.ok && <span className={mono}>{ledger.chains} chains, {ledger.rows} rows · at {ledger.at}</span>}
        {ledger && !ledger.ok && <span className="line-clamp-2" title={ledger.detail}>{ledger.detail}</span>}
        {note && <span>{note}</span>}
        {backup && <div title={`${backup.layer} ${backup.status} ${backup.at}`}>Last backup: {backup.status} · {backup.at.slice(0, 16)}</div>}
      </>}>
      <button className={`${btnLight} mt-1 self-start text-xs`} disabled={busy} onClick={() => void check()}>Verify now</button>
    </Kpi>
  );
}

const MAX_CRITICAL = 50;

function CriticalExpiry({ user }: { user: UserDto }) {
  const allowed = hasRight(user, "ti_view_stock");
  const [rows, setRows] = useState<BatchRow[] | null>(null);
  const [err, setErr] = useState("");
  const load = useCallback(() => {
    if (!allowed) return;
    setErr("");
    setRows(null);
    ti.expiry(30).then((r) => setRows([...r].sort((a, b) => a.daysLeft - b.daysLeft))).catch((e) => setErr(message(e)));
  }, [allowed]);
  useEffect(load, [load]);
  return (
    <section className="deck-card flex min-h-0 flex-col">
      <div className="flex items-center justify-between">
        <h2 className="deck-title">CRITICAL EXPIRY (≤30 DAYS)</h2>
        {allowed && <button className="mr-3 text-xs underline" onClick={() => openTcode("TI02")}>Open TI02</button>}
      </div>
      {!allowed ? <NotAvailable>Your role cannot view stock.</NotAvailable>
        : err ? <div className="p-3 text-sm text-bad">✗ {err} <button className="underline" onClick={load}>Retry</button></div>
        : rows === null ? <p className="p-3 text-sm text-mute">Loading…</p>
        : rows.length === 0 ? <p className="p-3 text-sm">✓ No batch expires within 30 days.</p>
        : (
          <div className="min-h-0 flex-1 overflow-auto px-3 pb-2">
            <table className="w-full text-xs">
              <thead className="sticky top-0 bg-panel text-left text-mute"><tr><th className="py-1">Medicine</th><th>Batch</th><th>Expiry</th><th className="text-right">Qty</th><th className="pl-2">State</th></tr></thead>
              <tbody>
                {rows.slice(0, MAX_CRITICAL).map((r) => (
                  <tr key={r.batchId} className="border-t border-edge/40">
                    <td className="py-1">{r.label}{r.isFoc && " [FOC]"}</td><td className={mono}>{r.batchNumber}</td><td className={`${mono} whitespace-nowrap`}>{r.expiryDate}</td>
                    <td className={`${mono} text-right`}>{r.remainingEa}</td>
                    <td className={`${mono} whitespace-nowrap pl-2 font-bold ${r.daysLeft < 0 ? "text-bad" : "text-accent"}`}>{r.daysLeft < 0 ? "✗ EXPIRED" : `⚠ ${r.daysLeft} d`}</td>
                  </tr>
                ))}
              </tbody>
            </table>
            {rows.length > MAX_CRITICAL && <p className="py-1 text-xs text-mute">{rows.length - MAX_CRITICAL} more in TI02.</p>}
          </div>
        )}
    </section>
  );
}

function AuditTrail({ user }: { user: UserDto }) {
  const tx01 = useApp((s) => s.tx01);
  const error = useApp((s) => s.error);
  const loadTx01 = useApp((s) => s.loadTx01);
  const events = tx01?.owner?.recentEvents;
  return (
    <section className="deck-card deck-audit flex min-h-0 flex-col">
      <div className="flex items-baseline justify-between">
        <h2 className="deck-title">RECENT BLOCK HASHES / AUDIT TRAIL</h2>
        <span className="mr-3 text-xs text-mute">Block hashes: Not available</span>
      </div>
      {user.role !== "OWNER" ? <NotAvailable>The audit trail is Owner-only.</NotAvailable>
        : !events ? (error ? <p className="p-3 text-sm text-bad">✗ {error} <button className="underline" onClick={() => void loadTx01()}>Retry</button></p> : <p className="p-3 text-sm text-mute">Loading…</p>)
        : events.length === 0 ? <p className="px-3 pb-2 text-sm text-mute">No audit events yet.</p>
        : (
          <div className="min-h-0 flex-1 overflow-auto px-3 pb-2">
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
    </section>
  );
}
