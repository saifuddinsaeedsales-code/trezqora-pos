import { invoke } from "./invoke";

/** The pharmacy's own identity (app_settings). This, and never the product name, heads customer bills. */
export interface PharmacyProfile {
  name: string; tagline: string; address: string; phone: string; drugLicenseNo: string; ntnStrn: string; footer: string;
}

export const profileApi = {
  get: () => invoke<PharmacyProfile>("shop_profile"),
  set: (ownerPin: string, profile: PharmacyProfile) => invoke<PharmacyProfile>("shop_profile_set", { ownerPin, profile }),
};

/** Same limits as Rust (`tv::set_profile`), shown before posting. The receipt printer prints English letters only. */
export const PROFILE_FIELDS: { key: keyof PharmacyProfile; label: string; max: number }[] = [
  { key: "name", label: "Pharmacy name", max: 80 },
  { key: "tagline", label: "Tagline / branch (optional)", max: 120 },
  { key: "address", label: "Address", max: 200 },
  { key: "phone", label: "Phone / contact", max: 40 },
  { key: "drugLicenseNo", label: "Drug sale licence no.", max: 60 },
  { key: "ntnStrn", label: "NTN / STRN", max: 60 },
  { key: "footer", label: "Bill footer message (optional)", max: 200 },
];

export function profileProblems(p: PharmacyProfile): string[] {
  const out: string[] = [];
  if (!p.name.trim()) out.push("Pharmacy name is required.");
  for (const f of PROFILE_FIELDS) {
    const v = p[f.key].trim();
    if (v.length > f.max) out.push(`${f.label}: at most ${f.max} characters.`);
    if (/[^\x20-\x7e]/.test(v)) out.push(`${f.label}: use English letters, digits and punctuation (one line).`);
  }
  return out;
}
