//! Only the two build-time artifacts reach deserialize. The guest receives
//! fixed source fixtures and a clock, with no WASI, filesystem or host objects.
use std::{
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};
use wasmtime::{
    Engine, InstancePre, Linker, Memory, Module, Result, Store, StoreLimits, StoreLimitsBuilder, Trap, TypedFunc,
    UpdateDeadline, ensure,
};

use crate::{Backend, Metrics, Runtime, config, status};

#[cfg(windows)]
#[path = "mount.rs"]
mod mount;
#[cfg(windows)]
pub use mount::measure_mount;

const LIMIT: usize = 16 << 20;
const FUEL: u64 = 40_000_000;

struct Ticker {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Runtime {
    fn ticker(engine: Engine) -> Result<Ticker> {
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let thread = std::thread::Builder::new().spawn(move || {
            while !done.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(1));
                engine.increment_epoch();
            }
        })?;
        Ok(Ticker {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Ticker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct State {
    limits: StoreLimits,
    deadline: u64,
}

struct Program {
    pre: InstancePre<State>,
    fuel: bool,
    ticker: Option<Ticker>,
}

impl Program {
    fn new(policy: &str) -> Result<Rc<Self>> {
        let bytes: &[u8] = match policy {
            #[cfg(feature = "epoch")]
            "epoch" => include_bytes!(concat!(env!("OUT_DIR"), "/epoch.cwasm")),
            #[cfg(feature = "fuel")]
            "fuel" => include_bytes!(concat!(env!("OUT_DIR"), "/fuel.cwasm")),
            #[cfg(feature = "both")]
            "both" => include_bytes!(concat!(env!("OUT_DIR"), "/both.cwasm")),
            _ => wasmtime::bail!("policy not compiled"),
        };
        let engine = Engine::new(&config::options(policy))?;
        // SAFETY: build.rs compiled this exact trusted guest with the same
        // Wasmtime version, target and settings. Never accept external bytes.
        let module = unsafe { Module::deserialize(&engine, bytes)? };
        let mut linker = Linker::new(&engine);
        // Freeze the guest clock to isolate the two Wasmtime mechanisms. A
        // QuickJS deadline would otherwise mask a missing or slow outer trap.
        linker.func_wrap("env", "__rquickjs_host_now_us", || 0.0_f64)?;
        let pre = linker.instantiate_pre(&module)?;
        let ticker = if policy == "fuel" {
            None
        } else {
            Some(Runtime::ticker(engine)?)
        };
        Ok(Rc::new(Self {
            pre,
            fuel: policy != "epoch",
            ticker,
        }))
    }

    fn store(&self) -> Store<State> {
        let limits = StoreLimitsBuilder::new()
            .memory_size(LIMIT)
            .memories(1)
            .tables(1)
            .instances(1)
            .build();
        let mut store = Store::new(self.pre.module().engine(), State { limits, deadline: 0 });
        store.limiter(|state| &mut state.limits);
        if self.ticker.is_some() {
            store.epoch_deadline_callback(|state| {
                Ok(if Runtime::now_us() >= state.data().deadline {
                    UpdateDeadline::Interrupt
                } else {
                    UpdateDeadline::Continue(1)
                })
            });
        }
        store
    }

    fn arm(&self, store: &mut Store<State>) -> Result<()> {
        if self.fuel {
            store.set_fuel(FUEL)?;
        }
        if self.ticker.is_some() {
            store.data_mut().deadline = Runtime::now_us() + 8_000;
            store.set_epoch_deadline(1);
        }
        Ok(())
    }

    fn instantiate(&self, index: u32) -> Result<Guest> {
        let mut store = self.store();
        // Only the fixed library and trusted helpers run in this phase.
        if self.fuel {
            store.set_fuel(100_000_000)?;
        }
        if self.ticker.is_some() {
            store.data_mut().deadline = Runtime::now_us() + 100_000;
            store.set_epoch_deadline(1);
        }
        let instance = self.pre.instantiate(&mut store)?;
        let open = instance.get_typed_func::<(u32, u32, u32), u32>(&mut store, "spk_open")?;
        ensure!(open.call(&mut store, (1, index, 0))? == 1, "guest setup failed");
        let memory = instance
            .get_memory(&mut store, "memory")
            .ok_or_else(|| wasmtime::format_err!("no memory"))?;
        ensure!(memory.ty(&store).maximum() == Some(256), "wrong guest memory maximum");
        Ok(Guest {
            step: instance.get_typed_func(&mut store, "spk_step")?,
            ping: instance.get_typed_func(&mut store, "spk_ping")?,
            initial: memory.data_size(&store),
            memory,
            store,
        })
    }
}

struct Guest {
    store: Store<State>,
    step: TypedFunc<(), u32>,
    ping: TypedFunc<(), u32>,
    memory: Memory,
    initial: usize,
}

pub struct Aot {
    program: Rc<Program>,
    guest: Option<Guest>,
    metrics: Metrics,
}

impl Aot {
    pub fn new(policy: &str, index: u32) -> Result<Self> {
        Self::mount(Program::new(policy)?, index)
    }

    fn mount(program: Rc<Program>, index: u32) -> Result<Self> {
        let guest = Some(program.instantiate(index)?);
        Ok(Self {
            program,
            guest,
            metrics: Metrics::default(),
        })
    }
}

impl Backend for Aot {
    fn step(&mut self, _: &str) -> u32 {
        let Some(guest) = &mut self.guest else {
            return status::INVALID;
        };
        if self.program.arm(&mut guest.store).is_err() {
            return status::INVALID;
        }
        let outcome = guest.step.call(&mut guest.store, ());
        self.metrics.linear = guest.memory.data_size(&guest.store);
        self.metrics.growth = self.metrics.linear - guest.initial;
        if self.program.fuel {
            self.metrics.fuel = FUEL - guest.store.get_fuel().unwrap_or(FUEL);
        }
        match outcome {
            Ok(code) => code,
            Err(e) => {
                // A trap unwinds through C. Drop the entire store before any
                // recovery attempt, including the test ping.
                self.guest = None;
                self.metrics.trapped = true;
                match e.downcast_ref::<Trap>() {
                    Some(Trap::OutOfFuel) => status::FUEL,
                    Some(Trap::Interrupt) => status::EPOCH,
                    Some(Trap::StackOverflow) => status::STACK_CAP,
                    _ => status::TRAP,
                }
            }
        }
    }

    fn ping(&mut self) -> bool {
        if self.guest.is_none() {
            let Some(index) = crate::PROBES.lines().position(|s| s.starts_with("next\t")) else {
                return false;
            };
            self.guest = self.program.instantiate(index as u32).ok();
            if self.step("next") != status::RENDERED {
                return false;
            }
        }
        self.guest.as_mut().is_some_and(|guest| {
            self.program.arm(&mut guest.store).is_ok() && guest.ping.call(&mut guest.store, ()).is_ok_and(|v| v == 1)
        })
    }

    fn metrics(&self) -> Metrics {
        self.metrics
    }
}
