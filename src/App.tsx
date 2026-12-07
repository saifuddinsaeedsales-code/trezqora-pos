import { useEffect } from "react";
import { useApp } from "./store/app";
import Wizard from "./screens/Wizard";
import Login from "./screens/Login";
import Shell from "./screens/Shell";
import LockShield from "./screens/LockShield";
import Blocked from "./screens/Blocked";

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

  if (!status) return <div className="p-8">Loading…</div>;
  if (status.boot === "NOT_SETUP") return <Wizard />;
  if (status.boot !== "READY") return <Blocked status={status} />;
  if (!status.user) return <Login />;
  return (
    <>
      <Shell />
      {status.locked && <LockShield />}
    </>
  );
}
