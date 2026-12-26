//! Page-only services and the same shell and view factories as the desktop window.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use au_audio::output_web::WebOutput;
use au_bridge::ScreenSide;
use au_contracts::engine::EngineApi;
use au_contracts::nav::{Route, RouteKind};
use au_platform::web::{PageSide, WebMediaSession, WebRuntime};
use au_ui_kit::{Assets, Nav, Registry, UiCx, top_field};
use au_ui_shell::window::Shell;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::web::{CanvasFontFallback, WebBackendPreference, WebPlatform};
use gpui_kit::{App, AppContext, Application, WindowOptions, open_window};
use wasm_bindgen::prelude::*;
use web_sys::MessagePort;

use crate::bridge::{Port, Receiver};
use crate::controls;

#[wasm_bindgen(js_namespace = Aurestia)]
extern "C" {
    fn ready();
    fn failure(reason: &str);
    #[wasm_bindgen(js_name = locationChanged)]
    fn location_changed(route: &str);
    fn listen(callback: &JsValue, font: &JsValue);
    #[wasm_bindgen(js_name = searchChanged)]
    fn search_changed(text: &str);
}

#[wasm_bindgen]
pub struct Browser {
    pub(crate) engine: Arc<dyn EngineApi>,
    pub(crate) platform: PageSide,
    pub(crate) local_files: bool,
    _link: Receiver,
    output: Arc<WebOutput>,
    media: RefCell<Option<Rc<WebMediaSession>>>,
}

#[wasm_bindgen]
pub async fn browser(screen: MessagePort, platform: MessagePort, local_files: bool) -> Result<Browser, JsValue> {
    let platform = PageSide::new(platform).map_err(|_| JsValue::from_str("storage"))?;
    let output = Arc::new(WebOutput::waiting().await.map_err(|_| JsValue::from_str("audio"))?);
    let engine = ScreenSide::new(
        Arc::new(Port(screen.clone())),
        Arc::new(WebRuntime),
        Some(output.clone()),
    );
    let target = engine.clone();
    let link = Receiver::new(screen, move |bytes| target.receive(bytes));
    let media = WebMediaSession::new(engine.clone()).ok();
    Ok(Browser {
        engine,
        platform,
        local_files,
        _link: link,
        output,
        media: RefCell::new(media.map(Rc::new)),
    })
}

#[wasm_bindgen]
impl Browser {
    pub fn silence(&self) {
        // A pending library query can outlive the tab's ownership of the media keys.
        drop(self.media.take());
        let _ = self.output.node().disconnect();
    }

    pub fn audio_node(&self) -> JsValue {
        self.output.node().clone().into()
    }

    pub fn rate(&self) -> u32 {
        self.output.sample_rate_hz()
    }
    pub fn feed(&self) -> MessagePort {
        self.output.feed_port()
    }
    pub fn routing(&self) -> MessagePort {
        self.output.page_port()
    }
    pub fn waiting(&self) -> bool {
        self.output.waiting_for_gesture()
    }

    pub async fn activate(&self) -> bool {
        let media = self.media.borrow().clone();
        match media {
            Some(media) => media.activate_element().await.is_ok(),
            None => true,
        }
    }

    pub fn draw(&self, initial: &str, webgl: bool) {
        let engine = self.engine.clone();
        let first = serde_json::from_str(initial).unwrap_or_else(|_| Route {
            kind: if engine.slices().library.borrow().tracks == 0 {
                RouteKind::Sources
            } else {
                RouteKind::Home
            },
            id: None,
            text: None,
        });
        let backend = if webgl {
            WebBackendPreference::WebGl
        } else {
            WebBackendPreference::Auto
        };
        // Same single-threaded platform as single_threaded_web(), with the spike's
        // browser fallback for missing emoji and CJK glyphs.
        let platform = WebPlatform::new_with_backend_and_font_fallback(false, backend, CanvasFontFallback::EmojiAndCjk);
        Application::with_platform(Rc::new(platform))
            .with_assets(Assets)
            .run(move |cx| {
                au_ui_kit::init(cx);
                let ui = UiCx {
                    engine,
                    nav: Nav::new(first, cx),
                };
                ui.share(cx);
                controls::follow(ui.engine.as_ref());
                navigation(ui.nav.clone(), cx);
                let mut registry = Registry::default();
                au_ui_kit::register(&mut registry);
                au_ui_shell::register(&mut registry);
                au_ui_library::register(&mut registry);
                au_ui_player::register(&mut registry);
                au_ui_home::register(&mut registry);
                watch_search(ui.nav.clone(), cx);
                let opening = open_window(WindowOptions::default(), cx, move |_, cx| {
                    cx.new(|_| Shell::new(ui, registry))
                });
                cx.spawn(async move |_| {
                    if opening.await.is_ok() {
                        ready();
                    } else {
                        failure("graphics");
                    }
                })
                .detach();
            });
    }
}

fn navigation(nav: Nav, cx: &mut App) {
    let changed = nav.clone();
    cx.observe(nav.history(), move |_, cx| {
        show(&changed, cx);
    })
    .detach();
    show(&nav, cx);
    let app = cx.to_async();
    let on_route = Closure::<dyn FnMut(String, u32)>::own_assert_unwind_safe(move |json: String, back: u32| {
        let Ok(route) = serde_json::from_str::<Route>(&json) else {
            return;
        };
        app.update(|cx| {
            for _ in 0..back.min(au_ui_kit::LONGEST as u32) {
                nav.back(cx);
            }
            nav.go(route, cx);
        });
    });
    let app = cx.to_async();
    let font = Closure::<dyn FnMut(js_sys::Uint8Array)>::own_assert_unwind_safe(move |data: js_sys::Uint8Array| {
        app.update(|cx| {
            if cx.text_system().add_fonts(vec![data.to_vec().into()]).is_ok() {
                cx.refresh_windows();
            }
        });
    });
    listen(on_route.as_ref(), font.as_ref());
    font.forget();
    on_route.forget();
}

fn show(nav: &Nav, cx: &App) {
    if let Ok(route) = serde_json::to_string(&nav.current(cx)) {
        location_changed(&route);
    }
}

// Navigation fires before the next view is constructed. Subscribe at construction,
// then check that the changing input is the actual search field, never a login field.
fn watch_search(nav: Nav, cx: &App) {
    cx.observe_new::<InputState>(move |_, _, cx| {
        if nav.current(cx).kind != RouteKind::Search {
            return;
        }
        let nav = nav.clone();
        cx.subscribe_self(move |input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && nav.current(cx).kind == RouteKind::Search
                && top_field::offered(cx).is_some_and(|(field, _)| field.entity_id() == cx.entity_id())
            {
                search_changed(input.value().as_ref());
            }
        })
        .detach();
    })
    .detach();
}
