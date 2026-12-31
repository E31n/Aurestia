//! The control for one `SettingKey`: the right one for its type, with undo handled by the row.

use au_contracts::engine::{
    Intent, Quality, SettingKey, SettingsIntent, SettingsSlice, ShuffleRules, TranslateService,
};
use au_ui_kit::controls::{
    Disableable as _, DropdownState, Entry, Sizable as _, SliderEvent, SliderState, dropdown, dropdown_state, field,
    on_choose, slider, switch_only,
};
use au_ui_kit::motion::Category;
use au_ui_kit::{Tokens, UiCx, follow_when, strings, t, type_size};
use gpui_kit::base::A11yDisabledExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Subscription, TestSupportExt as _, Window, div, px, text,
};
use serde_json::Value;
#[cfg(not(target_family = "wasm"))]
use {au_ui_kit::controls::button, gpui_kit::PathPromptOptions};

use super::choices;
use super::composites::{self, ShuffleState};
use super::format::{
    accent_display, accent_from_text, cache_bytes, cache_mib, effective, format_value, is_network_key, parse,
};

pub(super) struct KeyControl {
    ui: UiCx,
    key: SettingKey,
    label_key: &'static str,
    seen: Value,
    kind: Kind,
    _subs: Vec<Subscription>,
}

enum Kind {
    Bool,
    SeekStep,
    CloseAction,
    ThemeMode,
    VisualizerColours,
    Accent { input: Entity<InputState> },
    Percent { slider: Entity<SliderState> },
    Text { input: Entity<InputState> },
    Dropdown { list: Entity<DropdownState> },
    Folder,
    CacheLimit { slider: Entity<SliderState> },
    Layers,
    TranslateService { url: Entity<InputState> },
    Shuffle(ShuffleState),
    Unsupported,
}

impl KeyControl {
    pub(super) fn is_switch(&self) -> bool {
        matches!(self.kind, Kind::Bool)
    }

