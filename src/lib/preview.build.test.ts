// @vitest-environment node
import { mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { afterAll, describe, expect, it } from "vitest";
import { build } from "vite";

const root = resolve(__dirname, "../..");
const dirs: string[] = [];

async function bundleText(tauri: boolean): Promise<{ files: string[]; text: string }> {
  const outDir = mkdtempSync(join(tmpdir(), "tz-dist-"));
  dirs.push(outDir);
  const before = process.env.TAURI_ENV_PLATFORM;
  if (tauri) process.env.TAURI_ENV_PLATFORM = "windows";
  else delete process.env.TAURI_ENV_PLATFORM;
  try {
    await build({ root, configFile: join(root, "vite.config.ts"), logLevel: "silent", build: { outDir, emptyOutDir: true } });
  } finally {
    if (before === undefined) delete process.env.TAURI_ENV_PLATFORM;
    else process.env.TAURI_ENV_PLATFORM = before;
  }
  const files = readdirSync(join(outDir, "assets")).filter((f) => f.endsWith(".js"));
  const text = files.map((f) => readFileSync(join(outDir, "assets", f), "utf8")).join("\n") + readFileSync(join(outDir, "index.html"), "utf8");
  return { files, text };
}

afterAll(() => dirs.forEach((d) => rmSync(d, { recursive: true, force: true })));

describe("production bundle (Tauri CLI build) vs browser preview build", () => {
  it("Tauri build has no mock chunk, no DEMO DATA label and no mock marker", async () => {
    const { files, text } = await bundleText(true);
    expect(files.some((f) => f.startsWith("mock"))).toBe(false);
    for (const marker of ["DEMO DATA", "TREZQORA_DEMO_MOCK_V1", "mockInvoke", "DEMO Fakeamol"]) expect(text).not.toContain(marker);
    expect(text).toContain("__TAURI_INTERNALS__");
  }, 120_000);

  it("preview build carries the mock as a separate lazy chunk with the DEMO DATA label", async () => {
    const { files, text } = await bundleText(false);
    expect(files.some((f) => f.startsWith("mock"))).toBe(true);
    expect(text).toContain("DEMO DATA");
    expect(text).toContain("TREZQORA_DEMO_MOCK_V1");
  }, 120_000);
});
