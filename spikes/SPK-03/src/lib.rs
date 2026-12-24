//! Fixed corpus, with one integer ABI shared by all engines and hosts.
use std::cell::RefCell;

#[cfg(all(
    any(feature = "epoch", feature = "fuel", feature = "both"),
    not(target_arch = "wasm32")
))]
pub mod aot;
#[cfg(feature = "boa")]
mod boa;
#[cfg(all(
    any(feature = "epoch", feature = "fuel", feature = "both"),
    not(target_arch = "wasm32")
))]
mod config;
#[cfg(any(feature = "boa", feature = "quickjs"))]
mod frame;
#[cfg(all(feature = "guest", not(target_arch = "wasm32")))]
mod guest;
#[cfg(feature = "quickjs")]
mod quick;
pub mod status;

pub const PROBES: &str = include_str!("../cases.tsv");

pub struct Runtime;

impl Runtime {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn now_us() -> u64 {
        use std::{sync::OnceLock, time::Instant};
        static START: OnceLock<Instant> = OnceLock::new();
        START.get_or_init(Instant::now).elapsed().as_micros() as u64
    }

    #[cfg(all(target_arch = "wasm32", feature = "quickjs"))]
    pub fn now_us() -> u64 {
        #[link(wasm_import_module = "env")]
        unsafe extern "C" {
            fn __rquickjs_host_now_us() -> f64;
        }
        // SAFETY: the embedding provides this clock with the same signature as the C shim.
        unsafe { __rquickjs_host_now_us() as u64 }
    }
}

trait Backend {
    fn step(&mut self, case: &str) -> u32;
    fn ping(&mut self) -> bool;
    fn metrics(&self) -> Metrics {
        Metrics::default()
    }
}

#[derive(Default, Clone, Copy)]
pub struct Metrics {
    pub fuel: u64,
    pub growth: usize,
    pub linear: usize,
    pub trapped: bool,
}

pub fn metrics() -> Metrics {
    TRIAL.with_borrow(|slot| {
        slot.as_ref()
            .map_or_else(Metrics::default, |trial| trial.engine.metrics())
    })
}

struct Trial {
    case: &'static str,
    engine: Box<dyn Backend>,
}

thread_local! {
    static TRIAL: RefCell<Option<Trial>> = const { RefCell::new(None) };
}

fn load(engine: u32, index: u32, diagnostic: bool) -> Option<Trial> {
    let (case, body) = PROBES.lines().nth(index as usize)?.split_once('\t')?;
    let widget = match case {
        "next" => include_str!("../next.js").to_owned(),
        "badModule" | "staticImport" => body.to_owned(),
        s if s.starts_with("top") => body.to_owned(),
        _ => format!("export default {{render(ctx){{{body}}}}}"),
    };
    let source = include_str!("../probe.js").replace("__CASE__", case);
    let _ = (&source, &widget, diagnostic);
    let backend: Option<Box<dyn Backend>> = match engine {
        #[cfg(feature = "boa")]
        0 => Some(Box::new(boa::Boa::new(
            &source,
            widget,
            diagnostic && case == "aggregate",
        )?)),
        #[cfg(feature = "quickjs")]
        1 => Some(Box::new(quick::Quick::new(&source, widget, !diagnostic)?)),
        #[cfg(all(feature = "guest", not(target_arch = "wasm32")))]
        2 => Some(Box::new(guest::Guest::new(index)?)),
        #[cfg(all(
            any(feature = "epoch", feature = "fuel", feature = "both"),
            not(target_arch = "wasm32")
        ))]
        3..=5 => Some(Box::new(
            aot::Aot::new(["epoch", "fuel", "both"][engine as usize - 3], index)
                .map_err(|err| {
                    use std::io::Write;
                    let _ = writeln!(std::io::stderr(), "AOT setup failed: {err:?}");
                })
                .ok()?,
        )),
        _ => None,
    };
    Some(Trial { case, engine: backend? })
}

#[unsafe(no_mangle)]
pub extern "C" fn spk_open(engine: u32, index: u32, diagnostic: u32) -> bool {
    TRIAL.with_borrow_mut(|slot| {
        *slot = load(engine, index, diagnostic != 0);
        slot.is_some()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn spk_step() -> u32 {
    TRIAL.with_borrow_mut(|slot| {
        slot.as_mut()
            .map_or(status::INVALID, |trial| trial.engine.step(trial.case))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn spk_ping() -> bool {
    TRIAL.with_borrow_mut(|slot| slot.as_mut().is_some_and(|trial| trial.engine.ping()))
}

#[unsafe(no_mangle)]
pub extern "C" fn spk_close() {
    // Drop rooted values before Boa's thread-local collector is destroyed.
    TRIAL.with_borrow_mut(|slot| *slot = None);
}
