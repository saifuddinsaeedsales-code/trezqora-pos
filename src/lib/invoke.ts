import { invoke as tauriInvoke, type InvokeArgs } from "@tauri-apps/api/core";

/** True inside the Tauri app. `npm run dev` in a plain browser has no `__TAURI_INTERNALS__`. */
export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/**
 * The DEMO DATA preview is active: a preview build AND no Tauri runtime. `vite.config.ts` sets
 * `__TREZQORA_PREVIEW__` to false whenever the Tauri CLI runs the build (it sets `TAURI_ENV_PLATFORM`); then every
 * preview branch is constant-false and the bundler drops it with the `./mock` chunk and the DEMO DATA label.
 */
export function isPreview(): boolean {
  return __TREZQORA_PREVIEW__ && !isTauri();
}

/**
 * Every backend call goes through here. Inside Tauri this is exactly `@tauri-apps/api` `invoke` (production path
 * unchanged). In a plain browser preview build it answers from clearly synthetic DEMO DATA, loaded on demand;
 * nothing is saved and no Rust rule runs.
 */
export async function invoke<T>(cmd: string, args?: InvokeArgs): Promise<T> {
  if (__TREZQORA_PREVIEW__ && !isTauri()) {
    const { mockInvoke } = await import("./mock");
    return mockInvoke(cmd, (args ?? {}) as Record<string, unknown>) as Promise<T>;
  }
  return tauriInvoke<T>(cmd, args);
}
