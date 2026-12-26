/**
 * Browser preview only (`npm run dev` without Tauri). Clearly synthetic DEMO DATA so the screens can be clicked
 * through end to end. State lives in this module's memory only: a page reload starts again from the seed below.
 * This is NOT the Rust backend: it imitates the main rules (FEFO, tax-inclusive MRP, rupee rounding, credit limit,
 * refund channels, blind closing) so results carry across screens, but the database, hash chain, licence, printer
 * and scanner are not exercised. Loaded only through the preview branch of `invoke.ts`; a Tauri production build
 * compiles that branch out, so this module is not in its bundle.
 * Names, codes and numbers are invented: no real patient, licence, phone or CNIC data.
 */
import { DEMO_ZONES, addDaysTo, resolveDays, shopDate, shopDateTime } from "./shopday";
import { ageBucket, ageFifo } from "./ageing";

/** Marker checked by tests: must never appear in the Tauri production bundle. */
export const MOCK_MARKER = "TREZQORA_DEMO_MOCK_V1";
/** The visible label shown on every preview page. */
export const DEMO_LABEL = "DEMO DATA";

const NOT_SAVED = "DEMO DATA preview: nothing is saved here. Run the desktop app to post.";

type Args = Record<string, unknown>;
const fail = (msg: string): never => { throw msg; };
const nowText = () => new Date().toISOString().slice(0, 19).replace("T", " ");
/** The shop-local calendar day of a stored UTC stamp, and the shop's today (the Settings timezone, like Rust). */
const shopDay = (utc: string) => shopDate(utc, demoSettings.timezone);
const shopNow = () => shopDay(nowText());
const today = () => new Date().toISOString().slice(0, 10);
const pad = (n: number) => String(n).padStart(6, "0");
const halfUp = (num: number, den: number) => Math.floor((2 * num + den) / (2 * den));
const roundingDiff = (p: number) => { const r = ((p % 100) + 100) % 100; return r >= 50 ? 100 - r : 0 - r; }; // 0 - r: never -0
/** Like Rust `money::format_paisa` (no thousands separator), for messages that mirror Rust text. */
const formatPaisa = (p: number) => `${p < 0 ? "-" : ""}${Math.trunc(Math.abs(p) / 100)}.${String(Math.abs(p) % 100).padStart(2, "0")}`;
const money = (p: number) => `${p < 0 ? "-" : ""}${Math.trunc(Math.abs(p) / 100).toLocaleString("en-US")}.${String(Math.abs(p) % 100).padStart(2, "0")}`;
const addDays = (d: number) => new Date(Date.now() + d * 86_400_000).toISOString().slice(0, 10);
const daysLeft = (iso: string) => Math.round((Date.parse(iso) - Date.parse(today())) / 86_400_000);
const seq: Record<string, number> = {};
const next = (k: string) => (seq[k] = (seq[k] ?? 0) + 1);

// ------------------------------------------------------------------ users and session

/** Demo sign-ins: demo.owner / 111111 (also the Owner PIN for approvals), demo.cashier / 222222. */
const OWNER_PERMS = { pos_sale: true, pos_return: true, tm_grn: true, tm_supplier_return: true, tp_create_po: true, ti_view_stock: true, tf_khata_recovery: true, tx_view_sales: true };
const USERS = [
  { id: 1, username: "demo.owner", fullName: "DEMO Owner", role: "OWNER", pin: "111111", permissions: OWNER_PERMS as Record<string, boolean> },
  { id: 2, username: "demo.cashier", fullName: "DEMO Cashier A", role: "CASHIER", pin: "222222", permissions: { pos_sale: true } as Record<string, boolean> },
];
const OWNER_PIN = "111111";
let current: (typeof USERS)[number] | null = USERS[0];
let locked = false;
const pub = (u: (typeof USERS)[number]) => ({ id: u.id, username: u.username, fullName: u.fullName, role: u.role, permissions: u.permissions });
const me = () => current ?? fail("Not signed in");
const isOwner = () => me().role === "OWNER";
const need = (...flags: string[]) => { const u = me(); if (u.role !== "OWNER" && !flags.some((f) => u.permissions[f])) fail(`needs the ${flags.join(" or ")} permission`); };
const ownerOnly = () => { if (!isOwner()) fail("Owner only"); };
const checkPin = (pin: unknown) => { if (String(pin ?? "") !== OWNER_PIN) fail("Owner PIN is wrong (demo Owner PIN is 111111)"); };

// ------------------------------------------------------------------ medicines

interface Med {
  id: number; productCode: string; brandName: string; genericFormula: string; strength: string; manufacturer: string; dosageForm: string;
  storageTemp: string; packLabel: string; stripsPerBox: number; eaPerStrip: number; mlPerBottle: number; rackLocation: string;
  defaultSupplierId: number | null; minStockEa: number; taxBp: number; isControlledDrug: boolean; isActive: boolean; entityVersion: number;
  barcodes: { id: number; barcode: string; label: string; packMultiplierEa: number }[];
}
const medSeed = (id: number, brandName: string, strength: string, genericFormula: string, dosageForm: string, packLabel: string, storageTemp: string, isControlledDrug: boolean, mlPerBottle: number, taxBp: number): Med => ({
  id, productCode: `DEMO-${String(id).padStart(4, "0")}`, brandName, genericFormula, strength, manufacturer: "DEMO Maker", dosageForm, storageTemp, packLabel,
  stripsPerBox: 1, eaPerStrip: 10, mlPerBottle, rackLocation: "DEMO-A1", defaultSupplierId: 1, minStockEa: 20, taxBp, isControlledDrug, isActive: true, entityVersion: 1,
  barcodes: [{ id, barcode: `000000000000${id}`, label: "UNIT", packMultiplierEa: 1 }],
});
const MEDS: Med[] = [
  medSeed(1, "DEMO Fakeamol", "500mg", "Fakeamol (demo salt)", "TABLET", "1x10", "ROOM_15_25C", false, 0, 0),
  medSeed(2, "DEMO Syrupex", "120mg/5ml", "Fakeamol (demo salt)", "SYRUP", "60ml", "ROOM_15_25C", false, 60, 0),
  medSeed(3, "DEMO Controlex", "50mg", "Controlex (demo salt)", "CAPSULE", "1x10", "ROOM_15_25C", true, 0, 0),
  medSeed(4, "DEMO Coldvial", "100IU", "Coldvial (demo salt)", "INJECTION_VIAL", "1 vial", "FRIDGE_2_8C", false, 0, 1700),
];
seq.med = MEDS.length;
seq.barcode = MEDS.length;
const eaPerBox = (m: Med) => m.stripsPerBox * m.eaPerStrip;
const medOf = (id: unknown) => MEDS.find((m) => m.id === Number(id)) ?? fail("medicine not found");
const hit = (m: Med) => ({ id: m.id, productCode: m.productCode, brandName: m.brandName, genericFormula: m.genericFormula, strength: m.strength, manufacturer: m.manufacturer, dosageForm: m.dosageForm, packLabel: m.packLabel, rackLocation: m.rackLocation, isControlledDrug: m.isControlledDrug, isActive: m.isActive });
const medicine = (m: Med) => ({ ...m, eaPerBox: eaPerBox(m), dedupSignature: "demo", barcodes: m.barcodes.map((b) => ({ ...b })) });
const label = (m: Med) => `${m.brandName} ${m.strength}`.trim();

function medInput(a: Args) {
  const i = (a.input ?? {}) as Partial<Med>;
  if (!String(i.brandName ?? "").trim()) fail("Brand name is required");
  if (!String(i.genericFormula ?? "").trim()) fail("Generic formula is required");
  if (!Number.isInteger(i.stripsPerBox) || (i.stripsPerBox ?? 0) < 1 || !Number.isInteger(i.eaPerStrip) || (i.eaPerStrip ?? 0) < 1) fail("pack size must be whole numbers of at least 1");
  return i;
}
function addBarcode(m: Med, code: string, lbl: string) {
  const c = code.trim();
  if (!c) fail("barcode is empty");
  if (MEDS.some((x) => x.barcodes.some((b) => b.barcode === c))) fail(`barcode ${c} is already used`);
  m.barcodes.push({ id: next("barcode"), barcode: c, label: lbl, packMultiplierEa: lbl === "BOX" ? eaPerBox(m) : lbl === "STRIP" ? m.eaPerStrip : 1 });
}

// ------------------------------------------------------------------ batches (stock)

interface Batch { id: number; medicineId: number; batchNumber: string; expiryDate: string; isFoc: boolean; status: string; initialEa: number; remainingEa: number; costPerEaPaisa: number; mrpPerEaPaisa: number; grnNumber: string; grnId: number }
const BATCHES: Batch[] = [];
const addBatch = (b: Omit<Batch, "id">) => { const x = { ...b, id: next("batch") }; BATCHES.push(x); return x; };
// Opening stock so a sale works at once. Fakeamol has two batches so FEFO is visible (B1 expires first).
addBatch({ medicineId: 1, batchNumber: "DEMO-B1", expiryDate: addDays(25), isFoc: false, status: "ACTIVE", initialEa: 30, remainingEa: 30, costPerEaPaisa: 180, mrpPerEaPaisa: 250, grnNumber: "GRN-OPENING", grnId: 0 });
addBatch({ medicineId: 1, batchNumber: "DEMO-B2", expiryDate: addDays(400), isFoc: false, status: "ACTIVE", initialEa: 100, remainingEa: 100, costPerEaPaisa: 180, mrpPerEaPaisa: 250, grnNumber: "GRN-OPENING", grnId: 0 });
addBatch({ medicineId: 2, batchNumber: "DEMO-S1", expiryDate: addDays(300), isFoc: false, status: "ACTIVE", initialEa: 20, remainingEa: 20, costPerEaPaisa: 7000, mrpPerEaPaisa: 9500, grnNumber: "GRN-OPENING", grnId: 0 });
addBatch({ medicineId: 3, batchNumber: "DEMO-B3", expiryDate: addDays(200), isFoc: false, status: "ACTIVE", initialEa: 100, remainingEa: 100, costPerEaPaisa: 900, mrpPerEaPaisa: 1200, grnNumber: "GRN-OPENING", grnId: 0 });
addBatch({ medicineId: 4, batchNumber: "DEMO-V1", expiryDate: addDays(120), isFoc: false, status: "ACTIVE", initialEa: 5, remainingEa: 5, costPerEaPaisa: 150000, mrpPerEaPaisa: 185000, grnNumber: "GRN-OPENING", grnId: 0 });

/** EA-24: like Rust `pos::sell_from`: today, or with the Owner's near-expiry block ON more than 30 days ahead. */
const sellFrom = () => (demoSettings.blockNearExpirySale ? addDays(31) : today());
const sellable = (medicineId: number) => BATCHES
  .filter((b) => b.medicineId === medicineId && b.status === "ACTIVE" && b.remainingEa > 0 && b.expiryDate >= sellFrom())
  .sort((x, y) => (x.expiryDate < y.expiryDate ? -1 : x.expiryDate > y.expiryDate ? 1 : Number(x.isFoc) - Number(y.isFoc) || x.id - y.id));
const onHand = (medicineId: number) => BATCHES.filter((b) => b.medicineId === medicineId && b.status === "ACTIVE").reduce((a, b) => a + b.remainingEa, 0);

// ------------------------------------------------------------------ POS: quote / post (FEFO, MRP tax-inclusive)

