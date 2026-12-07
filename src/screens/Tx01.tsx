import { useEffect, useRef, useState } from "react";
import { parseOmni } from "../lib/omnibar";
import { useApp } from "../store/app";

export default function Tx01() {
  const { cart, addLine, clearCart, tx01, loadTx01, status, go } = useApp();
  const [text, setText] = useState("");
  const [note, setNote] = useState("");
  const ref = useRef<HTMLInputElement>(null);
  const isOwner = status?.user?.role === "OWNER";

  useEffect(() => {
    ref.current?.focus();
    void loadTx01();
  }, [loadTx01]);

  function submit(e: React.FormEvent) {
    e.preventDefault();
    const cmd = parseOmni(text);
    setText("");
    setNote("");
    if (cmd.kind === "tcode") {
      if (cmd.code === "TD01" || cmd.code === "TX01") go(cmd.code);
      else setNote(`${cmd.code} arrives in a later stage.`);
    } else if (cmd.kind === "item") addLine(cmd.qty, cmd.query);
    else if (cmd.kind === "command") {
      if (cmd.name === "clear") clearCart();
      else setNote(`Command "/${cmd.name}" is not available yet.`);
    }
  }

  return (
    <div className="mx-auto max-w-3xl">
      <form onSubmit={submit}>
        <input
          ref={ref}
          value={text}
          onChange={(e) => setText(e.target.value)}
          placeholder="Scan barcode or type: 3*panadol, TD, /clear"
          className="w-full rounded border-2 border-[#0b1f3a] p-3 text-lg"
        />
      </form>
      {note && <p className="mt-1 text-sm text-amber-700">{note}</p>}
      <p className="mt-2 text-xs text-slate-500">Medicine search and pricing arrive in the Stock/Sales stages; lines below are placeholders for the in-progress bill.</p>
      <ul className="mt-4 divide-y rounded border bg-white">
        {cart.length === 0 && <li className="p-3 text-slate-500">Empty bill</li>}
        {cart.map((l) => (
          <li key={l.id} className="flex justify-between p-3"><span>{l.query}</span><b>× {l.qty}</b></li>
        ))}
      </ul>
      <div className="mt-6 grid grid-cols-2 gap-3 text-sm">
        <div className="rounded border bg-white p-3">Held bills: <b>{tx01?.heldBills ?? "—"}</b></div>
        <div className="rounded border bg-white p-3">Expiring in 30 days: <b>{tx01?.expiryAlerts ?? "—"}</b></div>
      </div>
      {isOwner && tx01?.owner && (
        <div className="mt-4 rounded border bg-white p-3 text-sm">
          <b>Backups</b>
          {tx01.owner.backups.length === 0 && <p className="text-slate-500">No backups yet.</p>}
          {tx01.owner.backups.map((b, i) => (
            <p key={i}>{b.layer} · {b.status} · {b.at}</p>
          ))}
        </div>
      )}
    </div>
  );
}
