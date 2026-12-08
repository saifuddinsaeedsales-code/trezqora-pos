import { remember } from "../lib/prefs";
import { unsavedLabels } from "../lib/guard";
import { findTcode } from "../lib/tcodes";
import { HOME, OWNER_PANEL, useApp } from "./app";

/** Run a navigation at once, or ask first when a form on screen holds unsaved entries. */
export function guarded(run: () => void, signOut = false) {
  const { askLeave, cart } = useApp.getState();
  const labels = unsavedLabels();
  if (signOut && cart.length && !labels.includes("TS01 bill")) labels.push("TS01 bill");
  if (labels.length) askLeave({ labels, signOut, run });
  else run();
}

/** False when the code is unknown or not allowed for this user. */
export function openTcode(code: string): boolean {
  const user = useApp.getState().status?.user;
  const t = findTcode(user, code);
  if (!user || !t) return false;
  guarded(() => { remember(user, t.code); useApp.getState().go(t.code); });
  return true;
}

/** Home is always the front page. */
export function goHome(then?: () => void) {
  guarded(() => { useApp.getState().go(HOME); useApp.getState().setHomeTab("front"); then?.(); });
}

/** The dashboard is its own full screen, opened from the top of the command tree. */
export const openDashboard = () => guarded(() => useApp.getState().setHomeTab("dashboard"));

export const openOwnerPanel = () => guarded(() => useApp.getState().go(OWNER_PANEL));
export const signOut = () => guarded(() => void useApp.getState().logout(), true);

/** A medicine typed in the Omni-Bar goes onto the bill; the counter screen already open just takes it. */
export function openItem(qty: number, query: string) {
  const { screen, addLine, onCounter } = useApp.getState();
  if (screen !== HOME && onCounter) addLine(qty, query, false);
  else guarded(() => addLine(qty, query, true));
}