interface SaleLine { medicineId: number; qtyEa: number; dosePattern: string; durationCode: string; verify?: string[] }
interface SaleIn { customerId: number | null; lines: SaleLine[]; payments?: { channel: string; amountPaisa: number }[]; patient?: Record<string, string>; refillPhone?: string; requestId?: string }

function plan(input: SaleIn) {
  const taken = new Map<number, number>();
  return input.lines.map((l, i) => {
    const m = medOf(l.medicineId);
    if (!m.isActive) fail(`Line ${i + 1}: ${label(m)} is inactive`);
    if (!Number.isInteger(l.qtyEa) || l.qtyEa < 1) fail(`Line ${i + 1}: quantity must be at least 1`);
    let left = l.qtyEa;
    const picks: { b: Batch; qty: number }[] = [];
    let available = 0;
    for (const b of sellable(m.id)) {
      const free = b.remainingEa - (taken.get(b.id) ?? 0);
      if (free <= 0) continue;
      available += free;
      if (!left) continue;
      const t = Math.min(free, left);
      picks.push({ b, qty: t });
      taken.set(b.id, (taken.get(b.id) ?? 0) + t);
      left -= t;
    }
    if (left > 0) fail(`Line ${i + 1}: only ${available} EA of ${label(m)} in stock`);
    // MRP is tax-inclusive: the bill adds no tax; the tax inside the price is mrp*bp/(10000+bp).
    const gross = picks.reduce((a, p) => a + p.b.mrpPerEaPaisa * p.qty, 0);
    const taxIncluded = halfUp(gross * m.taxBp, 10_000 + m.taxBp);
    return { m, l, picks, gross, taxIncluded };
  });
}

function quote(input: SaleIn) {
  const p = plan(input);
  const lines = p.map((x, i) => ({
    lineNo: i + 1, medicineId: x.m.id, label: label(x.m), qtyEa: x.l.qtyEa, grossPaisa: x.gross, discountPaisa: 0, taxPaisa: 0, lineTotalPaisa: x.gross,
    verifyNeeded: 0, daysSupply: 0, schedule: "", controlled: x.m.isControlledDrug, coldChain: x.m.storageTemp === "FRIDGE_2_8C" || x.m.storageTemp === "FREEZER_MINUS_20C",
  }));
  const sub = lines.reduce((a, l) => a + l.lineTotalPaisa, 0);
  const rd = roundingDiff(sub);
  return {
    q: { lines, subtotalPaisa: sub, discountTotalPaisa: 0, taxTotalPaisa: 0, roundingDiffPaisa: rd, grandTotalPaisa: sub + rd,
      needsPatient: lines.some((l) => l.controlled), verifyRequired: false, coldChain: lines.filter((l) => l.coldChain).map((l) => l.label), saltAdvisories: [] },
    p,
  };
}

interface Customer { id: number; customerCode: string; name: string; phone: string; cnic: string; creditLimitPaisa: number; currentBalancePaisa: number; isActive: boolean }
const CUSTOMERS: Customer[] = [{ id: 1, customerCode: "CUST-0001", name: "DEMO Customer A", phone: "00000000001", cnic: "", creditLimitPaisa: 5_000_000, currentBalancePaisa: 0, isActive: true }];
seq.cust = 1;
interface Ledger { id: number; partyType: string; partyId: number; refType: string; refNumber: string; debitPaisa: number; creditPaisa: number; createdAt: string }
const LEDGER: Ledger[] = [];
const ledger = (partyType: string, partyId: number, refType: string, refNumber: string, debitPaisa: number, creditPaisa: number) =>
  LEDGER.push({ id: next("ledger"), partyType, partyId, refType, refNumber, debitPaisa, creditPaisa, createdAt: nowText() });

interface Shift { id: number; cashierId: number; openedAt: string; openingFloatPaisa: number; closedAt: string | null; declared: Record<string, number> | null; denominationsJson: string }
const SHIFTS: Shift[] = [];
const openShift = () => SHIFTS.find((s) => s.cashierId === me().id && !s.closedAt) ?? null;
const requireShift = () => openShift() ?? fail("Open your shift in TS01 first");
/** Locks a shift with the declarations (blind: no expected totals in the result). */
function closeShift(s: Shift, input: unknown) {
  const i = input as { denominations: Record<string, number>; declaredCreditPaisa: number; declaredExpensesPaisa: number; declaredCardPaisa: number; declaredBankOnlinePaisa: number };
  for (const k of Object.keys(i.denominations)) if (!DENOMS.includes(Number(k))) fail(`Rs ${k} is not a Pakistani note or coin`);
  const cash = Object.entries(i.denominations).reduce((t, [k, n]) => t + Number(k) * 100 * n, 0);
  s.closedAt = nowText();
  s.declared = { CASH: cash, CREDIT: i.declaredCreditPaisa, EXPENSES: i.declaredExpensesPaisa, CARD: i.declaredCardPaisa, BANK_ONLINE: i.declaredBankOnlinePaisa };
  s.denominationsJson = JSON.stringify(i.denominations);
  return { shiftId: s.id, closedAt: s.closedAt as string, declaredCashPaisa: cash, declaredCreditPaisa: i.declaredCreditPaisa, declaredExpensesPaisa: i.declaredExpensesPaisa, declaredCardPaisa: i.declaredCardPaisa, declaredBankOnlinePaisa: i.declaredBankOnlinePaisa, headHash: "DEMO0000000000000000000000000000", anchorsRecorded: 0 };
}
const shiftView = (s: Shift | null) => (s ? { id: s.id, cashierId: s.cashierId, openedAt: s.openedAt, openingFloatPaisa: s.openingFloatPaisa } : null);

interface InvItem { salesItemId: number; medicineId: number; label: string; soldEa: number; returnedEa: number; lineTotalPaisa: number; refundedPaisa: number; picks: { batchId: number; qty: number }[] }
interface Invoice { invoiceId: number; invoiceNumber: string; createdAt: string; customerId: number | null; customerName: string; paymentMode: string; grandTotalPaisa: number; roundingDiffPaisa: number; items: InvItem[]; payments: { channel: string; amountPaisa: number }[]; shiftId: number; cashier: string; returned: { mode: string; amount: number }[] }
const INVOICES: Invoice[] = [];
interface Return { id: number; number: string; shiftId: number; mode: string; amount: number; createdAt?: string; invoiceNumber?: string }
const RETURNS: Return[] = [];
const HELD: { id: number; holdCode: string; customerId: number | null; cartJson: string; createdAt: string; counter: number }[] = [];

/** CP-30 preview: one open-bill draft per demo user (this page only; it resets on reload like all demo data). */
const DRAFTS = new Map<number, { draft: SaleIn & { cartJson: string }; total: number | null; updatedAt: string }>();
const draftTotal = (d: SaleIn) => { try { return quote({ ...d, payments: [] }).q.grandTotalPaisa; } catch { return null; } };

/** EA-07 parity: request ids already posted in this demo session (Rust keeps them in `sale_post_requests`). */
const POSTED_REQUESTS = new Map<string, string>();
/** The refusal Rust gives for a malformed bill request id, or null when the id is acceptable (or absent). */
const requestIdError = (rid: string): string | null => {
  const t = rid.trim();
  return t && (t.length < 8 || t.length > 64) ? "the bill request id is not valid; reopen the bill" : null;
};

function postSale(a: Args) {
  need("pos_sale");
  const input = a.input as SaleIn;
  const rid = (input.requestId ?? "").trim();
  const bad = requestIdError(rid);
  if (bad) fail(bad);
  const prior = rid ? POSTED_REQUESTS.get(rid) : undefined;
  if (prior) fail(`this bill was already posted as ${prior}; it was not posted again`);
  const shift = requireShift();
  if (!input.lines.length) fail("the bill is empty");
  const { q, p } = quote(input);
  const pays = (input.payments ?? []).filter((x) => x.amountPaisa > 0);
  const paid = pays.reduce((s, x) => s + x.amountPaisa, 0);
  if (paid !== q.grandTotalPaisa) fail(`Payment: payments ${money(paid)} do not equal the total ${money(q.grandTotalPaisa)}`);
  const credit = pays.find((x) => x.channel === "CREDIT")?.amountPaisa ?? 0;
  const cust = input.customerId ? CUSTOMERS.find((c) => c.id === input.customerId) ?? null : null;
  if (credit > 0) {
    if (!cust) fail("Customer: a CREDIT payment needs a registered Customer Credit customer");
    else if (cust.currentBalancePaisa + credit > cust.creditLimitPaisa) fail(`Customer: credit limit ${money(cust.creditLimitPaisa)} would be exceeded`);
  }
  if (q.needsPatient && !(input.patient?.name ?? "").trim()) fail("Patient: a controlled drug needs the patient name, doctor and prescription");
  const n = next("inv");
  const number = `INV-DEMO-${pad(n)}`;
  for (const x of p) for (const pk of x.picks) pk.b.remainingEa -= pk.qty;
  const channels = [...new Set(pays.map((x) => x.channel))];
  const inv: Invoice = {
    invoiceId: n, invoiceNumber: number, createdAt: nowText(), customerId: cust?.id ?? null, customerName: cust?.name ?? "",
    paymentMode: channels.length === 1 ? channels[0] : "SPLIT", grandTotalPaisa: q.grandTotalPaisa, roundingDiffPaisa: q.roundingDiffPaisa,
    items: p.map((x, i) => ({ salesItemId: n * 100 + i + 1, medicineId: x.m.id, label: label(x.m), soldEa: x.l.qtyEa, returnedEa: 0, lineTotalPaisa: x.gross, refundedPaisa: 0, picks: x.picks.map((pk) => ({ batchId: pk.b.id, qty: pk.qty })) })),
    payments: pays, shiftId: shift.id, cashier: me().fullName, returned: [],
  };
  INVOICES.push(inv);
  if (rid) POSTED_REQUESTS.set(rid, number);
  if (credit > 0 && cust) { cust.currentBalancePaisa += credit; ledger("CUSTOMER", cust.id, "INVOICE", number, credit, 0); }
  DRAFTS.delete(me().id);
  return { invoiceId: n, invoiceNumber: number, grandTotalPaisa: q.grandTotalPaisa, roundingDiffPaisa: q.roundingDiffPaisa, qrPayload: `TZQ1|${number}|demo`, createdAt: inv.createdAt, refillsRegistered: 0, refillSkipped: false };
}

function receipt(number: string) {
  const inv = INVOICES.find((i) => i.invoiceNumber === number.trim().toUpperCase()) ?? fail(`invoice ${number} not found`);
  const W = 48;
  const lr = (l: string, r: string) => l.slice(0, W - r.length - 1).padEnd(W - r.length) + r;
  const lines: [string, boolean, boolean][] = [
    ["DEMO PHARMACY", true, true], ["DEMO address line", false, true], ["*** REPRINT (DEMO DATA) ***", true, true], ["-".repeat(W), false, false],
    [`Invoice ${inv.invoiceNumber}`, true, false], [`Date ${shopDateTime(inv.createdAt, demoSettings.timezone)}`, false, false], [`Cashier: ${inv.cashier}`, false, false],
  ];
  if (inv.customerName) lines.push([`Customer: ${inv.customerName}`, false, false]);
  lines.push(["-".repeat(W), false, false]);
  for (const it of inv.items) { lines.push([it.label, false, false]); lines.push([lr(`  ${it.soldEa} x ${money(Math.round(it.lineTotalPaisa / it.soldEa))}`, money(it.lineTotalPaisa)), false, false]); }
  lines.push(["-".repeat(W), false, false]);
  if (inv.roundingDiffPaisa) lines.push([lr("Rounding", money(inv.roundingDiffPaisa)), false, false]);
  lines.push([lr("TOTAL PKR", money(inv.grandTotalPaisa)), true, false]);
  for (const p of inv.payments) lines.push([lr(`  ${p.channel}`, money(p.amountPaisa)), false, false]);
  lines.push(["Prices include sales tax (MRP)", false, true], ["DEMO footer", false, true]);
  return { invoiceNumber: inv.invoiceNumber, widthChars: W, qr: `TZQ1|${inv.invoiceNumber}|demo`, lines: lines.map(([text, bold, center]) => ({ text, bold, center })) };
}

