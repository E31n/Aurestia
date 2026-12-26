import { bind } from "./controls.js";
import { initial, listen, locationChanged } from "./history.js";

const el = id => document.getElementById(id);
const splash = el("splash");
const errors = {
  old: "Use a recent browser and open Aurestia over HTTPS.",
  graphics: "Turn on hardware acceleration or try a browser with WebGL 2.",
  storage: "Aurestia needs space for your library. Allow site storage and try again outside private browsing.",
  busy: "Aurestia is open in another tab. Take over to listen here instead.",
  locked: "Your library is still in use. Close any other Aurestia tabs and try again.",
  worker: "The player could not start. Reload the page to try again.",
  audio: "This browser could not open its audio output. Check your sound settings and try again.",
};
let library, audio, screen, tabs, release, timeout;
let stopped = false, handingOver = false;

function progress(level, message) {
  splash.style.setProperty("--level", (100 - level) + "%");
  el("status").textContent = message;
}

function ready() {
  if (stopped) return;
  clearTimeout(timeout);
  progress(100, "Ready");
  setTimeout(() => {
    if (stopped) return;
    splash.classList.add("finished");
    el("actions").hidden = el("controls").hidden = el("access").hidden = false;
    setTimeout(() => { if (!stopped) splash.hidden = true; }, 260);
  }, 280);
}

function failure(reason) {
  if (stopped) return;
  if (handingOver) reason = "busy";
  stopped = true;
  clearTimeout(timeout);
  library?.terminate();
  audio?.terminate();
  tabs?.close();
  document.dispatchEvent(new Event("retire"));
  // Even if a Wasm trap caused this failure the next tab must be able to open.
  try { screen?.silence(); screen?.free(); } catch {}
  release?.();
  splash.hidden = false;
  splash.className = "stopped";
  el("controls").hidden = el("access").hidden = el("sound").hidden = true;
  el("password").value = "";
  for (const input of document.querySelectorAll("canvas, body > textarea")) input.inert = true;
  el("status").textContent = errors[reason] || errors.worker;
  el("takeover").hidden = reason !== "busy";
  el("retry").hidden = reason === "busy";
  el(reason === "busy" ? "takeover" : "retry").focus({preventScroll:true});
}

Object.assign(Aurestia, {ready, failure, listen, locationChanged});
el("retry").onclick = () => location.reload();
el("takeover").onclick = () => {
  // A retired GPUI window must not be started a second time in the same JS realm.
  if (!stopped) return;
  try {
    // Use this history entry only. A new tab can inherit a copy of sessionStorage.
    history.replaceState({...history.state, takeover:true}, "");
    location.reload();
  } catch {
    el("status").textContent = errors.locked;
    el("takeover").hidden = true;
    el("retry").hidden = false;
    el("retry").focus();
  }
};

async function settings() {
  // Offline or malformed host settings always fail closed. Never persist a server
  // address or keep a revoked folder permission alive in the service worker.
  try {
    const response = await fetch("/aurestia.json", {cache:"no-store", signal:AbortSignal.timeout(5000)});
    if (response.ok) {
      const {localFiles, server} = await response.json();
      return {local: localFiles === true, server: typeof server === "string" ? server : ""};
    }
  } catch {}
  return {local:false, server:""};
}

function launch(worker, options, transfer) {
  return new Promise((resolve, reject) => {
    worker.onerror = () => failure("worker");
    worker.onmessageerror = () => failure("worker");
    worker.onmessage = ({data}) => {
      if (data === "ready") resolve();
      else if (data === "closed") failure("busy");
      // We already hold the tab lock. A busy OPFS handle needs a retry, not
      // another takeover request to a tab that has already given up ownership.
      else { reject(data); failure(data === "busy" ? "locked" : data); }
    };
    worker.postMessage({type:"start", ...options}, transfer);
  });
}

