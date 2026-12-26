//! The sheet that shows every version of one song and lets the user choose or split one.

use std::collections::BTreeMap;

use au_contracts::engine::{Intent, LibraryIntent, PlaybackIntent};
use au_contracts::ids::{SourceId, TrackId, VersionId};
use au_contracts::model::{AudioFormat, Availability, Codec, Track, TrackVersion};
use au_ui_kit::controls::{Disableable as _, IconName, Selectable as _, button};
use au_ui_kit::cover::cover;
use au_ui_kit::{Tokens, UiCx, t};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, SharedString, Styled,
    TestSupportExt as _, Window, div, px, text,
};

use crate::downloads::format_bytes;

/// The content of the version picker for one song.
#[derive(IntoElement)]
pub struct VersionSheet {
    track: Track,
}

/// Returns the version picker for a song. Show it in a sheet:
/// `sheet(t!("downloads.version-title"), window, cx, |sheet, _, _| sheet.child(version_sheet(track)))`.
pub fn version_sheet(track: Track) -> VersionSheet {
    VersionSheet { track }
}

impl RenderOnce for VersionSheet {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let ui = UiCx::shared(cx).cloned();
        let sources: BTreeMap<SourceId, String> = match &ui {
            Some(ui) => ui
                .engine
                .slices()
                .sources
                .borrow()
                .sources
                .iter()
                .map(|status| (status.config.id, status.config.name.clone()))
                .collect(),
            None => BTreeMap::new(),
        };
        let played = match &ui {
            Some(ui) => {
                let playback = ui.engine.slices().playback.borrow();
                playback.track.as_ref().map(|track| (track.id, playback.version))
            }
            None => None,
        };
        let current = current_version(&self.track, played);
        let mut content = v_flex()
            .id("version-sheet")
            .test_support()
            .w_full()
            .gap_3()
            .child(header(&self.track, &tokens));
        if self.track.versions.is_empty() {
            let empty_title = t!("downloads.versions-empty-title");
            let empty_help = t!("downloads.versions-empty-help");
            content = content.child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(14.0))
                            .text_color(tokens.ink)
                            .child(text!(empty_title)),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(tokens.ink_muted)
                            .child(text!(empty_help)),
                    ),
            );
        } else {
            for version in &self.track.versions {
                content = content.child(version_row(
                    &self.track,
                    version,
                    current == Some(version.id),
                    sources.get(&version.source).map(String::as_str),
                    ui.as_ref(),
                    &tokens,
                ));
            }
        }
        content
    }
}

fn current_version(track: &Track, played: Option<(TrackId, Option<VersionId>)>) -> Option<VersionId> {
    if let Some((track_id, Some(version))) = played
        && track_id == track.id
        && track.versions.iter().any(|item| item.id == version)
    {
        return Some(version);
    }
    track
        .versions
        .iter()
        .find(|version| version.availability != Availability::Missing)
        .or_else(|| track.versions.first())
        .map(|version| version.id)
}

