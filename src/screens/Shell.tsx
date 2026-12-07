import { useEffect } from "react";
import { useApp } from "../store/app";
import Tx01 from "./Tx01";
import Owner from "./Owner";
import Td01 from "./Td01";
import Tp01 from "./Tp01";
import Tm01 from "./Tm01";
import Ts01 from "./Ts01";
import Ti01 from "./Ti01";
import Tf01 from "./Tf01";
import Tv01 from "./Tv01";

const MODULES = ["TX01", "TS01", "TD01", "TP01", "TM01", "TI01", "TF01", "TV01", "Owner"] as const;

export default function Shell() {
  const { status, screen, go, logout } = useApp();
  const isOwner = status?.user?.role === "OWNER";

  // Esc always returns to TX01 (the Omni-Bar focuses itself on mount).
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (e.key === "Escape") useApp.getState().go("TX01");
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, []);

  const banner =
    status && !status.postingAllowed
      ? `Posting is blocked (license: ${status.licenseState}, clock: ${status.clockState}).`
      : status?.clockState === "WARNING"
        ? "System clock looks wrong. Fix it before it locks posting."
        : status?.licenseState === "EXPIRING_SOON"
          ? `License expires in ${status.licenseDaysLeft} day(s).`
          : null;

  return (
    <div className="flex h-full flex-col">
      <header className="flex items-center gap-2 bg-[#0b1f3a] px-4 py-2 text-white">
        <b className="mr-4">TREZQORA</b>
        {MODULES.filter((m) => m !== "Owner" || isOwner).map((m) => (
          <button key={m} onClick={() => go(m)} className={`rounded px-3 py-1 text-sm ${screen === m ? "bg-white text-[#0b1f3a]" : "hover:bg-white/20"}`}>{m}</button>
        ))}
        <span className="ml-auto text-xs">{status?.user?.fullName} ({status?.user?.role})</span>
        <button onClick={() => void logout()} className="rounded bg-white/20 px-2 py-1 text-xs">Sign out</button>
      </header>
      {banner && <div className="bg-amber-200 px-4 py-1 text-sm">{banner}</div>}
      <main className="flex-1 overflow-auto p-4">
        {screen === "TX01" ? <Tx01 /> : screen === "TD01" ? <Td01 /> : screen === "TP01" ? <Tp01 /> : screen === "TM01" ? <Tm01 /> : screen === "TS01" ? <Ts01 /> : screen === "TI01" ? <Ti01 /> : screen === "TF01" ? <Tf01 /> : screen === "TV01" ? <Tv01 /> : screen === "Owner" && isOwner ? <Owner /> : <p>{screen} — coming in a later stage.</p>}
      </main>
      <footer className="px-4 py-1 text-xs text-slate-500">Esc = TX01 · Ctrl+L = Lock · TS01: Ctrl+S post &amp; print, F2 hold, F3 recall, F8 remove line · TF01: Ctrl+S close shift</footer>
    </div>
  );
}
