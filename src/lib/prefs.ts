import type { UserDto } from "./api";
import { findTcode } from "./tcodes";

/** Favorites and Omni-Bar history: per user, in this browser profile only. Storage failures are ignored. */
export const HISTORY_LIMIT = 10;
const key = (kind: "fav" | "hist", userId: number) => `trezqora.${kind}.${userId}`;

function read(k: string): string[] {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(k) ?? "[]");
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : [];
  } catch {
    return [];
  }
}
function write(k: string, v: string[]) {
  try { localStorage.setItem(k, JSON.stringify(v)); } catch { /* storage unavailable: keep working */ }
}

/** Saved codes the user may still open, without duplicates (a saved TX01 or a revoked right is dropped). */
function visible(user: UserDto, codes: string[]): string[] {
  return [...new Set(codes)].filter((c) => findTcode(user, c) !== null);
}

export const favorites = (user: UserDto) => visible(user, read(key("fav", user.id)));
export const history = (user: UserDto) => visible(user, read(key("hist", user.id))).slice(0, HISTORY_LIMIT);

export function toggleFavorite(user: UserDto, code: string): string[] {
  const now = read(key("fav", user.id));
  write(key("fav", user.id), now.includes(code) ? now.filter((c) => c !== code) : [...now, code]);
  return favorites(user);
}
export function remember(user: UserDto, code: string) {
  write(key("hist", user.id), [code, ...read(key("hist", user.id)).filter((c) => c !== code)].slice(0, HISTORY_LIMIT));
}
