import { search } from "./history.js";

const el = id => document.getElementById(id);
const controls = el("controls");
const words = el("words");
const seek = el("seek");
const login = el("login");
let dragging = false;

const time = ms => Math.floor(ms / 60000) + ":" + String(Math.floor(ms / 1000) % 60).padStart(2, "0");
function playback(title, playing, position, duration, saved) {
  if (el("now").textContent !== title) el("now").textContent = title;
  const action = playing ? "Pause" : "Play";
  if (el("toggle").textContent !== action) el("toggle").textContent = action;
  seek.disabled = !duration;
  seek.max = duration;
  seek.dataset.confirmed = position;
  if (!dragging) {
    seek.value = position;
    seek.setAttribute("aria-valuetext", time(position) + " / " + time(duration));
  }
  el("save").disabled = !title || saved;
  const label = saved ? "Saved offline" : "";
  if (el("saved").textContent !== label) el("saved").textContent = label;
}

function problem(reason) {
  el("problem").textContent = {
    server: "Check the address, sign-in details and whether your server allows this site.",
    folder: "Allow access to this folder and try again.",
    search: "Could not search your library. Try again.",
  }[reason] || "Please try again.";
}

function shortcuts(event) {
  // Let the browser perform these commands. Stop GPUI's textarea listener before it
  // can preventDefault, leaving text editing, clipboard and composition untouched.
  if (event.isComposing) return;
  const key = event.key.toLowerCase();
  if (((event.metaKey || event.ctrlKey) && !["a","c","v","x","y","z","arrowleft","arrowright"].includes(key)) ||
      (event.altKey && ["arrowleft","arrowright"].includes(key)) ||
      ["f5","f6","f11","f12"].includes(key)) event.stopPropagation();
}

export function bind(screen, library, config) {
  let generation = 0;
  const results = el("results");
  async function find(text) {
    const turn = ++generation;
    results.replaceChildren();
    if (!text.trim()) return;
    try {
      const matches = JSON.parse(await screen.search(text));
      if (turn !== generation) return;
      for (const [id, title] of matches) {
        const play = document.createElement("button");
        play.textContent = title;
        play.onclick = () => screen.play(BigInt(id));
        results.append(play);
      }
      if (!matches.length) results.textContent = "No songs found";
    } catch { if (turn === generation) problem("search"); }
  }
  let debounce;
  function searchChanged(text) {
    if (document.activeElement !== words) words.value = text;
    clearTimeout(debounce);
    debounce = setTimeout(() => find(text), 120);
  }
  function catalogue(count, json) {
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
  Object.assign(Aurestia, {playback, catalogue, searchChanged,
    confirmCopy: bytes => confirm("Copy " + (bytes / 1048576).toFixed(1) + " MB of music into this browser?")});
  window.addEventListener("keydown", shortcuts, true);
  const enable = event => {
    if (!event.isTrusted) return;
    screen.activate().catch(() => {});
    const check = () => {
      if (gestures.signal.aborted || screen.waiting()) return;
      el("sound").hidden = true;
      gestures.abort();
    };
    setTimeout(check, 100);
  };
  const gestures = new AbortController();
  document.addEventListener("retire", () => {
    gestures.abort();
    clearTimeout(debounce);
    generation++;
  }, {once:true});
  for (const event of ["click","pointerup","keydown"]) window.addEventListener(event, enable, {capture:true,signal:gestures.signal});
  for (const action of ["previous","toggle","next"]) el(action).onclick = () => screen.transport(action, 0);
  seek.onpointerdown = () => { dragging = true; };
  seek.onpointercancel = seek.onpointerup = () => { dragging = false; };
  seek.onchange = () => screen.transport("seek", seek.valueAsNumber);
  el("save").onclick = () => screen.save();
  el("access").onclick = () => { controls.classList.add("open"); words.focus(); };
  controls.addEventListener("focusin", () => controls.classList.add("open"));
  document.addEventListener("pointerdown", e => {
    if (e.target instanceof HTMLCanvasElement) controls.classList.remove("open");
  }, true);
  el("close").onclick = () => {
    controls.classList.remove("open");
    document.activeElement?.blur();
    document.querySelector("canvas")?.focus();
  };
  controls.onkeydown = e => { if (e.key === "Escape") el("close").click(); };
  document.addEventListener("route", ({detail}) => {
    clearTimeout(debounce);
    find(detail.kind === "search" ? detail.text || "" : "");
    el("access").classList.toggle("show", detail.kind === "sources" && (config.local || !!config.server));
  });
  el("search").onsubmit = e => {
    e.preventDefault();
    const query = words.value.trim();
    const before = generation;
    search(query);
    if (before === generation) find(query);
  };
  el("address").value = config.server;
  el("add").onclick = () => {
    login.hidden = !login.hidden;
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
      login.hidden = true;
      words.focus();
    } catch (error) { problem(error); }
    finally { el("submit").disabled = false; }
  };
  if (config.local) {
    el("pick").hidden = false;
    Aurestia.pickFolder = el("pick").onclick = () => screen.pick(crypto.randomUUID(), "My music").catch(problem);
  }
}