async function start() {
  timeout = setTimeout(() => failure("worker"), 120000);
  progress(24, "Loading the player…");
  const [wasm, config] = await Promise.all([window.started, settings()]);
  if (stopped) return;
  if (!wasm) return failure("worker");
  progress(52, "Connecting sound…");
  const bridge = new MessageChannel();
  const platform = new MessageChannel();
  const commands = new MessageChannel();
  const restored = new Promise(resolve => {
    function message(event) {
      if (event.data !== "restored") return;
      bridge.port1.removeEventListener("message", message);
      resolve();
    }
    bridge.port1.addEventListener("message", message);
  });
  screen = await wasm.browser(bridge.port1, platform.port1, config.local);
  if (stopped) { screen.free(); return; }
  const routing = screen.routing();
  const feed = screen.feed();
  // wasm-bindgen exposes its compiled module. Structured cloning shares compiled code
  // while each worker still receives its own memory, globals and event loop.
  const compiled = (await import("./BINDINGS.js")).default.__wbindgen_wasm_module;
  if (stopped) return;
  const shared = {compiled, local: config.local};
  audio = new Worker("/worker.js", {name:"audio", type:"module"});
  library = new Worker("/worker.js", {name:"library", type:"module"});
  progress(75, "Opening your library…");
  await Promise.all([
    launch(audio, {...shared, commands:commands.port1, routing, feed, rate:screen.rate()},
      [commands.port1, routing, feed]),
    launch(library, {...shared, commands:commands.port2, screen:bridge.port2, platform:platform.port2},
      [commands.port2, bridge.port2, platform.port2]),
    restored,
  ]);
  if (stopped) return;
  progress(90, "Opening your music…");
  Aurestia.host = Object.freeze({localFiles:config.local, server:config.server});
  bind(screen, library, config);
  if (stopped) return;
  // GPUI reports initialization failure before the window callback can run.
  clearTimeout(timeout);
  timeout = setTimeout(() => failure("graphics"), 30000);
  window.addEventListener("focus", () => { if (!stopped && !handingOver) library.postMessage({type:"focus"}); });
  screen.draw(initial(), new URLSearchParams(location.search).has("webgl"));
}

async function open() {
  if (!isSecureContext || !window.WebAssembly || !window.Worker || !window.AudioWorkletNode ||
      !window.BroadcastChannel || !window.MessageChannel || !window.BigInt) return failure("old");
  if (!navigator.locks || !navigator.storage?.getDirectory || !window.indexedDB) return failure("storage");
  if (!AbortSignal.timeout || !window.crypto?.subtle || !window.crypto?.randomUUID) return failure("old");
  const {takeover, ...state} = history.state || {};
  if (takeover) history.replaceState(state, "");
  timeout = setTimeout(() => failure("storage"), 15000);
  try { await navigator.storage.getDirectory(); } catch { return failure("storage"); }
  clearTimeout(timeout);
  if (stopped) return;
  if ("serviceWorker" in navigator) {
    navigator.serviceWorker.register("/sw.js").catch(() => {
      el("problem").textContent = "Offline start is unavailable. Allow site storage and reload.";
    });
  }
  tabs = new BroadcastChannel("aurestia-tabs");
  const options = takeover ? {signal:AbortSignal.timeout(8000)} : {ifAvailable:true};
  const owner = navigator.locks.request("aurestia-library", options, async lock => {
    if (!lock) return failure("busy");
    const end = new Promise(resolve => { release = resolve; });
    tabs.onmessage = ({data}) => {
      if (data !== "takeover" || stopped || handingOver) return;
      handingOver = true;
      if (!library) return failure("busy");
      library.postMessage({type:"stop"});
      setTimeout(() => failure("busy"), 2500);
    };
    addEventListener("pagehide", () => failure("busy"), {once:true});
    addEventListener("pageshow", e => { if (e.persisted) location.reload(); });
    // Terminated workers may never answer a pending startup request. The lock
    // lifetime must depend only on retirement, even during a partial startup.
    start().catch(failure);
    await end;
  });
  if (takeover) tabs.postMessage("takeover");
  await owner;
}

open().catch(error => failure(["TimeoutError", "AbortError"].includes(error?.name) ? "locked" : "storage"));
