//! The playback listener owns and polls one translation. Dropping it cancels the HTTP future.

use std::sync::Arc;

use au_contracts::engine::{NoticeLevel, SettingsSlice, TranslateService};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::TrackId;
use au_contracts::lyrics::LyricsDoc;
use au_contracts::rt::BoxFut;
use au_lyrics::translate::{LibreTranslate, MyMemory, Translator, fill, restore};

use super::{Shared, TRANSLATE_KEY};
use crate::spine::{EngineCx, notice};

#[derive(PartialEq)]
struct Options {
    target: String,
    service: TranslateService,
    always: bool,
    online: bool,
}

impl From<&SettingsSlice> for Options {
    fn from(settings: &SettingsSlice) -> Self {
        Self {
            target: settings.lyrics_translate_to(),
            service: settings.lyrics_translate_service(),
            always: settings.lyrics_translate_always(),
            online: settings.lyrics_online() && !settings.privacy_offline_only(),
        }
    }
}

pub(super) struct Translation {
    options: Options,
    pub(super) original: Option<Arc<LyricsDoc>>,
    #[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
    raw: Option<LyricsDoc>,
    pending: Option<BoxFut<'static, Outcome>>,
}

pub(super) struct Outcome {
    track: TrackId,
    doc: LyricsDoc,
    error: Option<CoreError>,
    requested: bool,
    button: bool,
}

impl Translation {
    pub(super) fn new(settings: &SettingsSlice) -> Self {
        Self {
            options: settings.into(),
            original: None,
            #[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
            raw: None,
            pending: None,
        }
    }

    pub(super) fn reset(&mut self) {
        self.pending = None;
        self.original = None;
        #[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
        {
            self.raw = None;
        }
    }

    pub(super) fn annotate(&mut self, shared: &Shared, mut doc: LyricsDoc, drift: i32) -> Arc<LyricsDoc> {
        #[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
        {
            self.raw = Some(doc.clone());
        }
        if let Some(reader) = &shared.readings {
            reader.annotate(&mut doc);
        }
        let mut display = Arc::new(doc);
        let original = display.clone();
        if drift != 0 {
            au_lyrics::timing::retime(Arc::make_mut(&mut display), &original, drift);
        }
        self.original = Some(original);
        display
    }

    #[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
    pub(super) fn refresh_readings(&mut self, cx: &EngineCx, shared: &Shared) {
        let Some(mut doc) = self.raw.clone() else { return };
        if let Some(reader) = &shared.readings {
            reader.annotate(&mut doc);
        }
        let original = Arc::new(doc.clone());
        self.original = Some(original.clone());
        cx.slices.lyrics.update(|slice| {
            if let Some(current) = &slice.doc {
                au_lyrics::timing::retime(&mut doc, &original, slice.drift_percent);
                for (new, old) in doc.lines.iter_mut().zip(&current.lines) {
                    new.translation.clone_from(&old.translation);
                }
                slice.doc = Some(Arc::new(doc));
            }
        });
    }

    pub(super) fn settings(&mut self, cx: &EngineCx, shared: &Arc<Shared>, settings: &SettingsSlice) {
        let next = Options::from(settings);
        if next == self.options {
            return;
        }
        let new_target = next.target != self.options.target;
        self.options = next;
        self.pending = None;
        cx.slices.lyrics.update(|slice| {
            slice.translating = false;
            if new_target && let (Some(source), Some(doc)) = (&self.original, &mut slice.doc) {
                for (line, original) in Arc::make_mut(doc).lines.iter_mut().zip(&source.lines) {
                    line.translation.clone_from(&original.translation);
                }
                slice.layers.translation = settings.lyrics_layers().translation;
            }
        });
        if self.options.always || new_target {
            self.start(cx, shared, false);
        }
    }

    pub(super) fn start(&mut self, cx: &EngineCx, shared: &Arc<Shared>, button: bool) {
        let slice = cx.slices.lyrics.get();
        let (Some(track), Some(doc)) = (slice.track, slice.doc.clone()) else {
            return;
        };
        if self.pending.is_some() && (!button || slice.translating) {
            return;
        }
        let requested = button || self.options.always;
        if requested {
            cx.slices.lyrics.update(|slice| slice.translating = true);
        }
        let own = cx.clone();
        let shared = shared.clone();
        let target = self.options.target.clone();
        let online = self.options.online;
        let service = self.options.service.clone();
        self.pending = Some(Box::pin(async move {
            let mut doc = (*doc).clone();
            if !requested {
                let error = restore(&shared.media, track, &mut doc, &target, own.rt.unix_ms())
                    .await
                    .err();
                return Outcome {
                    track,
                    doc,
                    error,
                    requested,
                    button,
                };
            }
            let translator = if online {
                translator(&own, &service).await.map(Some)
            } else {
                Ok(None)
            };
            let mut error = None;
            let translator = translator.unwrap_or_else(|problem| {
                error = Some(problem);
                None
            });
            if let Err(problem) = fill(
                &shared.media,
                track,
                &mut doc,
                &target,
                translator.as_deref(),
                own.rt.unix_ms(),
            )
            .await
            {
                error = Some(problem);
            }
            if button && !online && !has_translation(&doc) {
                error = Some(CoreError::new(ErrorCode::Offline, "online lyrics are disabled"));
            }
            Outcome {
                track,
                doc,
                error,
                requested,
                button,
            }
        }));
    }

    pub(super) async fn wait(&mut self) -> Outcome {
        match &mut self.pending {
            Some(task) => task.await,
            None => std::future::pending().await,
        }
    }

    pub(super) fn finish(&mut self, cx: &EngineCx, result: Outcome) {
        self.pending = None;
        if cx.slices.playback.get().track.as_ref().map(|track| track.id) != Some(result.track) {
            return;
        }
        let available = has_translation(&result.doc);
        cx.slices.lyrics.update(|slice| {
            slice.translating = false;
            if available {
                // A dictionary switch may have refreshed readings during translation.
                if let Some(current) = &mut slice.doc {
                    for (line, translated) in Arc::make_mut(current).lines.iter_mut().zip(result.doc.lines) {
                        line.translation = translated.translation;
                    }
                }
                if result.requested {
                    slice.layers.translation = true;
                }
            }
        });
        if let Some(error) = result.error {
            if !result.requested {
                tracing::debug!(code = ?error.code, "could not restore a translation");
            } else if matches!(self.options.service, TranslateService::MyMemory)
                && matches!(error.code, ErrorCode::RateLimited { .. })
            {
                cx.notice(notice(NoticeLevel::Warning, "lyrics.daily-limit"));
            } else {
                cx.report(&error);
            }
        } else if result.button && !available {
            cx.notice(notice(NoticeLevel::Info, "lyrics.no-translation-needed"));
        }
    }
}

fn has_translation(doc: &LyricsDoc) -> bool {
    doc.lines
        .iter()
        .any(|line| line.translation.as_ref().is_some_and(|text| !text.trim().is_empty()))
}

async fn translator(cx: &EngineCx, service: &TranslateService) -> Result<Box<dyn Translator>, CoreError> {
    let net = cx.net()?.clone();
    match service {
        TranslateService::MyMemory => Ok(Box::new(MyMemory::new(net, cx.db()?.clone(), cx.rt.clone()))),
        TranslateService::LibreTranslate { url } => {
            let key = cx.platform.secrets().get(TRANSLATE_KEY).await?;
            Ok(Box::new(LibreTranslate::new(net, url, key)?))
        }
        _ => Err(CoreError::new(ErrorCode::Unsupported, "unknown translation service")),
    }
}
