/**
 * Browser preview only (`npm run dev` without Tauri). Clearly fake data so the screens render; nothing is saved,
 * and none of the Rust rules (permissions, FEFO, chain, PIN) run. Never loaded inside the Tauri app.
 */



const NOT_SAVED = "Browser preview: nothing is saved here. Run the desktop app to post.";

interface FakeMed { id: number; code: string; brand: string; strength: string; formula: string; form: string; pack: string; mrp: number; controlled: boolean; temp: string; barcode: string; ml: number }

const MEDS: FakeMed[] = [
  { id: 1, code: "MED-0001", brand: "DEMO Panadol", strength: "500mg", formula: "Paracetamol (fake)", form: "TABLET", pack: "10x10", mrp: 250, controlled: false, temp: "ROOM_15_25C", barcode: "0000000000001", ml: 0 },
  { id: 2, code: "MED-0002", brand: "DEMO Calpol", strength: "120mg/5ml", formula: "Paracetamol (fake)", form: "SYRUP", pack: "60ml", mrp: 9500, controlled: false, temp: "ROOM_15_25C", barcode: "0000000000002", ml: 60 },
  { id: 3, code: "MED-0003", brand: "DEMO Tramal", strength: "50mg", formula: "Tramadol (fake)", form: "CAPSULE", pack: "1x10", mrp: 1200, controlled: true, temp: "ROOM_15_25C", barcode: "0000000000003", ml: 0 },
  { id: 4, code: "MED-0004", brand: "DEMO Insulin", strength: "100IU", formula: "Insulin (fake)", form: "INJECTION_VIAL", pack: "1 vial", mrp: 185000, controlled: false, temp: "FRIDGE_2_8C", barcode: "0000000000004", ml: 0 },
];

const user = { id: 1, username: "preview", fullName: "Preview Owner (fake)", role: "OWNER", permissions: { pos_sale: true, pos_return: true, tm_grn: true, tm_supplier_return: true, tp_create_po: true, ti_view_stock: true, tf_khata_recovery: true, tx_view_sales: true } };
let locked = false;
let shift: { id: number; cashierId: number; openedAt: string; openingFloatPaisa: number } | null = null;
let invSeq = 1;

const hit = (m: FakeMed) => ({ id: m.id, productCode: m.code, brandName: m.brand, genericFormula: m.formula, strength: m.strength, manufacturer: "DEMO Pharma", dosageForm: m.form, packLabel: m.pack, rackLocation: "DEMO-A1", isControlledDrug: m.controlled, isActive: true });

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
    boot: "READY", error: null, machineId: "PREVIEW-FAKE-MACHINE", vendorKeyConfigured: false, plan: "PREVIEW", licenseState: "PREVIEW",
    licenseDaysLeft: 99, clockState: "OK", postingAllowed: true, user, locked,
  }),
  login: () => user,
  logout: () => undefined,
  lock_session: () => { locked = true; },
  unlock_session: () => { locked = false; },
  tx01_summary: () => ({ heldBills: 0, expiryAlerts: 2, owner: { backups: [{ layer: "LOCAL", status: "OK (fake)", at: nowText(), path: "C:\\DEMO" }], recentEvents: [] } }),
  chain_health: () => ({ ok: true, chainsChecked: 0, rowsChecked: 0, issues: ["Browser preview: no database"] }),
  td_search: (a) => {
    const t = String(a.text ?? "").toLowerCase();
    return MEDS.filter((m) => `${m.brand} ${m.formula} ${m.code} ${m.barcode}`.toLowerCase().includes(t)).map(hit);
  },
  td_get_medicine: (a) => medicine(MEDS.find((m) => m.id === a.id) ?? MEDS[0]),
  td_list_discounts: () => [],
  td_list_kits: () => [],
  td_list_salts: () => [],
  td_import_template: () => "Brand_Name,Generic_Formula\n",
  sup_list: () => [{ id: 1, supplierCode: "SUP-0001", name: "DEMO Distributor (fake)", whatsappPhone: "920000000000", address: "", currentBalancePaisa: 0, isActive: true, entityVersion: 1 }],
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
  pos_dose: () => { throw "Browser preview: the dose calculator runs in the desktop app"; },
  pos_post: (a) => {
    const q = quote(a.input as Parameters<typeof quote>[0]);
    const n = `INV-DEMO-${String(invSeq++).padStart(6, "0")}`;
    return { invoiceId: invSeq, invoiceNumber: n, grandTotalPaisa: q.grandTotalPaisa, roundingDiffPaisa: q.roundingDiffPaisa, qrPayload: `TZQ1|${n}|fake`, createdAt: nowText(), refillsRegistered: 0, refillSkipped: false };
  },
  pos_held_list: () => [],
  pos_line_cancel: () => undefined,
  cust_search: () => [{ id: 1, customerCode: "CUST-0001", name: "DEMO Customer (fake)", phone: "920000000001", cnic: "", creditLimitPaisa: 0, currentBalancePaisa: 0, isActive: true }],
  cret_lookup: () => { throw "Browser preview: no invoices are stored"; },
  // TI01 / TF01 (fake figures only)
  ti_stock: () => MEDS.map((m, i) => ({
    medicineId: m.id, productCode: m.code, label: `${m.brand} ${m.strength}`, packLabel: m.pack, storageTemp: m.temp, coldChain: m.temp === "FRIDGE_2_8C",
    rackLocation: "DEMO-A1", regularEa: 40 + i * 10, focEa: i === 0 ? 10 : 0, totalEa: 50 + i * 10 - (i === 0 ? 0 : 10), boxes: 0, strips: 4 + i, looseEa: 0,
    blockedEa: 0, minStockEa: 20, lowStock: false, costValuePaisa: 10_000 * (i + 1),
  })),
  ti_expiry: () => [{ batchId: 1, medicineId: 1, label: "DEMO Panadol 500mg", batchNumber: "DEMO-B1", expiryDate: "2099-01-31", daysLeft: 25, isFoc: false, batchStatus: "ACTIVE", remainingEa: 30, coldChain: false, costValuePaisa: 3_000 }],
  ti_blocked: () => [],
  ti_dead_stock: () => [{ medicineId: 4, label: "DEMO Insulin 100IU", totalEa: 5, lastSaleAt: null, costValuePaisa: 500_000 }],
  ti_discrepancies: () => [],
  ti_count_list: () => [],
  shift_list: () => [],
  fin_vouchers: () => [],
  fin_statement: (a) => ({
    partyType: a.partyType, partyId: a.partyId, partyName: "DEMO Customer (fake)", closingBalancePaisa: 0, cachedBalancePaisa: 0,
    rows: [{ id: 1, refType: "INVOICE", refNumber: "INV-DEMO-000001", debitPaisa: 50_000, creditPaisa: 0, runningBalancePaisa: 50_000, createdAt: nowText() },
      { id: 2, refType: "CRV", refNumber: "CRV-DEMO-000001", debitPaisa: 0, creditPaisa: 50_000, runningBalancePaisa: 0, createdAt: nowText() }],
  }),
};

export async function mockInvoke(cmd: string, args: Record<string, unknown>): Promise<unknown> {
  const h = handlers[cmd];
  if (!h) throw NOT_SAVED;
  return h(args);
}
