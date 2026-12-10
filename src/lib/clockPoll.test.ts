import { describe, expect, it } from "vitest";
import type { StatusDto } from "./api";
import { mergeLiveStatus, STATUS_POLL_MS } from "./clockPoll";

const base = {
  boot: "READY", error: null, machineId: "M", vendorKeyConfigured: false, plan: "P", licenseState: "ACTIVE", licenseDaysLeft: 90,
  clockState: "OK", postingAllowed: true, user: { id: 7, username: "c", fullName: "C", role: "CASHIER", permissions: {} }, locked: false,
} as unknown as StatusDto;

describe("M2 live clock status", () => {
  it("shows the WARNING banner state mid-session without touching the signed-in user", () => {
    const merged = mergeLiveStatus(base, { ...base, clockState: "WARNING", user: null });
    expect(merged?.clockState).toBe("WARNING");
    expect(merged?.user).toBe(base.user);
    expect(merged?.postingAllowed).toBe(true);
  });
  it("follows a posting block and a recovery", () => {
    const blocked = mergeLiveStatus(base, { ...base, clockState: "LOCKED", postingAllowed: false });
    expect(blocked).toMatchObject({ clockState: "LOCKED", postingAllowed: false });
    expect(mergeLiveStatus(blocked, base)).toMatchObject({ clockState: "OK", postingAllowed: true });
  });
  it("returns the same object when nothing changed, and ignores a status taken before boot finished", () => {
    expect(mergeLiveStatus(base, { ...base })).toBe(base);
    expect(mergeLiveStatus(null, base)).toBeNull();
    expect(mergeLiveStatus(base, { ...base, boot: "FAILED", clockState: "WARNING" })).toBe(base);
  });
  it("polls about once a minute", () => {
    expect(STATUS_POLL_MS).toBe(60_000);
  });
});
