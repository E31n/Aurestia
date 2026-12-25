//! Follows the cover of the playing song, the next song in the queue and the chosen theme.

use std::collections::{BTreeMap, BTreeSet};
use std::pin::pin;
use std::sync::Arc;

use au_contracts::engine::{PlaybackSlice, QueueSlice, SettingKey, SettingsSlice, ThemeSlice};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::Accent;
use au_contracts::ids::CoverId;
use au_contracts::theme::ThemeMode;
use au_store::settings::SettingsRepo;
use au_theme::palette::{Palette, Rgb};
use au_theme::tokens::{NEUTRAL_SEED, ResolvedMode, tokens};
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::{mpsc, watch};

use super::cache::PaletteCache;
use super::palette::palette_of;
use crate::spine::{EngineCx, Hold};

const CACHE_SIZE: usize = 64;

type PaletteOutcome = (CoverId, Result<Palette, CoreError>);

pub(super) async fn run(
    cx: EngineCx,
    mut playback: watch::Receiver<Arc<PlaybackSlice>>,
    mut queue: watch::Receiver<Arc<QueueSlice>>,
    mut settings: watch::Receiver<Arc<SettingsSlice>>,
    mut system: watch::Receiver<bool>,
    hold: Hold,
) {
    let (tx, mut results) = mpsc::unbounded_channel::<PaletteOutcome>();
    let mut follow = Follow::new(PaletteCache::new(CACHE_SIZE), tx);
    follow.choices = load_choices(&cx).await;
    follow.system_dark = *system.borrow_and_update();
    follow.publish(&cx);
    let playing = playback.borrow_and_update().clone();
    follow.on_playback(&cx, &playing);
    let queued = queue.borrow_and_update().clone();
    follow.on_queue(&cx, &queued);
    drop(hold);

    let mut stopping = pin!(cx.stopping());
    loop {
        tokio::select! {
            biased;
            () = &mut stopping => break,
            changed = playback.changed() => {
                if changed.is_err() {
                    break;
                }
                let slice = playback.borrow_and_update().clone();
                follow.on_playback(&cx, &slice);
            }
            changed = settings.changed() => {
                if changed.is_err() {
                    break;
                }
                let slice = settings.borrow_and_update().clone();
                follow.on_settings(&cx, &slice);
            }
            Ok(()) = system.changed() => {
                follow.system_dark = *system.borrow_and_update();
                follow.publish(&cx);
            }
            changed = queue.changed() => {
                if changed.is_err() {
                    break;
                }
                let slice = queue.borrow_and_update().clone();
                follow.on_queue(&cx, &slice);
            }
            Some((id, outcome)) = results.recv() => follow.on_result(&cx, id, outcome),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Choices {
    mode: ThemeMode,
    accent: Accent,
    contrast: u8,
    reduce_motion: bool,
}

impl Choices {
    fn from_slice(slice: &SettingsSlice) -> Self {
        Self {
            mode: slice.theme_mode(),
            accent: slice.theme_accent(),
            contrast: slice.theme_contrast(),
            reduce_motion: slice.theme_reduce_motion().unwrap_or(false),
        }
    }
}

async fn load_choices(cx: &EngineCx) -> Choices {
    let current = cx.slices.settings.get();
    let mut choices = Choices::from_slice(&current);
    let Ok(db) = cx.db() else {
        return choices;
    };
    let values = match SettingsRepo::new(db.clone()).all().await {
        Ok(values) => values,
        Err(error) => {
            tracing::debug!(code = ?error.code, "theme settings could not be read");
            return choices;
        }
    };
    if let Some(mode) = stored(&values, &SettingKey::ThemeMode) {
        choices.mode = mode;
    }
    if let Some(accent) = stored(&values, &SettingKey::ThemeAccent) {
        choices.accent = accent;
    }
    if let Some(contrast) = stored(&values, &SettingKey::ThemeContrast) {
        choices.contrast = contrast;
    }
    if let Some(reduce) = stored::<Option<bool>>(&values, &SettingKey::ThemeReduceMotion) {
        choices.reduce_motion = reduce.unwrap_or(false);
    }
    choices
}

fn stored<T: DeserializeOwned>(values: &BTreeMap<SettingKey, Value>, key: &SettingKey) -> Option<T> {
    let value = values.get(key)?;
    serde_json::from_value(value.clone()).ok()
}

struct Follow {
    choices: Choices,
    system_dark: bool,
    /// The cover the theme should show. `None`: the app's own colours.
    want: Option<CoverId>,
    /// The cover behind the slice now.
    backdrop: Option<CoverId>,
    palette: Palette,
    cache: PaletteCache,
    results: mpsc::UnboundedSender<PaletteOutcome>,
    requesting: BTreeSet<CoverId>,
}

impl Follow {
    fn new(cache: PaletteCache, results: mpsc::UnboundedSender<PaletteOutcome>) -> Self {
        Self {
            choices: Choices::default(),
            system_dark: true,
            want: None,
            backdrop: None,
            palette: Palette::default(),
            cache,
            results,
            requesting: BTreeSet::new(),
        }
    }

    fn on_playback(&mut self, cx: &EngineCx, slice: &PlaybackSlice) {
        let Some(track) = slice.track.as_ref() else {
            // Nothing playing: keep the last colours, and let no answer for the old song appear later.
            self.want = self.backdrop;
            return;
        };
        let desired = track.cover;
        if self.want == desired {
            return;
        }
        self.want = desired;
        match desired {
            None => self.apply(cx, None, Palette::default()),
            Some(id) => self.settle(cx, id),
        }
    }

    fn on_queue(&mut self, cx: &EngineCx, slice: &QueueSlice) {
        let Some(cover) = slice.next.first().and_then(|item| item.cover) else {
            return;
        };
        if self.cache.contains(cover) || self.requesting.contains(&cover) {
            return;
        }
        self.request(cx, cover);
    }

    fn on_settings(&mut self, cx: &EngineCx, slice: &SettingsSlice) {
        let choices = Choices::from_slice(slice);
        if choices == self.choices {
            return;
        }
        self.choices = choices;
        self.publish(cx);
    }

    fn on_result(&mut self, cx: &EngineCx, id: CoverId, outcome: Result<Palette, CoreError>) {
        self.requesting.remove(&id);
        match outcome {
            Ok(palette) => {
                self.cache.insert(id, Some(palette.clone()));
                if self.want == Some(id) {
                    self.apply(cx, Some(id), palette);
                }
            }
            Err(error) => {
                tracing::debug!(cover = id.0, code = ?error.code, "a cover palette could not be made");
                // A server that is away now may answer the next time.
                if !matches!(error.code, ErrorCode::Offline | ErrorCode::Timeout) {
                    self.cache.insert(id, None);
                }
                if self.want == Some(id) {
                    self.apply(cx, None, Palette::default());
                }
            }
        }
    }

    fn settle(&mut self, cx: &EngineCx, id: CoverId) {
        match self.cache.get(id) {
            Some(Some(palette)) => self.apply(cx, Some(id), palette),
            Some(None) => self.apply(cx, None, Palette::default()),
            None => self.request(cx, id),
        }
    }

    fn request(&mut self, cx: &EngineCx, id: CoverId) {
        if !self.requesting.insert(id) {
            return;
        }
        let own = cx.clone();
        let tx = self.results.clone();
        cx.spawn(async move {
            let outcome = palette_of(&own, id).await;
            let _ = tx.send((id, outcome));
        })
        .detach();
    }

    fn apply(&mut self, cx: &EngineCx, backdrop: Option<CoverId>, palette: Palette) {
        self.backdrop = backdrop;
        self.palette = palette;
        self.publish(cx);
    }

    fn publish(&self, cx: &EngineCx) {
        let seed = seed_for(self.choices.accent, self.palette.seed);
        let next = ThemeSlice {
            mode: self.choices.mode,
            accent: self.choices.accent,
            tokens: Arc::new(tokens(
                seed,
                resolve_mode(self.choices.mode, self.system_dark),
                self.choices.contrast,
            )),
            contrast: self.choices.contrast,
            reduce_motion: self.choices.reduce_motion,
            backdrop: self.backdrop,
        };
        cx.slices.theme.set(next);
    }
}

fn resolve_mode(mode: ThemeMode, system_dark: bool) -> ResolvedMode {
    match mode {
        ThemeMode::Light => ResolvedMode::Light,
        ThemeMode::Dark => ResolvedMode::Dark,
        ThemeMode::Amoled => ResolvedMode::Amoled,
        _ if system_dark => ResolvedMode::Dark,
        _ => ResolvedMode::Light,
    }
}

fn seed_for(accent: Accent, cover: Rgb) -> Rgb {
    match accent {
        Accent::Auto => cover,
        Accent::Neutral => NEUTRAL_SEED,
        Accent::Fixed { color } => Rgb::from_u32(color.0 >> 8),
        _ => cover,
    }
}
