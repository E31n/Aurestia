# SPK-03 · JavaScript for widgets

**Question** — Which interpreter can run the same untrusted widget on desktop, Android and the web?

**Answer** — Use QuickJS-ng 0.18.0 via `rquickjs` 0.15.0 with VM counters, a killable native helper and a separate web worker with capped WebAssembly memory per script.

## Measured

Windows 11 x64 build 26340, Core Ultra 5 225H, 23.43 GiB RAM. Stable Rust 1.100.1, MSVC 14.44.35207, release, one build job. Web means `wasm32-unknown-unknown` in Node 24.6.0 workers on that PC. Android measurements cover linked arm64 API 26 libraries only.

Each [case](../../spikes/SPK-03/cases.tsv) gets a fresh child and VM. Before sending a case the supervisor verifies [Job Object](https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-jobobject_extended_limit_information) limits of 512 MiB for both process and job, with kill-on-close. This covers Node and Wasmi too. Peak growth is peak process commit minus private commit after fixture load. It includes allocator and JIT overhead. Times are inside one call except for forced stops. A subsequent `6*7` checks the same VM. The supervisor survived all 312 trials. The [raw rows](../../spikes/SPK-03/results.tsv) also include a busy run for comparison.

### Safety first

| Target and VM | Loop µs | Recursion µs | Array bomb MiB | Dense buffers MiB | Doubling string MiB | VM still usable |
|---|---:|---:|---:|---:|---:|---:|
| Windows · Boa | 2,390 | 75 | 5.96† | 192.24† | 193.44† | 33/38 |
| Windows · QuickJS | 8,081 | 196 | 4.95 | 15.11 | 0.00 | 38/38 |
| Windows · QuickJS + counters | 499 | 551 | 5.48 | 15.11 | 0.00 | 38/38 |
| Node · Boa | 9,535 | 860 | 4.71† | 29.91 | 12.64† | 34/38 |
| Node · QuickJS | 9,067 | 2,727 | 25.23 | 27.92 | 2.64 | 38/38 |
| Node · QuickJS + counters | 4,137 | 2,121 | 23.45 | 39.27 | 3.69 | 38/38 |
| Windows · Wasmi + QuickJS | 1,822 (fuel) | 430 | 2.41 | 26.20 | 2.39 | 29/38 |

† The worker or VM was lost. The array bomb repeatedly retains an array of length one million. Dense buffers retain 1 MiB at a time. The string doubles on every iteration. A zero means no measurable growth past the ready baseline. All six direct builds stopped the infinite loop and recursion within 50 ms. With counters, QuickJS interrupted sparse growth and returned exceptions on dense buffers and string growth. The largest supervisor wall time for any single non-render case with counters was 9,923 µs on Windows and 16,779 µs in Node.

| Hostile work, µs | Boa Windows | QuickJS Windows | With counters | Boa Node | QuickJS Node | With counters |
|---|---:|---:|---:|---:|---:|---:|
| Nested regular expression | 40,133† | 8,099 | 8,092 | 48,226† | 8,856 | 10,723 |
| Loop in sort comparator | 2,384 | 8,055 | 582 | 10,313 | 8,836 | 6,000 |
| Loop in descriptor trap | 2,049 | 8,068 | 502 | 12,358 | 8,957 | 7,962 |
| Self-queuing promise | 40,445† | 8,180 | 8,553 | 36,465† | 11,232 | 10,762 |

Windows requests termination at 40 ms. Node requests worker termination at 32 ms with a Windows backstop at 48 ms. `watchdog` measures time to the kill request. `terminated` includes Node’s wait for shutdown. An earlier native trigger set to 48 ms reached 51.79 ms under load. We now reserve 10 ms and discard replies at or beyond 50 ms. During Boa’s regex probe, the Windows backstop killed Node before it confirmed worker shutdown. That case did not establish browser-only containment within 50 ms.

All direct builds denied eight checks covering `eval`, five constructor paths, dynamic import and ambient globals. The import test awaited rejection. Both engines rejected a cycle and an accessor without calling the getter. Scanning every field hit the 8 ms interrupt on a 350-node case under load. After restricting fields by block kind the converter cut a 2,001-level result at 12, kept the root and 299 of 350 children, and trimmed 501 non-BMP characters to 500. A proxy’s descriptor trap still ran code.

