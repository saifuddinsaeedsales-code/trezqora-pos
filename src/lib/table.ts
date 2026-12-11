/**
 * Shared list behaviour (SAP-grade item 5): one filter, sort, totals and CSV export for the main lists and reports.
 *
 * Works only on the rows Rust already returned to this user, so a list never shows or exports more than the user's
 * rights allow (Rust checks every list command; cost and margin columns exist only when Rust sent them). The CSV
 * export blocks formula injection: a text cell that a spreadsheet would read as a formula gets a leading apostrophe.
 */

export type CellKind = "text" | "int" | "paisa";

export interface Column<T> {
  key: string;
  label: string;
  /** The raw cell: text, a whole number, or integer paisa. */
  value: (row: T) => string | number | null;
  kind?: CellKind;
  /** Add this column into the totals row (int and paisa columns only). */
  total?: boolean;
}

export interface SortState { key: string; dir: "asc" | "desc" }

/** Integer paisa -> "1234.56" for CSV (no thousands separator, so a spreadsheet reads it as a number). */
export function paisaPlain(p: number): string {
  const neg = p < 0;
  const a = Math.abs(p);
  return `${neg ? "-" : ""}${Math.trunc(a / 100)}.${String(a % 100).padStart(2, "0")}`;
}

function text<T>(c: Column<T>, r: T): string {
  const v = c.value(r);
  if (v === null || v === undefined) return "";
  if (typeof v === "number") return (c.kind ?? "text") === "paisa" ? paisaPlain(v) : String(v);
  return v;
}

/** Rows whose visible text contains every word of `q` (case-insensitive). Empty `q` keeps every row. */
export function filterRows<T>(rows: T[], cols: Column<T>[], q: string): T[] {
  const words = q.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return rows;
  return rows.filter((r) => {
    const hay = cols.map((c) => text(c, r).toLowerCase()).join("\u0001");
    return words.every((w) => hay.includes(w));
  });
}

/** Stable sort by one column; numbers compare as numbers, text by locale; empty cells last. */
export function sortRows<T>(rows: T[], cols: Column<T>[], s: SortState | null): T[] {
  const c = s && cols.find((x) => x.key === s.key);
  if (!s || !c) return rows;
  const sign = s.dir === "asc" ? 1 : -1;
  return rows
    .map((r, i) => ({ r, i, v: c.value(r) }))
    .sort((a, b) => {
      const ea = a.v === null || a.v === "", eb = b.v === null || b.v === "";
      if (ea || eb) return ea === eb ? a.i - b.i : ea ? 1 : -1;
      const d = typeof a.v === "number" && typeof b.v === "number" ? a.v - b.v : String(a.v).localeCompare(String(b.v), "en", { numeric: true });
      return d !== 0 ? d * sign : a.i - b.i;
    })
    .map((x) => x.r);
}

/** Sum of each `total` column over `rows` (integers only, so paisa stay exact). */
export function totals<T>(rows: T[], cols: Column<T>[]): Record<string, number> {
  const out: Record<string, number> = {};
  for (const c of cols) {
    if (!c.total) continue;
    out[c.key] = rows.reduce((s, r) => {
      const v = c.value(r);
      return typeof v === "number" && Number.isFinite(v) ? s + v : s;
    }, 0);
  }
  return out;
}

/** What a spreadsheet may run as a formula: =, +, -, @, tab or CR first (also after leading spaces). */
const FORMULA_START = /^[\s]*[=+\-@]|^[\t\r]/;

/** One CSV cell: a text cell that a spreadsheet would run as a formula is prefixed with "'"; quotes are doubled. */
export function csvCell(raw: string, kind: CellKind = "text"): string {
  let v = raw;
  // A number we formatted ourselves ("-12.50", "7") is safe; any other cell starting like a formula is neutralised.
  const ownNumber = kind !== "text" && /^-?\d+(\.\d+)?$/.test(v);
  if (!ownNumber && FORMULA_START.test(v)) v = `'${v}`;
  return /[",\r\n]/.test(v) || v !== v.trim() ? `"${v.replace(/"/g, '""')}"` : v;
}

/** The CSV file for `rows` (already filtered and sorted), with a TOTAL line when any column has totals. */
export function toCsv<T>(rows: T[], cols: Column<T>[]): string {
  const lines = [cols.map((c) => csvCell(c.label)).join(",")];
  for (const r of rows) lines.push(cols.map((c) => csvCell(text(c, r), c.kind)).join(","));
  if (cols.some((c) => c.total)) {
    const t = totals(rows, cols);
    lines.push(cols.map((c, i) => (c.total ? csvCell(c.kind === "paisa" ? paisaPlain(t[c.key]) : String(t[c.key]), c.kind) : i === 0 ? "TOTAL" : "")).join(","));
  }
  return lines.join("\r\n");
}
