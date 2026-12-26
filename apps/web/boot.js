// This script runs before Trunk's module, including on browsers that cannot load Wasm.
globalThis.Aurestia = {worklet: "/worklet.js"};
globalThis.started = new Promise(resolve => {
  const failed = () => resolve(null);
  addEventListener("unhandledrejection", failed, {once:true});
  addEventListener("TrunkApplicationStarted", () => {
    removeEventListener("unhandledrejection", failed);
    resolve(window.wasmBindings);
  }, {once:true});
});
document.addEventListener("DOMContentLoaded", () => {
  if (!window.isSecureContext || !window.WebAssembly || !window.Worker ||
      !window.AudioWorkletNode || !window.BroadcastChannel || !window.MessageChannel) {
    document.getElementById("status").textContent = "Use a recent browser and open Aurestia over HTTPS.";
    document.getElementById("splash").classList.add("stopped");
  }
});
