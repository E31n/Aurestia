//! Wires everything together, carries out intents, publishes slices.
//!
//! `compose` fills an [`EngineBuilder`] for its platform, and that makes an [`Engine`]. Every feature has a folder of
//! its own in `handlers`, `policy`, `query` or `session`. How they are reached and what they work with is in `spine`.

pub mod compose;
pub mod handlers;
pub mod policy;
pub mod query;
pub mod session;
#[doc(hidden)]
pub mod spine;

pub use spine::{Engine, EngineBuilder, Hooks, ProviderFactories, ProviderFactory};
