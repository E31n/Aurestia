import { search } from "./history.js";

const el = id => document.getElementById(id);
const controls = el("controls");
const words = el("words");
const seek = el("seek");
const login = el("login");
const access = el("access");
const sound = el("sound");
const downloadLabels = {
  saved: "Saved offline",
  saving: "Saving…",
  paused: "Download paused",
  full: "Free up space in this browser and try saving again.",
  failed: "Couldn’t save this song. Check your connection and try again.",
};
let currentPlay, dragging, seekPlay;

const time = ms => Math.floor(ms / 60000) + ":" + String(Math.floor(ms / 1000) % 60).padStart(2, "0");
function seekLabel() {
  seek.setAttribute("aria-valuetext", time(seek.valueAsNumber) + " / " + time(Number(seek.max)));
}
function playback(title, playing, position, duration, download, play) {
  currentPlay = play;
  if (el("now").textContent !== title) el("now").textContent = title;
  const action = playing ? "Pause" : "Play";
  if (el("toggle").textContent !== action) el("toggle").textContent = action;
  seek.disabled = !duration;
  seek.max = duration;
  seek.dataset.confirmed = position;
  if (dragging === undefined) {
    seek.value = position;
    seekLabel();
  }
  el("save").disabled = !title || ["saved", "saving", "paused"].includes(download);
  const label = downloadLabels[download] || "";
  if (el("saved").textContent !== label) el("saved").textContent = label;
}

function problem(reason) {
  el("problem").textContent = {
    server: "Check the address, sign-in details and whether your server allows this site.",
    folder: "Allow access to this folder and try again.",
    full: "Free up space in this browser and try adding the folder again.",
  }[reason] || "Please try again.";
  if (controls.classList.contains("open")) el("problem").scrollIntoView({block:"nearest"});
}

function shortcuts(event) {
  // Let the browser perform these commands. Stop GPUI's textarea listener before it
  // can preventDefault, leaving text editing, clipboard and composition untouched.
  if (event.isComposing || !(event.target instanceof HTMLTextAreaElement)) return;
  const key = event.key.toLowerCase();
  // Shift+Tab leaves the canvas for the adjacent native controls. Forward
  // traversal inside the canvas stays with GPUI.
  if (key === "tab" && event.shiftKey && !event.ctrlKey && !event.metaKey && !event.altKey && !access.hidden) {
    event.stopPropagation();
    event.preventDefault();
    access.focus();
    return;
  }
  if (((event.metaKey || event.ctrlKey) && !event.getModifierState("AltGraph") &&
       !["a","c","v","x","y","z","arrowleft","arrowright"].includes(key)) ||
      ((event.metaKey || event.altKey) && ["arrowleft","arrowright"].includes(key)) ||
      ["f5","f6","f11","f12"].includes(key)) event.stopPropagation();
}

// WebOutput handles the initial gesture. Once unlocked the same context can be
// interrupted again, for example by a call or a suspended background tab.
function bindSound(screen, signal) {
  const node = screen.audio_node();
  const context = node.context;
  let playing = false, mediaReady = false, activating = false;
  function status() {
    if (signal.aborted) return;
    if (context.state === "closed") return Aurestia.failure("audio");
    const first = screen.waiting();
    sound.hidden = !first && context.state === "running";
    sound.textContent = first ? "Tap to enable sound" : "Tap to resume sound";
    if (context.state !== "running") mediaReady = false;
  }
  function resume() {
    if (!screen.waiting() && context.state !== "running") context.resume().then(status, status);
  }
  function enable(event) {
    if (!event.isTrusted || event.repeat) return;
    resume();
    if (!mediaReady && !activating) {
      activating = true;
      screen.activate().then(ok => { mediaReady = ok; }, () => {}).finally(() => {
        activating = false;
        status();
      });
    }
    // An already-running context does not emit statechange on the first tap.
    if (!sound.hidden) queueMicrotask(status);
  }
  for (const event of ["click","pointerup","keydown"]) window.addEventListener(event, enable, {capture:true, signal});
  // A failed worklet cannot be resumed even if its context is still running.
  node.addEventListener("processorerror", () => Aurestia.failure("audio"), {signal});
  context.addEventListener("statechange", status, {signal});
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden && playing) resume();
  }, {signal});
  signal.addEventListener("abort", () => context.close().catch(() => {}), {once:true});
  status();
  return (title, active, ...rest) => {
    if (signal.aborted) return;
    if (active && !playing) resume();
    playing = active;
    playback(title, active, ...rest);
  };
}

