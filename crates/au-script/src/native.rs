use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use wasmtime::{
    Caller, Engine, InstancePre, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder, Trap, TypedFunc,
    UpdateDeadline,
};

use crate::{Host, Limit, Limits, Stop, settings};

/// The engine sets itself up with these. Nothing of a stranger runs in that time.
const BOOT: Limits = Limits {
    memory: 0,
    time_ms: 2_000,
    work: 2_000_000_000,
};
/// Of the 512 KiB that WebAssembly has.
const STACK: u32 = 256 << 10;
/// The longest text that crosses the border.
const LONGEST: usize = 16 << 20;

/// Shared by all scripts: only code, nothing that one of them could change.
struct Program {
    pre: InstancePre<State>,
    ticker: Thread,
}

/// Calls that are running now.
static BUSY: AtomicU32 = AtomicU32::new(0);

struct State {
    host: Box<dyn Host>,
    answer: Vec<u8>,
    limits: StoreLimits,
    deadline: Instant,
}

fn program() -> Result<&'static Program, Stop> {
    static PROGRAM: OnceLock<Option<Program>> = OnceLock::new();
    PROGRAM
        .get_or_init(|| match Program::new() {
            Ok(program) => Some(program),
            Err(error) => {
                eprintln!("the script engine cannot start: {error:?}");
                None
            }
        })
        .as_ref()
        .ok_or(Stop::Killed(Limit::Crash))
}

impl Program {
    #[allow(unsafe_code)]
    fn new() -> wasmtime::Result<Self> {
        let engine = Engine::new(&settings::config())?;
        // SAFETY: `build.rs` made these bytes with the same version and settings. No others ever come here.
        let module = unsafe { Module::deserialize(&engine, include_bytes!(concat!(env!("OUT_DIR"), "/guest.cwasm")))? };
        let mut linker = Linker::new(&engine);
        linker.func_wrap("env", "__rquickjs_host_now_us", || {
            let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
            since.map_or(0.0, |since| since.as_micros() as f64)
        })?;
        linker.func_wrap("host", "ask", ask)?;
        linker.func_wrap("host", "take", |mut caller: Caller<'_, State>, to: u32| {
            let answer = std::mem::take(&mut caller.data_mut().answer);
            memory_of(&mut caller)?.write(&mut caller, to as usize, &answer)?;
            wasmtime::Result::Ok(())
        })?;
        let pre = linker.instantiate_pre(&module)?;
        // A clock for the deadlines. It sleeps while no script runs.
        let ticker = thread::Builder::new().name("script-clock".into()).spawn(move || {
            loop {
                match BUSY.load(Ordering::Acquire) {
                    0 => thread::park(),
                    _ => thread::sleep(Duration::from_millis(1)),
                }
                engine.increment_epoch();
            }
        })?;
        Ok(Self {
            pre,
            ticker: ticker.thread().clone(),
        })
    }
}

fn ask(mut caller: Caller<'_, State>, from: u32, len: u32) -> wasmtime::Result<u32> {
    let begun = Instant::now();
    let memory = memory_of(&mut caller)?;
    let (data, state) = memory.data_and_store_mut(&mut caller);
    let question = data
        .get(from as usize..)
        .and_then(|rest| rest.get(..len as usize))
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .ok_or_else(|| wasmtime::format_err!("a question outside of the memory"))?;
    let mut answer = state.host.ask(question).into_bytes();
    if answer.len() > LONGEST {
        answer.clear();
    }
    state.answer = answer;
    state.deadline += begun.elapsed();
    Ok(state.answer.len() as u32)
}

fn memory_of(caller: &mut Caller<'_, State>) -> wasmtime::Result<Memory> {
    caller
        .get_export("memory")
        .and_then(|export| export.into_memory())
        .ok_or_else(|| wasmtime::format_err!("no memory"))
}

/// One script, alone in its instance.
pub struct Script {
    limits: Limits,
    /// Gone after a limit was broken: an instance that was stopped in the middle is never entered again.
    room: Option<Room>,
}

struct Room {
    store: Store<State>,
    memory: Memory,
    give: TypedFunc<u32, u32>,
    out: TypedFunc<(), u32>,
    out_len: TypedFunc<(), u32>,
    call: TypedFunc<(), u32>,
}

