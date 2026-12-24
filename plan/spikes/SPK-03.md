# SPK-03 · JavaScript for widgets

**Question** — Which interpreter can run the same untrusted widget on desktop, Android and the web?

**Answer** — Use stock QuickJS-ng 0.18.0 via `rquickjs` 0.15.0 in one private WebAssembly instance per widget. On native, precompile it for Wasmtime 52.0.1 and use both fuel and epochs. On the web, run the same portable module in a disposable worker.

This recommendation needs the proposed changes to the loop, recursion and heap rows below. No contract or decision has changed.

## Measured

Windows 11 x64 build 26340, Core Ultra 5 225H, 23.43 GiB RAM. Stable Rust 1.100.1, release with stripped symbols, MSVC 14.44.35207. Web measurements used Node 24.6.0 workers with `wasm32-unknown-unknown` on that PC. Android results are linked arm64 API 26 shared libraries built with NDK r28c, without device timings.

All unbounded probes ran in fresh children under a verified [Windows Job Object](https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-jobobject_extended_limit_information) with kill-on-close and hard 512 MiB process and job limits. The supervisor releases the case only after assignment. This is a lab precaution, including for Node. Wasmtime runs in the same process as its Rust host inside the child.

### One guest, three native policies

The [44 cases](../../spikes/SPK-03/cases.tsv) now use real ES modules. Ready means only trusted setup is done. The first call includes source parsing, linking, evaluation, a default export lookup, render, promise jobs and conversion. All three Wasmtime policies and the web worker use the same guest bytes. The Wasmtime import returns a fixed clock so QuickJS cannot mask a missing outer trap. The web worker supplies real monotonic time. See [current timings](../../spikes/SPK-03/runtime.tsv), [startup](../../spikes/SPK-03/startup.tsv) and [expected results](../../spikes/SPK-03/expected.tsv).

| Host and policy | Warm p50 / p95 µs | Loop µs | Recursion µs | Regex µs | Array bomb MiB | Dense MiB | Doubling MiB |
|---|---:|---:|---:|---:|---:|---:|---:|
| Windows · Wasmtime epoch | 187 / 255 | 9,557 | 772 | 9,204 | 1.75 | 14.03 | 0.00 |
| Windows · Wasmtime fuel | 173 / 227 | 3,703 | 754 | 1,921 | 0.75 | 14.03 | 0.00 |
| **Windows · both** | **207 / 307** | **3,021** | **561** | **2,543** | **0.75** | **14.03** | **0.03** |
| **Web · QuickJS guest** | **243 / 323** | **8,907** | **4,018** | **9,096** | **25.125** | **51.64** | **14.07** |
| Windows · Wasmi, current guest | 2,327 / 4,768 | — | — | — | — | — | — |
| Windows · native QuickJS | 89 / 152 | 8,059 | 313 | 8,125 | 5.46 | 15.14 | 0.00 |
| Windows · native Boa | 360 / 531 | 3,013 | 480 | 40,329† | 6.04† | 175.14† | 193.41† |

† Lost the child. Boa also lost both self-queuing promise cases. A low peak at forced termination does not establish a heap limit. The timing runs were sequential on a shared PC. Shared load limits the precision of any overhead estimate. For Wasmi, only the sample and the six new module probes were rerun. The appendix has the original full comparison.

“Next up” renders 14 blocks for four of five tracks. After 20 warm-ups, 200 calls reuse frozen input and include projection, JSON encoding, Rust decoding and exact tree comparison. Median and nearest-rank p95 exclude transport, setup and painting. Only this fixed batch and the 12-mount test get a 5 s outer watchdog. Other times above measure a single call. Peak growth is peak process commit minus private commit at ready.

The combined policy kept **28** stores alive and hit **14** fuel traps plus **2** Wasm stack traps. In all 16 trap cases, the host dropped the store, created a replacement, rendered the exact “Next up” tree and checked `6*7`. The web worker answered all 44 pings in the original instances. The slowest single-case wall times including recovery were 5,661 µs native and 12,832 µs web. The two 9 MiB buffers failed on both. Peak **linear memory** in the dense case was 15,808 KiB on both.

