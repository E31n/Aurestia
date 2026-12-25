//! Runs scripts in a sandbox: `au-script` with the surroundings of a widget.
//!
//! A script sees the values it was granted and asks for everything else through [RenderCtx], which checks each wish.
//! Nothing here relies on the prelude being left alone: it only makes a script pleasant to write.

use std::sync::Arc;

use crate::host::ScriptRunner;

#[cfg(not(target_family = "wasm"))]
mod sandbox;

/// `None` where scripts do not run yet: in the browser they need a worker of their own.
pub fn runner() -> Option<Arc<dyn ScriptRunner>> {
    #[cfg(not(target_family = "wasm"))]
    return Some(Arc::new(sandbox::Sandbox));
    #[cfg(target_family = "wasm")]
    None
}
