//! Runs scripts of strangers: plugins and widgets.
//!
//! Each script has QuickJS for itself, inside a WebAssembly instance with a hard limit for its memory, its work and
//! its time. It reaches nothing but the one function its host gives it. When it breaks a limit, the instance is thrown
//! away and nothing else has noticed (ADR-37).

use std::fmt;

#[cfg(not(target_family = "wasm"))]
mod native;
#[cfg(not(target_family = "wasm"))]
mod settings;

#[cfg(not(target_family = "wasm"))]
pub use self::native::Script;
#[cfg(target_family = "wasm")]
pub use self::web::Script;

/// What a script may use up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// In bytes, with the engine itself. At most 64 MiB.
    pub memory: usize,
    /// For one call, without the time it waits for its host.
    pub time_ms: u32,
    /// Units of work for one call. A slow computer reaches the time first, a fast one this.
    pub work: u64,
}

impl Limits {
    /// The table in `plan/contracts/07-widgets.md`.
    pub const WIDGET: Self = Self {
        memory: 16 << 20,
        time_ms: 50,
        // About 15 ms. Reading the data of a widget with full lists takes a third of it.
        work: 120_000_000,
    };
    /// A page of search results may be a megabyte of JSON.
    pub const PLUGIN: Self = Self {
        memory: 64 << 20,
        time_ms: 5_000,
        work: 20_000_000_000,
    };
}

/// The only way out of the sandbox. It may block: a script waits for the answer, and that time is not counted.
pub trait Host: Send + 'static {
    fn ask(&mut self, question: &str) -> String;
}

/// Nobody answers.
impl Host for () {
    fn ask(&mut self, _: &str) -> String {
        String::new()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The script has thrown this. It can be called again.
    Failed(String),
    /// It broke a limit and is gone.
    Killed(Limit),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    Time,
    Work,
    Memory,
    Stack,
    /// The engine itself gave up, or it was called after its end.
    Crash,
}

impl fmt::Display for Stop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Failed(message) => return f.write_str(message),
            Self::Killed(Limit::Time) => "the script took too long",
            Self::Killed(Limit::Work) => "the script did too much at once",
            Self::Killed(Limit::Memory) => "the script needed too much memory",
            Self::Killed(Limit::Stack) => "the script called itself too often",
            Self::Killed(Limit::Crash) => "the script has crashed",
        })
    }
}

impl std::error::Error for Stop {}

impl Stop {
    /// What is wrong and where in `main.js`, in one line.
    pub fn brief(&self) -> String {
        let text = self.to_string();
        let (what, place) = text.split_once('\n').unwrap_or((&text, ""));
        let at = place.find("main.js:").map(|start| {
            let place = &place[start..];
            &place[..place.find([')', '\n', ' ']).unwrap_or(place.len())]
        });
        at.map_or_else(|| what.to_owned(), |at| format!("{what} ({at})"))
    }
}

#[cfg(target_family = "wasm")]
mod web {
    use super::{Host, Limits, Stop};

    /// Scripts in the browser need a worker of their own, which does not exist yet.
    pub struct Script(std::convert::Infallible);

    impl Script {
        pub fn start(_: Limits, _: &str, _: &str, _: impl Host) -> Result<Self, Stop> {
            Err(Stop::Failed("scripts do not run in the browser yet".into()))
        }

        pub fn call(&mut self, _: &str) -> Result<String, Stop> {
            match self.0 {}
        }
    }
}
