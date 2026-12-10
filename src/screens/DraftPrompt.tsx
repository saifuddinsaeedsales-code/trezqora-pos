import { useEffect, useState } from "react";
import { fmtShop } from "../lib/shopday";
import { message } from "../lib/api";
import { draftApi, fromResumed, type DraftStatus } from "../lib/draft";
import { ts, type Customer } from "../lib/ts";
import { useApp } from "../store/app";
import { Button, Confirm, Dialog } from "./ui";

/**
 * CP-30: after sign-in (or a reload), offer the bill this user left open on this counter: Resume bill or Discard.
 * The core answers only for the signed-in, unlocked user on this counter PC, so another user's draft is never
 * read or shown. Shown only when no bill is on screen; until it is settled the bill is not auto-saved.
 */
export default function DraftPrompt() {
  const userId = useApp((s) => s.status?.user?.id);
  const gate = useApp((s) => s.draftGate);
  const [st, setSt] = useState<DraftStatus | null>(null);
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");

  useEffect(() => {
    if (userId === undefined || gate === userId) return;
    const { setDraftGate, cart } = useApp.getState();
    // A bill already on screen (after an unlock) is the newest; it is what gets saved.
    if (cart.length) { setDraftGate(userId); return; }
    let live = true;
    draftApi.status()
      .then((s) => { if (!live) return; if (s.status === "NONE") setDraftGate(userId); else setSt(s); })
      // No pos_sale right, or the draft table cannot be read: never block sign-in or billing.
      .catch(() => { if (live) setDraftGate(userId); });
    return () => { live = false; };
  }, [userId, gate]);

  if (userId === undefined || gate === userId || !st) return null;

  const settle = () => { setSt(null); setConfirm(false); setErr(""); useApp.getState().setDraftGate(userId); };

  async function resume() {
    setBusy(true);
    try {
      const r = await draftApi.resume();
      let k = 0;
      const { cart, customer } = fromResumed(r, () => --k); // negative keys never meet the screen's own key counter
      const changes = [...r.changes];
      let fresh: Customer | null = null;
      if (customer) {
        // Balance and limit are read again; the core re-checks Customer Credit at posting anyway.
        const list = await ts.customers(customer.customerCode).catch(() => [] as Customer[]);
        fresh = list.find((c) => c.id === customer.id && c.isActive) ?? null;
        if (!fresh) changes.push(`Customer Credit account ${customer.name} could not be loaded; choose the customer again`);
      } else if (r.draft.customerId !== null) {
        changes.push("The Customer Credit account could not be restored; choose the customer again");
      }
      const s = useApp.getState();
      s.setCart(() => cart);
      s.setResumed({ changes, oldTotalPaisa: r.oldTotalPaisa, newTotalPaisa: r.newTotalPaisa, customer: fresh });
      settle();
      s.go("TS01");
    } catch (e) {
      setErr(message(e));
      setSt({ status: "CORRUPT", updatedAt: st?.updatedAt ?? "", lines: 0 });
    } finally {
      setBusy(false);
    }
  }

  async function discard() {
    setBusy(true);
    try {
      await draftApi.discard();
      settle();
    } catch (e) {
      setConfirm(false);
      setErr(message(e));
    } finally {
      setBusy(false);
    }
  }

  if (confirm)
    return (
      <Confirm
        title="Discard the saved bill?"
        text={st.status === "OK" ? `Its ${st.lines} line(s) will be deleted. Nothing was sold or charged.` : "The damaged saved bill will be deleted. Nothing was sold or charged."}
        yes="Discard bill"
        onYes={() => void discard()}
        onNo={() => setConfirm(false)}
      />
    );

  const ok = st.status === "OK";
  return (
    // Esc does not dismiss it: the cashier answers first, so a new bill never overwrites the old one unasked.
    <Dialog title={ok ? "Unfinished bill" : "Saved bill cannot be read"} onClose={() => undefined} role="alertdialog">
      <p className="text-sm">
        {ok
          ? `A bill with ${st.lines} line(s) was left open on this counter (last change ${fmtShop(st.updatedAt)}). Prices, stock and expiry are checked again before payment.`
          : "The bill saved on this counter is damaged and cannot be shown. Discard it, or go on billing and the next bill replaces it."}
      </p>
      {err && <p role="alert" className="tz-error">{err}</p>}
      <div className="flex flex-wrap justify-end gap-2">
        {ok ? (
          <Button kind="primary" autoFocus disabled={busy} onClick={() => void resume()}>Resume bill</Button>
        ) : (
          <Button autoFocus disabled={busy} onClick={settle}>Go on billing</Button>
        )}
        <Button kind="danger" disabled={busy} onClick={() => setConfirm(true)}>Discard</Button>
      </div>
    </Dialog>
  );
}

