//! Plans the blend into the next song.

use au_contracts::audio::MixPlan;
use au_contracts::model::Track;
use au_contracts::rt::TaskHandle;

use crate::spine::EngineCx;

pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}

/// The player asks through `EngineCx::plan` before every preload. `None`: gapless, or the crossfade from the settings.
pub(crate) async fn plan(_cx: &EngineCx, _current: &Track, _next: &Track) -> Option<MixPlan> {
    None
}
