import { useEffect, useRef, useState, type ReactNode } from "react";
import { message } from "../lib/api";
import { td, type MedicineHit } from "../lib/td";
import { useEscLayer } from "../lib/guard";
import { useBlockedKeys } from "./LeaveDialog";

/*
 * Capsule component layer. Class strings stay exported so older markup keeps working; new markup uses the components.
 * Words only (no icons): status, alerts and keys are always spelled out.
 */
export const input = "tz-input";
export const btn = "tz-btn tz-btn-primary";
export const btnLight = "tz-btn tz-btn-secondary";
export const btnDanger = "tz-btn tz-btn-danger";
export const btnGhost = "tz-btn tz-btn-ghost";
export const mono = "font-mono tabular-nums";

/** What the opened T-Code asks of a screen: which view, and an optional starting action. */
export type EntryProps = { initialTab?: string; intent?: "new" | "held" | "supplier" };
export const pickTab = <T extends string>(tabs: readonly T[], wanted: string | undefined, fallback: T): T => tabs.find((t) => t === wanted) ?? fallback;

export const NoRight = () => <p className="text-muted">Your role does not have this screen. Ask the Owner.</p>;

export type ErrProps = { onError: (m: string) => void };

type BtnKind = "primary" | "secondary" | "danger" | "ghost";
export function Button({ kind = "secondary", className = "", ...p }: { kind?: BtnKind } & React.ButtonHTMLAttributes<HTMLButtonElement>) {
  return <button type="button" {...p} className={`tz-btn tz-btn-${kind} ${className}`} />;
}

export function Card({ title, children, className = "", actions }: { title?: ReactNode; children: ReactNode; className?: string; actions?: ReactNode }) {
  return (
    <section className={`tz-section ${className}`}>
      {(title || actions) && (
        <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
          {title && <h2 className="text-[0.95rem] font-extrabold">{title}</h2>}
          {actions}
        </div>
      )}
      {children}
    </section>
  );
}

/** Error line for a module or form: announced to screen readers, words only. */
/** SAP-grade item 6: why the post button next to it is disabled (nothing when it is enabled). */
export function Why({ text }: { text: string }) {
  if (!text) return null;
  return <p role="status" className="text-xs font-semibold text-danger">{text}</p>;
}

export function ErrorBar({ text }: { text: string }) {
  if (!text) return null;
  return <p role="alert" className="tz-error mb-2">{text}</p>;
}

export type Tone = "danger" | "cold" | "warn" | "info" | "ok" | "notice";
/** Full-width capsule alert. The label word comes first (COLD CHAIN, CONTROLLED, Warning). "notice" = Deep Navy + Mint outline (Capsule palette, no amber). */
export function AlertBar({ tone, label, children, role }: { tone: Tone; label?: string; children: ReactNode; role?: "alert" | "status" }) {
  return (
    <div role={role ?? (tone === "danger" ? "alert" : "status")} className={`tz-alert tz-alert-${tone}`}>
      {label && <b>{label}</b>}{label && <span aria-hidden="true">·</span>}<span className="tz-alert-text font-semibold">{children}</span>
    </div>
  );
}

export type PillKind = "CONTROLLED" | "COLD CHAIN" | "Expired" | "Near expiry" | "Blocked" | "Recalled" | "FOC" | "Low stock" | "Inactive" | "OK";
const PILL_TONE: Record<PillKind, string> = {
  CONTROLLED: "danger", "COLD CHAIN": "cold", Expired: "danger", "Near expiry": "warn", Blocked: "danger", Recalled: "danger",
  FOC: "ok", "Low stock": "warn", Inactive: "neutral", OK: "ok",
};
/** Status is never colour alone: the word is always the content. */
export function StatusPill({ kind, text }: { kind: PillKind; text?: string }) {
  return <span className={`tz-pill tz-pill-${PILL_TONE[kind]}`}>{text ?? kind}</span>;
}

export function KpiCard({ title, value, note, known }: { title: string; value: string; note: string; known?: boolean }) {
  return (
    <section className="tz-kpi">
      <h2>{title}</h2>
      <div className={known ? `v ${mono}` : "v text-base text-muted"}>{value}</div>
      <div className="n">{note}</div>
    </section>
  );
}

export function EmptyState({ text = "Nothing here yet" }: { text?: string }) {
  return <p className="tz-empty">{text}</p>;
}

/** Loading / error / empty / rows in one place, so every list shows the same three states. */
export function ListState<T>({ rows, error, empty, children }: { rows: T[] | null | undefined; error?: string; empty?: string; children: (rows: T[]) => ReactNode }) {
  if (error) return <p role="alert" className="tz-error">{error}</p>;
  if (!rows) return <p className="tz-empty">Loading…</p>;
  if (rows.length === 0) return <EmptyState text={empty} />;
  return <>{children(rows)}</>;
}