function bindPanel(signal) {
  const viewport = window.visualViewport;
  const mirror = () => document.querySelector("body > textarea");
  function fit() {
    if (!viewport || !controls.classList.contains("open")) return;
    // Some phone keyboards shrink only the visible viewport.
    controls.style.setProperty("--viewport-height", viewport.height + "px");
    controls.style.setProperty("--viewport-top", viewport.offsetTop + "px");
    const field = document.activeElement;
    if (controls.contains(field)) field.scrollIntoView({block:"nearest"});
  }
  function open() {
    if (controls.classList.contains("open")) return;
    controls.classList.add("open");
    access.setAttribute("aria-expanded", "true");
    // GPUI focuses the new page's search field after navigation. Its mirror
    // must not steal focus or reopen a phone keyboard behind the panel.
    const input = mirror();
    if (input) input.inert = true;
    // Keep the other targets still when the first gesture dismisses this prompt.
    controls.append(sound);
    fit();
  }
  function close() {
    if (!controls.classList.contains("open")) return;
    if (controls.contains(document.activeElement)) document.activeElement.blur();
    controls.classList.remove("open");
    access.setAttribute("aria-expanded", "false");
    el("actions").prepend(sound);
    const input = mirror();
    if (input) input.inert = false;
  }
  viewport?.addEventListener("resize", fit, {signal});
  viewport?.addEventListener("scroll", fit, {signal});
  access.onclick = () => {
    open();
    controls.scrollTop = 0;
    // Keep playback in reach without summoning a keyboard until the user taps Search.
    (matchMedia("(pointer: coarse)").matches ? el("toggle") : words).focus();
  };
  controls.addEventListener("focusin", open, {signal});
  document.addEventListener("pointerdown", e => {
    if (e.target instanceof HTMLCanvasElement) close();
  }, {capture:true, signal});
  el("close").onclick = event => {
    close();
    // GPUI receives hardware keys on its IME mirror, not on the canvas.
    const touch = event.detail && matchMedia("(pointer: coarse)").matches;
    const target = touch ? document.querySelector("canvas") : mirror();
    target?.focus({preventScroll:true});
  };
  controls.onkeydown = e => {
    if (e.key === "Escape" && !e.isComposing) {
      e.preventDefault();
      el("close").click();
    }
  };
}

function bindSearch(screen, config, signal) {
  let generation = 0, debounce;
  const results = el("results");
  async function find(text, turn) {
    try {
      const matches = JSON.parse(await screen.search(text));
      if (turn !== generation) return;
      for (const [id, title] of matches) {
        const play = document.createElement("button");
        play.textContent = title;
        play.onclick = event => {
          if (!event.detail) el("toggle").focus();
          search(text);
          screen.play(BigInt(id));
        };
        results.append(play);
      }
      if (!matches.length) results.textContent = "No songs found";
    } catch {
      if (turn === generation) results.textContent = "Could not search your library. Try again.";
    }
  }
  function update(text, delay = 0) {
    const turn = ++generation;
    clearTimeout(debounce);
    results.replaceChildren();
    if (!text.trim()) return;
    debounce = setTimeout(() => find(text.trim(), turn), delay);
  }
  // A new edit invalidates the last query immediately, even during composition.
  words.oninput = e => update(e.isComposing ? "" : words.value, 160);
  words.oncompositionend = () => update(words.value, 160);
  Aurestia.searchChanged = text => {
    if (signal.aborted || document.activeElement === words || words.value === text) return;
    words.value = text;
    update(text, 120);
  };
  document.addEventListener("route", ({detail}) => {
    update(detail.kind === "search" ? detail.text || "" : "");
    access.classList.toggle("show", detail.kind === "sources" && (config.local || !!config.server));
  }, {signal});
  el("search").onsubmit = e => {
    e.preventDefault();
    const query = words.value.trim();
    const before = generation;
    search(query);
    if (before === generation) update(query);
    if (matchMedia("(pointer: coarse)").matches) words.blur();
  };
  signal.addEventListener("abort", () => update(""), {once:true});
}