const invView = (inv: Invoice) => ({
  invoiceId: inv.invoiceId, invoiceNumber: inv.invoiceNumber, createdAt: inv.createdAt, customerId: inv.customerId, customerName: inv.customerName,
  paymentMode: inv.paymentMode, grandTotalPaisa: inv.grandTotalPaisa, roundingDiffPaisa: inv.roundingDiffPaisa,
  cashierId: USERS.find((u) => u.fullName === inv.cashier)?.id ?? 0,
  items: inv.items.map(({ picks: _p, ...it }) => it),
});
const findInv = (ref: unknown) => {
  const t = String(ref ?? "").trim().toUpperCase();
  const num = t.startsWith("TZQ1|") ? t.split("|")[1] : t;
  return INVOICES.find((i) => i.invoiceNumber === num) ?? fail(`invoice ${num || "(blank)"} not found`);
};

function postReturn(a: Args) {
  need("pos_sale", "pos_return");
  const shift = requireShift();
  const input = a.input as { invoiceRef: string; lines: { salesItemId: number; returnedEa: number }[]; refundMode: string; ownerPin: string };
  const mode = String(input.refundMode).toUpperCase();
  if (!["CASH", "BANK_ONLINE", "CREDIT_ADJUST"].includes(mode)) fail("refund by CASH, BANK_ONLINE or CREDIT_ADJUST");
  const inv = findInv(input.invoiceRef);
  // F1: same rule as Rust: a non-Owner's CASH refund on their own bill always needs the Owner PIN.
  const ownCash = me().role !== "OWNER" && mode === "CASH" && inv.cashier === me().fullName;
  if (!(me().role !== "OWNER" && me().permissions.pos_return) || ownCash) checkPin(input.ownerPin);
  if (!input.lines.length) fail("choose at least one item to return");
  const planR = input.lines.map((l) => {
    const it = inv.items.find((x) => x.salesItemId === l.salesItemId) ?? fail("item is not on this invoice");
    if (l.returnedEa < 1 || it.returnedEa + l.returnedEa > it.soldEa) fail("return quantity is more than what is left on this line");
    const left = it.lineTotalPaisa - it.refundedPaisa;
    const r = it.returnedEa + l.returnedEa === it.soldEa ? left : Math.min(halfUp(it.lineTotalPaisa * l.returnedEa, it.soldEa), left);
    return { it, n: l.returnedEa, r };
  });
  const full = inv.items.every((it) => it.returnedEa + (planR.find((x) => x.it === it)?.n ?? 0) === it.soldEa);
  const lines = planR.reduce((s, x) => s + x.r, 0);
  const total = full ? Math.max(lines + inv.roundingDiffPaisa, 0) : lines;
  if (mode === "CREDIT_ADJUST" && !inv.customerId) fail("CREDIT_ADJUST needs an invoice with a Customer Credit customer");
  if (inv.paymentMode === "CREDIT" && mode !== "CREDIT_ADJUST") fail("this invoice was sold on Customer Credit: the return goes back to the Credit Account (CREDIT_ADJUST), not cash or bank");
  const leg = (chs: string[]) => inv.payments.filter((p) => chs.includes(p.channel)).reduce((s, p) => s + p.amountPaisa, 0);
  const refunded = (m: string) => inv.returned.filter((r) => r.mode === m).reduce((s, r) => s + r.amount, 0);
  const moneyLeft = leg(["CASH", "CARD", "BANK_ONLINE"]) - refunded("CASH") - refunded("BANK_ONLINE");
  const cap = mode === "CASH" ? Math.min(leg(["CASH"]) - refunded("CASH"), moneyLeft) : mode === "BANK_ONLINE" ? moneyLeft : Infinity;
  if (total > cap) fail(`${mode} refund of ${money(total)} is more than the ${money(Math.max(cap, 0))} received that way and not yet refunded`);
  // Stock goes back to the batches it came from (latest-expiry pick first).
  for (const x of planR) {
    let back = x.n;
    for (const pk of [...x.it.picks].reverse()) {
      if (!back) break;
      const t = Math.min(pk.qty, back);
      const b = BATCHES.find((y) => y.id === pk.batchId);
      if (b) b.remainingEa += t;
      back -= t;
    }
    x.it.returnedEa += x.n;
    x.it.refundedPaisa += x.r;
  }
  inv.returned.push({ mode, amount: total });
  const n = next("ret");
  const number = `RET-INV-DEMO-${pad(n)}`;
  RETURNS.push({ id: n, number, shiftId: shift.id, mode, amount: total, createdAt: nowText(), invoiceNumber: inv.invoiceNumber });
  if (mode === "CREDIT_ADJUST" && inv.customerId) {
    const c = CUSTOMERS.find((x) => x.id === inv.customerId);
    if (c) { c.currentBalancePaisa -= total; ledger("CUSTOMER", c.id, "RETURN", number, 0, total); }
  }
  return { returnId: n, returnNumber: number, invoiceNumber: inv.invoiceNumber, refundAmountPaisa: total, refundMode: mode, fullReturn: full };
}

// ------------------------------------------------------------------ suppliers, POs, GRN

interface Supplier { id: number; supplierCode: string; name: string; whatsappPhone: string; address: string; currentBalancePaisa: number; isActive: boolean; entityVersion: number }
const SUPPLIERS: Supplier[] = [{ id: 1, supplierCode: "SUP-0001", name: "DEMO Distributor A", whatsappPhone: "00000000000", address: "", currentBalancePaisa: 0, isActive: true, entityVersion: 1 }];
seq.sup = 1;
interface PoLine { id: number; medicineId: number; orderedEa: number; expectedFocEa: number; receivedEa: number; receivedFocEa: number; expectedCostPerEaPaisa: number }
interface Po { id: number; poNumber: string; supplierId: number; poType: string; status: string; createdBy: number; approvedBy: number | null; approvedAt: string | null; cancelReason: string; createdAt: string; items: PoLine[] }
const POS: Po[] = [];
const poView = (p: Po) => {
  const items = p.items.map((l) => { const m = medOf(l.medicineId); return { ...l, productCode: m.productCode, brandName: m.brandName, strength: m.strength, storageTemp: m.storageTemp, eaPerBox: eaPerBox(m) }; });
  return { ...p, supplierName: SUPPLIERS.find((s) => s.id === p.supplierId)?.name ?? "?", pdfPath: "", expectedTotalPaisa: items.reduce((a, l) => a + l.orderedEa * l.expectedCostPerEaPaisa, 0), items };
};
function poLines(a: Args) {
  const i = a.input as { supplierId: number; items: Omit<PoLine, "id" | "receivedEa" | "receivedFocEa">[] };
  if (!SUPPLIERS.some((s) => s.id === i.supplierId)) fail("choose a supplier");
  if (!i.items.length) fail("add at least one item");
  for (const l of i.items) { medOf(l.medicineId); if (l.orderedEa < 1) fail("ordered quantity must be at least 1"); }
  return { supplierId: i.supplierId, items: i.items.map((l) => ({ ...l, id: next("poItem"), receivedEa: 0, receivedFocEa: 0 })) };
}
const poOf = (id: unknown) => POS.find((p) => p.id === Number(id)) ?? fail("PO not found");

interface Grn { grnId: number; grnNumber: string; supplierId: number; poNumber: string; createdAt: string; totalCostPaisa: number; batchIds: number[]; supplierInvoiceNo?: string }
const GRNS: Grn[] = [];
function expiryIso(s: string) {
  const t = s.trim();
  let m = /^(\d{2})\/(\d{2}|\d{4})$/.exec(t);
  if (m) { const y = m[2].length === 2 ? 2000 + Number(m[2]) : Number(m[2]); const mo = Number(m[1]); return new Date(Date.UTC(y, mo, 0)).toISOString().slice(0, 10); }
  m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(t);
  return m ? t : fail(`expiry "${s}" is not MM/YY or YYYY-MM-DD`);
}
/** EA-35 parity with `grn::mrp_check`: more than 20 % from the last paid batch MRP is warned, never blocked. */
function mrpWarning(brand: string, mrp: number, last: number): string | null {
  if (mrp <= 0 || last <= 0) return null;
  const diffBp = Math.trunc(((mrp - last) * 10_000) / last);
  if (Math.abs(diffBp) <= 2_000) return null;
  return `${brand}: MRP Rs ${formatPaisa(mrp)} per EA is ${Math.trunc(Math.abs(diffBp) / 100)}% ${diffBp > 0 ? "above" : "below"} the last batch (Rs ${formatPaisa(last)}); check it before posting`;
}
function grnMrpCheck(a: Args) {
  need("tm_grn");
  const out: string[] = [];
  for (const l of (a.lines ?? []) as { medicineId: number; mrpPerEaPaisa: number }[]) {
    const last = [...BATCHES].reverse().find((b) => b.medicineId === l.medicineId && !b.isFoc && b.mrpPerEaPaisa > 0);
    const w = last ? mrpWarning(medOf(l.medicineId).brandName, l.mrpPerEaPaisa, last.mrpPerEaPaisa) : null;
    if (w) out.push(w);
  }
  return out;
}

