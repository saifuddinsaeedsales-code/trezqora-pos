import { useEffect, useState } from "react";
import TrezqoraLogo from "../brand/TrezqoraLogo";
import { STATUS_POLL_MS } from "../lib/clockPoll";
import { closeTopLayer, useEscLayer } from "../lib/guard";
import { ALL_TCODES, BRANCHES } from "../lib/tcodes";
import { HOME, OWNER_PANEL, useApp } from "../store/app";
import { goHome, openOwnerPanel, signOut } from "../store/nav";
import LeaveDialog from "./LeaveDialog";
import ModuleBoundary from "./ErrorBoundary";
import OmniBar, { OMNI_ID } from "./OmniBar";
import Tx01 from "./Tx01";
import Owner from "./Owner";
import BackupBanner from "./BackupBanner";
import Td01 from "./Td01";
import Tp01 from "./Tp01";
import Tm01 from "./Tm01";
import Ts01 from "./Ts01";
import Ti01 from "./Ti01";
import Tf01 from "./Tf01";
import Tv01 from "./Tv01";
import Reports from "./Reports";

const SCREENS = { TS01: Ts01, TD01: Td01, TP01: Tp01, TM01: Tm01, TI01: Ti01, TF01: Tf01, TV01: Tv01, RPT: Reports };

const focusOmni = () => setTimeout(() => (document.getElementById(OMNI_ID) as HTMLInputElement | null)?.select(), 0);

const isTextField = (el: EventTarget | null) =>
  el instanceof HTMLElement && (el.isContentEditable || el.tagName === "TEXTAREA" || el.tagName === "SELECT" || el.tagName === "INPUT");

