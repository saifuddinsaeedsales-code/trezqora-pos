import { useState } from "react";
import type { UserDto } from "../lib/api";
import { favorites, toggleFavorite } from "../lib/prefs";
import { BRANCHES, canOpen, findTcode, type TCode } from "../lib/tcodes";
import { openDashboard, openTcode } from "../store/nav";
import { ModuleIcon } from "./moduleIcon";

/** Compact left pane of the front page: Dashboard, favorites, then the six branches. Only the user's own T-Codes appear. */
export default function CommandTree({ user }: { user: UserDto }) {
  const [fav, setFav] = useState(() => favorites(user));
  const [open, setOpen] = useState<Record<string, boolean>>({ "01": true });

  const row = (t: TCode) => {
    const on = fav.includes(t.code);
    return (
      <li key={t.code} className="tree-row flex items-center">
        <button className="flex min-w-0 flex-1 items-center gap-2.5 rounded-lg px-2 py-1.5 text-left hover:bg-sel" onClick={() => openTcode(t.code)}>
          <b className="tree-code">{t.code}</b><span className="min-w-0 text-sm leading-snug">{t.label}</span>
        </button>
        <button
          className={`tree-star rounded-md px-1.5 py-1 hover:bg-sel ${on ? "is-on text-accent" : "text-mute"}`} aria-pressed={on}
          aria-label={`${on ? "Remove" : "Add"} ${t.code} ${on ? "from" : "to"} favorites`} title={on ? "Remove from favorites" : "Add to favorites"}
          onClick={() => setFav(toggleFavorite(user, t.code))}
        >{on ? "★" : "☆"}</button>
      </li>
    );
  };

  return (
    <nav aria-label="Command tree" className="deck-card home-nav flex min-h-0 flex-col">
      <div className="min-h-0 flex-1 overflow-auto p-2">
        <button className="mb-3 flex w-full items-center gap-3 rounded-xl bg-sel px-3 py-2.5 text-left font-bold hover:text-accent" onClick={openDashboard}>
          <svg aria-hidden="true" viewBox="0 0 24 24" className="h-5 w-5 text-accent" fill="none" stroke="currentColor" strokeWidth="2" strokeLinejoin="round"><path d="M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z" /></svg>
          Dashboard
        </button>
        <h3 className="px-2 py-1 text-xs font-bold tracking-wider text-accent">★ FAVORITES</h3>
        <ul className="mb-1">
          {fav.map((c) => findTcode(user, c)).filter((t): t is TCode => t !== null).map(row)}
        </ul>
        {BRANCHES.map((b) => {
          const items = b.items.filter((t) => canOpen(user, t));
          if (!items.length) return null;
          const isOpen = !!open[b.no];
          return (
            <div key={b.no} className="border-t border-edge/30 py-0.5">
              <button className={`flex w-full items-center gap-3 rounded-lg px-2 py-2 text-left text-xs font-bold tracking-wider hover:bg-sel ${isOpen ? "text-accent" : ""}`} aria-expanded={isOpen} onClick={() => setOpen({ ...open, [b.no]: !isOpen })}>
                <ModuleIcon branch={b.no} />
                <span className="min-w-0 flex-1">{b.title}</span>
                <span aria-hidden="true" className="text-mute">{isOpen ? "▾" : "▸"}</span>
              </button>
              {isOpen && <ul className="pb-1">{items.map(row)}</ul>}
            </div>
          );
        })}
      </div>
    </nav>
  );
}
