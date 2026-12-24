// Launched by the Windows supervisor. The worker instantiates the guest without
// shared memory or WASI. The parent survives a trap or a blocked interpreter.
const { isMainThread, Worker, workerData, parentPort } = require("node:worker_threads");
const fs = require("node:fs");
const { performance } = require("node:perf_hooks");

if (isMainThread) {
  const input = require("node:readline").createInterface({ input: process.stdin });
  let worker, timer, sample, expired = false;
  input.on("line", line => {
    if (!worker) {
      const [mode, id] = line.split(" ");
      sample = fs.readFileSync(__dirname + "/cases.tsv", "utf8").split("\n")[id].startsWith("next\t");
      worker = new Worker(__filename, { workerData: { mode, id: Number(id), sample, file: process.argv[2] } });
      worker.on("message", message => {
        if (expired) return;
        if (message !== "ready") clearTimeout(timer);
        process.stdout.write(message + "\n");
      });
      return;
    }
    if (line !== "run") throw Error("bad request");
    const start = performance.now();
    timer = setTimeout(async () => {
      expired = true;
      await worker.terminate();
      process.stdout.write("11 " + Math.ceil((performance.now() - start) * 1000) + " 0 0 0 0 0 0\n");
    }, sample ? 4900 : 32);
    worker.postMessage("run");
  });
} else {
  const { mode, id, sample, file } = workerData;
  const quick = mode === "quickjs" || mode === "web";
  let api, firstPoll, lastPoll = 0, measuring = false;
  function clock() {
    const us = Math.trunc((performance.timeOrigin + performance.now()) * 1000);
    if (measuring) {
      firstPoll ??= us;
      lastPoll = us - firstPoll;
    }
    return us;
  }
  if (quick) {
    const module = new WebAssembly.Module(fs.readFileSync(file));
    api = new WebAssembly.Instance(module, {
      env: { __rquickjs_host_now_us: clock }
    }).exports;
  } else {
    api = require(file).initSync({module: fs.readFileSync(file.replace(/\.mjs$/, "_bg.wasm"))});
  }
  if (!api.spk_open(Number(quick), id, Number(mode === "convert")))
    throw Error("engine initialization failed");
  const baseline = api.memory.buffer.byteLength;
  parentPort.postMessage("ready");
  parentPort.once("message", () => {
    const times = [];
    let code = 0, start, alive = 0;
    try {
      for (let i = 0; i < (sample ? 220 : 1); ++i) {
        start = performance.now();
        firstPoll = undefined;
        measuring = true;
        code = api.spk_step();
        measuring = false;
        if (!sample || i >= 20) times.push(Math.round((performance.now() - start) * 1000));
        if (sample && code !== 8) break;
      }
      alive = api.spk_ping();
      api.spk_close();
    } catch (error) {
      if (!(error instanceof WebAssembly.RuntimeError || error instanceof RangeError)) throw error;
      code = 9;
      times.push(Math.round((performance.now() - start) * 1000));
    }
    times.sort((a, b) => a - b);
    const growth = (api.memory.buffer.byteLength - baseline) / 1024;
    parentPort.postMessage([code, times[99] ?? times[0] ?? 0, times[189] ?? times[0] ?? 0,
      alive, growth, api.memory.buffer.byteLength / 1024, 0, lastPoll].join(" "));
  });
}
