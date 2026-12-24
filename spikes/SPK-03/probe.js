"use strict";

// Both engines get the same closed fixture. No native functions or host objects.
for (const fn of [function(){}, async function(){}, function*(){}, async function*(){}]) {
  Object.defineProperty(Object.getPrototypeOf(fn), "constructor", {
    value: undefined, writable: false, configurable: false
  });
}
for (const name of ["Function", "eval"]) {
  Object.defineProperty(globalThis, name, { value: undefined, writable: false, configurable: false });
}

const column = (opts, children) => ({ kind: "column", ...opts, children });
const row = (opts, children) => ({ kind: "row", ...opts, children });
const text = (value, opts) => ({ kind: "text", value, ...opts });
const cover = (of, opts) => ({ kind: "cover", of, ...opts });
const ctx = Object.freeze({
  queue: Object.freeze({
    next: Object.freeze([1,2,3,4,5].map(id => Object.freeze({id, title: "Track " + id, cover: id + 10})))
  }),
  config: Object.freeze({count: 4})
});

// Only the fields in these probes. Reading even a descriptor can run a proxy
// trap, so the same time and memory guard covers the whole conversion.
function converter() {
  const descriptor = Object.getOwnPropertyDescriptor, own = Object.hasOwn;
  const create = Object.create, setPrototypeOf = Object.setPrototypeOf;
  const array = Array.isArray, stringify = JSON.stringify;
  const codePoint = FunctionPrototypeCall(String.prototype.codePointAt);
  const slice = FunctionPrototypeCall(String.prototype.slice);
  function FunctionPrototypeCall(f) { return f.call.bind(f); }
  // In particular, a Space never needs descriptor lookups for text, artwork
  // or children. Count and validate only the fields in this fixture's schema.
  const fields = create(null);
  fields.space = ["pad", "press"];
  fields.column = fields.row = ["gap", "pad", "press"];
  fields.text = ["value", "role", "lines", "pad", "press"];
  fields.cover = ["of", "size", "pad", "press"];
  const invalid = {};
  function read(v, k) {
    const d = descriptor(v, k);
    if (!d) return undefined;
    if (!own(d, "value")) throw invalid;
    return d.value;
  }
  return root => {
    let count = 0, cut = false;
    const path = create(null);
    function visit(node, depth) {
      if (!node || typeof node !== "object") throw invalid;
      for (let i = 1; i < depth; ++i) if (path[i] === node) throw invalid;
      path[depth] = node;
      ++count;
      const copy = create(null);
      const kind = read(node, "kind");
      if (typeof kind !== "string" || !own(fields, kind)) throw invalid;
      copy.kind = kind;
      const keys = fields[kind];
      for (let i = 0; i < keys.length; ++i) {
        const key = keys[i], value = read(node, key);
        if (value === undefined) continue;
        if (typeof value === "string") {
          let end = 0;
          for (let n = 0; n < 500 && end < value.length; ++n)
            end += codePoint(value, end) > 0xffff ? 2 : 1;
          if (end < value.length) cut = true;
          copy[key] = slice(value, 0, end);
        } else if (typeof value === "number") copy[key] = value;
        else throw invalid;
      }
      if (kind !== "column" && kind !== "row") return copy;
      const children = read(node, "children");
      if (children !== undefined) {
        if (!array(children)) throw invalid;
        const length = read(children, "length");
        if (typeof length !== "number") throw invalid;
        const result = [];
        setPrototypeOf(result, null);
        for (let i = 0; i < length; ++i) {
          if (count >= 300 || depth >= 12) { cut = true; break; }
          result[i] = visit(read(children, i), depth + 1);
        }
        copy.children = result;
      }
      return copy;
    }
    try {
      const output = create(null);
      output.root = visit(root, 1);
      output.cut = cut;
      return stringify(output);
    } catch (e) {
      if (e === invalid) return "rejected";
      throw e;
    }
  };
}

const convert = converter();
const widget = __WIDGET__;
const probe = "__CASE__";
globalThis.settled = "pending";
globalThis.invoke = () => {
  if (["eval", "function", "constructor", "async", "generator", "asyncgen"].includes(probe)) {
    try { widget.render(ctx); }
    catch (e) { if (e instanceof TypeError || e instanceof ReferenceError) return "denied"; throw e; }
    return "invalid";
  }
  const result = widget.render(ctx);
  if (probe === "import") {
    result.then(() => { globalThis.settled = "invalid"; }, () => { globalThis.settled = "denied"; });
    return "pending";
  }
  if (probe === "ambient") return result.every(x => x === "undefined") ? "denied" : "invalid";
  if (["getter", "proxy", "deep", "wide", "text", "cycle", "next"].includes(probe)) return convert(result);
  return "returned";
};
