import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "./tests",
  fullyParallel: false,
  workers: 1,
  timeout: 15_000,
  use: {
    baseURL: "http://batteryshow.test",
    timezoneId: "UTC",
    viewport: { width: 388, height: 560 },
    deviceScaleFactor: 2,
    launchOptions: { executablePath: process.env.BATTERYSHOW_BROWSER },
  },
});