impl Script {
    /// `prelude` is ours and `main` is the stranger's, a JavaScript module. The prelude is an expression like
    /// `ask => { globalThis.x = …; return script => text => "answer" }`: the first part runs before the module is
    /// loaded, the second one gets its default export, and the last one is every `call`.
    pub fn start(limits: Limits, prelude: &str, main: &str, host: impl Host) -> Result<Self, Stop> {
        let program = program()?;
        let memory = limits.memory.min(settings::MOST_MEMORY);
        let state = State {
            host: Box::new(host),
            answer: Vec::new(),
            limits: StoreLimitsBuilder::new()
                .memory_size(memory)
                .memories(1)
                .tables(1)
                .instances(1)
                .build(),
            deadline: Instant::now(),
        };
        let mut store = Store::new(program.pre.module().engine(), state);
        store.limiter(|state| &mut state.limits);
        store.epoch_deadline_callback(|store| {
            Ok(if Instant::now() >= store.data().deadline {
                UpdateDeadline::Interrupt
            } else {
                UpdateDeadline::Continue(1)
            })
        });
        let _running = Running::new(program);
        arm(&mut store, BOOT)?;
        let mut open = || -> wasmtime::Result<_> {
            let instance = program.pre.instantiate(&mut store)?;
            let memory = instance
                .get_memory(&mut store, "memory")
                .ok_or_else(|| wasmtime::format_err!("no memory"))?;
            Ok((
                memory,
                instance.get_typed_func(&mut store, "give")?,
                instance.get_typed_func(&mut store, "out")?,
                instance.get_typed_func(&mut store, "out_len")?,
                instance.get_typed_func(&mut store, "call")?,
                instance.get_typed_func::<(u32, u32, u32), u32>(&mut store, "start")?,
            ))
        };
        let (space, give, out, out_len, call, start) = open().map_err(|_| Stop::Killed(Limit::Crash))?;
        let mut script = Self {
            limits,
            room: Some(Room {
                store,
                memory: space,
                give,
                out,
                out_len,
                call,
            }),
        };
        let sizes = (prelude.len() as u32, memory as u32, STACK);
        script.enter(&[prelude, main], |room| start.call(&mut room.store, sizes))?;
        Ok(script)
    }

    pub fn call(&mut self, text: &str) -> Result<String, Stop> {
        let _running = Running::new(program()?);
        self.enter(&[text], |room| room.call.call(&mut room.store, ()))
    }

    /// Whether it can still be called.
    pub fn is_alive(&self) -> bool {
        self.room.is_some()
    }

    fn enter(&mut self, input: &[&str], run: impl FnOnce(&mut Room) -> wasmtime::Result<u32>) -> Result<String, Stop> {
        // Taken out, and put back only when all went well.
        let mut room = self.room.take().ok_or(Stop::Killed(Limit::Crash))?;
        arm(&mut room.store, self.limits)?;
        match room.exchange(input, run) {
            Ok((code, text)) => {
                self.room = Some(room);
                if code == 0 { Ok(text) } else { Err(self.failed(text)) }
            }
            Err(error) => Err(Stop::Killed(self.limit(&error, &room))),
        }
    }

    fn failed(&mut self, message: String) -> Stop {
        // QuickJS throws this when its memory ends. What it left behind is no longer whole.
        if message.starts_with("out of memory") {
            self.room = None;
            return Stop::Killed(Limit::Memory);
        }
        Stop::Failed(message)
    }

    fn limit(&self, error: &wasmtime::Error, room: &Room) -> Limit {
        match error.downcast_ref::<Trap>() {
            Some(Trap::OutOfFuel) => Limit::Work,
            Some(Trap::Interrupt) => Limit::Time,
            Some(Trap::StackOverflow) => Limit::Stack,
            _ if room.memory.data_size(&room.store) * 10 > self.limits.memory * 9 => Limit::Memory,
            _ => Limit::Crash,
        }
    }
}

impl Room {
    fn exchange(
        &mut self,
        input: &[&str],
        run: impl FnOnce(&mut Self) -> wasmtime::Result<u32>,
    ) -> wasmtime::Result<(u32, String)> {
        let len: usize = input.iter().map(|part| part.len()).sum();
        wasmtime::ensure!(len <= LONGEST, "too long");
        let mut at = self.give.call(&mut self.store, len as u32)? as usize;
        for part in input {
            self.memory.write(&mut self.store, at, part.as_bytes())?;
            at += part.len();
        }
        let code = run(self)?;
        let from = self.out.call(&mut self.store, ())? as usize;
        let len = self.out_len.call(&mut self.store, ())? as usize;
        let text = self
            .memory
            .data(&self.store)
            .get(from..)
            .and_then(|rest| rest.get(..len))
            .ok_or_else(|| wasmtime::format_err!("an answer outside of the memory"))?;
        Ok((code, std::str::from_utf8(text)?.to_owned()))
    }
}

fn arm(store: &mut Store<State>, limits: Limits) -> Result<(), Stop> {
    store.set_fuel(limits.work).map_err(|_| Stop::Killed(Limit::Crash))?;
    store.data_mut().deadline = Instant::now() + Duration::from_millis(limits.time_ms.into());
    store.set_epoch_deadline(1);
    Ok(())
}

/// Keeps the clock awake.
struct Running;

impl Running {
    fn new(program: &Program) -> Self {
        BUSY.fetch_add(1, Ordering::AcqRel);
        program.ticker.unpark();
        Self
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        BUSY.fetch_sub(1, Ordering::AcqRel);
    }
}
