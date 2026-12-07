import { invoke as tauriInvoke, type InvokeArgs } from "@tauri-apps/api/core";

/** True inside the Tauri app. `npm run dev` in a plain browser has no `__TAURI_INTERNALS__`. */
export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/**
 * Every backend call goes through here. Inside Tauri this is exactly `@tauri-apps/api` `invoke` (production path
 * unchanged). In a plain browser it answers from a clearly fake in-memory preview so the screens render instead of
 * hanging on "Loading…"; nothing is saved and no Rust rule runs. The mock is a separate lazily loaded chunk.
 */
export async function invoke<T>(cmd: string, args?: InvokeArgs): Promise<T> {
  if (isTauri()) return tauriInvoke<T>(cmd, args);
  const { mockInvoke } = await import("./mock");
  return mockInvoke(cmd, (args ?? {}) as Record<string, unknown>) as Promise<T>;
}