    pub(super) fn new(
        key: SettingKey,
        label_key: &'static str,
        ui: UiCx,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            let watched = key.clone();
            follow_when(
                &ui.engine.slices().settings,
                cx,
                move |a, b| {
                    a.values.get(&watched) != b.values.get(&watched)
                        || (super::is_color_style(&watched) && Tokens::preferred_style(a) != Tokens::preferred_style(b))
                        || ((is_network_key(&watched)
                            || matches!(&watched, SettingKey::Ui(name) if name == SettingsSlice::DATA_SAVER))
                            && a.privacy_offline_only() != b.privacy_offline_only())
                        || (watched == SettingKey::DiscordPresence
                            && crate::mini::valid_application_id(a) != crate::mini::valid_application_id(b))
                },
                |_: &mut Self, _, _| {},
            );
            if matches!(&key, SettingKey::Ui(name) if name == SettingsSlice::DATA_SAVER) {
                follow_when(
                    &ui.engine.slices().sources,
                    cx,
                    |a, b| a.youtube_music() != b.youtube_music(),
                    |_: &mut Self, _, _| {},
                );
            }
            if key == SettingKey::CacheLimitBytes {
                follow_when(
                    &ui.engine.slices().downloads,
                    cx,
                    |old, next| old.cache_bytes != next.cache_bytes,
                    |_: &mut Self, _, _| {},
                );
            }
            let initial = {
                let slice = ui.engine.slices().settings.borrow().clone();
                effective(&key, slice.as_ref())
            };
            let mut subs = Vec::new();
            let kind = match &key {
                SettingKey::Ui(name) if name == super::VISUAL_GRADIENT => Kind::VisualizerColours,
                key if Category::from_key(key).is_some() => Kind::Bool,
                key if super::format::toggle_default(key).is_some() => Kind::Bool,
                SettingKey::PlaybackAutoplay
                | SettingKey::PlaybackAutomix
                | SettingKey::DownloadsMetered
                | SettingKey::LibraryAnalysis
                | SettingKey::LibraryKeepWhenOff
                | SettingKey::PluginsAutoUpdate
                | SettingKey::LyricsOnline
                | SettingKey::CoversOnline
                | SettingKey::LyricsTranslateAlways
                | SettingKey::ScrobbleListenbrainz
                | SettingKey::ScrobbleLastfm
                | SettingKey::ServerStatus
                | SettingKey::HomeShowOnStart
                | SettingKey::DiscordPresence
                | SettingKey::ThemeReduceMotion
                | SettingKey::PrivacyOfflineOnly => Kind::Bool,
                SettingKey::PlaybackSeekStep => Kind::SeekStep,
                SettingKey::DesktopCloseAction => Kind::CloseAction,
                SettingKey::ThemeMode => Kind::ThemeMode,
                SettingKey::ThemeAccent => {
                    let input = text_input(&accent_display(&initial), window, cx);
                    subs.push(subscribe_text(cx, window, &input, key.clone()));
                    Kind::Accent { input }
                }
                key if *key == SettingKey::ThemeContrast
                    || matches!(key, SettingKey::Ui(name) if name == au_ui_kit::backdrop::BLUR_SETTING) =>
                {
                    let value = f32::from(parse::<u8>(&initial).unwrap_or(0));
                    let slider = new_slider(0.0, 100.0, 1.0, value, cx);
                    subs.push(subscribe_slider(cx, &slider, key.clone(), percent_value));
                    Kind::Percent { slider }
                }
                SettingKey::CacheLimitBytes => {
                    let value = cache_mib(parse::<u64>(&initial).unwrap_or(0));
                    let slider = new_slider(128.0, 16_384.0, 64.0, value, cx);
                    subs.push(subscribe_slider(cx, &slider, key.clone(), cache_value));
                    Kind::CacheLimit { slider }
                }
                SettingKey::ShuffleRules => {
                    let rules = parse::<ShuffleRules>(&initial).unwrap_or_default();
                    let (shuffle, shuffle_subs) = composites::make_shuffle(&key, &rules, ui.engine.clone(), cx);
                    subs.extend(shuffle_subs);
                    Kind::Shuffle(shuffle)
                }
                SettingKey::LyricsLayers => Kind::Layers,
                SettingKey::LyricsTranslateService => {
                    let url_text = match parse::<TranslateService>(&initial) {
                        Some(TranslateService::LibreTranslate { url }) => url,
                        _ => String::new(),
                    };
                    let url = text_input(&url_text, window, cx);
                    subs.push(subscribe_text(cx, window, &url, key.clone()));
                    Kind::TranslateService { url }
                }
                key if super::is_color_style(key)
                    || matches!(
                        key,
                        SettingKey::PlaybackQualityWifi
                            | SettingKey::PlaybackQualityMetered
                            | SettingKey::DownloadsQuality
                            | SettingKey::LyricsTranslateTo
                            | SettingKey::AppLanguage
                    ) =>
                {
                    let chosen = initial.as_str().unwrap_or_default();
                    let list = dropdown_state(entries(key, chosen), chosen, window, cx);
                    let set = key.clone();
                    subs.push(on_choose(&list, cx, move |ctl: &mut Self, tag, _| {
                        ctl.dispatch_set(set.clone(), Value::from(tag.as_ref()));
                    }));
                    Kind::Dropdown { list }
                }
                SettingKey::DownloadsFolder => Kind::Folder,
                SettingKey::ArtZerochanUser | SettingKey::ConnectRelay | SettingKey::ConnectDeviceName => {
                    let text = initial.as_str().unwrap_or_default();
                    let input = text_input(text, window, cx);
                    subs.push(subscribe_text(cx, window, &input, key.clone()));
                    Kind::Text { input }
                }
                _ => Kind::Unsupported,
            };
            Self {
                ui,
                key,
                label_key,
                seen: initial,
                kind,
                _subs: subs,
            }
        })
    }

    fn dispatch_set(&self, key: SettingKey, value: Value) {
        if key.check(&value).is_ok() {
            self.ui
                .engine
                .dispatch(Intent::Settings(SettingsIntent::Set { key, value }));
        }
    }

    fn sync(&mut self, current: &Value, window: &mut Window, cx: &mut Context<Self>) {
        match &mut self.kind {
            Kind::Accent { input } => sync_text(input, &accent_display(current), window, cx),
            Kind::Text { input } => {
                let text = current.as_str().unwrap_or_default().to_owned();
                sync_text(input, &text, window, cx);
            }
            Kind::Dropdown { list } => {
                let tag = current.as_str().unwrap_or_default().to_owned();
                let entries = entries(&self.key, &tag);
                list.update(cx, |list, cx| {
                    list.set_items(entries.into(), window, cx);
                    list.set_selected_value(&tag.into(), window, cx);
                });
            }
            Kind::Percent { slider } => {
                set_slider(slider, f32::from(parse::<u8>(current).unwrap_or(0)), window, cx);
            }
            Kind::CacheLimit { slider } => {
                set_slider(slider, cache_mib(parse::<u64>(current).unwrap_or(0)), window, cx);
            }
            Kind::TranslateService { url } => {
                let text = match parse::<TranslateService>(current) {
                    Some(TranslateService::LibreTranslate { url }) => url,
                    _ => String::new(),
                };
                sync_text(url, &text, window, cx);
            }
            Kind::Shuffle(shuffle) => {
                let rules = parse::<ShuffleRules>(current).unwrap_or_default();
                set_slider(&shuffle.artist, f32::from(rules.artist_gap), window, cx);
                set_slider(&shuffle.album, f32::from(rules.album_gap), window, cx);
                set_slider(&shuffle.recency, rules.recency_weight * 100.0, window, cx);
                set_slider(&shuffle.under, f32::from(rules.skip_under_s), window, cx);
                set_slider(&shuffle.rating, f32::from(rules.skip_rating_at_most), window, cx);
            }
            Kind::Bool
            | Kind::SeekStep
            | Kind::CloseAction
            | Kind::ThemeMode
            | Kind::VisualizerColours
            | Kind::Layers
            | Kind::Folder
            | Kind::Unsupported => {}
        }
    }

    fn control(
        &self,
        current: &Value,
        label: &SharedString,
        blocked: bool,
        tokens: &Tokens,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match &self.kind {
            Kind::Bool => self.bool_control(current, label, blocked),
            Kind::SeekStep => choices::seek_step(&self.key, self.ui.engine.clone(), current, label, blocked),
            Kind::CloseAction => choices::close(&self.key, self.ui.engine.clone(), current, label, blocked),
            Kind::VisualizerColours => choices::visualizer_colours(
                &self.key,
                self.ui.engine.clone(),
                current.as_bool().unwrap_or(false),
                label,
            ),
            Kind::ThemeMode => choices::mode(&self.key, self.ui.engine.clone(), current, label, blocked),
            Kind::Accent { input } => {
                choices::accent(&self.key, self.ui.engine.clone(), current, input, label, blocked)
            }
            Kind::Text { input } => field(input, label.clone())
                .id(format!("input-{}", self.key))
                .large()
                .w(px(248.))
                .max_w_full()
                .disabled(blocked)
                .into_any_element(),
            Kind::Dropdown { list } => dropdown(
                format!("choices-{}", self.key),
                list,
                label.clone(),
                px(super::fonts::FIELD_WIDTH),
                blocked,
                cx,
            )
            .into_any_element(),
            Kind::Folder => self.folder_control(current, blocked, tokens, cx),
            Kind::Percent { slider } | Kind::CacheLimit { slider } => {
                self.slider_control(slider, cx, label, blocked, tokens)
            }
            Kind::Layers => composites::layers(&self.key, self.ui.engine.clone(), current, blocked),
            Kind::TranslateService { url } => {
                composites::translate(&self.key, self.ui.engine.clone(), current, url, blocked)
            }
            Kind::Shuffle(shuffle) => composites::shuffle(shuffle, compact, cx, blocked, tokens),
            Kind::Unsupported => div()
                .text_size(type_size(13.0))
                .text_color(tokens.ink_muted)
                .child(text!(t!("settings.value-edited-elsewhere")))
                .into_any_element(),
        }
    }

    fn bool_control(&self, current: &Value, label: &SharedString, blocked: bool) -> AnyElement {
        // The stored preference is negative. Enabling animations releases the override
        // and lets the system decide, just like resetting this row.
        let master = self.key == SettingKey::ThemeReduceMotion;
        let category = Category::from_key(&self.key).is_some();
        let default = super::format::toggle_default(&self.key);
        let stored = current.as_bool().unwrap_or(category);
        let on = if master { !stored } else { stored };
        let engine = self.ui.engine.clone();
        let key = self.key.clone();
        switch_only(format!("switch-{}", self.key), label.clone(), on)
            .disabled(blocked)
            .on_change(move |next: &bool, _, _| {
                let key = key.clone();
                engine.dispatch(Intent::Settings(
                    if ((master || category) && *next) || default == Some(*next) {
                        SettingsIntent::Reset { key }
                    } else {
                        SettingsIntent::Set {
                            key,
                            value: Value::Bool(if master { !*next } else { *next }),
                        }
                    },
                ));
            })
            .into_any_element()
    }

    /// Where it is now, and the folder dialog of the system behind a button.
    fn folder_control(&self, current: &Value, blocked: bool, tokens: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let place = div()
            .min_w_0()
            .max_w_full()
            .text_size(type_size(13.0))
            .text_color(tokens.ink_muted)
            .child(text!(format_value(&self.key, current)));
        let row = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .child(place);
        #[cfg(not(target_family = "wasm"))]
        let row = row.child(
            button("choose-folder", t!("settings.folder-choose"))
                .disabled(blocked)
                .on_click(cx.listener(|ctl, _, _, cx| ctl.choose_folder(cx))),
        );
        #[cfg(target_family = "wasm")]
        let _ = (blocked, cx);
        row.into_any_element()
    }

    #[cfg(not(target_family = "wasm"))]
    fn choose_folder(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t!("settings.folder-choose")),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picker.await
                && let Some(path) = paths.first().and_then(|path| path.to_str())
            {
                let _ = this.update(cx, |ctl, _| ctl.dispatch_set(ctl.key.clone(), Value::from(path)));
            }
        })
        .detach();
    }

    fn slider_control(
        &self,
        slider_state: &Entity<SliderState>,
        cx: &App,
        label: &SharedString,
        blocked: bool,
        tokens: &Tokens,
    ) -> AnyElement {
        let value = slider_state.read(cx).value().end();
        let shown = if self.key == SettingKey::CacheLimitBytes {
            format_value(&self.key, &cache_value(value))
        } else {
            t!("settings.percent", value = value.round().to_string())
        };
        let usage = (self.key == SettingKey::CacheLimitBytes).then(|| {
            let bytes = self.ui.engine.slices().downloads.borrow().cache_bytes;
            t!(
                "settings.cache-used",
                size = super::format::used_bytes(bytes).to_string()
            )
        });
        let row = div()
            .flex()
            .items_center()
            .gap_2()
            .w(px(300.0))
            .max_w_full()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(slider(slider_state, label.clone()).comfortable().disabled(blocked)),
            )
            .child(
                div()
                    .w(px(80.))
                    .text_right()
                    .text_size(type_size(13.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(shown)),
            );
        let Some(usage) = usage else {
            return row.into_any_element();
        };
        div()
            .flex()
            .flex_col()
            .max_w_full()
            .items_end()
            .child(row)
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(tokens.ink_muted)
                    .child(text!(id = "cache-used", usage)),
            )
            .into_any_element()
    }
}