function grnPost(a: Args) {
  need("tm_grn");
  const i = a.input as { poId: number; supplierInvoiceNo: string; lines: { poItemId: number; batchNumber: string; expiry: string; receivedEa: number; receivedFocEa: number; costPerEaPaisa: number; mrpPerEaPaisa: number }[] };
  const po = poOf(i.poId);
  if (po.status !== "APPROVED_SENT" && po.status !== "PARTIAL") fail(`${po.poNumber} is ${po.status}; only an approved PO can be received`);
  if (!i.lines.length) fail("enter at least one received line");
  // EA-10: like Rust `grn::required_invoice` / `duplicate_invoice` (the Owner PIN accepts a repeat).
  const invoice = String(i.supplierInvoiceNo ?? "").trim();
  if (!invoice) fail("the supplier invoice number is required (type it from the supplier's bill)");
  const earlier = GRNS.find((g) => g.supplierId === po.supplierId && (g.supplierInvoiceNo ?? "").toUpperCase() === invoice.toUpperCase());
  if (earlier) {
    if (!a.invoiceOverridePin) fail(`supplier invoice ${invoice} is already on ${earlier.grnNumber}; check the bill, or the Owner PIN can accept the repeat`);
    checkPin(a.invoiceOverridePin);
  }
  for (const l of i.lines) {
    const pl = po.items.find((x) => x.id === l.poItemId) ?? fail("line is not on this PO");
    const mine = i.lines.filter((x) => x.poItemId === l.poItemId);
    if (pl.receivedEa + mine.reduce((s, x) => s + x.receivedEa, 0) > pl.orderedEa) fail(`${medOf(pl.medicineId).brandName}: more than ordered`);
    if (pl.receivedFocEa + mine.reduce((s, x) => s + x.receivedFocEa, 0) > pl.expectedFocEa) fail(`${medOf(pl.medicineId).brandName}: more FOC than expected on the PO`);
    if (!l.batchNumber.trim()) fail("batch number is required");
    if (l.mrpPerEaPaisa <= 0) fail("MRP is required");
    if (expiryIso(l.expiry) < today()) fail(`batch ${l.batchNumber} is already expired`);
  }
  const n = next("grn");
  const number = `GRN-DEMO-${pad(n)}`;
  const ids: number[] = [];
  const cold: string[] = [];
  let cost = 0;
  for (const l of i.lines) {
    const pl = po.items.find((x) => x.id === l.poItemId) as PoLine;
    const m = medOf(pl.medicineId);
    const exp = expiryIso(l.expiry);
    if (l.receivedEa > 0) ids.push(addBatch({ medicineId: m.id, batchNumber: l.batchNumber.trim(), expiryDate: exp, isFoc: false, status: "ACTIVE", initialEa: l.receivedEa, remainingEa: l.receivedEa, costPerEaPaisa: l.costPerEaPaisa, mrpPerEaPaisa: l.mrpPerEaPaisa, grnNumber: number, grnId: n }).id);
    if (l.receivedFocEa > 0) ids.push(addBatch({ medicineId: m.id, batchNumber: l.batchNumber.trim(), expiryDate: exp, isFoc: true, status: "ACTIVE", initialEa: l.receivedFocEa, remainingEa: l.receivedFocEa, costPerEaPaisa: 0, mrpPerEaPaisa: l.mrpPerEaPaisa, grnNumber: number, grnId: n }).id);
    pl.receivedEa += l.receivedEa;
    pl.receivedFocEa += l.receivedFocEa;
    cost += l.receivedEa * l.costPerEaPaisa;
    if (m.storageTemp === "FRIDGE_2_8C" || m.storageTemp === "FREEZER_MINUS_20C") cold.push(label(m));
  }
  po.status = po.items.every((l) => l.receivedEa >= l.orderedEa && l.receivedFocEa >= l.expectedFocEa) ? "COMPLETED_LOCKED" : "PARTIAL";
  const sup = SUPPLIERS.find((s) => s.id === po.supplierId);
  if (sup) sup.currentBalancePaisa += cost;
  ledger("SUPPLIER", po.supplierId, "GRN", number, 0, cost);
  GRNS.push({ grnId: n, grnNumber: number, supplierId: po.supplierId, poNumber: po.poNumber, createdAt: nowText(), totalCostPaisa: cost, batchIds: ids, supplierInvoiceNo: invoice });
  return { grnId: n, grnNumber: number, poNumber: po.poNumber, poStatus: po.status, totalCostPaisa: cost, batchIds: ids, coldChainItems: cold };
}
const grnView = (g: Grn) => ({
  grnId: g.grnId, grnNumber: g.grnNumber, supplierId: g.supplierId, supplierName: SUPPLIERS.find((s) => s.id === g.supplierId)?.name ?? "?", poNumber: g.poNumber,
  createdAt: g.createdAt, totalCostPaisa: g.totalCostPaisa,
  batches: BATCHES.filter((b) => g.batchIds.includes(b.id)).map((b) => ({ batchId: b.id, medicineId: b.medicineId, brandName: medOf(b.medicineId).brandName, batchNumber: b.batchNumber, expiryDate: b.expiryDate, isFoc: b.isFoc, batchStatus: b.status, initialEa: b.initialEa, remainingEa: b.remainingEa, costPerEaPaisa: b.costPerEaPaisa })),
});

// ------------------------------------------------------------------ inventory (TI01) and cycle counts

const owner = <T,>(v: T) => (isOwner() ? v : null);
function stockRows(a: Args) {
  need("ti_view_stock");
  const f = (a.filter ?? {}) as { text?: string; coldOnly?: boolean; lowOnly?: boolean };
  const t = String(f.text ?? "").toLowerCase();
  return MEDS.filter((m) => `${m.brandName} ${m.genericFormula} ${m.productCode}`.toLowerCase().includes(t)).map((m) => {
    const bs = BATCHES.filter((b) => b.medicineId === m.id && b.status === "ACTIVE");
    const regular = bs.filter((b) => !b.isFoc).reduce((s, b) => s + b.remainingEa, 0);
    const foc = bs.filter((b) => b.isFoc).reduce((s, b) => s + b.remainingEa, 0);
    const total = regular + foc;
    const box = eaPerBox(m);
    const cold = m.storageTemp === "FRIDGE_2_8C" || m.storageTemp === "FREEZER_MINUS_20C";
    return {
      medicineId: m.id, productCode: m.productCode, label: label(m), packLabel: m.packLabel, storageTemp: m.storageTemp, coldChain: cold, rackLocation: m.rackLocation,
      regularEa: regular, focEa: foc, totalEa: total, boxes: Math.trunc(total / box), strips: Math.trunc((total % box) / m.eaPerStrip), looseEa: (total % box) % m.eaPerStrip,
      blockedEa: 0, minStockEa: m.minStockEa, lowStock: total <= m.minStockEa, costValuePaisa: owner(bs.reduce((s, b) => s + b.remainingEa * b.costPerEaPaisa, 0)),
    };
  }).filter((r) => (!f.coldOnly || r.coldChain) && (!f.lowOnly || r.lowStock));
}
const batchRow = (b: Batch) => ({ batchId: b.id, medicineId: b.medicineId, label: label(medOf(b.medicineId)), batchNumber: b.batchNumber, expiryDate: b.expiryDate, daysLeft: daysLeft(b.expiryDate), isFoc: b.isFoc, batchStatus: b.status, remainingEa: b.remainingEa, coldChain: medOf(b.medicineId).storageTemp === "FRIDGE_2_8C", costValuePaisa: owner(b.remainingEa * b.costPerEaPaisa) });

interface CountItem { itemId: number; batchId: number; physical: number | null; system: number | null }
interface Count { id: number; countNumber: string; status: string; countedBy: number; approvedByOwnerId: number | null; createdAt: string; completedAt: string | null; items: CountItem[] }
const COUNTS: Count[] = [];
const countOf = (id: unknown) => COUNTS.find((c) => c.id === Number(id)) ?? fail("count not found");
const countView = (c: Count) => ({
  id: c.id, countNumber: c.countNumber, status: c.status, countedBy: c.countedBy, approvedByOwnerId: c.approvedByOwnerId, createdAt: c.createdAt, completedAt: c.completedAt,
  lines: c.items.map((it) => {
    const b = BATCHES.find((x) => x.id === it.batchId) as Batch;
    const sys = c.status === "IN_PROGRESS" ? b.remainingEa : it.system;
    return { itemId: it.itemId, batchId: b.id, medicineId: b.medicineId, label: label(medOf(b.medicineId)), batchNumber: b.batchNumber, expiryDate: b.expiryDate, isFoc: b.isFoc, physicalCountedEa: it.physical, systemEa: owner(sys), varianceEa: owner(it.physical === null || sys === null ? null : it.physical - sys) };
  }),
});

// ------------------------------------------------------------------ finance (TF01)

interface Voucher { id: number; voucherNumber: string; voucherType: string; partyId: number | null; partyName: string; expenseCategory: string; paymentChannel: string; amountPaisa: number; notes: string; shiftId: number | null; createdAt: string }
const VOUCHERS: Voucher[] = [];
const DENOMS = [5000, 1000, 500, 100, 50, 20, 10, 5, 2, 1];

function expected(s: Shift) {
  const inv = INVOICES.filter((i) => i.shiftId === s.id);
  const leg = (ch: string) => inv.reduce((a, i) => a + i.payments.filter((p) => p.channel === ch).reduce((x, p) => x + p.amountPaisa, 0), 0);
  const ref = (m: string) => RETURNS.filter((r) => r.shiftId === s.id && r.mode === m).reduce((a, r) => a + r.amount, 0);
  const vou = (t: string, ch: string) => VOUCHERS.filter((v) => v.shiftId === s.id && v.voucherType === t && v.paymentChannel === ch).reduce((a, v) => a + v.amountPaisa, 0);
  const net = (ch: string) => vou("CRV_CUSTOMER_RECEIPT", ch) - ref(ch) - vou("EXPENSE", ch) - vou("SPV_SUPPLIER_PAYMENT", ch);
  return {
    CASH: s.openingFloatPaisa + leg("CASH") + net("CASH"),
    CREDIT: leg("CREDIT") - ref("CREDIT_ADJUST"),
    EXPENSES: VOUCHERS.filter((v) => v.shiftId === s.id && v.voucherType === "EXPENSE").reduce((a, v) => a + v.amountPaisa, 0),
    CARD: leg("CARD"),
    BANK_ONLINE: leg("BANK_ONLINE") + net("BANK_ONLINE"),
  } as Record<string, number>;
}

// ------------------------------------------------------------------ handlers

const compliance = { drap2dEnabled: false, fbrPosEnabled: false, srbTaxEnabled: false };
const FBR_UNAVAILABLE = "Not available: this version has no FBR connection.";

const shopProfile = { name: "DEMO PHARMACY", tagline: "DEMO branch", address: "DEMO address line", phone: "00000000000", drugLicenseNo: "DEMO-LIC-0000", ntnStrn: "DEMO-NTN-0000", footer: "DEMO footer" };

const demoSettings = {
  hardware: { printerName: "", printerConnection: "USB", printerAddress: "", paperWidthMm: 80 },
  backup: { localDir: "", usbDrive: "", syncFolder: "" },
  fbrPosId: "",
  timezone: "Asia/Karachi",
  supplierReturnPinAbovePaisa: 500_000,
  blockNearExpirySale: false,
};
const demoZones = DEMO_ZONES;
/** The browser preview reaches no folder: a configured USB / synced folder is always "not found" here (like an unplugged drive). */
const demoMissingFolders = () => [
  { layer: "L2_USB", label: "USB folder", dir: demoSettings.backup.usbDrive.trim() },
  { layer: "L3_SYNC_FOLDER", label: "Synced folder", dir: demoSettings.backup.syncFolder.trim() },
].filter((m) => m.dir !== "");
const settingsView = () => ({
  hardware: { ...demoSettings.hardware }, backup: { ...demoSettings.backup }, fbrPosId: demoSettings.fbrPosId, fbrPosEnabled: false, fbrConnected: false,
  counterCode: "C1", timezone: demoSettings.timezone, supportedTimezones: demoZones, defaultBackupDir: "C:\\DEMO\\Backups", dataDir: "C:\\DEMO\\Data",
  supplierReturnPinAbovePaisa: demoSettings.supplierReturnPinAbovePaisa,
  blockNearExpirySale: demoSettings.blockNearExpirySale,
});

const LEGACY_MODULES = ["POS", "INVENTORY", "PURCHASING", "FINANCE", "MULTI_COUNTER", "CONTROLLED_DRUGS", "FBR"];
/** Preview licence profile. Default = a legacy licence (everything on). To try a limited licence in the browser preview, run
 *  localStorage.setItem("tz_preview_modules", "POS,INVENTORY") and reload (remove the key to go back). */
function previewEntitlements() {
  let mods = LEGACY_MODULES, explicit = false;
  try {
    const raw = globalThis.localStorage?.getItem("tz_preview_modules");
    if (raw) { mods = raw.split(",").map((m) => m.trim().toUpperCase()).filter(Boolean); explicit = true; }
  } catch { /* storage unavailable: legacy profile */ }
  return { explicit, mode: "PK", currency: "PKR", taxMode: "INCLUSIVE", timezone: "Asia/Karachi", maxBranches: 1, modules: mods, unknownModules: [] as string[] };
}

