use std::{cell::Cell, rc::Rc};

use rquickjs::{Context, Function, Runtime as Vm};

use crate::{Backend, Runtime, frame, status};

pub struct Quick {
    context: Context,
    deadline: Rc<Cell<u64>>,
    interrupted: Rc<Cell<bool>>,
}

impl Quick {
    pub fn new(source: &str) -> Option<Self> {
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
        let deadline = Rc::new(Cell::new(u64::MAX));
        let interrupted = Rc::new(Cell::new(false));
        let end = deadline.clone();
        let tripped = interrupted.clone();
        vm.set_interrupt_handler(Some(Box::new(move || {
            if Runtime::now_us() >= end.get() {
                tripped.set(true);
            }
            tripped.get()
        })));
        context.with(|ctx| ctx.eval::<(), _>(source)).ok()?;
        Some(Self {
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
                metered(ctx, case)
            }
            #[cfg(not(spk_meter))]
            {
                invoke(ctx, case)
            }
        });
        self.deadline.set(u64::MAX);
        if self.interrupted.get() {
            return status::INTERRUPTED;
        }
        result
    }

    fn ping(&mut self) -> bool {
        self.interrupted.set(false);
        self.context
            .with(|ctx| ctx.eval::<i32, _>("6*7").is_ok_and(|n| n == 42))
    }
}

#[cfg(spk_meter)]
fn metered(ctx: rquickjs::Ctx<'_>, case: &str) -> u32 {
    use rquickjs::qjs::JSContext;
    unsafe extern "C" {
        fn spk_begin(ctx: *mut JSContext);
        fn spk_end(ctx: *mut JSContext) -> u32;
    }
    let ptr = ctx.as_raw().as_ptr();
    // SAFETY: counters.ps1 adds these functions to this build only. Context::with
    // keeps the context live and the runtime locked for the entire call.
    unsafe { spk_begin(ptr) };
    let code = invoke(ctx, case);
    // SAFETY: still within the same Context::with, after pending jobs have run.
    match unsafe { spk_end(ptr) } {
        0 => code,
        1 => status::LOOP_CAP,
        2 => status::DEPTH_CAP,
        3 => status::STACK_CAP,
        _ => status::INVALID,
    }
}

fn invoke(ctx: rquickjs::Ctx<'_>, case: &str) -> u32 {
    let Ok(function) = ctx.globals().get::<_, Function>("invoke") else {
        return status::INVALID;
    };
    match function.call::<_, String>(()) {
        Ok(s) => {
            if matches!(case, "import" | "jobs" | "resumed") && ctx.drain_jobs().is_err() {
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
