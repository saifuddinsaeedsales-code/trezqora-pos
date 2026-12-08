import { useEscLayer } from "../lib/guard";
import type { Receipt } from "../lib/ts";
import { useBlockedKeys } from "./LeaveDialog";
import { btn } from "./ui";

/**
 * Thermal slip drawn from the receipt the desktop app has just sent to the printer: the same lines, bold and
 * centring, at the same character width. The QR is drawn by the printer itself, so only its place is marked.
 * No logo here, because the printed slip has none.
 */
export default function ReceiptPreview({ receipt, onClose }: { receipt: Receipt; onClose: () => void }) {
  useEscLayer(true, "modal", onClose);
  useBlockedKeys();
  const mm = receipt.widthChars <= 32 ? 58 : 80;
  return (
    <div className="fixed inset-0 z-30 flex flex-col items-center gap-2 bg-nav/70 p-4 text-on-nav">
      <p className="text-sm">Sent to the printer · {mm} mm slip</p>
      <div role="dialog" aria-modal="true" aria-label="Receipt preview" className="thermal min-h-0 overflow-auto" style={{ width: `calc(${receipt.widthChars}ch + 2rem)` }}>
        {receipt.lines.map((l, i) => (
          <div key={i} className={`whitespace-pre ${l.bold ? "font-bold" : ""} ${l.center ? "text-center" : ""}`}>{l.text || " "}</div>
        ))}
        <div className="mx-auto my-2 flex h-24 w-24 items-center justify-center border-2 border-dashed border-black text-center">QR<br />(printer)</div>
        <div className="text-center">{receipt.invoiceNumber}</div>
      </div>
      <button autoFocus className={btn} onClick={onClose}>Close (Esc)</button>
    </div>
  );
}