export function bind(screen, library, config) {
  const lifetime = new AbortController();
  const {signal} = lifetime;
  document.addEventListener("retire", () => lifetime.abort(), {once:true});
  window.addEventListener("keydown", shortcuts, {capture:true, signal});
  bindPanel(signal);
  bindSearch(screen, config, signal);
  function catalogue(count, json) {
    if (signal.aborted) return;
    el("library").dataset.tracks = count;
    if (!config.local) return;
    const folders = el("folders");
    folders.replaceChildren();
    for (const [source, key, name] of JSON.parse(json)) {
      const button = document.createElement("button");
      button.textContent = "Reconnect " + name;
      button.onclick = () => screen.reconnect(key)
        .then(() => library.postMessage({type:"reconnect", source})).catch(problem);
      folders.append(button);
    }
  }
  Object.assign(Aurestia, {playback:bindSound(screen, signal), catalogue,
    confirmCopy: bytes => confirm("Copy " + (bytes / 1048576).toFixed(1) + " MB of music into this browser?")});
  for (const action of ["previous","toggle","next"]) el(action).onclick = () => screen.transport(action);
  seek.onpointerdown = e => {
    if (!e.isPrimary || e.button !== 0) return;
    dragging = currentPlay;
    seek.setPointerCapture(e.pointerId);
  };
  // Some browsers release pointer capture before firing the final change.
  seek.oninput = () => {
    seekPlay = dragging ?? currentPlay;
    seekLabel();
  };
  seek.onchange = () => {
    screen.seek(seekPlay ?? currentPlay, seek.valueAsNumber);
    seekPlay = undefined;
  };
  seek.onlostpointercapture = () => { dragging = undefined; };
  seek.onpointercancel = () => {
    seek.value = seek.dataset.confirmed;
    seekLabel();
    dragging = seekPlay = undefined;
  };
  el("save").onclick = () => screen.save();
  el("address").value = config.server;
  el("add").onclick = () => {
    login.hidden = !login.hidden;
    el("add").setAttribute("aria-expanded", String(!login.hidden));
    if (!login.hidden) el(config.server ? "username" : "address").focus();
  };
  el("service").onchange = () => { el("user").hidden = el("service").value === "plugin"; };
  login.onsubmit = async e => {
    e.preventDefault();
    el("submit").disabled = true;
    el("problem").textContent = "";
    const password = el("password").value;
    el("password").value = "";
    try {
      const username = el("user").hidden ? "" : el("username").value.trim();
      await screen.login(el("service").value, el("address").value.trim(), username, password);
      if (signal.aborted) return;
      login.hidden = true;
      el("add").setAttribute("aria-expanded", "false");
      if (controls.classList.contains("open")) words.focus();
    } catch (error) { problem(error); }
    finally { el("submit").disabled = false; }
  };
  if (config.local) {
    el("pick").hidden = false;
    Aurestia.pickFolder = el("pick").onclick = () => {
      if (signal.aborted) return;
      el("problem").textContent = "";
      return screen.pick(crypto.randomUUID(), "My music").catch(problem);
    };
  }
}
