// What a plugin finds as `aurestia`, and how its functions answer the calls of plan/contracts/09.
ask => {
  "use strict";
  const { parse, stringify } = JSON;
  const { freeze, keys } = Object;
  const STATUS = { unauthorized: 401, notFound: 404, unsupported: 501, rateLimited: 429, unavailable: 503, invalid: 400 };

  class PluginError extends Error {
    constructor(code, message, retryAfterMs = null) {
      super(message);
      this.code = code in STATUS ? code : "unavailable";
      this.retryAfterMs = retryAfterMs;
    }
  }
  const host = (what, more = {}) => {
    const { value = null, error } = parse(ask(stringify({ ...more, what })));
    if (error) throw new PluginError(error.code, error.message, error.retryAfterMs);
    return value;
  };
  const me = host("me");

  // What was read once stays until somebody writes it, also from another instance of this script.
  const read = new Map();
  const store = freeze({
    get(key) {
      const known = read.get(key);
      const found = host("load", { key, known: known?.at });
      if (!found) return read.delete(key), null;
      if (!found.same) read.set(key, { at: found.at, value: found.value });
      return read.get(key).value;
    },
    set: (key, value) => void host("save", { key, value }),
    delete: key => void host("save", { key }),
  });
  const secrets = freeze({
    get: key => host("secret", { key }),
    set: (key, value) => void host("hide", { key, value: String(value) }),
    delete: key => void host("hide", { key }),
  });

  globalThis.aurestia = freeze({
    settings: freeze(me.settings),
    address: me.address,
    http(url, { method = "GET", headers = {}, body = null, timeoutMs, secondAfterMs, keepMs } = {}) {
      const text = body === null || typeof body === "string" ? body : stringify(body);
      const reply = host("http", { url: String(url), method, headers, body: text, timeoutMs, secondAfterMs, keepMs });
      return freeze({
        status: reply.status,
        ok: reply.status >= 200 && reply.status < 300,
        header: name => reply.headers[String(name).toLowerCase()] ?? null,
        text: () => reply.body,
        json: () => parse(reply.body),
      });
    },
    store,
    secrets,
    error: (code, message, retryAfterMs) => new PluginError(code, message, retryAfterMs),
    sleep: ms => void host("sleep", { ms }),
    sha256: text => host("sha256", { text: String(text) }),
    random: count => host("random", { count }),
  });
  const say = level => (...words) =>
    void host("log", { level, text: words.map(word => typeof word === "string" ? word : word?.stack ? `${word}\n${word.stack}` : stringify(word)).join(" ") });
  globalThis.console = freeze({ log: say("info"), info: say("info"), warn: say("warn"), error: say("error"), debug: say("info") });

  return plugin => {
    if (!plugin || typeof plugin !== "object") throw new Error("main.js must have a default export with functions");
    const has = name => typeof plugin[name] === "function";
    const run = (name, value) => {
      if (!has(name)) throw new PluginError("unsupported", "this plugin cannot do that");
      return plugin[name](value);
    };
    const capabilities = ["search", "stream", "lyrics", "similar", "playlists"].filter(has);
    if (plugin.videoSearch === true) capabilities.push("videoSearch");
    if (plugin.wordLyrics === true) capabilities.push("wordLyrics");
    const list = async items => ({ items: (await items) ?? [], cursor: null });
    const found = async (value, what) => {
      const one = await value;
      if (!one) throw new PluginError("notFound", `there is no such ${what}`);
      return one;
    };
    const ROUTES = {
      manifest: () => ({ asp: 1, id: me.id, name: me.name, version: me.version, auth: "bearer", capabilities, indexable: has("changes") }),
      health: async () => ({ ok: true, message: null, ...(has("health") ? await plugin.health() : null) }),
      search: ({ query, limit }) => list(run("search", { query: query.q ?? "", limit, ...(plugin.videoSearch === true ? { songsOnly: query.songsOnly === "1" } : {}) })),
      tracks: ({ id }) => found(run("track", { id }), "song"),
      albums: ({ id }) => found(run("album", { id }), "album"),
      artists: ({ id }) => found(run("artist", { id }), "artist"),
      playlists: ({ id }) => id === undefined ? list(run("playlists")) : found(run("playlist", { id }), "playlist"),
      lyrics: ({ id }) => list(run("lyrics", { id })),
      similar: ({ id, limit }) => list(run("similar", { id, limit })),
      stream: ({ id, body }) => found(run("stream", { id, maxKbps: body?.maxKbps ?? null, accept: body?.accept ?? [] }), "song"),
      changes: ({ query }) => run("changes", { cursor: query.cursor ?? "" }),
    };
    const answer = async call => {
      if (call.what === "refresh") return has("refresh") ? { status: 200, json: (await plugin.refresh()) ?? null } : { status: 204 };
      if (call.what === "page") {
        const page = has("page") ? await plugin.page({ path: call.path, query: call.query, address: me.address }) : null;
        if (!page) throw new PluginError("notFound", "there is no such page");
        return typeof page === "string" ? { status: 200, html: page } : { status: page.status ?? 200, html: page.html ?? "", to: page.to ?? null };
      }
      const [name, id] = call.path;
      if (!keys(ROUTES).includes(name)) throw new PluginError("notFound", "there is no such call");
      const limit = Math.min(1000, Math.max(1, Number.parseInt(call.query.limit ?? "50", 10) || 50));
      return { status: 200, json: await ROUTES[name]({ ...call, id, limit }) };
    };
    return async text => {
      try {
        return stringify(await answer(parse(text)));
      } catch (error) {
        if (error instanceof PluginError) {
          const { code, message, retryAfterMs } = error;
          return stringify({ status: STATUS[code], json: { code, message, retryAfterMs } });
        }
        console.error(error);
        return stringify({ status: 500, json: { code: "unavailable", message: "the plugin failed", retryAfterMs: null } });
      }
    };
  };
}
