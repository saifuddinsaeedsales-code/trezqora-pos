/** Command-tree width in rem (it grows with the text), set by dragging its edge; kept on this computer. */
export const NAV_MIN = 14;
export const NAV_MAX = 26;
export const NAV_DEFAULT = 18;
const KEY = "trezqora.nav.width";

export const clampNav = (v: number) => (Number.isFinite(v) ? Math.min(NAV_MAX, Math.max(NAV_MIN, v)) : NAV_DEFAULT);

export function loadNavWidth(): number {
  try {
    const raw = localStorage.getItem(KEY);
    return raw === null ? NAV_DEFAULT : clampNav(Number(raw));
  } catch {
    return NAV_DEFAULT;
  }
}

export function saveNavWidth(v: number) {
  try { localStorage.setItem(KEY, String(clampNav(v))); } catch { /* storage unavailable */ }
}
