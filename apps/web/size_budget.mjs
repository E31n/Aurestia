import { readFileSync } from "node:fs";
import { brotliCompressSync, constants } from "node:zlib";

const dist = new URL("dist/", import.meta.url);
const files = JSON.parse(readFileSync(new URL("precache.json", dist)));
if (!files.some(name => name.endsWith(".wasm"))) throw Error("Build the client first");
let total = 0;
for (const name of [...files, "sw.js", "precache.json"]) {
  const bytes = readFileSync(new URL(name, dist));
  const size = brotliCompressSync(bytes, {params: {[constants.BROTLI_PARAM_QUALITY]: 11}}).length;
  total += Math.min(size, bytes.length);
}
console.log(total, "bytes, Brotli");
if (total > 12_000_000) throw Error("Web download exceeds 12 MB");
