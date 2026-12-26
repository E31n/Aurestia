// Run in Trunk's staging directory, after wasm-bindgen has named its JS snippets.
import { copyFileSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { createHash } from "node:crypto";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const stage = process.env.TRUNK_STAGING_DIR;
if (!stage) throw Error("Run this through trunk build");
const here = fileURLToPath(new URL("./", import.meta.url));
const root = join(here, "../..");
const output = name => join(stage, name);
const read = name => readFileSync(join(here, name), "utf8");
const write = (name, data) => writeFileSync(output(name), data);
const moduleName = readdirSync(stage).find(name => name.endsWith(".js") && name.startsWith("aurestia"));
const binary = readdirSync(stage).find(name => name.endsWith(".wasm"));
if (!moduleName || !binary) throw Error("Missing Trunk output");
for (const file of ["manifest.webmanifest", "page.css", "boot.js", "controls.js", "history.js"]) {
  copyFileSync(join(here, file), output(file));
}
copyFileSync(join(root, "crates/au-audio/src/output_web/worklet.js"), output("worklet.js"));
const dictionary = {};
if (process.env.AURESTIA_IPADIC) {
  mkdirSync(output("optional/ja"), {recursive: true});
  for (const name of ["metadata.json", "char_def.bin", "unk.bin", "dict.trie", "dict.valsidx",
                       "dict.vals", "dict.wordsidx", "dict.words", "matrix.mtx"]) {
    const data = readFileSync(join(process.env.AURESTIA_IPADIC, name));
    dictionary[name] = Array.from(createHash("sha256").update(data).digest());
    write("optional/ja/" + name, data);
  }
}
for (const file of ["page.js", "worker.js"]) {
  write(file, read(file).replaceAll("BINDINGS.js", moduleName).replaceAll("BINARY.wasm", binary)
    .replace("IPADIC_FILES", JSON.stringify(dictionary)));
}

// Use the same logo as the desktop splash and the original 256px PNG from its icon.
const brand = join(root, "assets/brand");
const star = readFileSync(join(brand, "aurestia.svg"), "utf8");
write("aurestia.svg", star);
write("icon.svg", star.replace(/<title>/, '<rect width="1254" height="1254" fill="#202127"/><title>'));
const ico = readFileSync(join(brand, "aurestia.ico"));
for (let i = 0; i < ico.readUInt16LE(4); i++) {
  const entry = 6 + i * 16;
  if (ico[entry] || ico[entry + 1]) continue;
  const start = ico.readUInt32LE(entry + 12);
  write("icon.png", ico.subarray(start, start + ico.readUInt32LE(entry + 8)));
}

mkdirSync(output("optional"), {recursive:true});
for (const name of ["NotoSansCJKJP-Regular.otf", "NotoSansCJKJP-LICENSE.txt"]) {
  copyFileSync(join(root, "ui/au-ui-kit/tests/fonts", name), output("optional/" + name));
}

function files(dir = "") {
  return readdirSync(output(dir), {withFileTypes: true}).flatMap(entry => {
    const name = dir + entry.name;
    if (entry.isDirectory()) return name === "optional" ? [] : files(name + "/");
    return /\.(js|mjs|wasm|html|css|svg|png|webmanifest)$/.test(name) ? [name] : [];
  });
}
const list = files().sort();
const hash = createHash("sha256").update(read("sw.js"));
for (const file of list) hash.update(file).update(readFileSync(output(file)));
write("precache.json", JSON.stringify(list));
write("sw.js", read("sw.js").replace("BUILD_ID", hash.digest("hex")).replace("FILES_TO_CACHE", JSON.stringify(list)));
