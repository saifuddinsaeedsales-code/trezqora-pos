import { useState } from "react";
import { history } from "../lib/prefs";
import { useEscLayer } from "../lib/guard";
import { parseOmni } from "../lib/omnibar";
import { ALL_TCODES, findTcode, hasRight } from "../lib/tcodes";
import { openItem, openTcode } from "../store/nav";
import { useApp } from "../store/app";
import { Confirm } from "./ui";

export const OMNI_ID = "omni-input";

/** Header command bar: T-Codes, "3*panadol" / barcodes, /clear, and the last 10 T-Codes. */
export default function OmniBar() {
  const user = useApp((s) => s.status?.user);
  const [text, setText] = useState("");
  const [note, setNote] = useState("");
  const [list, setList] = useState<string[] | null>(null);
  const [askClear, setAskClear] = useState(0);
  useEscLayer(list !== null, "dropdown", () => setList(null));
  useEscLayer(note !== "", "dropdown", () => setNote(""));

  function run(code: string) {
    setList(null);
    setNote("");
    setText("");
    if (!openTcode(code)) setNote(`${code.toUpperCase()} is not available.`);
  }

  function submit(e: React.FormEvent) {
    e.preventDefault();
    const raw = text.trim();
    const cmd = parseOmni(raw);
    if (cmd.kind === "tcode") return run(cmd.code);
    setList(null);
    setNote("");
    if (cmd.kind === "empty") return;
    setText("");
    if (cmd.kind === "command") {
      const { cart, clearCart } = useApp.getState();
      if (cmd.name !== "clear") setNote(`Command "/${cmd.name}" is not available yet.`);
      else if (!cart.length) clearCart();
      else setAskClear(cart.length);
      return;
    }
    // Something shaped like a T-Code is never treated as a medicine name.
    if (/^t[a-z]\d{2}$/i.test(raw)) return setNote(`${raw.toUpperCase()} is not available.`);
    if (!hasRight(user, "pos_sale")) return setNote("Adding items needs the POS sale permission.");
    openItem(cmd.qty, cmd.query);
  }

  return (
    <form onSubmit={submit} role="search" className="relative flex min-w-0 flex-1 items-stretch">
      <div className="omni">
        <input
          id={OMNI_ID} autoFocus autoComplete="off" spellCheck={false} aria-label="Command or medicine"
          value={text} onChange={(e) => { setText(e.target.value); setNote(""); setList(null); }}
          placeholder="T-Code, barcode or 3*panadol   (Ctrl+K)"
          className="min-w-0 flex-1 bg-transparent px-2 py-1.5 font-mono text-sm outline-none"
        />
        {text && (
          <button type="button" aria-label="Clear command" className="px-2 text-xs font-semibold text-muted underline" onClick={() => { setText(""); setNote(""); document.getElementById(OMNI_ID)?.focus(); }}>Clear</button>
        )}
        <button
          type="button" aria-label="Recent T-Codes" aria-expanded={list !== null} title="Recent T-Codes (Ctrl+K focuses this box)" className="mr-1 shrink-0 rounded-full bg-raised px-3 py-1 text-xs font-semibold hover:bg-border"
          onClick={() => { setNote(""); setList(list === null && user ? history(user) : null); }}
        >Recent</button>
      </div>
      {list !== null && (
        <ul className="absolute right-0 left-0 top-full z-30 mt-1 max-h-[60vh] overflow-auto rounded-2xl border bg-card p-1 text-sm shadow-xl">
          {list.length === 0 && <li className="p-3 text-muted">No T-Codes opened yet.</li>}
          {list.map((c) => (
            <li key={c}>
              <button type="button" className="flex w-full gap-3 rounded-full px-3 py-1.5 text-left hover:bg-raised" onClick={() => run(c)}>
                <b className="font-mono">{c}</b><span>{findTcode(user, c)?.label ?? ALL_TCODES.find((t) => t.code === c)?.label}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
      {askClear > 0 && <Confirm title="Clear the bill in progress?" text={`${askClear} line(s) on the counter will be removed.`} yes="Clear the bill" onNo={() => setAskClear(0)} onYes={() => { setAskClear(0); useApp.getState().clearCart(); }} />}
      {note && <p role="status" className="absolute left-0 top-full z-30 mt-1 rounded-full border border-ink bg-card px-4 py-1.5 text-sm shadow-xl">{note}</p>}
    </form>
  );
}
