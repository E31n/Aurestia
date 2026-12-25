// Measures the page in a real browser without a window, and prints one JSON line per result.
//
//   PLAYWRIGHT=<folder of playwright-core> node measure.mjs <chrome|chromium|firefox|webkit> <url> <load|type|store|message|sound|all> [seconds]
import { createRequire } from "node:module";
import { mkdirSync } from "node:fs";

const { chromium, firefox, webkit } = createRequire(import.meta.url)(process.env.PLAYWRIGHT);
const [name, url, part = "all", seconds = "60"] = process.argv.slice(2);
const chrome = ["--autoplay-policy=no-user-gesture-required", "--mute-audio", "--use-angle=d3d11", "--enable-gpu", "--ignore-gpu-blocklist"];
const kinds = {
  chrome: () => chromium.launchPersistentContext(folder(), { channel: "chrome", headless: true, args: chrome, viewport, permissions }),
  chromium: () => chromium.launchPersistentContext(folder(), { headless: true, args: chrome, viewport, permissions }),
  firefox: () => firefox.launchPersistentContext(folder(), { headless: true, viewport, firefoxUserPrefs: { "media.volume_scale": "0.0", "media.autoplay.default": 0, "media.autoplay.blocking_policy": 0, "dom.storageManager.enabled": true } }),
  webkit: () => webkit.launchPersistentContext(folder(), { headless: true, viewport }),
};
const viewport = { width: 1280, height: 800 };
const permissions = ["clipboard-read", "clipboard-write"];
const folder = () => {
  const path = `${process.env.PROFILES}/${name}-${part}-${Date.now()}`; // a new one each time: a browser keeps its folder to itself
  mkdirSync(path, { recursive: true });
  return path;
};

const context = await kinds[name]();
const page = context.pages()[0] ?? (await context.newPage());
// Trunk names the module before it has started.
await page.addInitScript(() => addEventListener("TrunkApplicationStarted", () => (window.started = true)));
const say = (what, value) => console.log(JSON.stringify({ browser: name, what, ...value }));
page.on("console", (message) => message.type() === "error" && say("console", { text: message.text().slice(0, 400) }));
page.on("pageerror", (error) => say("crash", { text: String(error).slice(0, 400) }));

const pause = (ms) => new Promise((done) => setTimeout(done, ms));
const state = () => page.evaluate(() => JSON.parse(window.wasmBindings.state()));
const order = (words) => page.evaluate((words) => window.wasmBindings.order(words), words);
const until = async (what, test, ms = 120_000) => {
  const end = Date.now() + ms;
  for (;;) {
    const now = await page.evaluate(() => (window.started ? JSON.parse(window.wasmBindings.state()) : null));
    if (now?.failed.length) throw new Error(`${what}: ${now.failed.join("; ")}`);
    if (now && test(now)) return now;
    if (Date.now() > end) throw new Error(`${what}: not within ${ms} ms, ${JSON.stringify(now)?.slice(0, 500)}`);
    await pause(50);
  }
};
const open = async () => {
  await page.goto(url);
  return until("open", (now) => now.readyMs !== null && now.firstFrameMs !== null);
};
const at = (list, share) => [...list].sort((a, b) => a - b)[Math.round((list.length - 1) * share)];
const round = (value) => (value === undefined ? null : Math.round(value * 100) / 100);
const pace = (frames) => {
  const gaps = frames.slice(1).map((time, i) => time - frames[i]);
  return { frames: gaps.length, perSecond: round((1000 * gaps.length) / (frames.at(-1) - frames[0])), p95: round(at(gaps, 0.95)), worst: round(Math.max(...gaps)) };
};

