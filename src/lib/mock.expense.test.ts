import { describe, expect, it } from "vitest";
import { mockInvoke } from "./mock";
import { DRAWER_REFUSAL } from "./tf";

/** M1 in the DEMO preview: it must answer like the core (cashier cash expense needs the Owner PIN; drawer cap for all). */
const FLOAT = 50_000;
const expense = (amountPaisa: number, paymentChannel = "CASH", ownerPin = "") =>
  mockInvoke("fin_post_voucher", { input: { kind: "EXPENSE", partyId: null, expenseCategory: "Tea", paymentChannel, amountPaisa, notes: "", ownerPin } });
const signIn = (username: string, pin: string) => mockInvoke("login", { username, pin });

/** Signs in and makes sure that user has an open shift with the demo float. */
async function as(who: "cashier" | "owner") {
  await signIn(`demo.${who}`, who === "cashier" ? "222222" : "111111");
  if (!(await mockInvoke("shift_current", {}))) await mockInvoke("shift_open", { openingFloatPaisa: FLOAT });
}

// Order matters inside this file (one mock state): the cashier posts no cash expense before the exact-drawer test.
describe("M1 cash expense (preview mock)", () => {
  it("refuses a cashier's cash expense without the Owner PIN", async () => {
    await as("cashier");
    await expect(expense(1_000)).rejects.toMatch(/Owner PIN is required/);
  });
  it("refuses a wrong Owner PIN", async () => {
    await as("cashier");
    await expect(expense(1_000, "CASH", "999999")).rejects.toMatch(/Owner PIN is wrong/);
  });
  it("never checks the drawer before the PIN for a cashier", async () => {
    await as("cashier");
    await expect(expense(10_000_000)).rejects.toMatch(/Owner PIN is required/);
  });
  it("accepts a cashier's cash expense with the Owner PIN, up to exactly the drawer, and refuses one paisa more", async () => {
    await as("cashier");
    await expect(expense(1_000, "CASH", "111111")).resolves.toMatchObject({ amountPaisa: 1_000 });
    await expect(expense(FLOAT - 1_000 + 1, "CASH", "111111")).rejects.toBe(DRAWER_REFUSAL);
    await expect(expense(FLOAT - 1_000, "CASH", "111111")).resolves.toMatchObject({ amountPaisa: FLOAT - 1_000 });
  });
  it("leaves bank expenses unchanged (no PIN, no drawer cap)", async () => {
    await as("cashier");
    await expect(expense(10_000_000, "BANK_ONLINE")).resolves.toMatchObject({ paymentChannel: "BANK_ONLINE" });
  });
  it("posts the Owner's cash expense without a PIN", async () => {
    await as("owner");
    await expect(expense(1_000)).resolves.toMatchObject({ voucherType: "EXPENSE", amountPaisa: 1_000 });
  });
  it("caps the Owner too", async () => {
    await as("owner");
    await expect(expense(10_000_000)).rejects.toBe(DRAWER_REFUSAL);
  });
});
