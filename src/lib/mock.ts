/**
 * Browser preview only (`npm run dev` without Tauri). Clearly synthetic DEMO DATA so the screens render; nothing is
 * saved, and none of the Rust rules (permissions, FEFO, chain, PIN) run. Loaded only through the preview branch of
 * `invoke.ts`; a Tauri production build compiles that branch out, so this module is not in its bundle.
 * Names, codes and numbers are invented: no real patient, licence, phone or CNIC data.
 */

/** Marker checked by tests: must never appear in the Tauri production bundle. */
export const MOCK_MARKER = "TREZQORA_DEMO_MOCK_V1";
/** The visible label shown on every preview page. */
export const DEMO_LABEL = "DEMO DATA";

const NOT_SAVED = "DEMO DATA preview: nothing is saved here. Run the desktop app to post.";

interface FakeMed { id: number; code: string; brand: string; strength: string; formula: string; form: string; pack: string; mrp: number; controlled: boolean; temp: string; barcode: string; ml: number }

const MEDS: FakeMed[] = [
  { id: 1, code: "DEMO-0001", brand: "DEMO Fakeamol", strength: "500mg", formula: "Fakeamol (demo salt)", form: "TABLET", pack: "10x10", mrp: 250, controlled: false, temp: "ROOM_15_25C", barcode: "0000000000001", ml: 0 },
  { id: 2, code: "DEMO-0002", brand: "DEMO Syrupex", strength: "120mg/5ml", formula: "Fakeamol (demo salt)", form: "SYRUP", pack: "60ml", mrp: 9500, controlled: false, temp: "ROOM_15_25C", barcode: "0000000000002", ml: 60 },
  { id: 3, code: "DEMO-0003", brand: "DEMO Controlex", strength: "50mg", formula: "Controlex (demo salt)", form: "CAPSULE", pack: "1x10", mrp: 1200, controlled: true, temp: "ROOM_15_25C", barcode: "0000000000003", ml: 0 },
  { id: 4, code: "DEMO-0004", brand: "DEMO Coldvial", strength: "100IU", formula: "Coldvial (demo salt)", form: "INJECTION_VIAL", pack: "1 vial", mrp: 185000, controlled: false, temp: "FRIDGE_2_8C", barcode: "0000000000004", ml: 0 },
];

const user = { id: 1, username: "demo.owner", fullName: "DEMO Owner", role: "OWNER", permissions: { pos_sale: true, pos_return: true, tm_grn: true, tm_supplier_return: true, tp_create_po: true, ti_view_stock: true, tf_khata_recovery: true, tx_view_sales: true } };
let locked = false;
let shift: { id: number; cashierId: number; openedAt: string; openingFloatPaisa: number } | null = null;
let invSeq = 1;
const compliance = { drap2dEnabled: false, fbrPosEnabled: false, srbTaxEnabled: false };

const shopProfile = { name: "DEMO PHARMACY", tagline: "DEMO branch", address: "DEMO address line", phone: "00000000000", drugLicenseNo: "DEMO-LIC-0000", ntnStrn: "DEMO-NTN-0000", footer: "DEMO footer" };

const hit = (m: FakeMed) => ({ id: m.id, productCode: m.code, brandName: m.brand, genericFormula: m.formula, strength: m.strength, manufacturer: "DEMO Maker", dosageForm: m.form, packLabel: m.pack, rackLocation: "DEMO-A1", isControlledDrug: m.controlled, isActive: true });

const medicine = (m: FakeMed) => ({
  ...hit(m), storageTemp: m.temp, stripsPerBox: 1, eaPerStrip: 10, eaPerBox: 10, mlPerBottle: m.ml, defaultSupplierId: 1, minStockEa: 20, taxBp: 0,
  dedupSignature: "demo", entityVersion: 1, barcodes: [{ id: m.id, barcode: m.barcode, label: "UNIT", packMultiplierEa: 1 }],
});

const nowText = () => new Date().toISOString().slice(0, 19).replace("T", " ");

