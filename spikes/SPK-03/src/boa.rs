use std::rc::Rc;

use boa_engine::{
    Context, JsNativeError, JsResult, JsString, JsValue, Source,
    context::{ContextBuilder, HostHooks},
    error::EngineError,
    js_string,
    module::IdleModuleLoader,
    object::JsObject,
    realm::Realm,
};

use crate::{Backend, frame, status};

struct Hooks;

impl HostHooks for Hooks {
    fn ensure_can_compile_strings(
        &self,
        _: Realm,
        _: &[JsString],
        _: &JsString,
        _: bool,
        _: &mut Context,
    ) -> JsResult<()> {
        Err(JsNativeError::typ().with_message("disabled").into())
    }

    fn max_buffer_size(&self, _: &mut Context) -> u64 {
        16 << 20
    }
}

pub struct Boa {
    context: Context,
    invoke: JsObject,
    diagnostic: bool,
}

impl Boa {
    pub fn new(source: &str, diagnostic: bool) -> Option<Self> {
        let mut context = ContextBuilder::new()
            .host_hooks(Rc::new(Hooks))
            .module_loader(Rc::new(IdleModuleLoader))
            .build()
            .ok()?;
        let limits = context.runtime_limits_mut();
        limits.set_loop_iteration_limit(200_000);
        limits.set_recursion_limit(256);
        limits.set_stack_size_limit(16_384);
        let invoke = context.eval(Source::from_bytes(source)).ok()?.as_callable()?;
        Some(Self {
            context,
            invoke,
            diagnostic,
        })
    }
}

impl Backend for Boa {
    fn step(&mut self, case: &str) -> u32 {
        let ctx = &mut self.context;
        let value = self.invoke.call(&JsValue::undefined(), &[], ctx).and_then(|value| {
            if matches!(case, "import" | "jobs" | "resumed") {
                ctx.run_jobs()?;
            }
            if case == "import" {
                ctx.global_object().get(js_string!("settled"), ctx)
            } else {
                Ok(value)
            }
        });
        match value {
            Ok(v) => v
                .as_string()
                .and_then(|s| s.to_std_string().ok())
                .map_or(status::INVALID, |s| frame::check(case, &s)),
            Err(e) if matches!(e.as_engine(), Some(EngineError::RuntimeLimit(_))) => status::LIMIT,
            Err(e) => {
                if self.diagnostic {
                    // Regression #5657. Only the separate diagnostic worker takes this path.
                    let _ = std::hint::black_box(e.try_native(ctx));
                }
                status::EXCEPTION
            }
        }
    }

    fn ping(&mut self) -> bool {
        self.context
            .eval(Source::from_bytes("6*7"))
            .is_ok_and(|v| v.as_number() == Some(42.0))
    }
}
