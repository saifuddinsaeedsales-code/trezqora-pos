import { useEffect } from "react";
import { useApp } from "./store/app";
import Wizard from "./screens/Wizard";
import Login from "./screens/Login";
import Shell from "./screens/Shell";
import LockShield from "./screens/LockShield";
import Blocked from "./screens/Blocked";
import DraftPrompt from "./screens/DraftPrompt";
import StartScreen from "./screens/StartScreen";
import { isPreview } from "./lib/invoke";
import { ACTIVITY_EVENTS, idleTimer } from "./lib/idle";
import { draftQueue } from "./lib/draft";

export default function App() {
  const { status, refresh, lock, error } = useApp();

  useEffect(() => {
    void refresh();
  }, [refresh]);

  // Ctrl+L Lock Shield (only while a user is signed in)
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (e.ctrlKey && e.key.toLowerCase() === "l") {
        e.preventDefault();
        if (useApp.getState().status?.user) void lock();
      }
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, [lock]);

  // SAP-grade item 8: 5 idle minutes lock the screen with the same lock as Ctrl+L. The open bill stays in memory under
  // the Lock Shield, and its CP-30 draft is flushed to disk first, so nothing is lost.
  const signedIn = !!status?.user;
  const locked = !!status?.locked;
  useEffect(() => {
    if (!signedIn || locked) return;
    const t = idleTimer(() => { void draftQueue.flush().catch(() => undefined).then(() => lock()).catch(() => undefined); });
    for (const ev of ACTIVITY_EVENTS) window.addEventListener(ev, t.reset, { passive: true });
    return () => { t.stop(); for (const ev of ACTIVITY_EVENTS) window.removeEventListener(ev, t.reset); };
  }, [signedIn, locked, lock]);

  // Constant-false in a Tauri build, so this label is not in the production bundle.
  const banner = __TREZQORA_PREVIEW__ && isPreview() && (
    <div data-testid="demo-label" className="shrink-0 bg-nav px-4 py-1 text-center text-xs font-bold text-on-nav">
      DEMO DATA - browser preview, every name and number is invented, nothing is saved. Run the desktop app for the real system.
    </div>
  );
  // Start screen until Rust has run every start-up check; sign-in is never shown before that.
  if (!status) return <>{banner}<StartScreen error={error} onRetry={() => void refresh()} /></>;
  if (status.boot === "NOT_SETUP") return <>{banner}<Wizard /></>;
  if (status.boot !== "READY") return <>{banner}<Blocked status={status} /></>;
  if (!status.user) return <>{banner}<Login /></>;
  return (
    <div className="flex h-full flex-col">
      {banner}
      <Shell />
      {status.locked ? <LockShield /> : <DraftPrompt />}
    </div>
  );
}
