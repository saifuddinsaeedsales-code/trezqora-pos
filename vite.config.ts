import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

// The Tauri CLI sets TAURI_ENV_PLATFORM for `beforeBuildCommand` / `beforeDevCommand`. Without it (plain `npm run
// dev` / `npm run build`) the browser preview with DEMO DATA is compiled in; with it, the preview code and the mock
// module are dropped from the bundle.
const preview = !process.env.TAURI_ENV_PLATFORM;

export default defineConfig({
  plugins: [react(), tailwindcss()],
  define: { __TREZQORA_PREVIEW__: JSON.stringify(preview) },
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: { target: "es2022" },
  test: { environment: "node" },
});