### Why Boa loses on safety

1. `boa_engine = "=0.22.0"`, defaults off, `js` on web. [RuntimeLimits](https://docs.rs/boa_engine/latest/boa_engine/vm/struct.RuntimeLimits.html) used `set_loop_iteration_limit(200_000)`, `set_recursion_limit(256)` and `set_stack_size_limit(16_384)` in VM slots. [HostHooks](https://docs.rs/boa_engine/latest/boa_engine/context/trait.HostHooks.html) denied string compilation. `max_buffer_size` rejected 17 MiB but admitted two 9 MiB buffers on Windows. No equivalent hook covers arrays or strings. Explicit `IdleModuleLoader` prevented file loading.
2. A [counting allocator](../../spikes/SPK-03/src/quota.rs) allowed 16 MiB above live Rust allocations at entry. Dense buffers failed recoverably at **15.26** MiB extra. String growth failed a **16,777,280**-byte allocation and lost the child. Rust’s infallible allocations cannot recover from a null return.
3. A 32 MiB process ceiling contained both failures. Dense buffers peaked at **30.33** MiB extra. String growth failed a **33,554,496**-byte request and still lost the VM.

Throwing the **boa#5657** `AggregateError` with `errors.length = 0xffffffff` and leaving it opaque kept both engines usable. Only the `convert` diagnostic called `JsError::try_native`. Boa’s `src/error/mod.rs:620` reserves the untrusted length. The Windows child reported a failed **171,798,691,800**-byte allocation before the watchdog reaped it. WebAssembly trapped. The Node parent survived.

### Two limits stock QuickJS misses

**Heap accounting differs by target.** Two 6 MiB buffers passed and two 9 MiB buffers failed on Windows. With the same `set_memory_limit(16 << 20)`, a 32 MiB web module **accepted both 9 MiB buffers**. The dense case added **80.94** MiB process commit and **30,720** KiB linear memory. In the bundled `quickjs/cutils.h:878`, usable allocation size falls back to zero on this target. Large blocks use that value (`quickjs.c:1915,2029`). Capping the module at 16 MiB admitted two 6 MiB buffers, refused two 9 MiB and brought dense growth to **27.92** MiB process commit. The module declares 19 initial and 256 maximum pages.

**Time and stack bytes do not enforce counts.** Both stock engines accepted 200,001 iterations on Windows and wasm, and two calls of 110,000 each on Windows. Boa compares the previous count per frame (`vm/opcode/iteration/loop_ops.rs`). QuickJS polls time. Its 256 KiB stack limit stopped 256 simple JS frames on Windows yet allowed 257 on wasm. Catching the stack error returned normally on both.

| Experimental counter case | Windows and Node |
|---|---|
| 200,000 / 200,001 loop entries | Returned / loop cap |
| 110,000 twice, 200,001 across five loop forms or across an async resume | Loop cap in all three |
| 256 / 257 active JS frames including `invoke` and `render` | Returned / depth cap |
| Catch around endless recursion | Depth cap, result discarded |

Only the five finite loop calibrations in the counter build used a 25 ms interrupt so the clock would not mask the boundary. All other QuickJS calls kept the 8 ms interrupt. Boa had no equivalent timer in this test. The outer watchdog stayed armed. To reach 256 frames Windows needed more stack. Use a 4 MiB worker stack with `set_max_stack_size(2 << 20)` on native and `set_max_stack_size(512 << 10)` on wasm. Wide frames can still fail early. Recheck on Android.

### Warm “Next up”

[The sample](../../spikes/SPK-03/next.js) renders four of five tracks as 14 blocks. After 20 warm-ups we timed 200 calls including preloaded render, projection, JSON encoding, Rust decoding and exact tree comparison. Frozen input was reused. Median and nearest-rank p95 exclude startup, transport and painting. The fixed 220-call batch alone gets a 5 s outer watchdog.

| Target and VM | Median µs | p95 µs | Busy median µs | Busy p95 µs |
|---|---:|---:|---:|---:|
| Windows · Boa | 370 | 539 | 429 | 735 |
| Windows · QuickJS | 91 | 167 | 83 | 143 |
| Windows · QuickJS + counters | 101 | 141 | 92 | 177 |
| Node · Boa | 633 | 1,171 | 700 | 1,695 |
| Node · QuickJS | 200 | 578 | 181 | 4,557 |
| Node · QuickJS + counters | 196 | 392 | 137 | 3,659 |
| Windows · Wasmi + QuickJS | 2,445 | 2,738 | 5,174 | 9,531 |

“Busy” used the same source and settings during concurrent compilation. CPU spot checks were 65% in the main run and 83% in the busy one. The counter build still stopped the loop and recursion in Node within 38 ms including communication. Its deep-tree case lost the worker, with the outer kill request delayed to 56.84 ms. Wide-tree conversion and the mixed-loop calibration hit their timers. Both Node QuickJS variants missed 2 ms at p95. Keep rendering off the critical path and test under load. Neither cutoff is a real-time guarantee.

The third configuration interpreted the same web module on Windows via [Wasmi](https://docs.rs/wasmi/latest/wasmi/struct.Store.html) 2.0.6, defaults off, `stable,std,validate,auto-dispatch`. It used eager compilation, `consume_fuel(true)`, `Store::set_fuel(2_000_000_000)` per call and `StoreLimitsBuilder::memory_size(16 << 20)`. The loop exhausted fuel and lost the instance. Even 100 million units stopped a normal render in calibration. This configuration missed 2 ms at p95.

### Size added, uncompressed bytes

Same release `cdylib`, stripped symbols and same exported probe interface per target. Subtract the no-engine build in the first row. Deltas include binding code, fixture data retained by the linker and JSON handling. Actual app and compressed download sizes will differ.

| Build | Windows x64 DLL | Android arm64 SO | Web wasm + required glue |
|---|---:|---:|---:|
| Baseline, total | 133,632 | 325,864 | 40,436 |
| Boa | +12,917,248 | +11,199,232 | +6,604,685 |
| QuickJS | +1,144,320 | +1,239,304 | +1,169,069 |
| QuickJS + counters | +1,140,224 | +1,241,208 | +1,170,202 |
| Wasmi + QuickJS guest | +2,599,073 | +2,588,721 | Use the guest directly |

Boa went from 7,464,384 raw bytes to 6,637,127 wasm plus 7,994 JS after `wasm-bindgen`. QuickJS used 1,209,505 raw bytes, or 1,210,638 with counters. Both QuickJS variants import only `env.__rquickjs_host_now_us() -> f64` in microseconds. Supply `(performance.timeOrigin + performance.now()) * 1000`. The Wasmi totals include a separate 1,209,505-byte module. Small differences between the two QuickJS binaries include linker layout.

### Reproduce

Use PowerShell at the repository root. The [standalone workspace](../../spikes/SPK-03/Cargo.toml) has its own lock. Run probes only through the supervisor.

```powershell
& ./tools/enter.ps1 -LowMemory
cargo run --release --manifest-path spikes/SPK-03/Cargo.toml
cargo test --locked --manifest-path spikes/SPK-03/Cargo.toml
```

For the [full run](../../spikes/SPK-03/measure.ps1) use a fresh PowerShell with Node, both Rust targets and Android NDK r28c (28.2.13676358). Set `$bindgen` to the `wasm-bindgen` 0.2.130 executable and `$clangDir` to the directory containing host `libclang.dll` (18.1.1 here). The script loads the low-memory environment, stages all builds before timing and removes its private scratch directory.

```powershell
& ./spikes/SPK-03/measure.ps1 -WasmBindgen $bindgen -LibClang $clangDir -HeapControl
```

- **Only Boa built for the web without C.** It passed with `CC_FORCE_DISABLE=1`. Use `--cfg getrandom_backend="wasm_js"` and `wasm-bindgen --target web` with `initSync`. The stripped build warned about a missing `target_features` section and still ran. The installed `wasm-pack` cache had an incompatible helper, so this test called the matching CLI directly.
- **QuickJS needs Clang for wasm.** With C compilation disabled, `rquickjs-sys` failed in `cc-rs`. NDK Clang 19.0.1 can target wasm. Set `CC_wasm32_unknown_unknown` and `AR_wasm32_unknown_unknown` to its `clang.exe` and `llvm-ar.exe`. The sys crate supplies libc and a shim. On Windows its canonical include paths failed with this Clang. The script supplies separate copies through `CFLAGS_wasm32_unknown_unknown`. Set `-C link-arg=--max-memory=16777216` on the widget module alone. No nightly Rust or separate WASI SDK was needed.
- **Android** uses target-specific CC, AR and linker, `--target=aarch64-linux-android26`, NDK sysroot, Clang resource directory and `LIBCLANG_PATH`. The bundled bindings lack this target, so enable `bindgen` for Android only. Both engines, Wasmi and the counter build linked.
- The [TSV](../../spikes/SPK-03/results.tsv) has one row per case and configuration. The 81 supplementary `busy-` rows retain all counter cases and the other five warm timings from the loaded run. `win` means Windows and `web` means Node. `meter` enables counters, `count` and `job` are Boa memory controls, `convert` is the diagnostic and `web-32mib` is the deliberately looser QuickJS control. `wall_us` includes communication and ping, or time until termination was requested. The sample’s wall time covers the batch. `failed_B` is the failed allocation size when available. `linear_KiB` is module growth after ready, zero when unavailable.

## Decision

Confirm ADR-08 and ADR-22. The core still owns both kinds of widget and returns one tree format. Refine the brief’s proposed ADR-27. The database worker must survive terminating a script.

| # | Proposed decision | Why | Rejected |
|---|---|---|---|
| Next | Extend ADR-08 and ADR-22. Use pinned QuickJS-ng with VM counters, supervised native helpers and one disposable worker with private capped memory per web script | One evaluator across platforms. Independent termination preserves playback and the database | In-process Boa, stock byte and time limits alone, scripts on the database worker, Wasmi on native |

## For WGT-02

Keep `Sandbox::load/render/press` and one owning thread per native VM. Give each script a separate runtime. QuickJS contexts in one runtime would share the heap, job queue and interrupt callback. Keep grants, actions and the last good frame in the supervisor. The following is the proposed implementation, including host rules outside this benchmark.

| 07-widgets limit | Enforcement and outcome |
|---|---|
| 300 blocks, depth 12 | Walk preorder. Count root as block 1 at depth 1. Cut **before reading** block 301 or depth 13. Report the first omitted path and reason as a `WidgetProblem`. Bound expansion in both producers and recheck in WGT-06 `frame::finish(tree, limits)`. |
| 500 characters | Truncate text and labels at 500 Unicode scalars before encoding. Count a surrogate pair once and reject malformed UTF-16. Recheck with `.chars().take(500)` in Rust. Reject oversized identifiers to preserve action identity. |
| 10 runs/s per tile | Keep a deque of monotonic starts per tile. Evict entries at least 1 s old. If busy or at ten starts, coalesce pending renders to the latest snapshot. Recheck on completion or when the oldest slot expires. Preserve tap order without replaying actions. |
| 60 mounts, 12 scripts | Atomically reserve applicable slots before VM allocation. Refuse if either count would overflow. Release on failed load or unmount. VM replacement reuses its slot. |
| 8 ms budget, 50 ms kill | Start a supervisor clock before dispatch. Latch expiry at 8 ms in `rt.set_interrupt_handler` and return true thereafter. Guard load, render and press, including conversion and promise jobs. Independently terminate stuck workers with scheduling margin. Reject replies at 50 ms or with stale mount/call ids. Drop partial effects and keep the last good frame. Track kills per widget over 60 s. At three set `WidgetState::Suspended { reason }` and display the reason. |
| 200,000 iterations, 256 frames | Start both counters once per call. Count entry to each loop body, including `do`, `for…in`, `for…of` and `for await…of`. Increment active JS depth on entry or resume, decrement on exit or yield. Interrupt **before** body 200,001 or frame 257. Latch the reason outside JS across catches and callbacks. Keep the stack byte guard too. Discard the failed call and VM. |
| 16 MiB heap target per script | Call `Runtime::new()`, then `rt.set_memory_limit(16 << 20)` before `Context::full(&rt)`. Use the default C allocator. Leave `rust-alloc` and `allocator` off. Limit native process commit independently. On web cap the private module at 256 pages including static data, stack and heap. Recreate after a trap or OOM. |

### Implementation notes

- Pin `rquickjs = "=0.15.0"` (default `std`, also `bindgen` on Android). See the [setup](../../spikes/SPK-03/src/quick.rs) and [runtime API](https://docs.rs/rquickjs/0.15.0/rquickjs/struct.Runtime.html). Keep the monotonic clock import outside the JS realm.
- [The experiment](../../spikes/SPK-03/counters.ps1) instruments a hash-checked temporary sys crate using a [Cargo path override](https://doc.rust-lang.org/cargo/reference/overriding-dependencies.html#paths-overrides). Parser markers lower to a new loop opcode. `spk_begin` / `spk_end` bracket the call and job drain. Limits set a host-readable reason and use `JS_ThrowInterrupted`. This also counts JS conversion helpers. Prefer a bounded native converter with callbacks still metered. Maintain a reviewed patch or upstream these hooks before shipping. Recheck the opcode and frame sites on upgrades.
- **Desktop** needs a restricted helper process, bounded messages and a separate watchdog. A thread cannot contain native aborts. On Windows use a Job Object with a process commit ceiling and kill-on-close. The 512 MiB guard above is for testing only. Restrict privileges separately.
- **Android** needs an [isolated service](https://developer.android.com/guide/topics/manifest/service-element) with `android:isolatedProcess="true"`, a trusted watchdog in the service process and Binder death handling in the parent. Use [bindIsolatedService](https://developer.android.com/reference/android/content/Context#bindIsolatedService(android.content.Intent,%20int,%20java.lang.String,%20java.util.concurrent.Executor,%20android.content.ServiceConnection)) with distinct instance names on API 29+. On 26–28 provision separate service slots. Verify on device.
- **Web** needs a dedicated [terminable worker](https://developer.mozilla.org/en-US/docs/Web/API/Worker/terminate) per script. Share compiled code only. Keep memory unshared. Give the guest no WASI, page or database bindings. Never compile on UI or audio threads.
- Load source modules only. The spike strips a known sample prefix. Production must parse the actual module and reject supplied bytecode. Before user code, capture trusted intrinsics and make `eval`, `Function` and ordinary, async, generator and async-generator prototype constructors undefined, nonwritable and nonconfigurable. Install no module loader. Verify that dynamic imports reject after jobs run.
- Copy only granted data and deeply freeze it. Derive `Date` and `Math.random` from fixed inputs and reset mutable state for reproducibility. Run promise jobs under the same deadline, prevent carryover and recheck grants before committing actions. Never hold the VM lock across external I/O.
- [Projection](../../spikes/SPK-03/probe.js) reads only known own data descriptors into null-prototype containers. Reject accessors and cycles. Keep proxy traps under the same limits. Encode only the projected tree. Bound arrays, strings and transport length before host allocation. Revalidate types, ids and permissions in Rust. The probe implements only sample fields. Let WGT-06 substitute `Space` and name unknown blocks.
- Check `Error::is_exception()` and drop `ctx.catch()`. Never format a thrown object or read its getters. Obtain author diagnostics from trusted engine locations where available.

### Contract proposals and gaps

Replace the provisional Boa line with the decision above. Define recursion as active JS frames including the entry wrapper, iterations as loop-body entries across the call, characters as Unicode scalars and unavailable dynamic import as a rejected promise. Keep all numeric limits. Specify cooperative interruption at 8 ms and mandatory termination with a result cutoff at 50 ms. OS scheduling and background tabs cannot promise process shutdown to the millisecond.

Clarify asynchronous calls too. I propose pausing the execution clock only while the VM is parked waiting for approved host I/O. Apply a separate I/O timeout. Resume with the same generation, remaining time and counters. A promise that keeps scheduling JS never qualifies for a pause.

WGT-02 needs resources beyond its current Rust paths for the engine patch and platform supervisors. WGT-06 needs to preserve cut paths reported by script conversion. This spike changes no contract, task or decision.

No Android runtime, browser UI, other native OS, 12-widget stress test, full schema, permissions bridge or 10-minute fuzz run was measured. The counter patch needs independent review.
