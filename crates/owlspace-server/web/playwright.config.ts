import { defineConfig } from "@playwright/test";
import { existsSync } from "node:fs";
import process from "node:process";

const executablePath =
  process.env.OWLSPACE_CHROMIUM ??
  (existsSync("/usr/bin/google-chrome") ? "/usr/bin/google-chrome" : undefined);
export default defineConfig({
  testDir: "./e2e",
  globalSetup: "./e2e/global-setup.ts",
  workers: 2,
  timeout: 100_000,
  expect: { timeout: 12_000 },
  use: {
    browserName: "chromium",
    launchOptions: {
      ...(executablePath ? { executablePath } : {}),
      // Keep reminders inside Chromium rather than the shared OS notification center.
      args: ["--disable-features=NativeNotifications"],
    },
    trace: "retain-on-failure",
  },
  projects: ["root", "subpath"].flatMap((base) => [
    {
      name: `${base}-desktop`,
      use: {
        viewport: { width: 1440, height: 900 },
        colorScheme: "light" as const,
      },
    },
    {
      name: `${base}-mobile`,
      use: {
        viewport: { width: 390, height: 844 },
        colorScheme: "dark" as const,
        isMobile: true,
        hasTouch: true,
      },
    },
  ]),
});
