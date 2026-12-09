import { describe, expect, it } from "vitest";
import { DEMO_LABEL, MOCK_MARKER, mockInvoke } from "./mock";

/** Commands the Stage 1-6 screens call while rendering. Each must answer in the preview. */
const SCREEN_CALLS: [string, Record<string, unknown>][] = [
  ["app_status", {}], ["tx01_summary", {}], ["chain_health", {}], ["td_search", { text: "" }], ["td_get_medicine", { id: 1 }],
  ["td_list_discounts", {}], ["td_list_kits", {}], ["td_list_salts", {}], ["sup_list", {}], ["po_list", {}], ["po_pending_shares", {}],
  ["claims_list", {}], ["recall_radar", {}], ["stock_batches", {}], ["shift_current", {}], ["pos_held_list", {}], ["pos_draft_status", {}], ["cust_search", { text: "" }],
  ["ti_stock", {}], ["ti_expiry", {}], ["ti_blocked", {}], ["ti_dead_stock", {}], ["ti_discrepancies", {}], ["ti_count_list", {}],
  ["shift_list", {}], ["fin_vouchers", {}], ["fin_statement", { partyType: "CUSTOMER", partyId: 1 }],
  ["tv_users", {}], ["tv_compliance", {}], ["tv_fbr_queue", {}], ["tv_narcotics_report", {}], ["tv_recall_report", {}], ["tv_verify", {}],
  ["tv_backups", {}], ["lan_status", {}], ["lan_quarantine", {}],
  ["backup_status", {}], ["settings_get", {}], ["settings_test_backup", {}],
];

describe("DEMO DATA mock", () => {
  it("has the visible label and the bundle marker", () => {
    expect(DEMO_LABEL).toBe("DEMO DATA");
    expect(MOCK_MARKER).toBe("TREZQORA_DEMO_MOCK_V1");
  });

  it("answers every call the screens make while rendering", async () => {
    for (const [cmd, args] of SCREEN_CALLS) await expect(mockInvoke(cmd, args), cmd).resolves.not.toBeUndefined();
  });

  it("holds nothing that looks like a real phone, CNIC, licence or brand", async () => {
    const all = JSON.stringify(await Promise.all(SCREEN_CALLS.map(([c, a]) => mockInvoke(c, a))));
    expect(all).not.toMatch(/\b(03\d{9}|92\d{10}|\+92)/); // Pakistani mobile formats
    expect(all).not.toMatch(/\d{5}-\d{7}-\d/); // CNIC format
    expect(all).not.toMatch(/Panadol|Calpol|Tramal|Brufen|Augmentin|Insulin/i);
    const names = (await mockInvoke("td_search", { text: "" })) as { brandName: string }[];
    expect(names.every((m) => m.brandName.startsWith("DEMO "))).toBe(true);
    const users = (await mockInvoke("tv_users", {})) as { fullName: string }[];
    expect(users.every((u) => u.fullName.startsWith("DEMO "))).toBe(true);
  });
});
