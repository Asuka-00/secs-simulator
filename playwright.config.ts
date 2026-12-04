import { defineConfig } from "@playwright/test";

// UI tests run against the Vite dev server with a mocked Tauri backend (tests/app.ts).
// A port of its own, so `pnpm tauri dev` can stay open.
export default defineConfig({
  testDir: "tests",
  use: {
    baseURL: "http://localhost:1520",
    // the installed Chrome; no browser download needed
    channel: "chrome",
    viewport: { width: 1280, height: 800 },
  },
  webServer: {
    command: "pnpm exec vite --port 1520 --strictPort",
    // a port probe, not a URL: a URL check would go through http_proxy if one is set
    port: 1520,
    reuseExistingServer: true,
  },
});
