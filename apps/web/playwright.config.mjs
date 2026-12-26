import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "./tests",
  timeout: 90_000,
  expect: { timeout: 30_000 },
  workers: 1,
  preserveOutput: "never",
  use: { baseURL: process.env.AURESTIA_URL, viewport: { width: 1280, height: 800 } },
  projects: [
    { name: "chrome", use: { browserName: "chromium", channel: "chrome",
      launchOptions: { args: ["--mute-audio", "--enable-gpu"] } } },
    { name: "firefox", use: { browserName: "firefox",
      launchOptions: { firefoxUserPrefs: { "media.volume_scale": "0.0" } } } },
  ],
});
