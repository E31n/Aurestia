// Only the route name and numeric id belong in the URL. A search or a folder
// name stays in the tab's state, never in a request or a link someone shares.
let visit, current;
const routeFor = (kind, id = null, text = null) => ({kind, id, text});
function read() {
  const match = /^#([a-zA-Z]+)(?:\/(-?\d+))?$/.exec(location.hash);
  if (!match) return null;
  const [, kind, id] = match;
  const route = routeFor(kind, id ? Number(id) : null);
  const saved = history.state?.route;
  return saved && saved.kind === kind && saved.id === route.id ? saved : route;
}

export const initial = () => JSON.stringify(read());
export const search = text => visit(JSON.stringify(routeFor("search", null, text)), 0);
export function listen(callback, font) {
  visit = callback;
  // GPUI's canvas can fall back to the browser before the optional font arrives.
  // Register the same face in GPUI as soon as the HTML controls need it.
  const loaded = async event => {
    if (!event.fontfaces.some(face => face.family.includes("Aurestia CJK"))) return;
    document.fonts.removeEventListener("loadingdone", loaded);
    try {
      const response = await fetch("/optional/NotoSansCJKJP-Regular.otf", {cache:"force-cache"});
      if (response.ok) font(new Uint8Array(await response.arrayBuffer()));
    } catch { /* Continue with the browser fonts. */ }
  };
  document.fonts.addEventListener("loadingdone", loaded);
  addEventListener("popstate", () => {
    const route = read() || routeFor("home");
    const index = history.state?.index ?? current.index + 1;
    const steps = Math.max(0, current.index - index);
    current = {index, route};
    history.replaceState(current, "");
    title(route);
    visit(JSON.stringify(route), steps);
  });
}

function title(route) {
  const name = route.kind.replace(/[A-Z]/g, s => " " + s.toLowerCase());
  const label = name[0].toUpperCase() + name.slice(1);
  document.title = label + " · Aurestia";
  document.getElementById("title").textContent = label;
  document.getElementById("words").value = route.kind === "search" ? route.text || "" : "";
  document.getElementById("results").replaceChildren();
  document.dispatchEvent(new CustomEvent("route", {detail: route}));
}

export function locationChanged(json) {
  const route = JSON.parse(json);
  if (current && JSON.stringify(current.route) === json) return;
  const first = !current;
  current = {route, index: first ? history.state?.index ?? 0 : current.index + 1};
  const hash = "#" + route.kind + (route.id === null ? "" : "/" + route.id);
  if (first) history.replaceState(current, "", hash);
  else history.pushState(current, "", hash);
  title(route);
}