- **Loading.** Top-level `while(true){}` stopped in 2,897 µs with both guards and 9,388 µs on web. Self-queuing jobs scheduled at module scope stopped in 3,707 and 10,068 µs. Top-level `await` completed. Syntax errors and static imports failed at module loading. Dynamic import rejected after jobs ran. With hardening disabled, all eight native controls exposed the probed surface. With it enabled, both hosts denied those paths, including evaluation at module scope.
- **Conversion.** Both rejected getters and cycles and cut the deep, wide and text results correctly. The hostile descriptor proxy stopped in 2,811 µs native and 8,953 µs web. The sort comparator stopped in 2,677 and 8,837 µs. Throwing the opaque `AggregateError` produced an ordinary exception on both.
- **Fuel.** A trial cap of 8 million stopped valid work. The 2 × 6 MiB control used 12,732,376 units, the 2,001-level input used 8,616,306 and the 350-child input cut at 300 used 16,021,350. The first “Next up” call consumed 2,353,090 and the last warm call 1,837,986. **40 million** leaves about 2.5× the largest completed case here. Recalibrate after guest, engine or schema changes. It is a work ceiling, with no fixed conversion to milliseconds.
- **Changed semantics.** The native limit stopped even the empty 200,000-turn loop. Both selected paths allowed 257 small JS frames. Catching endless recursion returned on web but could not catch Wasmtime’s stack trap. The self-queuing promise ran out of fuel across jobs. The finite `resumed` script may already run out before its first await. Only the temporary counter build checks the literal JS boundaries.
- **Load sensitivity.** The default web test also recorded a 2,758 µs p95 against the 2,000 µs target. An isolated rerun with the same binary gave 852 µs. Both rows are retained. The guest and fixture were identical. The measurements do not isolate scheduling and compilation costs.

### Twelve live scripts

| Wasmtime | Shared setup µs | Per store + first frame p50 / p95 µs | First store extra KiB | All 12 incl. shared setup µs | All 12 private MiB |
|---|---:|---:|---:|---:|---:|
| Epoch | 3,325 | 977 / 1,410 | 1,540 | 15,480 | 22.20 |
| Fuel | 3,856 | 1,096 / 2,115 | 1,512 | 18,655 | 22.48 |
| **Both** | **4,155** | **1,119 / 1,441** | **1,536** | **17,815** | **22.93** |

Each row in [the startup log](../../spikes/SPK-03/startup.tsv) keeps every previous store alive. Row zero includes engine creation, deserialization, linking and the shared ticker if enabled. Each new store gets a fresh QuickJS runtime. First-frame time includes loading the sample. Private commit is relative to before creating the engine. The per-store percentiles use the nearest ranks among twelve identical scripts. Their private linear memories total 17,664 KiB. The test then pings all twelve and separately grows an unbounded test memory to 256 pages. The limiter rejected page 257 in every mode. This checks the store independently of the guest’s own declared maximum.

### What ships

[Sizes and link results](../../spikes/SPK-03/sizes.tsv) are uncompressed bytes. Each native build embeds a **single** precompiled artifact. Subtract the matching stripped no-engine library with the same exported probe interface. Embedded bytes are already included in the added bytes.

| Configuration | Windows embedded | Windows added | Android embedded | Android added |
|---|---:|---:|---:|---:|
| Epoch | 4,533,752 | 5,333,504 | 4,345,008 | 5,168,936 |
| Fuel | 4,877,888 | 5,657,600 | 4,607,248 | 5,413,864 |
| Both | 5,304,048 | **6,104,064** | 5,000,592 | **5,824,440** |

The combined builds leave 800,016 bytes on Windows and 823,848 on Android for the runtime, host glue and linker layout after subtracting the artifact. The browser uses **1,217,795 bytes**, **+1,177,012** over its baseline, with no binding generator or separate JS glue for QuickJS. The twelve build-script copies and the browser guest had the same SHA-256, `cce7e0621ff1809948ad3fe8a2bbc1ade7143d1f0108cc74c198c644aaedae85`. The compiled machine code differs by architecture and policy. The guest includes the fixed fixtures and test interface. These are spike costs. Repeat the size check with the production API.