impl Render for KeyControl {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let slice = self.ui.engine.slices().settings.borrow().clone();
        let invalid_id = self.key == SettingKey::DiscordPresence && !crate::mini::valid_application_id(&slice);
        let current = if invalid_id {
            Value::Bool(false)
        } else {
            effective(&self.key, slice.as_ref())
        };
        if current != self.seen {
            self.seen = current.clone();
            self.sync(&current, window, cx);
        }
        let label = t!(self.label_key);
        // Always allow turning this off, even after the plugin has been removed.
        let unavailable = matches!(&self.key, SettingKey::Ui(name) if name == SettingsSlice::DATA_SAVER)
            && !slice.data_saver()
            && (slice.privacy_offline_only() || self.ui.engine.slices().sources.borrow().youtube_music().is_none());
        let blocked = invalid_id || unavailable || (slice.privacy_offline_only() && is_network_key(&self.key));
        let compact = window.viewport_size().width < px(520.);
        let inner = self.control(&current, &label, blocked, &tokens, compact, cx);
        let control = div()
            .id(format!("control-{}", self.key))
            .key_context("Input mode=setting")
            .min_w_0()
            .flex()
            .items_center()
            .gap_2()
            .child(inner);
        let control = if self.key == SettingKey::AppLanguage || super::is_color_style(&self.key) {
            control.w(px(super::fonts::FIELD_WIDTH)).max_w_full()
        } else {
            control
        };
        control.test_support().a11y_disabled(blocked)
    }
}