fn header(track: &Track, tokens: &Tokens) -> impl IntoElement {
    let artists = crate::tracks::ui::artists_line(&track.artists);
    let title = SharedString::from(track.title.clone());
    let mut info = v_flex().flex_1().min_w_0().gap_0p5().child(
        div()
            .truncate()
            .text_size(px(16.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(tokens.ink)
            .child(text!(title)),
    );
    if !artists.is_empty() {
        let artists = SharedString::from(artists);
        info = info.child(
            div()
                .truncate()
                .text_size(px(12.0))
                .text_color(tokens.ink_muted)
                .child(text!(artists)),
        );
    }
    h_flex()
        .w_full()
        .items_center()
        .gap_3()
        .child(cover(track.cover, px(48.0)))
        .child(info)
}

fn version_row(
    track: &Track,
    version: &TrackVersion,
    current: bool,
    source_name: Option<&str>,
    ui: Option<&UiCx>,
    tokens: &Tokens,
) -> impl IntoElement {
    let source: SharedString = match source_name {
        Some(name) => SharedString::from(name),
        None => t!("downloads.version-source-unknown"),
    };
    let spec = format_text(&version.format);
    let meta: SharedString = match version.size_bytes {
        Some(size) => SharedString::from(format!("{source} · {spec} · {}", format_bytes(size))),
        None => SharedString::from(format!("{source} · {spec}")),
    };
    let available = version.availability != Availability::Missing;
    let title = SharedString::from(version.title.clone());
    let pick_id = ("version-pick", version.id.0 as u64);
    let split_id = ("version-split", version.id.0 as u64);
    let pick_label = if current {
        t!("downloads.version-current")
    } else {
        t!("downloads.version-use")
    };
    let pick_name = if current {
        t!(
            "downloads.version-current-version",
            title = version.title.as_str(),
            source = source.as_str()
        )
    } else {
        t!(
            "downloads.version-choose",
            title = version.title.as_str(),
            source = source.as_str()
        )
    };
    let split_name = t!(
        "downloads.version-split-version",
        title = version.title.as_str(),
        source = source.as_str()
    );
    let mut pick = button(pick_id, pick_label)
        .accessibility_label(pick_name)
        .selected(current)
        .aria_selected(current);
    if !available {
        pick = pick.disabled(true);
    }
    if let Some(ui) = ui {
        let engine = ui.engine.clone();
        let track_id = track.id;
        let version_id = version.id;
        pick = pick.on_click(move |_, _, _| {
            engine.dispatch(Intent::Playback(PlaybackIntent::SelectVersion {
                track: track_id,
                version: version_id,
            }));
        });
    }
    let mut split = button(split_id, t!("downloads.version-split"))
        .accessibility_label(split_name)
        .disabled(!available);
    if let Some(ui) = ui {
        let engine = ui.engine.clone();
        let version_id = version.id;
        split = split.on_click(move |_, _, _| {
            engine.dispatch(Intent::Library(LibraryIntent::SplitVersion { version: version_id }));
        });
    }
    let current_text = t!("downloads.version-current");
    let unavailable_text = t!("downloads.version-unavailable");
    h_flex()
        .id(("version-row", version.id.0 as u64))
        .flex_wrap()
        .test_support()
        .w_full()
        .gap_3()
        .items_center()
        .px_2()
        .py_3()
        .border_b_1()
        .border_color(tokens.border)
        .when(current, |this| this.bg(tokens.selection))
        .child(cover(track.cover, px(40.0)))
        .child(
            v_flex()
                .flex_1()
                .min_w(px(156.))
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(14.0))
                                .text_color(tokens.ink)
                                .child(text!(title)),
                        )
                        .when(current, |this| {
                            this.child(
                                h_flex()
                                    .flex_shrink_0()
                                    .gap_1()
                                    .items_center()
                                    .child(
                                        Icon::new(IconName::CheckCircle)
                                            .with_size(gpui_kit::component::Size::Size(px(16.0)))
                                            .text_color(tokens.accent),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(tokens.accent)
                                            .child(text!(current_text)),
                                    ),
                            )
                        }),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.ink_muted)
                        .child(text!(meta)),
                )
                .when(!available, |this| {
                    this.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(tokens.warning)
                            .child(text!(unavailable_text)),
                    )
                }),
        )
        .child(
            h_flex()
                .flex_wrap()
                .max_w_full()
                .gap_2()
                .items_center()
                .child(pick.h(px(44.)))
                .child(split.h(px(44.))),
        )
}

fn format_text(format: &AudioFormat) -> String {
    let mut parts = vec![codec_name(format.codec).to_owned()];
    if let Some(bits) = format.bit_depth {
        parts.push(format!("{bits} bit"));
    }
    if let Some(rate) = format.sample_rate_hz {
        let khz = f64::from(rate) / 1000.0;
        if (khz - khz.round()).abs() < 0.05 {
            parts.push(format!("{} kHz", khz.round() as u32));
        } else {
            parts.push(format!("{khz:.1} kHz"));
        }
    }
    if let Some(kbps) = format.bitrate_kbps {
        parts.push(format!("{} kbps", grouped(kbps)));
    }
    parts.join(" · ")
}

fn codec_name(codec: Codec) -> &'static str {
    match codec {
        Codec::Flac => "FLAC",
        Codec::Alac => "ALAC",
        Codec::Wav => "WAV",
        Codec::Aiff => "AIFF",
        Codec::Mp3 => "MP3",
        Codec::Aac => "AAC",
        Codec::HeAac => "HE-AAC",
        Codec::Opus => "Opus",
        Codec::Vorbis => "Vorbis",
        _ => "Audio",
    }
}

fn grouped(value: u32) -> String {
    if value < 1000 {
        return value.to_string();
    }
    format!("{} {:03}", value / 1000, value % 1000)
}
