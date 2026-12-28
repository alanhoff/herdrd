import { defineConfig } from "@playwright/test";
import { resolve } from "node:path";

const mesh=!!process.env.HERDRD_MESH_IMAGE;
const selected=process.argv.some(arg=>/^(?:-g|--grep)(?:=|$)|\.spec\.ts(?::\d+)*$/.test(arg));
export default defineConfig({
  testDir: __dirname,
  grep: mesh || selected ? undefined : /@smoke/,
  testMatch:mesh?"mesh.spec.ts":"*.spec.ts",
  testIgnore:mesh?[]:"mesh.spec.ts",
  workers: 1,
  retries: 0,
  timeout: 90000,
  expect: { timeout: 15000 },
  use: {
    baseURL: process.env.HERDRD_LAB_URL || "https://localhost:37440",
    trace: "off",
    actionTimeout: 10000,
    screenshot: "off",
    viewport: { width: 1366, height: 850 },
    acceptDownloads: true,
  },
  webServer: process.env.HERDRD_LAB_URL ? undefined : {
    command: process.platform === "win32" ? "python3 e2e/lab.py" : "exec python3 e2e/lab.py",
    cwd: resolve(__dirname, ".."),
    url: "https://localhost:37440/dashboard",
    reuseExistingServer: false,
    ignoreHTTPSErrors: true,
    gracefulShutdown: { signal: "SIGTERM", timeout: 30000 },
    timeout: 90000,
  },
  projects: [{ name: "chromium", use: { browserName: "chromium" } }],
});