/// Dropdown values are the same strings the settings store uses.
fn entries(key: &SettingKey, chosen: &str) -> Vec<Entry> {
    let mut entries = match key {
        key if super::is_color_style(key) => {
            return super::ColorStyle::ALL
                .into_iter()
                .map(|style| Entry::new(style.name(), super::format::style_label(style)))
                .collect();
        }
        SettingKey::PlaybackQualityWifi | SettingKey::PlaybackQualityMetered | SettingKey::DownloadsQuality => {
            return [
                Quality::Original,
                Quality::Kbps320,
                Quality::Kbps256,
                Quality::Kbps192,
                Quality::Kbps128,
                Quality::Kbps96,
            ]
            .into_iter()
            .filter_map(|quality| {
                let Value::String(tag) = serde_json::to_value(quality).ok()? else {
                    return None;
                };
                Some(Entry::new(tag, super::format::quality_label(quality)))
            })
            .collect();
        }
        // The app itself speaks only English so far.
        SettingKey::AppLanguage => vec![
            Entry::new("", t!("settings.language-system")),
            Entry::new("en", strings::language("en")),
        ],
        _ => strings::LANGUAGES
            .iter()
            .map(|tag| Entry::new(*tag, strings::language(tag)))
            .collect(),
    };
    entries.sort_by(|a, b| (!a.value.is_empty(), &a.label).cmp(&(!b.value.is_empty(), &b.label)));
    if !entries.iter().any(|entry| entry.value == chosen) {
        entries.insert(0, Entry::new(chosen.to_owned(), strings::language(chosen)));
    }
    entries
}

