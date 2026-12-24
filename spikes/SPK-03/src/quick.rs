use std::{cell::Cell, rc::Rc};

use rquickjs::{Context, Ctx, Function, Module, Object, Persistent, Runtime as Vm};

use crate::{Backend, Runtime, frame, status};

pub struct Quick {
    // Drop the rooted export before its runtime.
    widget: Option<Persistent<Object<'static>>>,
    module: Option<String>,
    context: Context,
    deadline: Rc<Cell<u64>>,
    interrupted: Rc<Cell<bool>>,
}

impl Quick {
    pub fn new(harness: &str, module: String, harden: bool) -> Option<Self> {
        let vm = Vm::new().ok()?;
        vm.set_memory_limit(16 << 20);
        // The default can exceed the entire wasm shadow stack.
        let stack = match (cfg!(spk_meter), cfg!(target_arch = "wasm32")) {
            (false, _) => 256 << 10,
            (true, true) => 512 << 10,
            (true, false) => 2 << 20,
        };
        vm.set_max_stack_size(stack);
        let context = Context::full(&vm).ok()?;
        // Only trusted setup runs before "ready". The negative control skips
        // just this hardening step and exercises the identical fixture.
        context
            .with(|ctx| {
                if harden {
                    ctx.eval::<(), _>(include_str!("../harden.js"))?;
                }
                ctx.eval::<(), _>(harness)
            })
            .ok()?;
        let deadline = Rc::new(Cell::new(0));
        let interrupted = Rc::new(Cell::new(false));
        let end = deadline.clone();
        let tripped = interrupted.clone();
        vm.set_interrupt_handler(Some(Box::new(move || {
            if Runtime::now_us() >= end.get() {
                tripped.set(true);
            }
            tripped.get()
        })));
        Some(Self {
            widget: None,
            module: Some(module),
            context,
            deadline,
            interrupted,
        })
    }
}

impl Backend for Quick {
    fn step(&mut self, case: &str) -> u32 {
        self.interrupted.set(false);
        // Only the five finite calibration cases get extra time in the counter
        // build. A timer firing first would hide the iteration boundary.
        let calibrate =
            cfg!(spk_meter) && matches!(case, "loops200000" | "loops200001" | "split" | "mixed" | "resumed");
        self.deadline
            .set(Runtime::now_us() + if calibrate { 25_000 } else { 8_000 });
        let result = self.context.with(|ctx| {
            #[cfg(spk_meter)]
            {
                metered(&ctx, || invoke(&ctx, case, self.module.take(), &mut self.widget))
            }
            #[cfg(not(spk_meter))]
            {
                invoke(&ctx, case, self.module.take(), &mut self.widget)
            }
        });
        if self.interrupted.get() {
            return status::INTERRUPTED;
        }
        result
    }

    fn ping(&mut self) -> bool {
        self.interrupted.set(false);
        self.deadline.set(Runtime::now_us() + 8_000);
        self.context
            .with(|ctx| ctx.eval::<i32, _>("6*7").is_ok_and(|n| n == 42))
    }
}

#[cfg(spk_meter)]
fn metered(ctx: &Ctx<'_>, call: impl FnOnce() -> u32) -> u32 {
    use rquickjs::qjs::JSContext;
    unsafe extern "C" {
        fn spk_begin(ctx: *mut JSContext);
        fn spk_end(ctx: *mut JSContext) -> u32;
    }
    let ptr = ctx.as_raw().as_ptr();
    // SAFETY: counters.ps1 adds these functions to this build only. Context::with
    // keeps the context live and the runtime locked for the entire call.
    unsafe { spk_begin(ptr) };
    let code = call();
    // SAFETY: still within the same Context::with, after pending jobs have run.
    match unsafe { spk_end(ptr) } {
        0 => code,
        1 => status::LOOP_CAP,
        2 => status::DEPTH_CAP,
        3 => status::STACK_CAP,
        _ => status::INVALID,
    }
}

fn load(ctx: &Ctx<'_>, source: String) -> rquickjs::Result<Persistent<Object<'static>>> {
    let (module, promise) = Module::declare(ctx.clone(), "main.js", source)?.eval()?;
    promise.finish::<()>()?;
    Ok(Persistent::save(ctx, module.get::<_, Object>("default")?))
}

fn invoke(ctx: &Ctx<'_>, case: &str, source: Option<String>, widget: &mut Option<Persistent<Object<'static>>>) -> u32 {
    if let Some(source) = source {
        match load(ctx, source) {
            Ok(export) if ctx.drain_jobs().is_ok() => *widget = Some(export),
            Ok(_) => return status::MODULE_ERROR,
            Err(e) => {
                if e.is_exception() {
                    drop(ctx.catch());
                }
                return status::MODULE_ERROR;
            }
        }
    }
    let Some(export) = widget.clone() else {
        return status::INVALID;
    };
    let Ok(function) = ctx.globals().get::<_, Function>("invoke") else {
        return status::INVALID;
    };
    match function.call::<_, String>((export,)) {
        Ok(s) => {
            if ctx.drain_jobs().is_err() {
                return status::EXCEPTION;
            }
            if case == "import" {
                return ctx
                    .globals()
                    .get::<_, String>("settled")
                    .map_or(status::INVALID, |v| frame::check(case, &v));
            }
            frame::check(case, &s)
        }
        Err(e) if e.is_exception() => {
            // Never stringify a thrown value or walk its properties.
            drop(ctx.catch());
            status::EXCEPTION
        }
        Err(_) => status::INVALID,
    }
}
