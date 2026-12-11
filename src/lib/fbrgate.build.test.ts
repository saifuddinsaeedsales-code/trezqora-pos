import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { mockInvoke } from "./mock";
import type { ComplianceView } from "./tv";

/** FBR gate (Owner decision 11 Dec 2026): the preview answers like the core. FBR cannot be switched on (no connector). */
const view = () => mockInvoke("tv_compliance", {}) as Promise<ComplianceView>;
const set = (drap2dEnabled: boolean, fbrPosEnabled: boolean, srbTaxEnabled: boolean) =>
  mockInvoke("tv_compliance_set", { ownerPin: "111111", switches: { drap2dEnabled, fbrPosEnabled, srbTaxEnabled } }) as Promise<ComplianceView>;

describe("FBR switch gate (preview mock)", () => {
  it("says FBR is not available, with a short English reason", async () => {
    const v = await view();
    expect(v.fbrCanEnable).toBe(false);
    expect(v.fbrUnavailableReason).toBe("Not available: this version has no FBR connection.");
  });
  it("refuses turning FBR on and changes nothing", async () => {
    await expect(set(true, true, true)).rejects.toMatch(/FBR cannot be switched on/);
    const v = await view();
    expect(v.switches).toEqual({ drap2dEnabled: false, fbrPosEnabled: false, srbTaxEnabled: false });
  });
  it("still saves the DRAP and SRB switches", async () => {
    const v = await set(true, false, true);
    expect(v.switches).toEqual({ drap2dEnabled: true, fbrPosEnabled: false, srbTaxEnabled: true });
    await set(false, false, false);
  });
  it("TV01 shows the reason instead of an ON button while FBR is off, with no amber", () => {
    const s = readFileSync(new URL("../screens/Tv01.tsx", import.meta.url), "utf8");
    expect(s).toContain("fbrUnavailableReason");
    expect(s).toContain("fbrCanEnable");
    const fbrRow = s.slice(s.indexOf("function fbrSwitch"), s.indexOf("// end fbrSwitch"));
    expect(fbrRow.length).toBeGreaterThan(0);
    expect(fbrRow).not.toMatch(/warn|amber/);
  });
});
