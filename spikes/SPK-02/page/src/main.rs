//! The page of this spike. It only draws: a list, a text field and a picture, with the controls and colours of the app.

mod link;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use au_ui_kit::Tokens;
use au_ui_kit::controls::{ButtonVariants, IconName, button, field, field_state, icon_button};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::web::{CanvasFontFallback, WebBackendPreference, WebPlatform};
use gpui_kit::{
    App, AppContext, Application, Context, Entity, Image, ImageFormat, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, Subscription, UniformListScrollHandle, Window, WindowOptions, div, img, point, px, uniform_list,
};
use serde::Serialize;
use spk02_shared::{Payload, Sample, Sound, ToPage, ToWorker};
use wasm_bindgen::prelude::*;

const ROWS: usize = 10_000;
static COVER: &[u8] = include_bytes!("../cover.jpg");

gpui_kit::assets::icon_assets!(Icons, [Music, Pause, Play, Search, X]);

/// What the measuring script reads.
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct State {
    first_frame_ms: Option<f64>,
    ready_ms: Option<f64>,
    opened_ms: Option<f64>,
    songs: u32,
    typed: String,
    hits: Vec<String>,
    /// From the key to the answer, on the page.
    search_ms: Vec<f64>,
    search_inside_ms: Vec<f64>,
    /// `(order, middle, slowest of 95 %, slowest, slowest by number of letters)`
    raced: Vec<(String, f64, f64, f64, Vec<f64>)>,
    persisted: Option<bool>,
    sound: Sound,
    /// `(id, ms until the sound card did it)`
    acted: Vec<(u32, f64)>,
    done: Vec<(String, f64, f64, u32)>,
    /// `(what, bytes, making, sending, reading)`
    samples: Vec<(String, u32, f64, f64, f64)>,
    failed: Vec<String>,
    frames: Vec<f64>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
    static ASKED: RefCell<Vec<(u32, f64)>> = const { RefCell::new(Vec::new()) };
    static SCROLL: RefCell<bool> = const { RefCell::new(false) };
    static WAKE: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

fn now() -> f64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map_or(0.0, |clock| clock.now())
}

fn wake() {
    WAKE.with_borrow(|wake| wake.iter().for_each(|wake| wake()));
}

/// Everything the script may read, as JSON.
#[wasm_bindgen]
pub fn state() -> String {
    STATE
        .with_borrow(|state| serde_json::to_string(state))
        .unwrap_or_default()
}

/// Forgets the times of the frames, so that the next ones stand for themselves.
#[wasm_bindgen]
pub fn fresh() {
    STATE.with_borrow_mut(|state| state.frames.clear());
}

#[wasm_bindgen]
pub fn scroll(on: bool) {
    SCROLL.set(on);
    wake();
}

/// `play`, `pause`, `seek 60000`, `import 10000 200`, `rebuild 500`, `race 300 rank`, `sample songs 20`, `clear`
#[wasm_bindgen]
pub fn order(words: &str) -> u32 {
    let mut parts = words.split(' ');
    let what = parts.next().unwrap_or_default();
    let rest: Vec<&str> = parts.collect();
    let number = |at: usize| rest.get(at).and_then(|word| word.parse().ok()).unwrap_or(0);
    let id = ASKED.with_borrow_mut(|asked| {
        let id = asked.len() as u32 + 1;
        asked.push((id, js_sys::Date::now()));
        id
    });
    link::send(&match what {
        "play" => {
            link::resume();
            ToWorker::Play { id }
        }
        "pause" => ToWorker::Pause { id },
        "seek" => ToWorker::Seek { ms: number(0), id },
        "import" => ToWorker::Import {
            songs: number(0),
            batch: number(1),
        },
        "rebuild" => ToWorker::Rebuild { batch: number(0) },
        "race" => ToWorker::Race {
            searches: number(0),
            rank: rest.get(1) == Some(&"rank"),
        },
        "sample" => {
            let what = match rest.first().copied() {
                Some("slice") => Sample::Slice,
                Some("frame") => Sample::Frame,
                _ => Sample::Songs,
            };
            ToWorker::Sample { what, times: number(1) }
        }
        _ => ToWorker::Clear,
    });
    id
}

/// An answer of the worker, with its size and how long it took to read it.
fn hear(message: ToPage, bytes: u32, read_ms: f64) {
    STATE.with_borrow_mut(|state| match message {
        ToPage::Ready { songs, opened_ms } => {
            state.ready_ms = Some(now());
            state.opened_ms = Some(opened_ms);
            state.songs = songs;
        }
        ToPage::SoundReady => {}
        ToPage::AskPersist => link::ask_to_persist(),
        ToPage::PersistKnown { granted } => state.persisted = granted,
        ToPage::Hits {
            text,
            titles,
            took_ms,
            sent,
        } => {
            state.search_ms.push(now() - sent);
            state.search_inside_ms.push(took_ms);
            if text == state.typed {
                state.hits = titles;
            }
        }
        ToPage::Done {
            what,
            ms,
            longest_ms,
            songs,
        } => {
            state.songs = songs;
            state.done.push((what, ms, longest_ms, songs));
        }
        ToPage::Raced {
            what,
            p50_ms,
            p95_ms,
            worst_ms,
            slowest,
        } => state.raced.push((what, p50_ms, p95_ms, worst_ms, slowest)),
        ToPage::Sampled { made_ms, sent, value } => {
            let what = match value {
                Payload::Slice(_) => "slice",
                Payload::Frame(_) => "frame",
                Payload::Songs(_) => "songs",
            };
            let whole = js_sys::Date::now() - sent;
            state.samples.push((what.into(), bytes, made_ms, whole, read_ms));
        }
        ToPage::Sound(sound) => state.sound = sound,
        ToPage::Acted { id, at } => {
            if let Some(asked) =
                ASKED.with_borrow(|asked| asked.iter().find(|(other, _)| *other == id).map(|(_, at)| *at))
            {
                state.acted.push((id, at - asked));
            }
        }
        ToPage::Failed { what, why } => state.failed.push(format!("{what}: {why}")),
    });
    wake();
}

