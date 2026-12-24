//! Third configuration: interpret exactly the browser QuickJS module on native.
use wasmi::{
    CompilationMode, Config, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder, TrapCode, TypedFunc,
};

use crate::{Backend, Runtime, status};

// Metering the C interpreter is expensive. Even 100 million units stopped
// the four-row control render in this particular build.
const FUEL: u64 = 2_000_000_000;

pub struct Guest {
    store: Store<StoreLimits>,
    step: TypedFunc<(), u32>,
    ping: TypedFunc<(), u32>,
    trapped: bool,
}

impl Guest {
    pub fn new(index: u32) -> Option<Self> {
        let file = std::env::var_os("SPK03_GUEST")?;
        let bytes = std::fs::read(file).ok()?;
        let mut config = Config::default();
        // Charge the same fuel independent of which functions have already been translated.
        config.compilation_mode(CompilationMode::Eager).consume_fuel(true);
        let engine = Engine::new(&config);
        let module = Module::new(&engine, &bytes[..]).ok()?;
        let mut linker = Linker::new(&engine);
        linker
            .func_wrap("env", "__rquickjs_host_now_us", || Runtime::now_us() as f64)
            .ok()?;
        let limits = StoreLimitsBuilder::new().memories(1).memory_size(16 << 20).build();
        let mut store = Store::new(&engine, limits);
        store.limiter(|limits| limits);
        store.set_fuel(FUEL).ok()?;
        let instance = linker.instantiate_and_start(&mut store, &module).ok()?;
        let open = instance
            .get_typed_func::<(u32, u32, u32), u32>(&store, "spk_open")
            .ok()?;
        if open.call(&mut store, (1, index, 0)).ok()? != 1 {
            return None;
        }
        Some(Self {
            step: instance.get_typed_func(&store, "spk_step").ok()?,
            ping: instance.get_typed_func(&store, "spk_ping").ok()?,
            store,
            trapped: false,
        })
    }
}

impl Backend for Guest {
    fn step(&mut self, _: &str) -> u32 {
        if self.store.set_fuel(FUEL).is_err() {
            return status::INVALID;
        }
        match self.step.call(&mut self.store, ()) {
            Ok(code) => code,
            Err(error) => {
                self.trapped = true;
                if error.as_trap_code() == Some(TrapCode::OutOfFuel) {
                    status::FUEL
                } else {
                    status::TRAP
                }
            }
        }
    }

    fn ping(&mut self) -> bool {
        // Do not re-enter a wasm instance unwound through C by a trap.
        !self.trapped && self.store.set_fuel(FUEL).is_ok() && self.ping.call(&mut self.store, ()).is_ok_and(|n| n == 1)
    }
}
