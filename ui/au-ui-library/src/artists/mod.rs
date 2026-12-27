//! Artists.

mod browse;
mod overview;
mod page;

use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{ButtonVariants as _, IconName, button, empty_state, skeleton};
use au_ui_kit::grid::{ArtistSource, CoverGrid};
use au_ui_kit::{Registry, Tokens, UiCx, follow, t};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AnyView, App, AppContext as _, ClickEvent, Context, Entity, InteractiveElement as _, IntoElement, ParentElement,
    Render, Styled, Subscription, Task, TestSupportExt as _, Window, div, px, text,
};

use self::browse::{Browse, Catalog, Filter};

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Artists, open_list);
    reg.view(RouteKind::Artist, page::open);
}

fn open_list(_route: Route, ui: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    let input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(t!("artist.search"))
            .clean_on_escape()
    });
    cx.new(|cx| ArtistsView::new(ui, input, cx)).into()
}

enum Results {
    Paged,
    Loading,
    Failed,
    Indexed { source: ArtistSource, count: u32 },
}

struct ArtistsView {
    ui: UiCx,
    input: Entity<InputState>,
    _events: Subscription,
    browse: Browse,
    revision: u64,
    generation: u64,
    catalog: Option<Catalog>,
    results: Results,
    task: Option<Task<()>>,
}

impl ArtistsView {
    fn new(ui: UiCx, input: Entity<InputState>, cx: &mut Context<Self>) -> Self {
        let revision = ui.engine.slices().library.borrow().revision;
        let events = cx.subscribe(&input, |view: &mut Self, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let search = input.read(cx).value().trim().to_lowercase();
                if search != view.browse.search {
                    view.browse.search = search;
                    view.refresh(cx);
                }
            }
        });
        follow(&ui.engine.slices().library, cx, |view: &mut Self, library, cx| {
            if library.revision != view.revision {
                view.revision = library.revision;
                view.task = None;
                view.catalog = None;
                view.results = Results::Paged;
                view.refresh(cx);
            }
        });
        follow(&ui.engine.slices().sources, cx, |_: &mut Self, _, _| {});
        Self {
            ui,
            input,
            _events: events,
            browse: Browse::default(),
            revision,
            generation: 0,
            catalog: None,
            results: Results::Paged,
            task: None,
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if let Some(catalog) = &self.catalog {
            let artists = catalog.matching(&self.browse);
            self.generation += 1;
            let key = format!("artists:{}:{}", self.revision, self.generation);
            self.results = Results::Indexed {
                count: artists.len() as u32,
                source: ArtistSource::indexed(key, artists),
            };
        } else if self.browse == Browse::default() || self.ui.engine.slices().library.borrow().artists == 0 {
            self.results = Results::Paged;
        } else if !matches!(self.results, Results::Failed) {
            self.results = Results::Loading;
            if self.task.is_none() {
                let engine = self.ui.engine.clone();
                let revision = self.revision;
                self.task = Some(cx.spawn(async move |view, cx| {
                    let catalog = Catalog::load(engine.as_ref(), revision).await;
                    let _ = view.update(cx, |view, cx| {
                        if view.revision != revision {
                            return;
                        }
                        view.task = None;
                        view.catalog = catalog;
                        if view.catalog.is_none() {
                            view.results = Results::Failed;
                        }
                        view.refresh(cx);
                    });
                }));
            }
        }
        cx.notify();
    }

    fn show_all(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.input
            .update(cx, |state, cx| state.set_value(String::new(), window, cx));
        self.browse.search.clear();
        self.browse.filter = Filter::All;
        self.refresh(cx);
    }
}

impl Render for ArtistsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let count = self.ui.engine.slices().library.borrow().artists;
        let empty = crate::tracks::ui::library_is_empty(&self.ui);
        let arriving = crate::tracks::ui::library_is_arriving(&self.ui);
        let tools =
            (!empty && !arriving && count > 0).then(|| self.tools(cx.entity().downgrade(), cx).into_any_element());
        let subtitle = match self.results {
            Results::Paged => t!("library.artists", count = count),
            Results::Indexed { count, .. } => t!("library.artists", count = count),
            Results::Loading | Results::Failed => Default::default(),
        };
        let page = crate::page::page(window, &tokens).child(crate::page::header(
            t!("library.artists-title"),
            text!(subtitle),
            tools,
            &tokens,
        ));
        let body = div().flex_1().min_h_0().w_full();
        let body = if empty {
            body.child(crate::tracks::ui::empty_library_state(&self.ui))
        } else if arriving {
            body.child(crate::tracks::ui::arriving_library_state(&self.ui, cx))
        } else if count == 0 {
            body.child(
                div()
                    .id("artists-no-credits")
                    .test_support()
                    .size_full()
                    .child(empty_state(
                        IconName::UserSpeakRounded,
                        t!("library.no-artists-title"),
                        t!("library.no-artists-help"),
                    )),
            )
        } else {
            let source = match &self.results {
                Results::Paged => ArtistSource::new(),
                Results::Loading => return page.child(body.child(skeleton(px(144.), px(144.)))),
                Results::Failed => {
                    return page.child(body.child(crate::page::retry("artists-retry", cx, |view, cx| {
                        view.results = Results::Paged;
                        view.refresh(cx);
                    })));
                }
                Results::Indexed { count: 0, .. } => {
                    return page.child(
                        body.child(
                            empty_state(IconName::Filter, t!("artist.empty-title"), t!("artist.empty-help")).action(
                                button("artists-show-all", t!("artist.show-all"))
                                    .primary()
                                    .on_click(cx.listener(Self::show_all)),
                            ),
                        ),
                    );
                }
                Results::Indexed { source, .. } => source.clone(),
            };
            let grid = CoverGrid::new(source, &self.ui);
            body.child(if crate::page::narrow(window) {
                grid.tile_width(px(148.))
            } else {
                grid
            })
        };
        page.child(body)
    }
}
