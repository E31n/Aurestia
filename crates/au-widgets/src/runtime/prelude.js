// What a script widget finds around it, and how its functions are called. Contract: plan/contracts/07-widgets.md, "Scripts".
ask => {
  "use strict";
  const { parse, stringify } = JSON;
  const { assign, freeze, keys } = Object;
  const { isArray } = Array;
  const hide = name => Object.defineProperty(globalThis, name, { value: undefined, writable: false, configurable: false });
  // They would let a script see how much memory is in use, or what time it really is.
  for (const name of ["WeakRef", "FinalizationRegistry", "performance"]) hide(name);

  const host = question => {
    const { value = null, error } = parse(ask(stringify(question)));
    if (error) throw assign(new Error(error.message), { code: error.code });
    return value;
  };

  // The same data gives the same picture: the time stands still during a call, and chance is the same all day.
  let now = host({ what: "now" });
  let seed = 0;
  const RealDate = Date;
  function Date_(...parts) {
    if (!new.target) return new RealDate(now).toString();
    return parts.length ? new RealDate(...parts) : new RealDate(now);
  }
  assign(Date_, { now: () => now, parse: RealDate.parse, UTC: RealDate.UTC, prototype: RealDate.prototype });
  Object.defineProperty(RealDate.prototype, "constructor", { value: Date_, writable: false, configurable: false });
  globalThis.Date = Date_;
  Math.random = () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };

  // One helper for each block. What is false, null or undefined among the children is left out.
  const only = children => (isArray(children) ? children : [children]).flat(8).filter(child => child);
  const holds = kind => (props, children) =>
    isArray(props) ? { kind, children: only(props) } : { ...props, kind, children: only(children ?? []) };
  const plain = kind => props => ({ ...props, kind });
  const about = (kind, field) => (value, props) => ({ ...props, kind, [field]: value });
  const written = value => (value !== null && typeof value === "object" ? value : String(value ?? ""));
  const live = name => freeze({ kind: "live", value: name });
  assign(globalThis, {
    column: holds("column"),
    row: holds("row"),
    stack: holds("stack"),
    grid: holds("grid"),
    scroll: holds("scroll"),
    carousel: ({ every, ...props } = {}, children) => ({ ...holds("carousel")(props, children), everyS: every }),
    text: (value, props) => ({ ...props, kind: "text", value: written(value) }),
    cover: about("cover", "of"),
    picture: about("picture", "art"),
    icon: about("icon", "name"),
    emblem: plain("emblem"),
    bar: about("bar", "value"),
    ring: (value, props, children) => ({ ...holds("ring")(props ?? {}, children), value }),
    chart: about("chart", "values"),
    stars: about("stars", "value"),
    spectrum: plain("spectrum"),
    lyric: plain("lyric"),
    button: plain("button"),
    slider: about("slider", "of"),
    toggle: about("toggle", "of"),
    space: plain("space"),
    // The screen fills these in by itself, in every frame.
    live: freeze(Object.fromEntries(
      ["position", "left", "progress", "volume", "level", "beat", "clock", "sleep"].map(name => [name, live(name)]))),
  });

  const frozen = value => {
    if (value !== null && typeof value === "object") {
      for (const key of keys(value)) frozen(value[key]);
      freeze(value);
    }
    return value;
  };
  const net = freeze({
    async get(url, { headers = {} } = {}) {
      const body = host({ what: "get", url: String(url), headers });
      return freeze({ text: () => body, json: () => parse(body) });
    },
  });
  const storage = freeze({
    get: async key => host({ what: "read", key: String(key) }),
    set: async (key, value) => void host({ what: "store", key: String(key), value: value ?? null }),
  });

  return widget => {
    if (typeof widget?.render !== "function") throw new Error("main.js must export default { render(ctx) { … } }");
    return async text => {
      const { press, values } = parse(text);
      now = values.now;
      seed = Math.floor(now / 86400000);
      let actions = press === null ? null : [];
      const ctx = freeze({
        ...frozen(values),
        net,
        storage,
        do(name, args = {}) {
          if (!actions) throw new Error("ctx.do works only while onPress is running");
          // The host runs four and names what was too much.
          if (actions.length < 5) actions.push({ name: String(name), args });
        },
      });
      if (press === null) return stringify(await widget.render(ctx)) ?? "null";
      await widget.onPress?.(press, ctx);
      const asked = actions;
      actions = null;
      return stringify(asked);
    };
  };
}
