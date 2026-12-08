import { describe, expect, it } from "vitest";
import { message } from "./api";
import { DEMO_LABEL, mockInvoke } from "./mock";
import { TERMS, displayText } from "./terms";
import { PERMISSION_KEYS } from "./tv";

/** The retired word, built from parts so this file does not contain it either. */
const OLD = ["kh", "ata"].join("");
const OLD_URDU = "\u06A9\u06BE\u0627\u062A";
/** Stored keys that keep the old spelling on purpose (DB/IPC/sync compatibility). */
const KEPT_KEYS = ["tf_" + OLD + "_recovery"];

describe("Customer Credit terminology (audit fix 4)", () => {
  it("maps old stored text to the new label at display time", () => {
    expect(displayText(`${OLD[0].toUpperCase()}${OLD.slice(1)} recovery (CRV)`)).toBe("Customer Credit recovery (CRV)");
    expect(displayText(`Refund to ${OLD.toUpperCase()}`)).toBe("Refund to Customer Credit");
    expect(displayText(`${OLD_URDU}ہ`)).toBe("Customer Credit");
    expect(displayText("CREDIT_ADJUST 500")).toBe("CREDIT_ADJUST 500");
    expect(message(`needs a registered ${OLD} customer`)).toBe("needs a registered Customer Credit customer");
  });

  it("keeps the permission key and serialized names unchanged", async () => {
    const keys = PERMISSION_KEYS.map(([k]) => k as string);
    expect(keys).toContain(KEPT_KEYS[0]);
    const label = PERMISSION_KEYS.find(([k]) => k === KEPT_KEYS[0])?.[1] ?? "";
    expect(label).toBe("Customer Credit recovery (CRV)");
    const st = (await mockInvoke("app_status", {})) as { user?: { permissions: Record<string, boolean> } } | null;
    if (st?.user) expect(Object.keys(st.user.permissions)).toContain(KEPT_KEYS[0]);
    expect(DEMO_LABEL).toBe("DEMO DATA");
  });

  it("defines the three labels", () => {
    expect(TERMS).toEqual({ customerCredit: "Customer Credit", creditAccount: "Credit Account", creditPill: "Credit" });
  });
});