const NARCOTICS_DEMO_ROWS = [
  { localDate: "2099-01-01", medicine: "DEMO Controlex 50mg", batchNumber: "DEMO-B3", entryType: "RECEIPT", refNumber: "GRN-DEMO-000001", qtyInEa: 100, qtyOutEa: 0, runningBalanceEa: 100, patientName: "", doctorName: "", prescriptionRef: "" },
  { localDate: "2099-01-02", medicine: "DEMO Controlex 50mg", batchNumber: "DEMO-B3", entryType: "SALE", refNumber: "INV-DEMO-000001", qtyInEa: 0, qtyOutEa: 10, runningBalanceEa: 90, patientName: "DEMO Patient A", doctorName: "DEMO Doctor", prescriptionRef: "RX-DEMO-1" },
];

const handlers: Record<string, (a: Args) => unknown> = {
  app_status: () => ({
    boot: "READY", error: null, machineId: "DEMO-MACHINE-0000", vendorKeyConfigured: false, plan: "DEMO", licenseState: "DEMO",
    licenseDaysLeft: 99, clockState: "OK", postingAllowed: true, user: current ? pub(current) : null, locked: current ? locked : false, counterCode: "C1",
    entitlements: previewEntitlements(),
    shopTimezone: demoSettings.timezone,
    keyProtection: "WINDOWS_USER",
  }),
  login: (a) => {
    const u = USERS.find((x) => x.username === String(a.username ?? "").trim().toLowerCase());
    if (!u || u.pin !== String(a.pin ?? "")) fail("Wrong username or PIN (demo: demo.owner / 111111, demo.cashier / 222222)");
    current = u as (typeof USERS)[number]; locked = false;
    return pub(current);
  },
  logout: () => { current = null; locked = false; },
  lock_session: () => { locked = true; },
  unlock_session: (a) => { if (String(a.pin ?? "") !== me().pin) fail("Wrong PIN"); locked = false; },
  tx01_summary: () => ({
    heldBills: HELD.length, expiryAlerts: BATCHES.filter((b) => b.status === "ACTIVE" && b.remainingEa > 0 && daysLeft(b.expiryDate) <= 30).length,
    owner: isOwner() ? { backups: [{ layer: "LOCAL", status: "OK (demo)", at: nowText(), path: "C:\\DEMO" }], recentEvents: [], pinLockAlerts: [] } : null,
  }),
  pin_lock_alerts_ack: () => { ownerOnly(); return 0; },
  shop_profile: () => ({ ...shopProfile }),
  shop_profile_set: (a) => { ownerOnly(); checkPin(a.ownerPin); Object.assign(shopProfile, a.profile as object); return { ...shopProfile }; },
  chain_health: () => ({ ok: true, chainsChecked: 0, rowsChecked: 0, issues: ["DEMO DATA preview: no database"] }),

  // TD01
  td_search: (a) => {
    const words = String(a.text ?? "").toLowerCase().split(/\s+/).filter(Boolean);
    return MEDS.filter((m) => (a.includeInactive || m.isActive) && words.every((w) => `${m.brandName} ${m.genericFormula} ${m.productCode} ${m.manufacturer} ${m.barcodes.map((b) => b.barcode).join(" ")}`.toLowerCase().includes(w))).map(hit);
  },
  td_get_medicine: (a) => medicine(medOf(a.id)),
  td_create_medicine: (a) => {
    ownerOnly();
    const i = medInput(a);
    const id = next("med");
    const m: Med = { ...(i as Med), id, productCode: `DEMO-${String(id).padStart(4, "0")}`, isActive: true, entityVersion: 1, barcodes: [], mlPerBottle: i.mlPerBottle ?? 0, defaultSupplierId: i.defaultSupplierId ?? 1 };
    if (MEDS.some((x) => x.brandName.toLowerCase() === m.brandName.toLowerCase() && x.strength.toLowerCase() === m.strength.toLowerCase())) fail("a medicine with this brand and strength already exists");
    for (const b of (a.barcodes ?? []) as { barcode: string; label: string }[]) addBarcode(m, b.barcode, b.label);
    MEDS.push(m);
    return medicine(m);
  },
  td_update_medicine: (a) => {
    ownerOnly();
    const m = medOf(a.id);
    if (Number(a.expectedVersion) !== m.entityVersion) fail("someone else changed this medicine; reopen it");
    Object.assign(m, medInput(a), { id: m.id, productCode: m.productCode, barcodes: m.barcodes, isActive: m.isActive, entityVersion: m.entityVersion + 1 });
    return medicine(m);
  },
  td_set_medicine_active: (a) => { ownerOnly(); const m = medOf(a.id); m.isActive = !!a.active; m.entityVersion++; return medicine(m); },
  td_add_barcode: (a) => { ownerOnly(); const m = medOf(a.medicineId); const b = a.barcode as { barcode: string; label: string }; addBarcode(m, b.barcode, b.label); return medicine(m); },
  td_remove_barcode: (a) => { ownerOnly(); const m = MEDS.find((x) => x.barcodes.some((b) => b.id === Number(a.barcodeId))) ?? fail("barcode not found"); m.barcodes = m.barcodes.filter((b) => b.id !== Number(a.barcodeId)); return medicine(m); },
  td_list_discounts: () => [],
  td_list_kits: () => [],
  td_list_salts: () => [],
  td_import_template: () => "Brand_Name,Generic_Formula\n",

  // TP01 / TM01
  sup_list: (a) => SUPPLIERS.filter((s) => a.includeInactive || s.isActive),
  po_list: (a) => POS.filter((p) => !a.status || p.status === a.status).map(poView).reverse(),
  po_create: (a) => {
    need("tp_create_po");
    const n = next("po");
    const p: Po = { id: n, poNumber: `PO-DEMO-${pad(n)}`, poType: "MANUAL", status: "DRAFT", createdBy: me().id, approvedBy: null, approvedAt: null, cancelReason: "", createdAt: nowText(), ...poLines(a) };
    POS.push(p);
    return poView(p);
  },
  po_update: (a) => { need("tp_create_po"); const p = poOf(a.id); if (p.status !== "DRAFT" && p.status !== "AUTO_DRAFT") fail(`${p.poNumber} is ${p.status}; only a draft can be edited`); Object.assign(p, poLines(a)); return poView(p); },
  po_approve: (a) => { ownerOnly(); checkPin(a.ownerPin); const p = poOf(a.id); if (p.status !== "DRAFT" && p.status !== "AUTO_DRAFT") fail(`${p.poNumber} is ${p.status}`); Object.assign(p, { status: "APPROVED_SENT", approvedBy: me().id, approvedAt: nowText() }); return poView(p); },
  po_cancel: (a) => { const p = poOf(a.id); if (["COMPLETED_LOCKED", "CANCELLED", "PARTIAL"].includes(p.status)) fail(`${p.poNumber} is ${p.status}`); Object.assign(p, { status: "CANCELLED", cancelReason: String(a.reason ?? "") }); return poView(p); },
  po_share: () => fail("DEMO DATA preview: WhatsApp and PDF run in the desktop app"),
  po_pending_shares: () => [],
  grn_post: (a) => grnPost(a),
  grn_mrp_check: (a) => grnMrpCheck(a),
  grn_get: (a) => grnView(GRNS.find((g) => g.grnNumber === String(a.number ?? "").trim().toUpperCase()) ?? fail(`GRN ${String(a.number)} not found`)),
  claims_list: () => [],
  recall_radar: () => [],
  // EA-12: like Rust `returns::hold_batch` / `release_batch` / `release_recall` (Owner, reason, Owner PIN).
  batch_hold: (a) => {
    ownerOnly();
    if (String(a.reason ?? "").trim() === "") fail("a reason is required (up to 300 characters)");
    const b = BATCHES.find((x) => x.id === Number(a.batchId)) ?? fail("batch not found");
    const [from, to] = a.hold ? ["ACTIVE", "QUARANTINE"] : ["QUARANTINE", "ACTIVE"];
    if (b.status !== from) fail(a.hold ? (b.status === "QUARANTINE" ? `batch ${b.batchNumber} is already on hold` : `batch ${b.batchNumber} cannot be put on hold (${b.status})`) : `batch ${b.batchNumber} is not on hold`);
    checkPin(a.ownerPin);
    b.status = to;
    return null;
  },
  recall_release: (a) => {
    ownerOnly();
    if (String(a.reason ?? "").trim() === "") fail("a reason is required (up to 300 characters)");
    fail(`recall ${String(a.recallRef ?? "").trim()} not found (the DEMO has no recalls)`);
  },
  stock_batches: (a) => BATCHES.filter((b) => b.medicineId === Number(a.medicineId) && b.remainingEa > 0).map((b) => ({ batchId: b.id, batchNumber: b.batchNumber, expiryDate: b.expiryDate, isFoc: b.isFoc, batchStatus: b.status, remainingEa: b.remainingEa, costPerEaPaisa: b.costPerEaPaisa, grnNumber: b.grnNumber })),

  // TS01
  shift_current: () => (current ? shiftView(openShift()) : null),
  shift_open: (a) => {
    need("pos_sale", "pos_return");
    if (openShift()) fail("you already have an open shift");
    // EA-08: one drawer, one shift (like Rust `shift::open`).
    const other = SHIFTS.find((x) => !x.closedAt);
    if (other) {
      const name = USERS.find((u) => u.id === other.cashierId)?.fullName ?? "?";
      fail(`${name}'s shift SHIFT-${other.id} is still open on this counter (one drawer, one shift); ${name} closes it first (blind closing), or the Owner closes it for them in TF01 Shift reports`);
    }
    const s: Shift = { id: next("shift"), cashierId: me().id, openedAt: nowText(), openingFloatPaisa: Number(a.openingFloatPaisa ?? 0), closedAt: null, declared: null, denominationsJson: "{}" };
    SHIFTS.push(s);
    return shiftView(s);
  },
  pos_scan: (a) => {
    const code = String(a.code ?? "").trim();
    for (const m of MEDS) { const b = m.barcodes.find((x) => x.barcode === code); if (b && m.isActive) return [{ medicineId: m.id, qtyEa: b.packMultiplierEa }]; }
    return [];
  },
  pos_quote: (a) => quote(a.input as SaleIn).q,
  pos_dose: () => fail("DEMO DATA preview: the dose calculator runs in the desktop app"),
  pos_post: (a) => postSale(a),
  pos_hold: (a) => {
    need("pos_sale");
    const n = next("hold");
    const h = { id: n, holdCode: `HOLD-${String(n).padStart(3, "0")}`, customerId: (a.customerId as number | null) ?? null, cartJson: String(a.cartJson ?? "[]"), createdAt: nowText(), counter: 1 };
    HELD.push(h);
    DRAFTS.delete(me().id);
    return h;
  },
  pos_draft_save: (a) => {
    need("pos_sale");
    const d = a.draft as SaleIn & { cartJson: string };
    if (!d.lines.length) DRAFTS.delete(me().id);
    else DRAFTS.set(me().id, { draft: { customerId: d.customerId ?? null, lines: d.lines, cartJson: String(d.cartJson ?? "") }, total: draftTotal(d), updatedAt: nowText() });
  },
  pos_draft_status: () => {
    need("pos_sale");
    const d = DRAFTS.get(me().id);
    return d ? { status: "OK", updatedAt: d.updatedAt, lines: d.draft.lines.length } : { status: "NONE", updatedAt: "", lines: 0 };
  },
  pos_draft_resume: () => {
    need("pos_sale");
    const d = DRAFTS.get(me().id) ?? fail("no saved bill to resume");
    const now = draftTotal(d.draft);
    const changes = now === d.total ? [] : [now === null ? "the bill cannot be priced as it stands" : `Bill total was ${d.total ?? "-"} paisa, now ${now} paisa`];
    return { draft: d.draft, changes, oldTotalPaisa: d.total, newTotalPaisa: now };
  },
  pos_draft_discard: () => { need("pos_sale"); DRAFTS.delete(me().id); },
  pos_held_list: () => HELD.map(({ counter: _c, ...h }) => h),
  pos_recall: (a) => {
    const i = HELD.findIndex((h) => h.id === Number(a.id));
    if (i < 0) fail("held bill not found (already recalled?)");
    const [h] = HELD.splice(i, 1);
    const { counter: _c, ...rest } = h;
    return rest;
  },
  pos_reprint: (a) => {
    const k = String(a.invoiceNumber ?? "").toUpperCase();
    // F3: same rule as Rust: without tx_view_sales, only the bills of your own open shift.
    const inv = INVOICES.find((i) => i.invoiceNumber === k);
    if (inv && !viewSales() && !(inv.cashier === me().fullName && openShift() !== null && inv.shiftId === openShift()?.id)) fail("you can reprint only the bills of your own open shift; ask the Owner");
    REPRINTS[k] = (REPRINTS[k] ?? 0) + 1;
    return receipt(k);
  },
  pos_line_cancel: () => undefined,
  cust_search: (a) => {
    const t = String(a.text ?? "").toLowerCase();
    return CUSTOMERS.filter((c) => c.isActive && `${c.name} ${c.phone} ${c.customerCode}`.toLowerCase().includes(t));
  },
  cust_create: (a) => {
    const i = a.input as { name: string; phone: string; cnic: string; creditLimitPaisa: number };
    if (!i.name.trim() || !i.phone.trim()) fail("Customer: name and phone are required");
    if (CUSTOMERS.some((c) => c.phone === i.phone.trim())) fail("Customer: this phone is already registered");
    const n = next("cust");
    const c: Customer = { id: n, customerCode: `CUST-${String(n).padStart(4, "0")}`, name: i.name.trim(), phone: i.phone.trim(), cnic: i.cnic, creditLimitPaisa: i.creditLimitPaisa, currentBalancePaisa: 0, isActive: true };
    CUSTOMERS.push(c);
    return c;
  },
  cret_lookup: (a) => { need("pos_sale", "pos_return"); return invView(findInv(a.invoiceRef)); },
  cret_post: (a) => postReturn(a),

  // TI01
  ti_stock: (a) => stockRows(a),
  ti_expiry: (a) => BATCHES.filter((b) => b.status === "ACTIVE" && b.remainingEa > 0 && daysLeft(b.expiryDate) <= Number(a.withinDays ?? 90)).sort((x, y) => (x.expiryDate < y.expiryDate ? -1 : 1)).map(batchRow),
  ti_blocked: () => BATCHES.filter((b) => b.status !== "ACTIVE" && b.remainingEa > 0).map(batchRow),
  ti_dead_stock: () => MEDS.filter((m) => onHand(m.id) > 0 && !INVOICES.some((i) => i.items.some((it) => it.medicineId === m.id))).map((m) => ({ medicineId: m.id, label: label(m), totalEa: onHand(m.id), lastSaleAt: null, costValuePaisa: owner(BATCHES.filter((b) => b.medicineId === m.id).reduce((s, b) => s + b.remainingEa * b.costPerEaPaisa, 0)) })),
  ti_discrepancies: () => [],
  ti_count_list: () => COUNTS.map((c) => ({ id: c.id, countNumber: c.countNumber, status: c.status, lines: c.items.length, counted: c.items.filter((i) => i.physical !== null).length, createdAt: c.createdAt })).reverse(),
  ti_count_start: (a) => {
    need("ti_view_stock");
    const ids = (a.medicineIds ?? []) as number[];
    const bs = BATCHES.filter((b) => ids.includes(b.medicineId) && b.status === "ACTIVE" && b.remainingEa > 0);
    if (!bs.length) fail("no stock batches for the chosen medicines");
    const n = next("count");
    const c: Count = { id: n, countNumber: `CC-DEMO-${pad(n)}`, status: "IN_PROGRESS", countedBy: me().id, approvedByOwnerId: null, createdAt: nowText(), completedAt: null, items: bs.map((b) => ({ itemId: next("countItem"), batchId: b.id, physical: null, system: null })) };
    COUNTS.push(c);
    return countView(c);
  },
  ti_count_get: (a) => countView(countOf(a.id)),
  ti_count_record: (a) => {
    const c = countOf(a.id);
    if (c.status !== "IN_PROGRESS") fail(`${c.countNumber} is ${c.status}`);
    for (const e of (a.entries ?? []) as { itemId: number; physicalEa: number }[]) { const it = c.items.find((x) => x.itemId === e.itemId) ?? fail("line not on this count"); it.physical = e.physicalEa; }
    return countView(c);
  },
  ti_count_refresh: (a) => countView(countOf(a.id)),
  ti_count_approve: (a) => {
    ownerOnly(); checkPin(a.ownerPin);
    const c = countOf(a.id);
    if (c.status !== "IN_PROGRESS") fail(`${c.countNumber} is ${c.status}`);
    if (c.items.some((i) => i.physical === null)) fail("count every line before approving");
    let adj = 0; let net = 0;
    for (const it of c.items) {
      const b = BATCHES.find((x) => x.id === it.batchId) as Batch;
      it.system = b.remainingEa;
      const v = (it.physical as number) - b.remainingEa;
      if (v) { adj++; net += v; b.remainingEa = it.physical as number; }
    }
    Object.assign(c, { status: "APPROVED_LOCKED", approvedByOwnerId: me().id, completedAt: nowText() });
    return { countNumber: c.countNumber, adjustments: adj, netVarianceEa: net };
  },

  // TF01
  shift_close: (a) => closeShift(requireShift(), a.input),
  // EA-09: the Owner closes a cashier's abandoned shift (Owner PIN + reason), like Rust `shift::force_close`.
  shift_force_close: (a) => {
    ownerOnly();
    if (String(a.reason ?? "").trim() === "") fail("enter the reason for closing this shift for the cashier");
    const s = SHIFTS.find((x) => x.id === Number(a.shiftId)) ?? fail("shift not found");
    if (s.closedAt) fail("this shift is already closed");
    if (s.cashierId === me().id) fail("this is your own shift; close it in TF01 Blind closing");
    checkPin(a.ownerPin);
    return closeShift(s, a.input);
  },
  shift_report: (a) => {
    ownerOnly();
    const s = SHIFTS.find((x) => x.id === Number(a.shiftId)) ?? fail("shift not found");
    if (!s.closedAt || !s.declared) fail("This shift is still open");
    const e = expected(s);
    const d = s.declared as Record<string, number>;
    return {
      shiftId: s.id, cashierId: s.cashierId, cashierName: USERS.find((u) => u.id === s.cashierId)?.fullName ?? "?", openedAt: s.openedAt, closedAt: s.closedAt, openingFloatPaisa: s.openingFloatPaisa,
      cashDenominationsJson: s.denominationsJson, rowHash: "DEMO",
      channels: ["CASH", "CREDIT", "EXPENSES", "CARD", "BANK_ONLINE"].map((ch) => ({ channel: ch, declaredPaisa: d[ch], expectedPaisa: e[ch], variancePaisa: d[ch] - e[ch], status: d[ch] < e[ch] ? "SHORT" : d[ch] > e[ch] ? "EXCESS" : "BALANCED" })),
    };
  },
  shift_list: () => SHIFTS.map((s) => ({ id: s.id, counterId: 1, cashierName: USERS.find((u) => u.id === s.cashierId)?.fullName ?? "?", openedAt: s.openedAt, closedAt: s.closedAt, status: s.closedAt ? "CLOSED_LOCKED" : "OPEN" })).reverse(),
  fin_post_voucher: (a) => {
    const i = a.input as { kind: "CRV" | "SPV" | "EXPENSE"; partyId: number | null; expenseCategory: string; paymentChannel: string; amountPaisa: number; notes: string; ownerPin?: string };
    if (!(i.amountPaisa > 0)) fail("amount must be more than zero");
    const s = openShift();
    if (i.paymentChannel === "CASH" && !s) fail("a cash voucher needs your open shift");
    // M1, as in the core: a non-Owner's cash expense needs the Owner PIN (checked first, so the drawer cannot be probed),
    // and no cash expense may take more than the shift's expected cash. The refusal names no amount (blind closing).
    if (i.kind === "EXPENSE" && i.paymentChannel === "CASH" && s) {
      if (!isOwner()) {
        if (!i.ownerPin) fail("Owner PIN is required for a cash expense");
        checkPin(i.ownerPin);
      }
      if (expected(s).CASH - i.amountPaisa < 0) fail("expense is more than the cash in the drawer");
    }
    const type = i.kind === "CRV" ? "CRV_CUSTOMER_RECEIPT" : i.kind === "SPV" ? "SPV_SUPPLIER_PAYMENT" : "EXPENSE";
    const n = next(`v${i.kind}`);
    const number = `${i.kind === "EXPENSE" ? "EXP" : i.kind}-DEMO-${pad(n)}`;
    let partyName = "";
    if (i.kind === "CRV") {
      const c = CUSTOMERS.find((x) => x.id === i.partyId) ?? fail("choose a customer");
      if (i.amountPaisa > c.currentBalancePaisa) fail(`receipt is more than the ${money(c.currentBalancePaisa)} owed`);
      c.currentBalancePaisa -= i.amountPaisa; partyName = c.name; ledger("CUSTOMER", c.id, "CRV", number, 0, i.amountPaisa);
    } else if (i.kind === "SPV") {
      const sp = SUPPLIERS.find((x) => x.id === i.partyId) ?? fail("choose a supplier");
      sp.currentBalancePaisa -= i.amountPaisa; partyName = sp.name; ledger("SUPPLIER", sp.id, "SPV", number, i.amountPaisa, 0);
    }
    const v: Voucher = { id: n, voucherNumber: number, voucherType: type, partyId: i.partyId, partyName, expenseCategory: i.expenseCategory, paymentChannel: i.paymentChannel, amountPaisa: i.amountPaisa, notes: i.notes, shiftId: s?.id ?? null, createdAt: nowText() };
    VOUCHERS.push(v);
    return v;
  },
  fin_vouchers: () => [...VOUCHERS].reverse(),
  fin_statement: (a) => {
    const type = String(a.partyType);
    const id = Number(a.partyId);
    const party = type === "CUSTOMER" ? CUSTOMERS.find((c) => c.id === id) : SUPPLIERS.find((s) => s.id === id);
    if (!party) fail("party not found");
    let run = 0;
    // Customer: debit raises what they owe. Supplier: credit raises what we owe.
    const rows = LEDGER.filter((l) => l.partyType === type && l.partyId === id).map((l) => {
      run += type === "CUSTOMER" ? l.debitPaisa - l.creditPaisa : l.creditPaisa - l.debitPaisa;
      return { id: l.id, refType: l.refType, refNumber: l.refNumber, debitPaisa: l.debitPaisa, creditPaisa: l.creditPaisa, runningBalancePaisa: run, createdAt: l.createdAt };
    });
    return { partyType: type, partyId: id, partyName: party?.name ?? "?", closingBalancePaisa: run, cachedBalancePaisa: party?.currentBalancePaisa ?? 0, rows };
  },

  // TV01 (Stage 6), DEMO DATA only
  tv_users: () => USERS.map((u) => ({ id: u.id, username: u.username, fullName: u.fullName, role: u.role, permissions: u.permissions, isActive: true, lockedUntil: null, entityVersion: 1 })),
  // Like Rust (11 Dec 2026 FBR gate): no FBR connector exists, so OFF to ON is refused; OFF and DRAP/SRB always save.
  tv_compliance: () => ({ switches: compliance, fbrPending: compliance.fbrPosEnabled ? 1 : 0, fbrLastError: "", fbrTransportConfigured: false, fbrCanEnable: false, fbrUnavailableReason: FBR_UNAVAILABLE }),
  tv_compliance_set: (a) => {
    const next = a.switches as typeof compliance;
    if (next.fbrPosEnabled && !compliance.fbrPosEnabled) fail(`FBR cannot be switched on. ${FBR_UNAVAILABLE}`);
    Object.assign(compliance, next);
    return handlers.tv_compliance(a);
  },
  tv_fbr_queue: () => (compliance.fbrPosEnabled ? [{ id: 1, invoiceNumber: "INV-DEMO-000001", status: "PENDING", attempts: 0, nextAttemptAt: nowText(), lastError: "" }] : []),
  tv_fbr_retry: () => ({ attempted: 0, submitted: 0, stillPending: compliance.fbrPosEnabled ? 1 : 0 }),
  tv_narcotics_report: (a) => {
    // Like Rust: blank To = the shop's today, blank From = the first of that month. The demo rows are fixed.
    const { from, to } = resolveDays(String(a.from ?? ""), String(a.to ?? ""), nowText(), demoSettings.timezone, true);
    if (from > to) fail("the start date is after the end date");
    return { pdfPath: "", rows: NARCOTICS_DEMO_ROWS };
  },
  tv_recall_report: () => ({ pdfPath: "", rows: [{ recallRef: "RCL-DEMO-1", localDate: "2099-01-03", medicine: "DEMO Fakeamol 500mg", batchNumber: "DEMO-B1", reason: "DEMO recall", stockLeftEa: 30, soldEa: 20, invoices: 2 }] }),
  tv_verify: () => ({ ok: true, chainsChecked: 0, rowsChecked: 0, issues: [] }),
  tv_backups: () => [{ path: "C:\\DEMO\\trezqora_20990101_000000_demo.trezbackup", name: "trezqora_20990101_000000_demo.trezbackup", sizeBytes: 1024, recordedSha: null }],
  tv_restore_check: () => ({ ok: false, restored: false, previousDb: "", rollbackNeeded: false, dropped: [], checks: [{ name: "read", ok: false, detail: "DEMO DATA preview: no files are read" }] }),
  lan_status: () => ({
    local: { selfCounterId: 1, lanEnabled: false, listenLan: false, lanPort: 47815, isPrimary: true },
    counters: [{ id: 1, counterCode: "C1", counterName: "DEMO Main Counter", isPrimary: true, isActive: true, pairedAt: null, lastSeenAt: nowText() }],
    serverAddress: "127.0.0.1:47815", pairingOpen: false, pairingWrongAttempts: 0, lastSync: null, pendingPush: 0,
  }),
  lan_discover: () => [],
  lan_quarantine: () => [],

  // R0/R1 (DEMO DATA only): Settings, backup status, test print / test backup
  run_backup_now: () => [{ layer: "L2_LOCAL", ok: true, path: "C:\\DEMO\\trezqora_20990101_000000_demo.trezbackup", error: "" },
    ...demoMissingFolders().map((m) => ({ layer: m.layer, ok: false, path: m.dir, error: "folder not found" }))],
  backup_status: () => ({ lastSuccessAt: nowText(), ageMinutes: 5, lastFailureAt: null, lastFailureError: "", failing: false, onlyOnDataDisk: true, missingFolders: demoMissingFolders().map((m) => `${m.label} ${m.dir}`), staleFolders: [], nextSlotAt: null }),
  settings_get: () => { ownerOnly(); return settingsView(); },
  settings_set_hardware: (a) => { ownerOnly(); checkPin(a.ownerPin); demoSettings.hardware = { ...(a.input as typeof demoSettings.hardware) }; return settingsView(); },
  settings_set_backup: (a) => { ownerOnly(); checkPin(a.ownerPin); demoSettings.backup = { ...(a.input as typeof demoSettings.backup) }; return settingsView(); },
  settings_set_timezone: (a) => { ownerOnly(); checkPin(a.ownerPin); if (!demoZones.includes(String(a.timezone))) throw new Error("timezone must be one of the supported IANA names"); demoSettings.timezone = String(a.timezone); return settingsView(); },
  settings_set_supplier_return_limit: (a) => {
    ownerOnly(); checkPin(a.ownerPin);
    const p = Number(a.paisa);
    if (!Number.isSafeInteger(p) || p < 0) fail("the supplier return limit cannot be below 0");
    demoSettings.supplierReturnPinAbovePaisa = p; return settingsView();
  },
  settings_set_near_expiry_block: (a) => { ownerOnly(); checkPin(a.ownerPin); demoSettings.blockNearExpirySale = a.on === true; return settingsView(); },
  settings_set_fbr_pos_id: (a) => { ownerOnly(); checkPin(a.ownerPin); demoSettings.fbrPosId = String(a.id ?? ""); return settingsView(); },
  settings_test_backup: () => { ownerOnly(); return [{ layer: "L2_LOCAL", dir: "C:\\DEMO\\Backups", ok: true, error: "" }, ...demoMissingFolders().map((m) => ({ layer: m.layer, dir: m.dir, ok: false, error: "folder not found" }))]; },
  settings_test_print: () => { ownerOnly(); return "DEMO DATA preview: no printer is contacted"; },
};


