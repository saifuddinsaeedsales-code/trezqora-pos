import { useState } from "react";
import type { UserDto } from "../lib/api";
import { favorites, toggleFavorite } from "../lib/prefs";
import { BRANCHES, canOpen, findTcode, type TCode } from "../lib/tcodes";
import { openDashboard, openTcode } from "../store/nav";

/** Compact left pane of the front page: Dashboard, favorites, then the six branches. Only the user's own T-Codes appear. */
export default function CommandTree({ user }: { user: UserDto }) {
  const [fav, setFav] = useState(() => favorites(user));
  const [open, setOpen] = useState<Record<string, boolean>>({ "01": true });

  const row = (t: TCode) => {
    const on = fav.includes(t.code);
    return (
      <li key={t.code} className="tree-row flex items-center gap-1">
        <button className="flex min-w-0 flex-1 items-center gap-2.5 rounded-full px-2 py-1.5 text-left" onClick={() => openTcode(t.code)}>
          <b className="tree-code">{t.code}</b><span className="min-w-0 text-sm leading-snug">{t.label}</span>
        </button>
        <button
          className={`tree-star ${on ? "is-on" : ""}`} aria-pressed={on}
          aria-label={`${on ? "Remove" : "Add"} ${t.code} ${on ? "from" : "to"} favourites`} title={on ? "Remove from favourites" : "Add to favourites"}
          onClick={() => setFav(toggleFavorite(user, t.code))}
        >{on ? "Pinned" : "Pin"}</button>
      </li>
    );
  };

  return (
    <nav aria-label="Command tree" className="home-nav flex min-h-0 flex-col">
      <div className="min-h-0 flex-1 overflow-auto p-3">
        <button className="mb-3 flex w-full items-center rounded-full bg-primary px-4 py-2.5 text-left font-extrabold text-on-primary" onClick={openDashboard}>
          Dashboard
        </button>
        <h3 className="tree-head">FAVOURITES</h3>
        <ul className="mb-1">
          {fav.map((c) => findTcode(user, c)).filter((t): t is TCode => t !== null).map(row)}
          {fav.length === 0 && <li className="px-2 py-1 text-xs text-muted-on-nav">Pin a T-Code to keep it here.</li>}
        </ul>
        {BRANCHES.map((b) => {
          const items = b.items.filter((t) => canOpen(user, t));
          if (!items.length) return null;
          const isOpen = !!open[b.no];
          return (
            <div key={b.no} className="border-t border-white/15 py-0.5">
              <button className="tree-branch flex w-full items-center gap-3 rounded-full px-2 py-2 text-left text-xs font-bold tracking-wider" aria-expanded={isOpen} onClick={() => setOpen({ ...open, [b.no]: !isOpen })}>
                <span className="min-w-0 flex-1">{b.no} · {b.title}</span>
                <span className="text-[0.65rem] font-semibold text-muted-on-nav">{isOpen ? "Hide" : "Show"}</span>
              </button>
              {isOpen && <ul className="pb-1">{items.map(row)}</ul>}
            </div>
          );
        })}
      </div>
    </nav>
  );
}
