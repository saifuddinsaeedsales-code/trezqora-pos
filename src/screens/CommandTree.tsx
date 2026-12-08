import { useState } from "react";
import type { UserDto } from "../lib/api";
import { favorites, toggleFavorite } from "../lib/prefs";
import { BRANCHES, canOpen, findTcode, type TCode } from "../lib/tcodes";
import { openTcode } from "../store/nav";

/** Left pane of the front page: favorites, then the six branches. Only the user's own T-Codes appear. */
export default function CommandTree({ user }: { user: UserDto }) {
  const [fav, setFav] = useState(() => favorites(user));
  const [open, setOpen] = useState<Record<string, boolean>>({ "01": true });

  const row = (t: TCode) => {
    const on = fav.includes(t.code);
    return (
      <li key={t.code} className="flex items-stretch">
        <button className="flex min-w-0 flex-1 items-baseline gap-2 rounded-md px-2 py-1 text-left hover:bg-sel" onClick={() => openTcode(t.code)}>
          <b className="font-mono text-xs text-accent">{t.code}</b><span className="min-w-0 text-sm">{t.label}</span>
        </button>
        <button
          className={`rounded-md px-2 hover:bg-sel ${on ? "text-accent" : "text-mute"}`} aria-pressed={on}
          aria-label={`${on ? "Remove" : "Add"} ${t.code} ${on ? "from" : "to"} favorites`} title={on ? "Remove from favorites" : "Add to favorites"}
          onClick={() => setFav(toggleFavorite(user, t.code))}
        >{on ? "★" : "☆"}</button>
      </li>
    );
  };

  return (
    <nav aria-label="Command tree" className="deck-card flex min-h-0 flex-col">
      <h2 className="deck-title">COMMAND TREE</h2>
      <div className="min-h-0 flex-1 overflow-auto px-1 pb-2">
        <h3 className="px-2 py-1 text-xs font-bold tracking-wider text-accent">★ FAVORITES</h3>
        <ul>
          {fav.length === 0 && <li className="px-2 pb-1 text-xs text-mute">Press ☆ beside a T-Code to pin it here.</li>}
          {fav.map((c) => findTcode(user, c)).filter((t): t is TCode => t !== null).map(row)}
        </ul>
        {BRANCHES.map((b) => {
          const items = b.items.filter((t) => canOpen(user, t));
          if (!items.length) return null;
          const isOpen = !!open[b.no];
          return (
            <div key={b.no} className="border-t border-edge/40">
              <button className="flex w-full items-center gap-2 px-2 py-1.5 text-left text-xs font-bold tracking-wider hover:bg-sel" aria-expanded={isOpen} onClick={() => setOpen({ ...open, [b.no]: !isOpen })}>
                <span aria-hidden="true" className="w-3">{isOpen ? "▾" : "▸"}</span>{b.no} · {b.title}
              </button>
              {isOpen && <ul className="pb-1 pl-2">{items.map(row)}</ul>}
            </div>
          );
        })}
      </div>
    </nav>
  );
}