const parts = {
  async load() {
    const now = await open();
    const graphics = await page.evaluate(async () => ({ webgpu: !!(navigator.gpu && (await navigator.gpu.requestAdapter())), isolated: crossOriginIsolated, agent: navigator.userAgent }));
    say("load", { firstFrameMs: round(now.firstFrameMs), readyMs: round(now.readyMs), openedMs: round(now.openedMs), songs: now.songs, ...graphics });
    await page.screenshot({ path: `${process.env.PROFILES}/${name}-page.png` });
  },
  async type() {
    await open();
    await page.mouse.click(1126, 64);
    await page.keyboard.type("glass la", { delay: 60 });
    const typed = await until("type", (now) => now.typed === "glass la");
    say("type", { typed: typed.typed, hits: typed.hits.length, keyToAnswerP95: round(at(typed.searchMs, 0.95)) });
    await page.evaluate(() => navigator.clipboard.writeText("夜の駅 ñandú").catch(() => {}));
    await page.keyboard.press("Control+A");
    await page.keyboard.press("Control+V");
    await pause(600);
    say("paste", { typed: (await state()).typed });
    await page.keyboard.press("Control+A");
    await page.keyboard.press("Delete");
    if (name.startsWith("chrom")) {
      const cdp = await context.newCDPSession(page);
      for (const text of ["よ", "よる", "よるの"]) await cdp.send("Input.imeSetComposition", { text, selectionStart: text.length, selectionEnd: text.length });
      await pause(200);
      const during = (await state()).typed;
      await page.screenshot({ path: `${process.env.PROFILES}/${name}-ime.png` });
      await cdp.send("Input.insertText", { text: "夜の" });
      await pause(300);
      say("ime", { during, after: (await state()).typed });
    } else {
      await page.keyboard.insertText("夜の");
      await pause(300);
      say("insert", { after: (await state()).typed });
    }
  },
  async store() {
    let now = await open();
    if (now.songs) {
      await order("clear");
      await until("clear", (now) => now.songs === 0);
    }
    await order("import 50000 500");
    now = await until("import", (now) => now.done.some(([what]) => what.startsWith("import")));
    say("import", { runs: now.done });
    for (const kind of ["rank", "own"]) {
      await order(`race 400 ${kind}`);
      now = await until("race", (now) => now.raced.length === (kind === "rank" ? 1 : 2));
    }
    for (const [what, p50, p95, worst, slowest] of now.raced) say("search", { order: what, p50: round(p50), p95: round(p95), worst: round(worst), slowestByLetters: slowest.map(round), songs: now.songs });
    // One after the other: each begins with an empty index.
    for (const batch of [0, 1000, 250]) {
      await order(`rebuild ${batch}`);
      now = await until("rebuild", (now) => now.done.some(([what]) => what === `rebuild by ${batch}`));
    }
    say("rebuild", { runs: now.done.filter(([what]) => what.startsWith("rebuild")).map(([what, ms, longest]) => [what, round(ms), round(longest)]) });
    say("persist", { granted: now.persisted });
    now = await open();
    say("reload", { songs: now.songs, openedMs: round(now.openedMs), readyMs: round(now.readyMs) });
  },
  async message() {
    let now = await open();
    await order("import 1000 500");
    await until("import", (now) => now.done.length === 1);
    for (const what of ["slice", "frame", "songs"]) await order(`sample ${what} 30`);
    now = await until("sample", (now) => now.samples.length === 90);
    for (const what of ["slice", "frame", "songs"]) {
      const some = now.samples.filter(([kind]) => kind === what);
      say("message", { kind: what, bytes: some[0][1], packP50: round(at(some.map((one) => one[2]), 0.5)), wholeP50: round(at(some.map((one) => one[3]), 0.5)), readP50: round(at(some.map((one) => one[4]), 0.5)), readP95: round(at(some.map((one) => one[4]), 0.95)) });
    }
  },
  async sound() {
    let now = await open();
    if (now.songs < 40000) {
      await order("import 50000 500");
      now = await until("import", (now) => now.done.length === 1);
    }
    const before = now.done.length;
    // Alone first, with a list that scrolls all the time.
    await order("play");
    await until("play", (now) => now.sound.played_ms > 300);
    await page.evaluate(() => { window.wasmBindings.scroll(true); window.wasmBindings.fresh(); });
    const half = (Number(seconds) * 1000) / 2;
    await pause(half);
    now = await state();
    say("scroll and play", { sound: now.sound, ...pace(now.frames) });
    // With an import and index rebuild running, pause, resume and seek repeatedly.
    await page.evaluate(() => window.wasmBindings.fresh());
    const end = Date.now() + half;
    let round_ = 0;
    let ordered = 2;
    const firstAction = now.acted.length;
    await order("import 10000 50");
    await order("rebuild 250");
    while (Date.now() < end) {
      const id = await order(round_ % 3 === 0 ? "pause" : round_ % 3 === 1 ? "play" : `seek ${10_000 + round_ * 500}`);
      await until("act", (now) => now.acted.some(([other]) => other === id), 5000);
      round_++;
      await pause(120);
      // The next two only when these are through: two imports at once would use the same ids.
      if ((await state()).done.length - before === ordered && Date.now() + 4000 < end) {
        ordered += 2;
        await order("import 10000 50");
        await order("rebuild 250");
      }
    }
    await order("play");
    await pause(300);
    now = await state();
    const acted = now.acted.slice(firstAction).map(([, ms]) => ms);
    say("all at once", { sound: now.sound, ...pace(now.frames), actions: acted.length, actedP50: round(at(acted, 0.5)), actedP95: round(at(acted, 0.95)), actedWorst: round(Math.max(...acted)), runs: now.done.slice(before).map(([what, ms, longest]) => [what, round(ms), round(longest)]) });
  },
};

try {
  for (const one of part === "all" ? ["load", "type", "store", "message", "sound"] : [part]) await parts[one]();
} catch (error) {
  say("failed", { text: String(error).slice(0, 800) });
  process.exitCode = 1;
}
await context.close();
