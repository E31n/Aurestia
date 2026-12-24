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
        vm.set_max_stack_size(256 << 10);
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
        self.deadline.set(Runtime::now_us() + 8_000);
        let result = self.context.with(|ctx| invoke(ctx, case));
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

fn invoke(ctx: rquickjs::Ctx<'_>, case: &str) -> u32 {
    let Ok(function) = ctx.globals().get::<_, Function>("invoke") else {
        return status::INVALID;
    };
    match function.call::<_, String>(()) {
        Ok(s) => {
            if matches!(case, "import" | "jobs") && ctx.drain_jobs().is_err() {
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