With default features off, the literal `runtime`-only build failed to link on Windows with LNK1120 for `wasmtime_tls_get` and `wasmtime_tls_set`. Version 52.0.1 selects its custom OS interface when `std` is off. Use **`runtime,std`** in the application. `cargo tree -e normal,features` for the single-policy build shows no `cranelift-codegen`, `wasmtime-internal-cranelift` or native QuickJS. Some Cranelift data structures remain. All three Android libraries linked. `llvm-readelf` confirmed AArch64 and the exported ABI. The combined library needs only `libdl.so` and `libc.so`. [Wasmtime lists Android as supported with less testing](https://docs.wasmtime.dev/stability-platform-support.html). Device startup, trap handling and performance still need verification.

## Decision

Choose Wasmtime with both guards on native. Each script gets bounded WebAssembly memory. Fuel gives a repeatable work ceiling across jobs and expensive built-ins. Epochs enforce elapsed time even if the device processes fewer units per millisecond. Guest C memory errors are confined to the guest within the WebAssembly sandbox’s guarantees. A compromised engine can still forge guest output. Keep permissions and final validation in Rust. Wasmtime itself, the trusted build and the host imports remain in the trusted computing base.

| Native approach | Trade-off |
|---|---|
| Stock native QuickJS plus helpers | Smallest and fastest here. A process boundary is needed for native faults. Adds platform-specific process isolation, watchdogs, IPC, quota accounting and recovery. |
| Wasmi plus the browser guest | Small footprint and no native-code artifact. Missed 2 ms on both the original and current guest. The new self-queuing module took 39,296 µs to stop with Wasmi. |
| Wasmtime plus the browser guest | Meets the target without a helper. Costs about 6 MB uncompressed per architecture, a trusted precompile step and on-device qualification. Fuel and epoch checks each add code. |

**Fallback if Android qualification fails.** Use one [isolated service](https://developer.android.com/guide/topics/manifest/service-element) for all scripts, with QuickJS in its own small library and one runtime per widget. Serialize dispatch so there is one known in-flight widget. An independent watchdog in the service can end it if the VM sticks. On Binder death the app drops pending effects, restarts the service and remounts unaffected scripts. Charge the failure only to the in-flight widget and suspend only that widget when it reaches the kill threshold. Keep playback, grants and last frames outside the service. Twelve isolated services would multiply process overhead. Desktop would need a restricted helper, bounded messages and a separate supervisor on each OS.

**Why retire the counters.** The [temporary experiment](../../spikes/SPK-03/counters.ps1) established that the literal 200,000 / 256 boundary is implementable. It adds parser markers, an opcode and frame hooks to a hash-checked private copy of the sys crate. These counts miss expensive work in built-ins. They do not justify a continuing C fork here. If exact JS counts are retained, WGT-02 needs an upstream change or a reviewed, pinned `rquickjs-sys` fork through `[patch.crates-io]`. Never ship the experiment script. Start the loop counter once per logical call, preserve the accumulated count across jobs and host waits, pop active frames on yield and charge them again on resume. Latch the first breach outside JS. The new native control hit the loop cap during module loading in 572 µs. The test bracket covers immediately queued jobs, including `for await`. It does not implement parked host I/O.

Confirm ADR-08 and ADR-22. Refine the brief’s proposed ADR-27 so killing a script worker leaves the database worker alive.

| # | Proposed decision | Why | Rejected |
|---|---|---|---|
| Next | Run stock QuickJS-ng as one private WebAssembly instance per script. Use precompiled Wasmtime with fuel and epochs on native and a dedicated worker on web | Shared evaluator, bounded linear memory and recoverable guest traps | In-process native JS, platform helpers as the default, Wasmi, a permanent counter fork, scripts on the database worker |

## For WGT-02

Keep `Sandbox::load/render/press`. Share a single trusted engine and compiled module. Give each script its own store, instance, runtime, context, globals, job queue and generation number. Use background workers with native stack headroom. This test used 4 MiB on Windows. Keep the UI, audio, database and authorization outside this boundary. The scheduling and permission rules here are proposed host work.

| 07-widgets limit | Enforcement and outcome |
|---|---|
| 300 blocks, depth 12 | Walk preorder with root at 1 and depth 1. Cut before reading block 301 or level 13. Return the first omitted path and reason as a `WidgetProblem`. WGT-06 rechecks in `frame::finish(tree, limits)` for both producers. |
| 500 characters | Count Unicode scalars. Trim text and labels before encoding. Reject malformed UTF-16 and oversized identifiers. Recheck with `.chars().take(500)` in Rust. |
| 10 starts/s per tile | Keep a deque of monotonic starts per tile. Evict entries at least 1 s old. When busy or at ten starts, coalesce renders to the latest snapshot. Recheck when the call completes or a slot expires. Preserve tap order without replaying actions. |
| 60 mounts, 12 scripts | Reserve applicable slots atomically before VM allocation. Refuse overflow. Release on failed load or unmount. A replacement retains its slot. |
| 8 ms budget, 50 ms kill | Start before dispatch. On native arm the store with the remaining budget and an independent ticker. On web latch expiry in `Runtime::set_interrupt_handler` and have a separate parent request termination at 32 ms. Reject late results at 50 ms and stale generations on every host. Stop jobs and discard staged effects. Keep the last good frame. After three kills within a rolling 60 s set `WidgetState::Suspended { reason }` and display the reason. |
| 200,000 iterations, 256 frames | **Propose replacing this row.** Use 40,000,000 Wasmtime fuel units per native call plus a 512 KiB Wasm stack. Use a 256 KiB QuickJS stack byte guard and the time budget everywhere. Web has no Wasmtime fuel. On trap drop the store, never re-enter it, and report the reason. A caught JS stack exception alone does not prove a kill. |
| 16 MiB heap target | **Propose a private linear-memory maximum** of 256 × 64 KiB pages per script, including static data, the guest shadow stack, Rust and JS allocations. Set it in the guest linker and again in native stores. Keep QuickJS’s own quota as a secondary check. Account separately for executable code, VM metadata, host buffers and native stacks. |

### Build and embed

1. Pin `rquickjs = "=0.15.0"`, default `std`, with its bundled QuickJS-ng 0.18.0. Leave `rust-alloc`, `allocator`, native loaders and Android bindgen off for the shared guest. Compile the Rust `cdylib` for `wasm32-unknown-unknown` with `-C link-arg=--max-memory=16777216` on this module alone.
2. **Only Boa built for web without C.** It passed with `CC_FORCE_DISABLE=1`, feature `js`, `--cfg getrandom_backend="wasm_js"` and wasm-bindgen 0.2.130. With C disabled, QuickJS failed in cc-rs. FND-02’s `tools/enter` locates the NDK’s `clang.exe` and `llvm-ar.exe` for wasm. The [guest build](../../spikes/SPK-03/guest.ps1) supplies these if missing and also copies `vendor/wasi-libc/include` and `wasm-shim/include` from `rquickjs-sys` into distinct build directories. Use two `-isystem` paths in `CFLAGS_wasm32_unknown_unknown`. Clang 19.0.1 could not use the canonical Windows verbatim paths and discarded a duplicate include path. No nightly Rust, WASI SDK, host libclang or installed wasm-bindgen CLI is needed for this path.
3. The [workspace](../../spikes/SPK-03/Cargo.toml) uses Cargo resolver 3. A normal build runs [build.rs](../../spikes/SPK-03/build.rs) with host-only `wasmtime = "=52.0.1"`, defaults off, `cranelift`, and `cranelift-codegen = "=0.139.1"`, defaults off, `x86,arm64`. The Windows script invokes PowerShell. Its untested non-Windows path expects `pwsh`. The inner locked Cargo build uses the separate `widget` profile under the shared target root. This avoids waiting on the outer profile lock. The build script uses a 16 MiB compiler thread because the Windows main stack overflowed. This is separate from guest execution.
4. [Precompile](https://docs.wasmtime.dev/examples-pre-compiling-wasm.html) the trusted portable guest with `Config::target(TARGET)` and `Engine::precompile_module`. Ship only the chosen native artifact per ABI. Embed the bytes from `OUT_DIR`. The app uses `wasmtime = { version = "=52.0.1", default-features = false, features = ["runtime","std"] }`. Rebuild when the guest, target, runtime or settings change. [Module::deserialize is unsafe](https://docs.rs/wasmtime/latest/wasmtime/struct.Module.html#method.deserialize). It consumes native machine code. Only the trusted build supplies these bytes. Accept widget source as data. Never deserialize a widget’s bytecode, downloaded cache or user-provided artifact.
5. For Android use NDK `clang.exe`, `llvm-ar.exe`, `--target=aarch64-linux-android26` and `aarch64-linux-android26-clang.cmd` as the Cargo linker. [sizes.ps1](../../spikes/SPK-03/sizes.ps1) shows the target-scoped variables and verifies the library and normal dependency graph. Native QuickJS in the earlier comparison additionally needed feature `bindgen`, host libclang 18.1.1, NDK sysroot and Clang resource paths.

### Runtime details

- See [shared configuration](../../spikes/SPK-03/src/config.rs) and [native host](../../spikes/SPK-03/src/aot.rs). Use `Config::consume_fuel(true)`, `epoch_interruption(true)`, `max_wasm_stack(512 << 10)`, `wasm_multi_memory(false)`, `memory_reservation(16 << 20)`, `memory_reservation_for_growth(0)`, `memory_guard_size(64 << 10)`. A reservation controls address space. Set the [hard growth limit](https://docs.rs/wasmtime/latest/wasmtime/struct.StoreLimitsBuilder.html#method.memory_size) with `StoreLimitsBuilder::new().memory_size(16 << 20).memories(1).tables(1).instances(1).build()` and `store.limiter(|state| &mut state.limits)` before `InstancePre::instantiate`. Only the trusted guest bootstrap gets 100 million units and 100 ms. Reset to the widget budget before parsing any user input.
- Call [Store::set_fuel](https://docs.rs/wasmtime/latest/wasmtime/struct.Store.html#method.set_fuel) once at logical entry. Check remaining fuel with `get_fuel()`. Fuel measures weighted Wasm work. It does not count JavaScript loop entries. Call `engine.increment_epoch()` on an independent thread roughly every millisecond. Set `store.set_epoch_deadline(1)` and an `epoch_deadline_callback` returning `UpdateDeadline::Continue(1)` until the monotonic deadline, then `Interrupt`. This avoids assuming the ticker wakes exactly on time. Map `Trap::OutOfFuel`, `Interrupt` and `StackOverflow` separately. The [epoch mechanism](https://docs.wasmtime.dev/examples-interrupting-wasm.html) checks guest execution at safe points. It cannot preempt a blocking host import. Keep imports bounded and stage I/O outside the VM.
- [QuickJS setup](../../spikes/SPK-03/src/quick.rs) uses `Runtime::new()`, `set_memory_limit(16 << 20)`, `set_max_stack_size(256 << 10)`, then `Context::full`. The [web worker](../../spikes/SPK-03/worker.cjs) supplies only `env.__rquickjs_host_now_us() -> f64` in microseconds, using `Math.trunc((performance.timeOrigin + performance.now()) * 1000)`. The web interrupt callback compares against `start_us + 8_000` and stays true once tripped. The worker must discard results from expired generations. In a browser share compiled code only, give each [terminable worker](https://developer.mozilla.org/en-US/docs/Web/API/Worker/terminate) unshared memory and no WASI, page or database bindings.
- Run [hardening](../../spikes/SPK-03/harden.js) before any widget code. Remove `eval`, `Function` and the ordinary, async, generator and async-generator prototype constructors with immutable descriptors. The probe also hides `WebAssembly`, `SharedArrayBuffer` and `Reflect`. Removing the `Reflect` intrinsic is a conservative restriction on the available JS surface. Install no loader. Capture trusted projection intrinsics. Under one budget call [Module::declare](https://docs.rs/rquickjs/0.15.0/rquickjs/struct.Module.html#method.declare) on `main.js`, `.eval()`, `promise.finish::<()>()`, obtain the default export and drain jobs before returning. Reject unresolved promises with no authorized host wait. On later calls meter JS, conversion and job drain together. Drop rooted exports before the runtime.
- On a real authorized host wait, park the store without a VM lock. Save remaining active time, fuel and call generation. Resume with those remaining amounts and a rearmed epoch deadline. Never refill fuel on a job, yield or resume. A chain of microtasks counts as active execution. Use a separate I/O timeout and recheck grants before committing effects.
- [Projection](../../spikes/SPK-03/probe.js) reads known own data descriptors into null-prototype containers. Reject accessors and cycles. Proxy traps still run under the limits. Bound encoded length before host allocation and revalidate types, identifiers and grants in Rust. The spike covers sample fields only. Copy and deeply freeze granted input. Fix `Date` and `Math.random` from inputs for reproducible golden tests. On an exception, drop `ctx.catch()` without formatting it or traversing its properties. Use trusted engine locations for author diagnostics.

### Reproduce

Use a fresh PowerShell from the repository root, Node 22 or later, stable Rust with both cross targets, MSVC and NDK r28c. Run the probes **only through the Windows supervisor**. The [standalone workspace](../../spikes/SPK-03/Cargo.toml) has its own lock.

```powershell
& ./tools/enter.ps1 -LowMemory
$m = 'spikes/SPK-03/Cargo.toml'
cargo run --release --manifest-path spikes/SPK-03/Cargo.toml
cargo test --locked --manifest-path $m
cargo build --release --locked -j 2 --manifest-path $m --no-default-features --features both --lib
& ./spikes/SPK-03/sizes.ps1
```

The default run verifies Boa, native QuickJS, Wasmtime with both mechanisms and Node with the very guest used by the precompiler. Add `--features epoch,fuel` to include the two isolated policies. For 12 stores run `cargo run --release --locked --manifest-path $m --features epoch,fuel -- --mount both`, replacing `both` with `epoch` or `fuel` for the other policies. Use `--case raw eval` to see the negative control and `--case quota under` for the allocator boundary. In the executable, `--case web next` checks the selected Node path directly. The [setup tests](../../spikes/SPK-03/tests/setup.rs) verify all eight negative controls and their hardened counterparts.

- `runtime.tsv` reports time inside the guest call, including trap handling, and `wall_us` through the reply including ping and any replacement. The outer watchdog requests termination at 40 ms or 48 ms for Node. The Node parent requests termination at 32 ms. `failed_B` is a failed Rust allocation when known. `linear_KiB` is growth since ready and `total_KiB` is absolute linear memory. Fuel and web `last_poll_us` refer to the last measured call. Unavailable metrics use zero. The `raw`, `quota` and `meter` controls use fresh Windows children. `busy-web` and `retry-web` retain the observed miss and its follow-up. `guest` is Wasmi. To repeat that control after the normal build, set `$env:SPK03_GUEST = "$env:CARGO_TARGET_DIR/wasm32-unknown-unknown/widget/spk03.wasm"` and use `cargo run --release --manifest-path $m --no-default-features --features guest -- --case guest next`.
- In `expected.tsv`, `deadline` covers five finite web loop calibrations. Require an actual clock poll. If the last poll reached 8,000 µs the only valid result is interruption. Otherwise require normal return. The combined policy always requires fuel exhaustion for these cases. A missing probe, arbitrary exception, wrong recovery state or late reply fails verification.
- For the earlier variants, `& ./spikes/SPK-03/measure.ps1 -WasmBindgen $bindgen -LibClang $clangDir -HeapControl` takes the wasm-bindgen 0.2.130 executable and directory of host `libclang.dll`. It stages builds before timing. Current runs include the new module probes. In `results.tsv`, `win` means Windows, `web` means Node, `meter` is the temporary C experiment, `count` and `job` are Boa memory controls, `convert` invokes the diagnostic path and `web-32mib` is the deliberately looser control.

### Contract proposals and open work

Replace the provisional Boa line and the two resource rows as above. Specify active execution across promise jobs, pausing only for approved host I/O, and a hard result cutoff at 50 ms. A wall deadline cannot guarantee physical worker shutdown by a particular millisecond under OS scheduling or a throttled browser tab. Define characters as Unicode scalars and unavailable dynamic import as a rejected promise.

WGT-02 needs build configuration, a small guest crate and worker assets outside its current runtime and test paths. WGT-06 needs to preserve cut paths reported by script conversion. The spike exercises a fixed corpus. WGT-02 owns the public widget API. Android execution, macOS and Linux, browser UI and throttling, twelve simultaneous busy scripts, the full schema and permission bridge, parked I/O, deterministic time and randomness, and the 10-minute fuzz run remain unverified.

## Appendix · Earlier comparison

The [original 38-case runs](../../spikes/SPK-03/results.tsv) used a preloaded fixture that stripped the sample's export prefix. They establish performance and failure modes for the alternatives. The new module and hardening tests above supersede the old setup checks. The original supervisor survived all 312 trials. Another 81 rows retain observations under concurrent compilation.

### Initial safety comparison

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
2. A [counting allocator](../../spikes/SPK-03/src/quota.rs) allowed exactly 16 MiB above live Rust allocations at entry. The new guarded control admitted a single 16,777,216-byte request, refused one further byte and returned to baseline after free. [Atomic fetch_add](https://doc.rust-lang.org/std/sync/atomic/struct.AtomicUsize.html#method.fetch_add) returns the previous value, so the allocation was charged once. The guard now compares a checked sum explicitly. The **15.26 MiB** for dense buffers is Windows private commit growth. It includes allocator effects and only whole 1 MiB buffers fit. String growth failed a **16,777,280**-byte allocation and lost the child. Rust’s infallible allocations cannot recover from a null return.
3. A 32 MiB process ceiling contained both failures. Dense buffers peaked at **30.33** MiB extra. String growth failed a **33,554,496**-byte request and still lost the VM.

Throwing the **boa#5657** `AggregateError` with `errors.length = 0xffffffff` and leaving it opaque kept both engines usable. Only the `convert` diagnostic called `JsError::try_native`. Boa’s `src/error/mod.rs:620` reserves the untrusted length. The Windows child reported a failed **171,798,691,800**-byte allocation before the watchdog reaped it. WebAssembly trapped. The Node parent survived.

### Why a separate memory limit matters

**Heap accounting differs by target.** Two 6 MiB buffers passed and two 9 MiB buffers failed on Windows. With the same `set_memory_limit(16 << 20)`, a 32 MiB web module **accepted both 9 MiB buffers**. The dense case added **80.94** MiB process commit and **30,720** KiB linear memory. In the bundled `quickjs/cutils.h:878`, usable allocation size falls back to zero on this target. Large blocks use that value (`quickjs.c:1915,2029`). Capping the module at 16 MiB admitted two 6 MiB buffers, refused two 9 MiB and brought dense growth to **27.92** MiB process commit. That earlier module declared 19 initial and 256 maximum pages.

**Time and stack bytes do not enforce counts.** Both stock engines accepted 200,001 iterations on Windows and wasm, and two calls of 110,000 each on Windows. Boa compares the previous count per frame (`vm/opcode/iteration/loop_ops.rs`). QuickJS polls time. Its 256 KiB stack limit stopped 256 simple JS frames on Windows yet allowed 257 on wasm. Catching the stack error returned normally on both.

| Experimental counter case | Windows and Node |
|---|---|
| 200,000 / 200,001 loop entries | Returned / loop cap |
| 110,000 twice, 200,001 across five loop forms or across an async resume | Loop cap in all three |
| 256 / 257 active JS frames including `invoke` and `render` | Returned / depth cap |
| Catch around endless recursion | Depth cap, result discarded |

Only the five finite loop calibrations in the counter build used a 25 ms interrupt so the clock would not mask the boundary. All other QuickJS calls kept the 8 ms interrupt. Boa had no equivalent timer in this test. The outer watchdog stayed armed. To reach 256 frames Windows needed more stack. The experiment used a 4 MiB worker stack with `set_max_stack_size(2 << 20)` on native and `set_max_stack_size(512 << 10)` on wasm. Wide frames can still fail early.

### Initial warm timings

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

The `initial-` rows in the size TSV correspond to these builds. Boa’s web binary went from 7,464,384 raw bytes to 6,637,127 wasm plus 7,994 JS after `wasm-bindgen`. Wasmi needs the original 1,209,505-byte guest alongside its library. Each companion is counted once. These figures use the earlier no-engine baseline.
