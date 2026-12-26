// This script runs before Trunk's module, including on browsers that cannot load Wasm.
globalThis.Aurestia = {};
globalThis.started = new Promise(resolve => {
  addEventListener("TrunkApplicationStarted", () => resolve(window.wasmBindings), {once: true});
});
document.addEventListener("DOMContentLoaded", () => {
  if (!window.isSecureContext || !window.WebAssembly || !window.Worker ||
      !window.AudioWorkletNode || !window.BroadcastChannel || !window.MessageChannel) {
    document.getElementById("status").textContent = "Use a recent browser and open Aurestia over HTTPS.";
    document.getElementById("splash").classList.add("stopped");
  }
});
