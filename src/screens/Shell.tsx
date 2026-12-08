import { useEffect, useState } from "react";
import TrezqoraLogo from "../brand/TrezqoraLogo";
import { closeTopLayer, useEscLayer } from "../lib/guard";
import { ALL_TCODES } from "../lib/tcodes";
import { HOME, OWNER_PANEL, useApp } from "../store/app";
import { goHome, openOwnerPanel, signOut } from "../store/nav";
import LeaveDialog from "./LeaveDialog";
import OmniBar, { OMNI_ID } from "./OmniBar";
import Tx01 from "./Tx01";
import Owner from "./Owner";
import Td01 from "./Td01";
import Tp01 from "./Tp01";
import Tm01 from "./Tm01";
import Ts01 from "./Ts01";
import Ti01 from "./Ti01";
import Tf01 from "./Tf01";
import Tv01 from "./Tv01";

const SCREENS = { TS01: Ts01, TD01: Td01, TP01: Tp01, TM01: Tm01, TI01: Ti01, TF01: Tf01, TV01: Tv01 };

const focusOmni = () => setTimeout(() => (document.getElementById(OMNI_ID) as HTMLInputElement | null)?.select(), 0);

const isTextField = (el: EventTarget | null) =>
  el instanceof HTMLElement && (el.isContentEditable || el.tagName === "TEXTAREA" || el.tagName === "SELECT" || el.tagName === "INPUT");

export default function Shell() {
  const { status, screen, navKey, leave, loadShift } = useApp();
  const isOwner = status?.user?.role === "OWNER";

  // Esc: dropdown, then modal, then the front page with the Omni-Bar focused. Ctrl+K and "/" focus the Omni-Bar.
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (useApp.getState().status?.locked) return;
      if (e.key === "Escape") {
        if (e.defaultPrevented || closeTopLayer()) return;
        e.preventDefault();
        if (useApp.getState().screen === HOME) focusOmni();
        else goHome(focusOmni);
      } else if (e.ctrlKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        focusOmni();
      } else if (e.key === "/" && !e.ctrlKey && !e.altKey && !e.metaKey && !isTextField(e.target)) {
        e.preventDefault();
        focusOmni();
      }
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, []);

  useEffect(() => { void loadShift(); }, [loadShift, navKey]);

  const banner =
    status && !status.postingAllowed
      ? `Posting is blocked (license: ${status.licenseState}, clock: ${status.clockState}).`
      : status?.clockState === "WARNING"
        ? "System clock looks wrong. Fix it before it locks posting."
        : status?.licenseState === "EXPIRING_SOON"
          ? `License expires in ${status.licenseDaysLeft} day(s).`
          : null;

  const entry = ALL_TCODES.find((t) => t.code === screen);
  const Screen = entry ? SCREENS[entry.screen] : null;

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <header className="flex items-center gap-3 border-b border-edge/50 bg-field px-4 py-2">
        <button aria-label="TREZQORA front page" title="Front page (Esc)" onClick={() => goHome(focusOmni)} className="shrink-0 rounded-lg">
          <TrezqoraLogo />
        </button>
        <div className="flex min-w-0 flex-1 justify-center"><div className="flex w-full max-w-3xl"><OmniBar /></div></div>
        <ShiftPill />
        <UserPill isOwner={isOwner} />
      </header>
      {banner && <div role="alert" className="bg-amber-200 px-4 py-1 text-sm font-bold">⚠ {banner}</div>}
      <main className={`min-h-0 flex-1 overflow-auto ${entry?.screen === "TS01" ? "flex flex-col px-3 py-2" : screen === HOME ? "p-3" : "p-4"}`}>
        {screen === HOME ? <Tx01 />
          : screen === OWNER_PANEL && isOwner ? <Owner />
          : Screen && entry ? <Screen key={navKey} initialTab={entry.tab} intent={entry.intent} />
          : <p>Not available.</p>}
      </main>
      {leave && <LeaveDialog leave={leave} />}
    </div>
  );
}

function ShiftPill() {
  const shift = useApp((s) => s.shift);
  const open = shift && shift !== "error";
  return (
    <span className="shrink-0 whitespace-nowrap rounded-full border px-3 py-1 text-xs">
      {shift === undefined ? "Shift …" : shift === "error" ? "⚠ Shift unknown" : open ? <>● Shift <b className="font-mono">#{shift.id}</b></> : "○ No shift"}
    </span>
  );
}

function UserPill({ isOwner }: { isOwner: boolean }) {
  const user = useApp((s) => s.status?.user);
  const [open, setOpen] = useState(false);
  useEscLayer(open, "dropdown", () => setOpen(false));
  const pick = (f: () => void) => () => { setOpen(false); f(); };
  return (
    <div className="relative shrink-0">
      <button aria-expanded={open} onClick={() => setOpen(!open)} className="max-w-[16rem] truncate whitespace-nowrap rounded-full bg-sel px-3 py-1 text-xs">
        <b>{user?.role}</b> · {user?.fullName} ▾
      </button>
      {open && (
        <div className="absolute right-0 top-full z-30 mt-1 w-48 rounded-lg border bg-panel p-1 text-sm shadow-xl">
          {isOwner && <button className="block w-full rounded px-3 py-1.5 text-left hover:bg-sel" onClick={pick(openOwnerPanel)}>Licence &amp; backup</button>}
          <button className="block w-full rounded px-3 py-1.5 text-left hover:bg-sel" onClick={pick(signOut)}>Sign out</button>
        </div>
      )}
    </div>
  );
}
