import { useEffect, useRef } from "react";
import { useEscLayer } from "../lib/guard";
import { useApp, type Leave } from "../store/app";

/** Blocks the posting and bill keys while a dialog covers the screen. */
export function useBlockedKeys() {
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (/^F\d{1,2}$/.test(e.key) || (e.ctrlKey && ["s", "k"].includes(e.key.toLowerCase()))) { e.preventDefault(); e.stopPropagation(); }
    };
    window.addEventListener("keydown", h, true);
    return () => window.removeEventListener("keydown", h, true);
  }, []);
}

export default function LeaveDialog({ leave }: { leave: Leave }) {
  const askLeave = useApp((s) => s.askLeave);
  const from = useRef(document.activeElement as HTMLElement | null);
  const stay = () => { askLeave(null); from.current?.focus(); };
  useEscLayer(true, "modal", stay);
  useBlockedKeys();
  const bill = leave.labels.includes("TS01 bill");
  return (
    <div className="tz-dialog-back">
      <div role="alertdialog" aria-modal="true" aria-labelledby="leave-title" className="tz-dialog">
        <b id="leave-title" className="text-lg">Warning: unsaved entries</b>
        <p className="text-sm">Not saved yet: <b>{leave.labels.join(", ")}</b>.</p>
        <p className="text-sm text-muted">
          {leave.signOut ? "Signing out discards them all, including the bill."
            : bill ? "The bill lines are kept. Payment, customer and prescription entries are cleared. To park the bill instead, stay and press F2."
            : "If you leave, what you typed is discarded."}
        </p>
        <button autoFocus onClick={stay} className="tz-btn tz-btn-primary">Stay here (Esc)</button>
        <button onClick={() => { askLeave(null); leave.run(); }} className="tz-btn tz-btn-secondary">
          {leave.signOut ? "Discard and sign out" : bill ? "Leave, keep the bill lines" : "Discard and leave"}
        </button>
      </div>
    </div>
  );
}
