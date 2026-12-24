"use strict";

// Install before any widget module is declared. These prototype paths still
// reach string compilers when only the two globals have been removed.
for (const fn of [function(){}, async function(){}, function*(){}, async function*(){}]) {
  Object.defineProperty(Object.getPrototypeOf(fn), "constructor", {
    value: undefined, writable: false, configurable: false
  });
}
for (const name of ["Function", "eval", "WebAssembly", "SharedArrayBuffer", "Reflect"]) {
  Object.defineProperty(globalThis, name, { value: undefined, writable: false, configurable: false });
}