/** Modal with a focus trap; Esc closes it through the guard layers, and the bill keys are blocked behind it. */
export function Dialog({ title, onClose, children, role = "dialog" }: { title: string; onClose: () => void; children: ReactNode; role?: "dialog" | "alertdialog" }) {
  const box = useRef<HTMLDivElement>(null);
  const from = useRef(document.activeElement as HTMLElement | null);
  useEscLayer(true, "modal", () => { onClose(); from.current?.focus(); });
  useBlockedKeys();
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const focusables = () => [...el.querySelectorAll<HTMLElement>("button,input,select,textarea,a[href],[tabindex]:not([tabindex='-1'])")].filter((x) => !x.hasAttribute("disabled"));
    if (!el.contains(document.activeElement)) (el.querySelector<HTMLElement>("[autofocus]") ?? focusables()[0])?.focus();
    const trap = (e: KeyboardEvent) => {
      if (e.key !== "Tab") return;
      const f = focusables();
      if (!f.length) return;
      const first = f[0], last = f[f.length - 1];
      if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus(); }
      else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
    };
    el.addEventListener("keydown", trap);
    return () => el.removeEventListener("keydown", trap);
  }, []);
  return (
    <div className="tz-dialog-back">
      <div ref={box} role={role} aria-modal="true" aria-label={title} className="tz-dialog">
        <b className="text-lg">{title}</b>
        {children}
      </div>
    </div>
  );
}

/** Two-step confirm in a themed dialog (replaces window.confirm, which ignores the Esc layers). */
export function Confirm({ title, text, yes, onYes, onNo }: { title: string; text: ReactNode; yes: string; onYes: () => void; onNo: () => void }) {
  return (
    <Dialog title={title} onClose={onNo} role="alertdialog">
      <p className="text-sm">{text}</p>
      <div className="flex flex-wrap justify-end gap-2">
        <Button autoFocus onClick={onNo}>Cancel (Esc)</Button>
        <Button kind="danger" onClick={onYes}>{yes}</Button>
      </div>
    </Dialog>
  );
}

/** Key strip at the foot of a screen: the key, then what it does. Buttons where a click also works. */
export function FKeyBar({ keys }: { keys: { k: string; label: string; run?: () => void; disabled?: boolean }[] }) {
  return (
    <div className="tz-fkeys" aria-label="Keys">
      {keys.map((x) => x.run
        ? <button key={x.k} type="button" disabled={x.disabled} onClick={x.run}><kbd>{x.k}</kbd>{x.label}</button>
        : <span key={x.k}><kbd>{x.k}</kbd>{x.label}</span>)}
    </div>
  );
}

export function PinBox({ pin, setPin }: { pin: string; setPin: (s: string) => void }) {
  return <input type="password" inputMode="numeric" autoComplete="off" aria-label="Owner PIN" className={`${input} w-36`} value={pin} onChange={(e) => setPin(e.target.value)} placeholder="Owner PIN" />;
}

/** Medicine search box with a drop-down of hits; calls onPick and clears. */
export function MedPicker({ onPick, onError, placeholder }: { onPick: (h: MedicineHit) => void; placeholder?: string } & ErrProps) {
  const [q, setQ] = useState("");
  const [hits, setHits] = useState<MedicineHit[]>([]);
  useEffect(() => {
    let live = true;
    const h = setTimeout(() => {
      if (!q.trim()) return setHits([]);
      td.search(q).then((r) => live && setHits(r.slice(0, 12))).catch((e) => onError(message(e)));
    }, 120);
    return () => { live = false; clearTimeout(h); };
  }, [q, onError]);
  useEscLayer(hits.length > 0, "dropdown", () => setHits([]));
  return (
    <div className="relative">
      <input value={q} onChange={(e) => setQ(e.target.value)} aria-label={placeholder ?? "Find medicine"} placeholder={placeholder ?? "Add medicine: name, formula, code or barcode"} className={`${input} w-full`} />
      {hits.length > 0 && (
        <ul className="absolute z-10 mt-1 max-h-72 w-full divide-y overflow-auto rounded-2xl border bg-card text-sm shadow-lg">
          {hits.map((h) => (
            <li key={h.id} className="cursor-pointer p-2 hover:bg-raised" onClick={() => { onPick(h); setQ(""); setHits([]); }}>
              <b>{h.brandName} {h.strength}</b> <span className="text-xs text-muted">{h.genericFormula} · {h.packLabel} · {h.productCode}</span>
              {h.isControlledDrug && <> <StatusPill kind="CONTROLLED" /></>}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
