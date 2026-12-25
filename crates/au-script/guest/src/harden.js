"use strict";

// Runs before anything else. The prototypes lead to the compilers of strings as well.
for (const fn of [function () {}, async function () {}, function* () {}, async function* () {}]) {
  Object.defineProperty(Object.getPrototypeOf(fn), "constructor", {
    value: undefined, writable: false, configurable: false,
  });
}
for (const name of ["Function", "eval", "WebAssembly", "SharedArrayBuffer", "Reflect"]) {
  Object.defineProperty(globalThis, name, { value: undefined, writable: false, configurable: false });
}
