import { useEffect, useState } from "react";
import { message } from "../lib/api";
import { DOC_LABEL, docflow, linkLabel, ordered, type DocFlow, type DocKind } from "../lib/docflow";
import { fmtShop } from "../lib/shopday";
import { formatPaisa } from "../lib/td";
import { Button, Dialog, mono } from "./ui";

/**
 * SAP-grade item 4: read-only document flow. Opens on one document and lists the documents linked to it. Rust decides
 * which of them this user may see; the rest are only counted. Clicking a number re-centres the flow on it. Nothing here
 * posts, edits or prints.
 */
export function DocFlowDialog({ kind, number, onClose }: { kind: DocKind; number: string; onClose: () => void }) {
  const [at, setAt] = useState<{ kind: DocKind; number: string }>({ kind, number });
  const [flow, setFlow] = useState<DocFlow | null>(null);
  const [err, setErr] = useState("");
  useEffect(() => {
    setFlow(null);
    setErr("");
    docflow.related(at.kind, at.number).then(setFlow).catch((e) => setErr(message(e)));
  }, [at]);
  return (
    <Dialog title={`Document flow: ${at.number}`} onClose={onClose}>
      {err && <p role="alert" className="tz-error">{err}</p>}
      {!flow && !err && <p className="text-sm text-muted">Loading…</p>}
      {flow && (
        <div className="tz-scroll flex flex-col gap-2 text-sm">
          <table className="tz-table">
            <thead><tr><th>Document</th><th>Number</th><th>Date</th><th>Party</th><th>Detail</th><th className="text-right">Amount</th></tr></thead>
            <tbody>
              {ordered(flow.nodes).map((n) => (
                <tr key={`${n.kind}:${n.number}`} className={n.isStart ? "font-bold" : ""}>
                  <td>{DOC_LABEL[n.kind]}{n.isStart ? " (this one)" : ""}</td>
                  <td className={mono}>
                    {n.isStart ? n.number : <button type="button" className="tz-link" onClick={() => setAt({ kind: n.kind, number: n.number })}>{n.number}</button>}
                  </td>
                  <td className={mono}>{fmtShop(n.createdAt)}</td>
                  <td>{n.party}</td>
                  <td>{n.detail}</td>
                  <td className="num">{n.amountPaisa === null ? "" : formatPaisa(n.amountPaisa)}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {flow.links.length > 0 && (
            <ul className="text-xs text-muted" aria-label="Links">
              {flow.links.map((l) => <li key={`${l.from}>${l.to}`}><span className={mono}>{linkLabel(l.from)}</span> leads to <span className={mono}>{linkLabel(l.to)}</span></li>)}
            </ul>
          )}
          {flow.nodes.length === 1 && <p className="text-xs text-muted">No linked documents.</p>}
          {flow.hidden > 0 && <p className="text-xs text-muted">{flow.hidden} linked document(s) are not shown: your role cannot view them.</p>}
          {flow.truncated && <p className="text-xs text-muted">The list stops at 60 documents.</p>}
        </div>
      )}
      <div className="flex justify-end"><Button autoFocus onClick={onClose}>Close (Esc)</Button></div>
    </Dialog>
  );
}

/** A small "Flow" button for a list row; opens the dialog on that document. */
export function FlowButton({ kind, number }: { kind: DocKind; number: string }) {
  const [open, setOpen] = useState(false);
  // Clicks stay here: a list row that selects itself on click must not react to the button or the dialog.
  return (
    <span onClick={(e) => e.stopPropagation()}>
      <button type="button" className="tz-btn tz-btn-ghost" aria-label={`Document flow for ${number}`} onClick={() => setOpen(true)}>Flow</button>
      {open && <DocFlowDialog kind={kind} number={number} onClose={() => setOpen(false)} />}
    </span>
  );
}