// ------------------------------------------------------------------ Capsule Round: reports (TS04, TF04, Dashboard), licence/recovery

const REPRINTS: Record<string, number> = {};
const viewSales = () => isOwner() || !!me().permissions.tx_view_sales;
function demoDay(date: string) {
  const inv = INVOICES.filter((i) => shopDay(i.createdAt) === date);
  const ret = RETURNS.filter((r) => r.createdAt && shopDay(r.createdAt) === date);
  const leg = (c: string) => inv.reduce((a, i) => a + i.payments.filter((p) => p.channel === c).reduce((x, p) => x + p.amountPaisa, 0), 0);
  const sales = inv.reduce((a, i) => a + i.grandTotalPaisa, 0);
  const refunds = ret.reduce((a, r) => a + r.amount, 0);
  const cost = isOwner() ? inv.reduce((a, i) => a + i.items.reduce((x, it) => x + it.picks.reduce((y, pk) => y + pk.qty * (BATCHES.find((b) => b.id === pk.batchId)?.costPerEaPaisa ?? 0), 0), 0), 0) : null;
  return {
    date, bills: inv.length, grossPaisa: sales - inv.reduce((a, i) => a + i.roundingDiffPaisa, 0), discountPaisa: 0, taxPaisa: 0, roundingPaisa: inv.reduce((a, i) => a + i.roundingDiffPaisa, 0), salesPaisa: sales,
    cashPaisa: leg("CASH"), cardPaisa: leg("CARD"), bankOnlinePaisa: leg("BANK_ONLINE"), creditPaisa: leg("CREDIT"), returns: ret.length, returnsPaisa: refunds,
    netPaisa: sales - refunds, costPaisa: cost, focSalesPaisa: isOwner() ? 0 : null, marginPaisa: cost === null ? null : sales - refunds - cost,
  };
}
/** EA-11: one party's ledger bills (rows raising the balance) matched FIFO against the rows lowering it. */
function demoBills(type: string, id: number) {
  const rows = LEDGER.filter((l) => l.partyType === type && l.partyId === id);
  const raise = (l: Ledger) => (type === "SUPPLIER" ? l.creditPaisa : l.debitPaisa);
  const lower = (l: Ledger) => (type === "SUPPLIER" ? l.debitPaisa : l.creditPaisa);
  const bills = rows.filter((l) => raise(l) > 0);
  const [open, unmatched] = ageFifo(bills.map((l) => [raise(l), 0] as const), rows.reduce((x, l) => x + lower(l), 0));
  const day = Date.parse(shopNow());
  return { unmatched, bills: bills.map((l, i) => ({ refType: l.refType, refNumber: l.refNumber, localDate: shopDay(l.createdAt),
    ageDays: Math.max(0, Math.round((day - Date.parse(shopDay(l.createdAt))) / 86_400_000)), amountPaisa: raise(l), openPaisa: open[i] })) };
}
function demoAgeing(type: string) {
  const parties: { id: number; name: string; currentBalancePaisa: number }[] = type === "SUPPLIER" ? SUPPLIERS : CUSTOMERS;
  const rows = parties.map((p) => {
    const m = demoBills(type, p.id);
    const buckets = [0, 0, 0, 0];
    for (const b of m.bills) buckets[ageBucket(b.ageDays)] += b.openPaisa;
    return { partyId: p.id, partyName: p.name, bucketsPaisa: buckets, unmatchedPaisa: m.unmatched, totalPaisa: buckets.reduce((x, y) => x + y, m.unmatched), balancePaisa: p.currentBalancePaisa };
  }).filter((r) => r.totalPaisa !== 0 || r.unmatchedPaisa !== 0 || r.bucketsPaisa.some((b) => b !== 0));
  const sum = (f: (r: (typeof rows)[number]) => number) => rows.reduce((x, r) => x + f(r), 0);
  return { partyType: type, asOf: shopNow(), rows, bucketsPaisa: [0, 1, 2, 3].map((i) => sum((r) => r.bucketsPaisa[i])), unmatchedPaisa: sum((r) => r.unmatchedPaisa), totalPaisa: sum((r) => r.totalPaisa) };
}
Object.assign(handlers, {
  rpt_invoices: (a: Args) => {
    need("pos_sale");
    const f = (a.filter ?? {}) as { text?: string; from?: string; to?: string };
    const t = String(f.text ?? "").trim().toLowerCase();
    // Same rules as Rust: nothing typed = the shop's today (viewers only); a search text still looks through every date.
    const nothing = !f.from && !f.to && !t;
    const from = nothing && viewSales() ? shopNow() : f.from || "0000-01-01";
    const to = f.to || shopNow();
    return INVOICES.filter((i) => viewSales() || (i.cashier === me().fullName && openShift() !== null && i.shiftId === openShift()?.id))
      .filter((i) => !t || i.invoiceNumber.toLowerCase().includes(t) || i.customerName.toLowerCase().includes(t))
      .filter((i) => { const d = shopDay(i.createdAt); return d >= from && d <= to; })
      .slice().reverse().map((i) => ({
        invoiceNumber: i.invoiceNumber, createdAt: i.createdAt, localDate: shopDay(i.createdAt), cashierName: i.cashier, customerName: i.customerName,
        paymentMode: i.paymentMode, grandTotalPaisa: i.grandTotalPaisa, itemsEa: i.items.reduce((x, it) => x + it.soldEa, 0),
        returnedEa: i.items.reduce((x, it) => x + it.returnedEa, 0), reprints: REPRINTS[i.invoiceNumber] ?? 0,
      }));
  },
  rpt_sales: (a: Args) => {
    if (!viewSales()) fail("not allowed: needs the view-sales permission (tx_view_sales)");
    const { from, to } = resolveDays(String(a.from ?? ""), String(a.to ?? ""), nowText(), demoSettings.timezone, false);
    if (from > to) fail("the start date is after the end date");
    const dates = [...new Set([...INVOICES.map((i) => shopDay(i.createdAt)), ...RETURNS.map((r) => (r.createdAt ? shopDay(r.createdAt) : ""))])].filter((d) => d && d >= from && d <= to).sort();
    const days = dates.map(demoDay);
    const total = days.reduce((t, d) => {
      const out: Record<string, unknown> = { ...t };
      for (const [k, v] of Object.entries(d)) if (typeof v === "number") out[k] = ((t as unknown as Record<string, number | null>)[k] ?? 0) + v;
      return out as typeof d;
    }, { ...demoDay("none"), date: `${from}..${to}` });
    return { from, to, days, total, marginVisible: isOwner() };
  },
  rpt_outside_closing: (a: Args) => {
    ownerOnly();
    const { from, to } = resolveDays(String(a.from ?? ""), String(a.to ?? ""), nowText(), demoSettings.timezone, false);
    if (from > to) fail("the start date is after the end date");
    const vouchers = VOUCHERS.filter((v) => v.shiftId === null && shopDay(v.createdAt) >= from && shopDay(v.createdAt) <= to)
      .map((v) => ({ voucherNumber: v.voucherNumber, createdAt: v.createdAt, localDate: shopDay(v.createdAt), voucherType: v.voucherType, paymentChannel: v.paymentChannel, amountPaisa: v.amountPaisa }));
    const dates = [...new Set(vouchers.map((v) => v.localDate))].sort();
    const days = dates.map((date) => { const on = vouchers.filter((v) => v.localDate === date); return { date, count: on.length, totalPaisa: on.reduce((x, v) => x + v.amountPaisa, 0) }; });
    return { from, to, days, vouchers, totalPaisa: vouchers.reduce((x, v) => x + v.amountPaisa, 0) };
  },
  // EA-11: the same FIFO ageing as Rust over the DEMO party ledger (the DEMO keeps no explicit allocations).
  rpt_supplier_ageing: () => { ownerOnly(); return demoAgeing("SUPPLIER"); },
  rpt_customer_ageing: () => { need("tf_khata_recovery"); return demoAgeing("CUSTOMER"); },
  rpt_open_bills: (a: Args) => {
    const type = String(a.partyType);
    if (type === "SUPPLIER") ownerOnly(); else need("tf_khata_recovery");
    const id = Number(a.partyId);
    const party = type === "CUSTOMER" ? CUSTOMERS.find((c) => c.id === id) : SUPPLIERS.find((x) => x.id === id);
    if (!party) fail("party not found");
    const m = demoBills(type, id);
    return { partyType: type, partyId: id, partyName: party?.name ?? "?", asOf: shopNow(), bills: m.bills.filter((b) => b.openPaisa > 0), unmatchedPaisa: m.unmatched,
      totalPaisa: m.bills.reduce((x, b) => x + b.openPaisa, m.unmatched), balancePaisa: party?.currentBalancePaisa ?? 0 };
  },
  rpt_stock_value: () => {
    ownerOnly();
    const day = shopNow();
    const rows = MEDS.map((m) => {
      const list = BATCHES.filter((b) => b.medicineId === m.id && b.remainingEa !== 0);
      const ok = list.filter((b) => b.status === "ACTIVE" && b.expiryDate >= day && b.remainingEa > 0);
      const no = list.filter((b) => !ok.includes(b));
      const sum = (l: Batch[], f: (b: Batch) => number) => l.reduce((x, b) => x + f(b), 0);
      return { medicineId: m.id, productCode: m.productCode, label: label(m), sellableEa: sum(ok, (b) => b.remainingEa), sellableCostPaisa: sum(ok, (b) => b.remainingEa * b.costPerEaPaisa),
        sellableMrpPaisa: sum(ok, (b) => b.remainingEa * b.mrpPerEaPaisa), blockedEa: sum(no, (b) => b.remainingEa), blockedCostPaisa: sum(no, (b) => b.remainingEa * b.costPerEaPaisa), n: list.length };
    }).filter((r) => r.n > 0).map(({ n: _n, ...r }) => r);
    const total = { medicineId: 0, productCode: "", label: "TOTAL", sellableEa: 0, sellableCostPaisa: 0, sellableMrpPaisa: 0, blockedEa: 0, blockedCostPaisa: 0 };
    for (const r of rows) for (const k of ["sellableEa", "sellableCostPaisa", "sellableMrpPaisa", "blockedEa", "blockedCostPaisa"] as const) total[k] += r[k];
    return { asOf: day, rows, total };
  },
  rpt_purchases: (a: Args) => {
    ownerOnly();
    const { from, to } = resolveDays(String(a.from ?? ""), String(a.to ?? ""), nowText(), demoSettings.timezone, true);
    if (from > to) fail("the start date is after the end date");
    const inDays = (utc: string) => { const d = shopDay(utc); return d >= from && d <= to; };
    const grns = GRNS.filter((g) => inDays(g.createdAt)).map((g) => {
      const bs = BATCHES.filter((b) => b.grnId === g.grnId);
      return { grnNumber: g.grnNumber, localDate: shopDay(g.createdAt), supplierName: SUPPLIERS.find((x) => x.id === g.supplierId)?.name ?? "?", supplierInvoiceNo: g.supplierInvoiceNo ?? "",
        paidEa: bs.filter((b) => !b.isFoc).reduce((x, b) => x + b.initialEa, 0), focEa: bs.filter((b) => b.isFoc).reduce((x, b) => x + b.initialEa, 0), costPaisa: g.totalCostPaisa, supplierId: g.supplierId };
    });
    const suppliers = SUPPLIERS.map((x) => ({ supplierId: x.id, supplierName: x.name, grns: grns.filter((g) => g.supplierId === x.id).length,
      costPaisa: grns.filter((g) => g.supplierId === x.id).reduce((t, g) => t + g.costPaisa, 0), creditNotesPaisa: 0 })).filter((x) => x.grns > 0);
    return { from, to, grns: grns.map(({ supplierId: _s, ...g }) => g), suppliers, costPaisa: grns.reduce((t, g) => t + g.costPaisa, 0), creditNotesPaisa: 0 };
  },
  rpt_refills_due: (a: Args) => {
    need("pos_sale");
    const n = Number(a.withinDays);
    if (!Number.isInteger(n) || n < 0 || n > 60) fail("look ahead 0 to 60 days");
    return []; // the DEMO registers no refill reminders
  },
  rpt_dashboard: () => {
    if (!viewSales()) fail("not allowed: needs the view-sales permission (tx_view_sales)");
    const day0 = shopNow();
    const d = demoDay(day0);
    const week = Array.from({ length: 7 }, (_, i) => {
      const date = addDaysTo(day0, i - 6);
      return { date, salesPaisa: demoDay(date).salesPaisa, expensesPaisa: VOUCHERS.filter((v) => v.voucherType === "EXPENSE" && shopDay(v.createdAt) === date).reduce((x, v) => x + v.amountPaisa, 0) };
    });
    return { today: day0, billsToday: d.bills, salesTodayPaisa: d.salesPaisa, paidTodayPaisa: d.cashPaisa + d.cardPaisa + d.bankOnlinePaisa, creditTodayPaisa: d.creditPaisa, returnsTodayPaisa: d.returnsPaisa, week };
  },
  apply_renewal: () => { ownerOnly(); fail("DEMO DATA preview: no vendor key, so no licence can be renewed here."); },
  recovery_challenge: () => ({ machineId: "DEMO-MACHINE-0000", nonce: "DEMO-NONCE-0000" }),
  unlock_clock: () => fail("DEMO DATA preview: the clock is never locked here."),
  reset_owner_pin: () => fail("DEMO DATA preview: a vendor token is needed; none exists here."),
  rehost_installation: () => fail("rehosting is only available when this computer does not match the installation"),
  unlock_key_with_recovery_code: () => fail("the recovery code is only asked for here when this Windows user cannot open the database key"),
  cust_set_limit: (a: Args) => {
    ownerOnly();
    const c = CUSTOMERS.find((x) => x.id === Number(a.id)) ?? fail("customer not found");
    const v = Number(a.limitPaisa);
    if (!Number.isSafeInteger(v) || v < 0) fail("credit limit must be 0 or more");
    c.creditLimitPaisa = v;
    return { ...c };
  },
});