fn new_slider(min: f32, max: f32, step: f32, value: f32, cx: &mut App) -> Entity<SliderState> {
    cx.new(|_| SliderState::new().min(min).max(max).step(step).default_value(value))
}

fn text_input(value: &str, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    let state = cx.new(|cx| InputState::new(window, cx));
    if !value.is_empty() {
        state.update(cx, |state, cx| state.set_value(value.to_owned(), window, cx));
    }
    state
}

fn sync_text(input: &Entity<InputState>, text: &str, window: &mut Window, cx: &mut Context<KeyControl>) {
    if input.read(cx).value().as_ref() != text {
        input.update(cx, |state, cx| state.set_value(text.to_owned(), window, cx));
    }
}

fn set_slider(slider_state: &Entity<SliderState>, value: f32, window: &mut Window, cx: &mut Context<KeyControl>) {
    if (slider_state.read(cx).value().end() - value).abs() > 0.001 {
        slider_state.update(cx, |state, cx| state.set_value(value, window, cx));
    }
}

fn percent_value(value: f32) -> Value {
    Value::from(value.round().clamp(0.0, 100.0) as u8)
}

fn cache_value(mib: f32) -> Value {
    Value::from(cache_bytes(mib))
}

fn text_to_value(key: &SettingKey, text: &str) -> Option<Value> {
    match key {
        SettingKey::ThemeAccent => accent_from_text(text).and_then(|accent| serde_json::to_value(accent).ok()),
        SettingKey::LyricsTranslateService => {
            let url = text.trim().to_owned();
            if url.is_empty() {
                None
            } else {
                let value = serde_json::to_value(TranslateService::LibreTranslate { url }).ok()?;
                key.check(&value).is_ok().then_some(value)
            }
        }
        _ => {
            let value = Value::String(text.to_owned());
            key.check(&value).is_ok().then_some(value)
        }
    }
}

fn subscribe_text(
    cx: &mut Context<KeyControl>,
    window: &mut Window,
    input: &Entity<InputState>,
    key: SettingKey,
) -> Subscription {
    cx.subscribe_in(
        input,
        window,
        move |ctl: &mut KeyControl,
              input: &Entity<InputState>,
              event: &InputEvent,
              _window: &mut Window,
              cx: &mut Context<KeyControl>| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            let text = input.read(cx).value().to_string();
            if let Some(value) = text_to_value(&key, &text) {
                ctl.dispatch_set(key.clone(), value);
            }
        },
    )
}

fn subscribe_slider(
    cx: &mut Context<KeyControl>,
    slider_state: &Entity<SliderState>,
    key: SettingKey,
    to_value: fn(f32) -> Value,
) -> Subscription {
    cx.subscribe(
        slider_state,
        move |ctl: &mut KeyControl, _: Entity<SliderState>, event: &SliderEvent, cx: &mut Context<KeyControl>| {
            cx.notify();
            if let SliderEvent::Release(value) = event {
                ctl.dispatch_set(key.clone(), to_value(value.end()));
            }
        },
    )
}
