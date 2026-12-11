import { useMemo, useState, type ReactNode } from "react";
import { filterRows, sortRows, toCsv, totals, type Column, type SortState } from "../lib/table";
import { formatPaisa, saveTextFile } from "../lib/td";
import { btnLight, input, mono } from "./ui";

/**
 * SAP-grade item 5: the one list used by the main lists and reports. Filter (every word must match), click a heading
 * to sort (again to reverse), a totals row for money and count columns, and "Save CSV" of exactly the rows on screen.
 * It shows and exports only what Rust returned for this user; it never asks Rust for more.
 */
export default function DataTable<T>({
  name,
  rows,
  columns,
  rowKey,
  actions,
  empty = "Nothing here yet",
  maxShown = 500,
  rowClass,
}: {
  /** File name stem for the CSV ("trezqora_<name>.csv"). */
  name: string;
  rows: T[];
  columns: Column<T>[];
  rowKey: (r: T) => string | number;
  /** Optional buttons per row (not exported). */
  actions?: (r: T) => ReactNode;
  empty?: string;
  /** Rows drawn on screen (a long list stays fast); filter, sort, totals and CSV always use every row. */
  maxShown?: number;
  /** Optional row highlight (for example low stock); display only. */
  rowClass?: (r: T) => string;
}) {
  const [q, setQ] = useState("");
  const [sort, setSort] = useState<SortState | null>(null);
  const shown = useMemo(() => sortRows(filterRows(rows, columns, q), columns, sort), [rows, columns, q, sort]);
  const sums = useMemo(() => totals(shown, columns), [shown, columns]);
  const hasTotals = columns.some((c) => c.total);
  const flip = (key: string) => setSort((s) => (s?.key === key ? { key, dir: s.dir === "asc" ? "desc" : "asc" } : { key, dir: "asc" }));
  const cell = (c: Column<T>, r: T) => {
    const v = c.value(r);
    if (v === null || v === undefined) return "";
    return typeof v === "number" && c.kind === "paisa" ? formatPaisa(v) : String(v);
  };
  const numeric = (c: Column<T>) => c.kind === "int" || c.kind === "paisa";
  return (
    <div className="flex min-h-0 flex-col gap-2" data-testid={`table-${name}`}>
      <div className="flex flex-wrap items-center gap-2">
        <input className={`${input} min-w-[14rem] flex-1 text-sm`} aria-label="Filter this list" placeholder="Filter this list" value={q} onChange={(e) => setQ(e.target.value)} />
        <span className="text-xs text-muted">
          {shown.length === rows.length ? `${rows.length} rows` : `${shown.length} of ${rows.length} rows`}
          {shown.length > maxShown ? `, first ${maxShown} on screen (filter to narrow; totals and CSV use all ${shown.length})` : ""}
        </span>
        <button type="button" className={btnLight} disabled={!shown.length} onClick={() => saveTextFile(`trezqora_${name}.csv`, toCsv(shown, columns))}>Save CSV</button>
      </div>
      {!shown.length ? <p className="tz-empty">{rows.length ? "No row matches the filter." : empty}</p> : (
        <div className="tz-scroll">
          <table className="tz-table">
            <thead>
              <tr>
                {columns.map((c) => (
                  <th key={c.key} className={numeric(c) ? "text-right" : ""} aria-sort={sort?.key === c.key ? (sort.dir === "asc" ? "ascending" : "descending") : "none"}>
                    <button type="button" className="font-semibold" onClick={() => flip(c.key)}>
                      {c.label}{sort?.key === c.key ? (sort.dir === "asc" ? " (A-Z)" : " (Z-A)") : ""}
                    </button>
                  </th>
                ))}
                {actions && <th />}
              </tr>
            </thead>
            <tbody>
              {shown.slice(0, maxShown).map((r) => (
                <tr key={rowKey(r)} className={rowClass?.(r) ?? ""}>
                  {columns.map((c) => <td key={c.key} className={numeric(c) ? `num ${mono}` : ""}>{cell(c, r)}</td>)}
                  {actions && <td className="text-right">{actions(r)}</td>}
                </tr>
              ))}
            </tbody>
            {hasTotals && (
              <tfoot>
                <tr className="font-bold">
                  {columns.map((c, i) => (
                    <td key={c.key} className={numeric(c) ? `num ${mono}` : ""}>
                      {c.total ? (c.kind === "paisa" ? formatPaisa(sums[c.key]) : String(sums[c.key])) : i === 0 ? "Total" : ""}
                    </td>
                  ))}
                  {actions && <td />}
                </tr>
              </tfoot>
            )}
          </table>
        </div>
      )}
    </div>
  );
}