// SAP-grade item 4 (preview only): document flow over the demo invoices, returns, POs and GRNs. Rust is the real rule.
Object.assign(handlers, {
  doc_flow: (a: Args) => {
    const kind = String(a.kind ?? ""), number = String(a.number ?? "").trim();
    type N = { kind: string; number: string; createdAt: string; party: string; amountPaisa: number | null; detail: string; isStart: boolean };
    const nodes: N[] = [], links: { from: string; to: string }[] = [];
    const inv = (i: Invoice, start: boolean): N => ({ kind: "INVOICE", number: i.invoiceNumber, createdAt: i.createdAt, party: i.customerName, amountPaisa: i.grandTotalPaisa, detail: i.paymentMode, isStart: start });
    const ret = (r: Return, start: boolean): N => ({ kind: "CUSTOMER_RETURN", number: r.number, createdAt: r.createdAt ?? "", party: "", amountPaisa: r.amount, detail: r.mode, isStart: start });
    if (kind === "INVOICE" || kind === "CUSTOMER_RETURN") {
      if (!viewSales()) fail("you may not view this document");
      const r0 = kind === "CUSTOMER_RETURN" ? RETURNS.find((r) => r.number === number) ?? fail(`not found: ${kind} ${number}`) : null;
      const i = INVOICES.find((x) => x.invoiceNumber === (r0 ? r0.invoiceNumber : number)) ?? fail(`not found: ${kind} ${number}`);
      nodes.push(inv(i, !r0));
      for (const r of RETURNS.filter((x) => x.invoiceNumber === i.invoiceNumber)) {
        nodes.push(ret(r, r === r0));
        links.push({ from: `INVOICE:${i.invoiceNumber}`, to: `CUSTOMER_RETURN:${r.number}` });
      }
    } else if (kind === "PO" || kind === "GRN") {
      need("tp_create_po", "tm_grn");
      const g0 = kind === "GRN" ? GRNS.find((g) => g.grnNumber === number) ?? fail(`not found: ${kind} ${number}`) : null;
      const p = POS.find((x) => x.poNumber === (g0 ? g0.poNumber : number)) ?? fail(`not found: ${kind} ${number}`);
      const sup = SUPPLIERS.find((x) => x.id === p.supplierId)?.name ?? "";
      nodes.push({ kind: "PO", number: p.poNumber, createdAt: p.createdAt, party: sup, amountPaisa: null, detail: p.status, isStart: !g0 });
      for (const g of GRNS.filter((x) => x.poNumber === p.poNumber)) {
        nodes.push({ kind: "GRN", number: g.grnNumber, createdAt: g.createdAt, party: sup, amountPaisa: g.totalCostPaisa, detail: "", isStart: g === g0 });
        links.push({ from: `PO:${p.poNumber}`, to: `GRN:${g.grnNumber}` });
      }
    } else fail(`not found: ${kind} ${number}`);
    return { nodes, links, hidden: 0, truncated: false };
  },
});

export async function mockInvoke(cmd: string, args: Record<string, unknown>): Promise<unknown> {
  const h = handlers[cmd];
  if (!h) throw `${NOT_SAVED} [${MOCK_MARKER}]`;
  return h(args);
}

/** EA-37: the pure rules the mock re-implements, checked against the same cases as Rust (mock.parity.build.test.ts). */
export const PARITY = { roundingDiff, formatPaisa, mrpWarning, requestIdError };