export default function Shell() {
  const { status, screen, homeTab, navKey, leave, loadShift, loadProfile, pollStatus } = useApp();
  const front = screen === HOME && homeTab === "front";
  const isOwner = status?.user?.role === "OWNER";

  // Blueprint 3: the Omni-Bar exists only on the front page. Esc, Ctrl+K and "/" lead there and focus it
  // (an unsaved entry asks first). Esc closes an open dropdown or dialog before leaving.
  useEffect(() => {
    const toOmni = () => {
      const s = useApp.getState();
      if (s.screen === HOME && s.homeTab === "front") focusOmni();
      else goHome(focusOmni);
    };
    const h = (e: KeyboardEvent) => {
      if (useApp.getState().status?.locked) return;
      if (e.key === "Escape") {
        if (e.defaultPrevented || closeTopLayer()) return;
        e.preventDefault();
        toOmni();
      } else if (e.ctrlKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        toOmni();
      } else if (e.key === "/" && !e.ctrlKey && !e.altKey && !e.metaKey && !isTextField(e.target)) {
        e.preventDefault();
        toOmni();
      }
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, []);

  useEffect(() => { void loadShift(); }, [loadShift, navKey]);
  useEffect(() => { void loadProfile(); }, [loadProfile, navKey]);
  // M2: the core re-evaluates the clock for "now" on every status read; reading it on each screen change and once a
  // minute puts a mid-session clock rollback into the same banner the boot path shows.
  useEffect(() => { void pollStatus(); }, [pollStatus, navKey]);
  useEffect(() => {
    const t = setInterval(() => void pollStatus(), STATUS_POLL_MS);
    return () => clearInterval(t);
  }, [pollStatus]);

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
  const title = screen === OWNER_PANEL ? "Licence & backup" : entry?.label ?? "";
  const branch = BRANCHES.find((b) => b.items.some((t) => t.code === screen));

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <header className="tz-header">
        {screen === "TS01" ? <PosHeader /> : front ? <HomeHeader /> : screen === HOME ? <DashboardHeader /> : (
          <ModuleHeading section={branch?.title ?? "ADMINISTRATION"} title={title} />
        )}
        <ShiftPill />
        <UserPill isOwner={isOwner} />
        {screen === "TS01" && <CounterPills />}
      </header>
      {banner && <div role="alert" className="bg-warn px-4 py-1.5 text-sm font-bold text-warn-ink">Warning: {banner}</div>}
      {isOwner && <BackupBanner />}
      <main className={`min-h-0 flex-1 overflow-auto ${entry?.screen === "TS01" ? "flex flex-col px-3 py-2" : screen === HOME ? "p-3" : "p-4"}`}>
        {screen === HOME ? <ModuleBoundary key="home" name="Front page"><Tx01 /></ModuleBoundary>
          : screen === OWNER_PANEL && isOwner ? <ModuleBoundary key="owner" name="Owner panel"><Owner /></ModuleBoundary>
          : Screen && entry ? <ModuleBoundary key={`m-${navKey}`} name={`${entry.code} ${entry.label}`}><Screen key={navKey} initialTab={entry.tab} intent={entry.intent} /></ModuleBoundary>
          : <p>Not available.</p>}
      </main>
      {leave && <LeaveDialog leave={leave} />}
    </div>
  );
}

export const POS_SCAN_SLOT = "pos-scan-slot";

const counterNo = (code: string | null | undefined) => Number(code?.replace(/\D/g, "") || 1);

/** TS01 only: the module name and the scan box (filled by the counter screen). Capsule: no logo inside a module. */
function PosHeader() {
  return (
    <div className="flex min-w-0 flex-1 items-center gap-4">
      <button title="Front page (Esc)" aria-label="POS, back to the front page" onClick={() => goHome(focusOmni)} className="shrink-0 rounded-lg">
        <h1 className="whitespace-nowrap text-xl font-extrabold">POS</h1>
      </button>
      <div id={POS_SCAN_SLOT} className="relative min-w-0 flex-1" />
    </div>
  );
}

function CounterPills() {
  const code = useApp((s) => s.status?.counterCode);
  const ready = useApp((s) => s.status?.postingAllowed);
  return (
    <>
      <span className="pos-pill pos-counter">Counter {counterNo(code)}</span>
      <span className={`tz-pill ${ready ? "tz-pill-ok" : "tz-pill-danger"} pos-pill-state`}>{ready ? "READY" : "POSTING BLOCKED"}</span>
    </>
  );
}

/** Modules show their own name only (Capsule: no logo, icon, Omni-Bar or sibling buttons). Esc or a click on the name returns home. */
function ModuleHeading({ section, title }: { section: string; title: string }) {
  return (
    <div className="flex min-w-0 flex-1 items-center">
      <button title="Front page (Esc)" onClick={() => goHome(focusOmni)} className="module-heading">
        <span className="min-w-0">
          <span className="block text-[0.65rem] font-bold tracking-[0.22em] text-muted">{section}</span>
          <h1 className="truncate text-xl font-extrabold leading-tight">{title}</h1>
        </span>
      </button>
    </div>
  );
}

/** Front page only: brand and the Omni-Bar. */
function HomeHeader() {
  return (
    <div className="flex min-w-0 flex-1 flex-wrap items-center gap-3">
      <TrezqoraLogo />
      <div className="ml-4 flex min-w-[15rem] max-w-md flex-1"><OmniBar /></div>
    </div>
  );
}

/** Dashboard: no back arrow; the brand itself leads back to the front page (Esc does too). */
function DashboardHeader() {
  return (
    <div className="flex min-w-0 flex-1 items-center gap-3">
      <button aria-label="TREZQORA, back to the front page" title="Front page (Esc)" onClick={() => goHome(focusOmni)} className="shrink-0 rounded-lg">
        <TrezqoraLogo />
      </button>
      <span aria-hidden="true" className="h-6 w-px bg-border" />
      <h1 className="truncate text-lg font-bold">Dashboard</h1>
    </div>
  );
}

function ShiftPill() {
  const shift = useApp((s) => s.shift);
  const open = shift && shift !== "error";
  return (
    <span className="pos-pill shrink-0">
      {shift === undefined ? "Shift …" : shift === "error" ? "Shift unknown" : open ? <>Shift <b className="font-mono">#{shift.id}</b></> : "No shift"}
    </span>
  );
}

const initials = (name: string) => name.split(/\s+/).filter(Boolean).slice(0, 2).map((w) => w[0]?.toUpperCase()).join("");

function UserPill({ isOwner }: { isOwner: boolean }) {
  const user = useApp((s) => s.status?.user);
  const pharmacy = useApp((s) => s.profile?.name);
  const [open, setOpen] = useState(false);
  useEscLayer(open, "dropdown", () => setOpen(false));
  const pick = (f: () => void) => () => { setOpen(false); f(); };
  return (
    <div className="relative shrink-0">
      <button aria-expanded={open} aria-label="User menu" onClick={() => setOpen(!open)} className="tz-userpill">
        <span aria-hidden="true" className="tz-avatar">{initials(user?.fullName ?? "")}</span>
        <span className="min-w-0 leading-tight">
          <span className="block truncate"><b>{user?.fullName}</b> <span className="text-muted">Menu</span></span>
          <span className="block truncate text-muted">{pharmacy || user?.role}</span>
        </span>
      </button>
      {open && (
        <div className="absolute right-0 top-full z-30 mt-1 w-52 rounded-2xl border bg-card p-1.5 text-sm shadow-xl">
          <p className="px-3 py-1 text-xs text-muted">Role: {user?.role}</p>
          {isOwner && <button className="block w-full rounded-full px-3 py-1.5 text-left hover:bg-raised" onClick={pick(openOwnerPanel)}>Licence &amp; backup</button>}
          <button className="block w-full rounded-full px-3 py-1.5 text-left hover:bg-raised" onClick={pick(signOut)}>Sign out</button>
        </div>
      )}
    </div>
  );
}
