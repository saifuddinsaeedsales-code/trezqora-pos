import { useEffect } from "react";
import { useApp } from "./store/app";
import Wizard from "./screens/Wizard";
import Login from "./screens/Login";
import Shell from "./screens/Shell";
import LockShield from "./screens/LockShield";
import Blocked from "./screens/Blocked";
import { isTauri } from "./lib/invoke";

const PREVIEW = !isTauri();

export default function App() {
  const { status, refresh, lock } = useApp();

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

  const banner = PREVIEW && (
    <div className="bg-fuchsia-700 px-4 py-1 text-center text-xs font-bold text-white">
      BROWSER PREVIEW - FAKE DATA - nothing is saved. Run the desktop app (npm run tauri dev) for the real system.
    </div>
  );
  if (!status) return <>{banner}<div className="p-8">Loading…</div></>;
  if (status.boot === "NOT_SETUP") return <>{banner}<Wizard /></>;
  if (status.boot !== "READY") return <>{banner}<Blocked status={status} /></>;
  if (!status.user) return <>{banner}<Login /></>;
  return (
    <>
      {banner}
      <Shell />
      {status.locked && <LockShield />}
    </>
  );
}
