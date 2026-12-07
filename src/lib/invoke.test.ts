import { afterEach, describe, expect, it, vi } from "vitest";

const tauriInvoke = vi.fn(async (cmd: string, _args?: unknown) => `tauri:${cmd}`);
vi.mock("@tauri-apps/api/core", () => ({ invoke: (cmd: string, args?: unknown) => tauriInvoke(cmd, args) }));

import { invoke, isPreview, isTauri } from "./invoke";

const g = globalThis as { window?: unknown };

afterEach(() => {
  delete g.window;
  tauriInvoke.mockClear();
});

describe("invoke: Tauri branch", () => {
  it("goes straight to @tauri-apps/api invoke when __TAURI_INTERNALS__ exists", async () => {
    g.window = { __TAURI_INTERNALS__: {} };
    expect(isTauri()).toBe(true);
    expect(isPreview()).toBe(false);
    await expect(invoke("app_status")).resolves.toBe("tauri:app_status");
    await expect(invoke("tv_users")).resolves.toBe("tauri:tv_users");
    expect(tauriInvoke).toHaveBeenCalledTimes(2);
  });
});

describe("invoke: browser preview branch (no Tauri runtime)", () => {
  it("answers from synthetic DEMO DATA and never calls Tauri", async () => {
    expect(isTauri()).toBe(false);
    expect(isPreview()).toBe(true);
    const st = await invoke<{ machineId: string; user: { fullName: string } }>("app_status");
    expect(st.machineId).toMatch(/^DEMO-/);
    expect(st.user.fullName).toMatch(/^DEMO /);
    await expect(invoke("something_unknown")).rejects.toMatch(/DEMO DATA preview: nothing is saved/);
    expect(tauriInvoke).not.toHaveBeenCalled();
  });

  it("renders TV01 data for the preview too", async () => {
    const users = await invoke<{ username: string }[]>("tv_users");
    expect(users.map((u) => u.username)).toEqual(["demo.owner", "demo.cashier"]);
    const lan = await invoke<{ serverAddress: string }>("lan_status");
    expect(lan.serverAddress).toBe("127.0.0.1:47815");
  });
});
