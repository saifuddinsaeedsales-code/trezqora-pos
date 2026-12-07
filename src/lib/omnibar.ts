export type OmniCommand =
  | { kind: "empty" }
  | { kind: "item"; qty: number; query: string }
  | { kind: "command"; name: string; arg: string }
  | { kind: "tcode"; code: string };

/** Module T-codes: full ("TD01") or 2-letter ("TD"). */
const TCODES = ["TX", "TD", "TP", "TM", "TS", "TI", "TF", "TV"];

/** "3*panadol", "panadol x3", "2 x amoxil", "/hold", plain text/barcode => qty 1. */
export function parseOmni(raw: string): OmniCommand {
  const s = raw.trim();
  if (!s) return { kind: "empty" };
  const t = /^(T[A-Z])(01)?$/i.exec(s);
  if (t && TCODES.includes(t[1].toUpperCase())) return { kind: "tcode", code: `${t[1].toUpperCase()}01` };
  if (s.startsWith("/")) {
    const [name, ...rest] = s.slice(1).split(/\s+/);
    return { kind: "command", name: name.toLowerCase(), arg: rest.join(" ") };
  }
  let m = /^(\d{1,4})\s*[*xX]\s*(.+)$/.exec(s);
  if (m) return { kind: "item", qty: Number(m[1]), query: m[2].trim() };
  m = /^(.+?)\s*[*xX]\s*(\d{1,4})$/.exec(s);
  if (m && !/^\d+$/.test(m[1])) return { kind: "item", qty: Number(m[2]), query: m[1].trim() };
  return { kind: "item", qty: 1, query: s };
}
