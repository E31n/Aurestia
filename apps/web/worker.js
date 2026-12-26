// One audio instance and one library instance. Queued ports keep early messages intact.
// Digest list is generated from the optional dictionary beside this build.
globalThis.Aurestia = {dictionary: () => JSON.stringify({base: location.origin, files: IPADIC_FILES})};
let owner;
self.onmessage = async ({data}) => {
  try {
    switch (data.type) {
      case "start": {
        const wasm = await import("./BINDINGS.js");
        await wasm.default({module_or_path: data.compiled || "./BINARY.wasm"});
        if (self.name === "audio") {
          owner = wasm.decoder(data.commands, data.routing, data.feed, data.rate, data.local);
        } else {
          owner = await wasm.library(data.screen, data.platform, data.commands, data.local);
        }
        postMessage("ready");
        break;
      }
      case "focus": owner?.focused(); break;
      case "reconnect": owner?.reconnected(BigInt(data.source)); break;
      case "stop":
        await owner?.shutdown();
        postMessage("closed");
        break;
    }
  } catch (reason) {
    postMessage(reason === "storage" || reason === "busy" ? reason : "worker");
  }
};
self.onunhandledrejection = () => postMessage("worker");
