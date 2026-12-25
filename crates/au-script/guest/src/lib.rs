//! QuickJS with a border of four functions. Everything in here belongs to one script and goes with it.
//!
//! The host writes into the buffer from `give`, calls `start` once and then `call`, and reads the answer at `out`.

use std::cell::RefCell;

use rquickjs::{Context, Ctx, Function, Module, Persistent, Promise, Runtime, Value};

#[link(wasm_import_module = "host")]
unsafe extern "C" {
    /// Hands a text to the host, waits for its answer and returns how long that is.
    fn ask(from: *const u8, len: u32) -> u32;
    /// Writes the answer of the last `ask`.
    fn take(to: *mut u8);
}

const DONE: u32 = 0;
const FAILED: u32 = 1;
const LONGEST_ERROR: usize = 2_000;

struct Vm {
    // Before its context, which it lives in.
    answer: Option<Persistent<Function<'static>>>,
    context: Context,
}

thread_local! {
    static VM: RefCell<Option<Vm>> = const { RefCell::new(None) };
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Room for the next input.
#[unsafe(no_mangle)]
pub extern "C" fn give(len: u32) -> *mut u8 {
    INPUT.with_borrow_mut(|input| {
        input.clear();
        input.resize(len as usize, 0);
        input.as_mut_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn out() -> *const u8 {
    OUT.with_borrow(Vec::as_ptr)
}

#[unsafe(no_mangle)]
pub extern "C" fn out_len() -> u32 {
    OUT.with_borrow(|out| out.len() as u32)
}

/// The input is the prelude of the host, `split` bytes long, and behind it the script.
///
/// The prelude is an expression: a function that gets `ask` and may set up globals. It returns one that gets what the
/// script exports as its default, and that one returns the function that answers a call. All of it speaks text.
#[unsafe(no_mangle)]
pub extern "C" fn start(split: u32, heap: u32, stack: u32) -> u32 {
    let input = INPUT.take();
    finish(|| {
        let text = String::from_utf8(input).map_err(|_| "the script is not UTF-8".to_owned())?;
        let (prelude, main) = text.split_at_checked(split as usize).ok_or("no script")?;
        let runtime = Runtime::new().map_err(|error| error.to_string())?;
        runtime.set_memory_limit(heap as usize);
        runtime.set_max_stack_size(stack as usize);
        let context = Context::full(&runtime).map_err(|error| error.to_string())?;
        let answer = context.with(|ctx| said(&ctx, load(&ctx, prelude, main)))?;
        VM.set(Some(Vm {
            answer: Some(answer),
            context,
        }));
        Ok(String::new())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn call() -> u32 {
    let input = INPUT.take();
    finish(|| {
        let text = String::from_utf8(input).map_err(|_| "the call is not UTF-8".to_owned())?;
        VM.with_borrow(|vm| {
            let vm = vm.as_ref().ok_or("nothing was started")?;
            let answer = vm.answer.clone().ok_or("nothing was started")?;
            vm.context.with(|ctx| {
                let run = || settled(&ctx, answer.restore(&ctx)?.call((text,))?)?.get::<String>();
                said(&ctx, run())
            })
        })
    })
}

fn load(ctx: &Ctx<'_>, prelude: &str, main: &str) -> rquickjs::Result<Persistent<Function<'static>>> {
    ctx.eval::<(), _>(include_str!("harden.js"))?;
    let prelude: Function = ctx.eval(prelude)?;
    let ready: Function = prelude.call((Function::new(ctx.clone(), ask_host)?,))?;
    let (module, promise) = Module::declare(ctx.clone(), "main.js", main)?.eval()?;
    promise.finish::<()>()?;
    let script: Value = module.get("default")?;
    let answer: Function = settled(ctx, ready.call((script,))?)?.get()?;
    Ok(Persistent::save(ctx, answer))
}

/// A script may answer at once or with a promise. It has nothing to wait for but itself.
fn settled<'js>(ctx: &Ctx<'js>, value: Value<'js>) -> rquickjs::Result<Value<'js>> {
    let value = match Promise::from_value(value.clone()) {
        Ok(promise) => promise.finish()?,
        Err(_) => value,
    };
    // What fails in there was not waited for by the script either.
    let _ = ctx.drain_jobs();
    Ok(value)
}

fn ask_host(text: String) -> String {
    // SAFETY: the host reads only what is given here, and writes exactly as much as it has announced.
    let bytes = unsafe {
        let len = ask(text.as_ptr(), text.len() as u32) as usize;
        let mut bytes = vec![0; len];
        take(bytes.as_mut_ptr());
        bytes
    };
    String::from_utf8(bytes).unwrap_or_default()
}

/// Reading an error may run code of the script. That is as limited as everything else in here.
fn said<T>(ctx: &Ctx<'_>, result: rquickjs::Result<T>) -> Result<T, String> {
    result.map_err(|error| {
        if !error.is_exception() {
            return error.to_string();
        }
        let thrown = ctx.catch();
        let Some(exception) = thrown.as_exception() else {
            return thrown.get::<String>().unwrap_or_else(|_| "something that is no error was thrown".into());
        };
        let message = exception.message().unwrap_or_default();
        match exception.stack().as_deref().map(str::trim) {
            Some(place) if !place.is_empty() => format!("{message}\n{place}"),
            _ => message,
        }
    })
}

fn finish(run: impl FnOnce() -> Result<String, String>) -> u32 {
    let (code, text) = match run() {
        Ok(text) => (DONE, text),
        Err(message) => (FAILED, message.chars().take(LONGEST_ERROR).collect()),
    };
    OUT.set(text.into_bytes());
    code
}
