/** Editable front-page wording. Cosmetic only, kept on this computer; storage failures are ignored. */
export interface HomeCopy {
  frontKicker: string; frontLine1: string; frontLine2: string; frontNote: string;
  dashLine1: string; dashLine2: string; dashNote: string;
}

export const DEFAULT_COPY: HomeCopy = {
  frontKicker: "SMARTER PHARMACY, SAFER SALES", frontLine1: "Your pharmacy,", frontLine2: "one click away.",
  frontNote: "Type a code in the box above and press Enter. Example: TS01",
  dashLine1: "Your pharmacy,", dashLine2: "at a glance.", dashNote: "Smarter insights. Better decisions.",
};

const KEY = "trezqora.home.copy";
export const COPY_MAX = 90;

export function loadCopy(): HomeCopy {
  const out = { ...DEFAULT_COPY };
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? "{}") as Record<string, unknown>;
    for (const k of Object.keys(out) as (keyof HomeCopy)[]) {
      const x = v[k];
      if (typeof x === "string" && x.trim()) out[k] = x.slice(0, COPY_MAX);
    }
  } catch { /* broken or unavailable storage: defaults */ }
  return out;
}

export function saveCopy(c: HomeCopy) {
  try { localStorage.setItem(KEY, JSON.stringify(c)); } catch { /* storage unavailable */ }
}

export function resetCopy(): HomeCopy {
  try { localStorage.removeItem(KEY); } catch { /* storage unavailable */ }
  return { ...DEFAULT_COPY };
}