function quote(input: { lines: { medicineId: number; qtyEa: number; dosePattern: string; durationCode: string }[] }) {
  const lines = input.lines.map((l, i) => {
    const m = MEDS.find((x) => x.id === l.medicineId) ?? MEDS[0];
    const total = m.mrp * l.qtyEa;
    return { lineNo: i + 1, medicineId: m.id, label: `${m.brand} ${m.strength}`, qtyEa: l.qtyEa, grossPaisa: total, discountPaisa: 0, taxPaisa: 0, lineTotalPaisa: total, verifyNeeded: 1, daysSupply: 0, schedule: "", controlled: m.controlled, coldChain: m.temp === "FRIDGE_2_8C" };
  });
  const sub = lines.reduce((a, l) => a + l.lineTotalPaisa, 0);
  const r = sub % 100;
  const rd = r >= 50 ? 100 - r : -r;
  return {
    lines, subtotalPaisa: sub, discountTotalPaisa: 0, taxTotalPaisa: 0, roundingDiffPaisa: rd, grandTotalPaisa: sub + rd,
    needsPatient: lines.some((l) => l.controlled), verifyRequired: false,
    coldChain: lines.filter((l) => l.coldChain).map((l) => l.label), saltAdvisories: [],
  };
}

const handlers: Record<string, (a: Record<string, unknown>) => unknown> = {
  app_status: () => ({
    boot: "READY", error: null, machineId: "DEMO-MACHINE-0000", vendorKeyConfigured: false, plan: "DEMO", licenseState: "DEMO",
    licenseDaysLeft: 99, clockState: "OK", postingAllowed: true, user, locked, counterCode: "C1",
  }),
  login: () => user,
  logout: () => undefined,
  lock_session: () => { locked = true; },
  unlock_session: () => { locked = false; },
  tx01_summary: () => ({ heldBills: 0, expiryAlerts: 2, owner: { backups: [{ layer: "LOCAL", status: "OK (demo)", at: nowText(), path: "C:\\DEMO" }], recentEvents: [] } }),
  chain_health: () => ({ ok: true, chainsChecked: 0, rowsChecked: 0, issues: ["DEMO DATA preview: no database"] }),
  shop_profile: () => ({ ...shopProfile }),
  shop_profile_set: (a) => { Object.assign(shopProfile, a.profile as object); return { ...shopProfile }; },
  td_search: (a) => {
    const t = String(a.text ?? "").toLowerCase();
    return MEDS.filter((m) => `${m.brand} ${m.formula} ${m.code} ${m.barcode}`.toLowerCase().includes(t)).map(hit);
  },
  td_get_medicine: (a) => medicine(MEDS.find((m) => m.id === a.id) ?? MEDS[0]),
  td_list_discounts: () => [],
  td_list_kits: () => [],
  td_list_salts: () => [],
  td_import_template: () => "Brand_Name,Generic_Formula\n",
  sup_list: () => [{ id: 1, supplierCode: "SUP-0001", name: "DEMO Distributor A", whatsappPhone: "00000000000", address: "", currentBalancePaisa: 0, isActive: true, entityVersion: 1 }],
  po_list: () => [],
  po_pending_shares: () => [],
  claims_list: () => [],
  recall_radar: () => [],
  stock_batches: () => [],
  shift_current: () => shift,
  shift_open: (a) => (shift = { id: 1, cashierId: 1, openedAt: nowText(), openingFloatPaisa: Number(a.openingFloatPaisa ?? 0) }),
  pos_scan: (a) => {
    const m = MEDS.find((x) => x.barcode === String(a.code ?? "").trim());
    return m ? [{ medicineId: m.id, qtyEa: 1 }] : [];
  },
  pos_quote: (a) => quote(a.input as Parameters<typeof quote>[0]),
  // Preview only: the real calculator is Rust (dose.rs).
  pos_dose: (a) => {
    const med = MEDS.find((x) => x.id === a.medicineId);
    const liquid = med?.form === "SYRUP" || med?.form === "DROPS";
    const ml = /^(\d+(\.\d)?)ML\s+/.exec(String(a.pattern).trim().toUpperCase());
    if (liquid !== !!ml) throw liquid ? "liquids need the dose in ml, like 5ml 1-1-1" : "ml doses are only for syrups and drops";
    const pattern = String(a.pattern).trim().toUpperCase().slice(ml ? ml[0].length : 0);
    const freq: Record<string, number> = { OD: 1, BD: 2, TDS: 3, QID: 4, Q4H: 6, Q6H: 4, Q8H: 3, Q12H: 2, Q24H: 1 };
    const perDay = freq[pattern] ?? (/^(\d+(\.5)?)(-\d+(\.5)?){1,3}$/.test(pattern) ? pattern.split("-").reduce((t, n) => t + Number(n), 0) : 0);
    const m = /^(\d{1,4})([DWM]?)$/.exec(String(a.duration).trim().toUpperCase());
    const days = m ? Number(m[1]) * (m[2] === "W" ? 7 : m[2] === "M" ? 30 : 1) : 0;
    if (!perDay || !days) throw "DEMO DATA preview: use a dose like 1-0-1 or BD, and days like 5";
    const totalMl = ml ? Math.ceil(Number(ml[1]) * perDay * days) : 0;
    return { daysSupply: days, qtyEa: ml ? Math.ceil(totalMl / (med?.ml || 1)) : Math.ceil(perDay * days), totalMl, scheduleEn: "", scheduleRomanUr: "" };
  },
  pos_post: (a) => {
    const q = quote(a.input as Parameters<typeof quote>[0]);
    const n = `INV-DEMO-${String(invSeq++).padStart(6, "0")}`;
    return { invoiceId: invSeq, invoiceNumber: n, grandTotalPaisa: q.grandTotalPaisa, roundingDiffPaisa: q.roundingDiffPaisa, qrPayload: `TZQ1|${n}|fake`, createdAt: nowText(), refillsRegistered: 0, refillSkipped: false };
  },
  pos_held_list: () => [],
  pos_reprint: (a) => ({
    invoiceNumber: String(a.invoiceNumber), widthChars: 48, qr: "TZQ1|fake",
    lines: ([["DEMO PHARMACY", true, true], ["DEMO address line", false, true], ["*** REPRINT ***", true, true], ["-".repeat(48), false, false],
      [`Invoice ${String(a.invoiceNumber)}`, true, false], ["Cashier: DEMO Owner", false, false], ["-".repeat(48), false, false], ["DEMO Fakeamol 500mg", false, false],
      ["  2 x 2.50".padEnd(44) + "5.00", false, false], ["-".repeat(48), false, false], ["TOTAL PKR".padEnd(44) + "5.00", true, false], ["DEMO footer", false, true]] as const)
      .map(([text, bold, center]) => ({ text, bold, center })),
  }),
  pos_line_cancel: () => undefined,
  cust_search: () => [{ id: 1, customerCode: "CUST-0001", name: "DEMO Customer A", phone: "00000000001", cnic: "", creditLimitPaisa: 0, currentBalancePaisa: 0, isActive: true }],
  cret_lookup: () => { throw "DEMO DATA preview: no invoices are stored"; },
  // TI01 / TF01 (fake figures only)
  ti_stock: () => MEDS.map((m, i) => ({
    medicineId: m.id, productCode: m.code, label: `${m.brand} ${m.strength}`, packLabel: m.pack, storageTemp: m.temp, coldChain: m.temp === "FRIDGE_2_8C",
    rackLocation: "DEMO-A1", regularEa: 40 + i * 10, focEa: i === 0 ? 10 : 0, totalEa: 50 + i * 10 - (i === 0 ? 0 : 10), boxes: 0, strips: 4 + i, looseEa: 0,
    blockedEa: 0, minStockEa: 20, lowStock: false, costValuePaisa: 10_000 * (i + 1),
  })),
  ti_expiry: () => [{ batchId: 1, medicineId: 1, label: "DEMO Fakeamol 500mg", batchNumber: "DEMO-B1", expiryDate: "2099-01-31", daysLeft: 25, isFoc: false, batchStatus: "ACTIVE", remainingEa: 30, coldChain: false, costValuePaisa: 3_000 }],
  ti_blocked: () => [],
  ti_dead_stock: () => [{ medicineId: 4, label: "DEMO Coldvial 100IU", totalEa: 5, lastSaleAt: null, costValuePaisa: 500_000 }],
  ti_discrepancies: () => [],
  ti_count_list: () => [],
  shift_list: () => [],
  fin_vouchers: () => [],
  fin_statement: (a) => ({
    partyType: a.partyType, partyId: a.partyId, partyName: "DEMO Customer A", closingBalancePaisa: 0, cachedBalancePaisa: 0,
    rows: [{ id: 1, refType: "INVOICE", refNumber: "INV-DEMO-000001", debitPaisa: 50_000, creditPaisa: 0, runningBalancePaisa: 50_000, createdAt: nowText() },
      { id: 2, refType: "CRV", refNumber: "CRV-DEMO-000001", debitPaisa: 0, creditPaisa: 50_000, runningBalancePaisa: 0, createdAt: nowText() }],
  }),
  // TV01 (Stage 6), DEMO DATA only
  tv_users: () => [
    { id: 1, username: "demo.owner", fullName: "DEMO Owner", role: "OWNER", permissions: user.permissions, isActive: true, lockedUntil: null, entityVersion: 1 },
    { id: 2, username: "demo.cashier", fullName: "DEMO Cashier A", role: "CASHIER", permissions: { pos_sale: true }, isActive: true, lockedUntil: null, entityVersion: 1 },
  ],
  tv_compliance: () => ({ switches: compliance, fbrPending: compliance.fbrPosEnabled ? 1 : 0, fbrLastError: "", fbrTransportConfigured: false }),
  tv_compliance_set: (a) => { Object.assign(compliance, a.switches as object); return handlers.tv_compliance(a); },
  tv_fbr_queue: () => (compliance.fbrPosEnabled ? [{ id: 1, invoiceNumber: "INV-DEMO-000001", status: "PENDING", attempts: 0, nextAttemptAt: nowText(), lastError: "" }] : []),
  tv_fbr_retry: () => ({ attempted: 0, submitted: 0, stillPending: compliance.fbrPosEnabled ? 1 : 0 }),
  tv_narcotics_report: () => ({ pdfPath: "", rows: [
    { localDate: "2099-01-01", medicine: "DEMO Controlex 50mg", batchNumber: "DEMO-B3", entryType: "RECEIPT", refNumber: "GRN-DEMO-000001", qtyInEa: 100, qtyOutEa: 0, runningBalanceEa: 100, patientName: "", doctorName: "", prescriptionRef: "" },
    { localDate: "2099-01-02", medicine: "DEMO Controlex 50mg", batchNumber: "DEMO-B3", entryType: "SALE", refNumber: "INV-DEMO-000001", qtyInEa: 0, qtyOutEa: 10, runningBalanceEa: 90, patientName: "DEMO Patient A", doctorName: "DEMO Doctor", prescriptionRef: "RX-DEMO-1" },
  ] }),
  tv_recall_report: () => ({ pdfPath: "", rows: [{ recallRef: "RCL-DEMO-1", localDate: "2099-01-03", medicine: "DEMO Fakeamol 500mg", batchNumber: "DEMO-B1", reason: "DEMO recall", stockLeftEa: 30, soldEa: 20, invoices: 2 }] }),
  tv_verify: () => ({ ok: true, chainsChecked: 0, rowsChecked: 0, issues: [] }),
  tv_backups: () => [{ path: "C:\\DEMO\\trezqora_20990101_000000_demo.trezbackup", name: "trezqora_20990101_000000_demo.trezbackup", sizeBytes: 1024, recordedSha: null }],
  tv_restore_check: () => ({ ok: false, restored: false, previousDb: "", checks: [{ name: "read", ok: false, detail: "DEMO DATA preview: no files are read" }] }),
  lan_status: () => ({
    local: { selfCounterId: 1, lanEnabled: false, listenLan: false, lanPort: 47815, isPrimary: true },
    counters: [{ id: 1, counterCode: "C1", counterName: "DEMO Main Counter", isPrimary: true, isActive: true, pairedAt: null, lastSeenAt: nowText() }],
    serverAddress: "127.0.0.1:47815", pairingOpen: false, pairingWrongAttempts: 0, lastSync: null, pendingPush: 0,
  }),
  lan_discover: () => [],
  lan_quarantine: () => [],
};

export async function mockInvoke(cmd: string, args: Record<string, unknown>): Promise<unknown> {
  const h = handlers[cmd];
  if (!h) throw `${NOT_SAVED} [${MOCK_MARKER}]`;
  return h(args);
}
