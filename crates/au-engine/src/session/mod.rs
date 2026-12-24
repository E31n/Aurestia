//! Continues where it stopped.

use au_contracts::rt::TaskHandle;

use crate::spine::EngineCx;

pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}
