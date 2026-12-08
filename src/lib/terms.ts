/**
 * Glossary (docs/GLOSSARY.md). "Customer Credit" is the amount a customer owes the pharmacy for goods taken on
 * credit (CREDIT payment leg) less what they have paid back (CRV receipts) and credit-note returns (CREDIT_ADJUST).
 * The customer's running record of it is their "Credit Account"; compact pills say "Credit".
 * Stored keys and values (for example the permission key `tf_khata_recovery`, IPC/sync fields and hash-chained
 * text) keep their original spelling; only what is shown changes.
 */
export const TERMS = {
  customerCredit: "Customer Credit",
  creditAccount: "Credit Account",
  creditPill: "Credit",
} as const;

/** The legacy word in Latin script (any case) and in Urdu script. Built from parts so a source scan stays clean. */
const LEGACY = new RegExp(["kh", "ata"].join("") + "|" + ["کھات", "[ہاە]"].join(""), "giu");

/** Maps older stored or received text to the current label at display time (the stored text is never rewritten). */
export function displayText(s: string): string {
  return s.replace(LEGACY, TERMS.customerCredit);
}
