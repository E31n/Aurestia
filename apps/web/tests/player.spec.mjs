import { test as base, expect, chromium, firefox } from "@playwright/test";
import { execFileSync } from "node:child_process";

// Firefox may disable OPFS in a private context. Use fresh, real profiles just as in SPK-02.
const test = base.extend({
  context: async ({ browserName, launchOptions, viewport, channel }, use, info) => {
    const browser = browserName === "firefox" ? firefox : chromium;
    const context = await browser.launchPersistentContext(info.outputPath("profile"), {
      ...launchOptions, channel, viewport, baseURL:process.env.AURESTIA_URL,
    });
    try { await use(context); } finally { await context.close(); }
  },
});

const button = (page, name) => page.getByRole("button", { name, exact: true });
const seek = page => page.getByRole("slider", { name: "Seek" });
const position = page => expect.poll(() => seek(page).evaluate(e => e.valueAsNumber));

async function open(page) {
  await page.goto("/");
  await expect(page.locator("canvas").first()).toBeVisible();
  await expect(page.locator("#controls")).toBeAttached();
  await expect(page.locator("#splash")).toBeHidden();
  await page.getByRole("searchbox").focus();
}

async function play(page) {
  // Observe real non-silent PCM leaving the worklet, including after an offline reload.
  await page.addInitScript(() => {
    window.AudioWorkletNode = class extends AudioWorkletNode {
      constructor(...args) {
        super(...args);
        if (args[1] !== "aurestia") return;
        this.port.onmessage = ({data}) => {
          if (data.played && Math.abs(data.last) > 0.001) window.heard = true;
        };
        this.port.postMessage({monitor:true});
      }
    };
  });
  await open(page);
  await expect(button(page, "Add folder")).toHaveCount(0);
  await button(page, "Add server").click();
  await page.getByLabel("Address").fill(process.env.AURESTIA_FIXTURE);
  await page.getByLabel("Username").fill("listener");
  await page.getByLabel("Password").fill(crypto.randomUUID());
  await button(page, "Sign in").click();
  await expect(page.locator("#library")).toHaveAttribute("data-tracks", "1");
  await page.getByRole("searchbox").fill("Lantern");
  await page.getByRole("searchbox").press("Enter");
  await expect(page).toHaveURL(/#search/);
  await button(page, "Glass Lantern").click();
  await expect(button(page, "Pause")).toBeVisible();
  await position(page).toBeGreaterThan(300);
  await expect.poll(() => page.evaluate(() => window.heard)).toBe(true);
}

test("log_in_search_play_seek", async ({ page }) => {
  await play(page);
  await seek(page).press("Home");
  await seek(page).press("PageUp");
  await position(page).toBeGreaterThan(2300);
  await button(page, "Pause").click();
  await expect(button(page, "Play")).toBeVisible();
  await seek(page).fill("18000");
  await expect.poll(() => seek(page).evaluate(e => Number(e.dataset.confirmed))).toBeGreaterThanOrEqual(17900);
  await page.goBack();
  await expect(page).toHaveURL(/#sources/);
  await page.goForward();
  await expect(page).toHaveURL(/#search/);
});

test("reload_continues_where_it_was", async ({ page }) => {
  await play(page);
  await position(page).toBeGreaterThan(2000);
  await button(page, "Pause").click();
  await expect(button(page, "Play")).toBeVisible();
  const saved = await seek(page).evaluate(e => e.valueAsNumber);
  await page.reload();
  await expect(page.locator("#now")).toContainText("Glass Lantern");
  await expect.poll(async () => Math.abs((await seek(page).evaluate(e => e.valueAsNumber)) - saved)).toBeLessThan(700);
  await expect(button(page, "Play")).toBeAttached();
});

test("second_tab_explains_itself", async ({ page, context }) => {
  await open(page);
  const next = await context.newPage();
  await next.goto("/");
  await expect(next.getByRole("status").first()).toContainText("another tab");
  await button(next, "Take over").click();
  await expect(next.locator("#splash")).toBeHidden();
  await expect(button(page, "Take over")).toBeVisible();
});

test("works_offline_after_first_visit", async ({ page, context }) => {
  await play(page);
  await button(page, "Save offline").click();
  await expect(page.locator("#saved")).toHaveText("Saved offline");
  await page.evaluate(() => navigator.serviceWorker.ready.then(() => true));
  await context.setOffline(true);
  await page.reload();
  await expect(page.locator("#now")).toContainText("Glass Lantern");
  await button(page, "Play").focus();
  const start = await seek(page).evaluate(e => e.valueAsNumber);
  await button(page, "Play").click();
  await position(page).toBeGreaterThan(start + 400);
  await expect.poll(() => page.evaluate(() => window.heard)).toBe(true);
});

test("storage_blocked_explains_how_to_recover", async ({ page }) => {
  await page.addInitScript(() => Object.defineProperty(navigator, "storage", {value: null}));
  await page.goto("/");
  await expect(page.locator("#status")).toContainText("Allow site storage");
  await expect(button(page, "Try again")).toBeVisible();
  await expect(page.locator("canvas")).toHaveCount(0);
});

test("folder_access_requires_host_opt_in", async ({ page }) => {
  await page.route("**/aurestia.json", route => route.fulfill({
    json: {localFiles:true, server:process.env.AURESTIA_FIXTURE},
  }));
  await open(page);
  await expect(button(page, "Add folder")).toBeVisible();
  await button(page, "Add server").click();
  await expect(page.getByLabel("Address")).toHaveValue(process.env.AURESTIA_FIXTURE);
});

test("size_budget", () => {
  execFileSync(process.execPath, ["size_budget.mjs"]);
});