struct Page {
    words: Entity<InputState>,
    list: UniformListScrollHandle,
    cover: Arc<Image>,
    down: bool,
    _typing: Subscription,
}

impl Page {
    fn new(window: &mut Window, cx: &mut App) -> Entity<Self> {
        let words = field_state("Search 50,000 songs", window, cx);
        cx.new(|cx| Self {
            _typing: cx.subscribe(&words, |_: &mut Self, words, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = words.read(cx).value().to_string();
                    STATE.with_borrow_mut(|state| state.typed = text.clone());
                    link::send(&ToWorker::Search { text, sent: now() });
                    cx.notify();
                }
            }),
            words,
            list: UniformListScrollHandle::new(),
            cover: Arc::new(Image::from_bytes(ImageFormat::Jpeg, COVER.to_vec())),
            down: true,
        })
    }

    /// A finger that never rests: 24 px in every frame, back and forth.
    fn glide(&mut self) {
        let list = self.list.0.borrow();
        let (now, most) = (list.base_handle.offset(), list.base_handle.max_offset());
        let next = now.y + if self.down { px(-24.0) } else { px(24.0) };
        if next <= -most.y {
            self.down = false;
        } else if next >= px(0.0) {
            self.down = true;
        }
        list.base_handle.set_offset(point(now.x, next.clamp(-most.y, px(0.0))));
    }
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        STATE.with_borrow_mut(|state| {
            state.first_frame_ms.get_or_insert_with(now);
            state.frames.push(now());
        });
        if SCROLL.with_borrow(|on| *on) {
            self.glide();
            window.request_animation_frame();
        }
        let tokens = *Tokens::get(cx);
        let state = STATE.with_borrow(Clone::clone);
        let sound = state.sound;
        let about = format!(
            "{} songs · played {:.1} s · ring {:.0} ms · {} gaps",
            state.songs,
            sound.played_ms / 1000.0,
            sound.ring_ms,
            sound.gaps
        );
        let row = move |at: usize, name: String| {
            h_flex()
                .id(at)
                .h(px(34.0))
                .px_3()
                .gap_3()
                .hover(|style| style.bg(tokens.surface_raised))
                .child(
                    div()
                        .w(px(56.0))
                        .text_color(tokens.ink_subtle)
                        .child(format!("{}", at + 1)),
                )
                .child(div().flex_1().min_w_0().truncate().child(name))
                .child(div().text_color(tokens.ink_muted).child("3:34"))
        };
        let hits = state.hits.clone();
        let rows = if state.typed.is_empty() { ROWS } else { hits.len() };
        let list = uniform_list("songs", rows, move |range, _, _| {
            range
                .map(|at| {
                    row(
                        at,
                        hits.get(at)
                            .cloned()
                            .unwrap_or_else(|| format!("Glass Lantern {at} · 月の窓 · 봄의 바다")),
                    )
                })
                .collect()
        })
        .track_scroll(&self.list)
        .flex_1();
        let top = h_flex()
            .gap_4()
            .child(img(self.cover.clone()).size(px(96.0)).rounded(px(8.0)))
            .child(
                v_flex()
                    .flex_1()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(20.0))
                            .child("Aurestia in the browser · 日本語 हिन्दी"),
                    )
                    .child(div().text_color(tokens.ink_muted).child(about))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                button("play", "Play")
                                    .primary()
                                    .icon(IconName::Play)
                                    .on_click(|_, _, _| {
                                        order("play");
                                    }),
                            )
                            .child(icon_button("pause", IconName::Pause, "Pause").on_click(|_, _, _| {
                                order("pause");
                            })),
                    ),
            )
            .child(div().w(px(280.0)).child(field(&self.words, "Search")));
        v_flex()
            .size_full()
            .p_4()
            .gap_3()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .text_size(px(14.0))
            .child(top)
            .child(list)
            .children(
                state
                    .failed
                    .last()
                    .map(|why| div().text_color(tokens.danger).child(why.clone())),
            )
    }
}

fn main() {
    console_error_panic_hook::set_once();
    let ask = |name: &str| {
        let search = web_sys::window()
            .and_then(|window| window.location().search().ok())
            .unwrap_or_default();
        search.contains(name)
    };
    let backend = if ask("webgl") {
        WebBackendPreference::WebGl
    } else {
        WebBackendPreference::Auto
    };
    // On the thread of the page, and with the fonts of the browser for letters that ours does not have.
    let platform = WebPlatform::new_with_backend_and_font_fallback(false, backend, CanvasFontFallback::EmojiAndCjk);
    Application::with_platform(Rc::new(platform))
        .with_assets(Icons)
        .run(|cx: &mut App| {
            au_ui_kit::init(cx);
            link::start(hear);
            let opened = gpui_kit::open_window(WindowOptions::default(), cx, Page::new);
            cx.spawn(async move |cx| match opened.await {
                Ok((window, page)) => {
                    let cx = cx.clone();
                    let wake = move || {
                        let page = page.clone();
                        // The page may be drawing right now, so ask it a moment later.
                        let cx = cx.clone();
                        wasm_bindgen_futures::spawn_local(async move {
                            cx.update(|cx| page.update(cx, |_, cx| cx.notify()));
                        });
                    };
                    let _ = window;
                    WAKE.set(Some(Box::new(wake)));
                }
                Err(error) => web_sys::console::error_1(&format!("{error:#}").into()),
            })
            .detach();
        });
}
