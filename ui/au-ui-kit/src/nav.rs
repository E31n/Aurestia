//! Which page is open, and the way back.

use std::any::{Any, TypeId};
use std::collections::{HashMap, VecDeque};

use au_contracts::nav::{Route, RouteKind};
use gpui_kit::{App, AppContext, Entity, Pixels};

/// So many pages one can go back.
pub const LONGEST: usize = 50;

/// The way through the app. A copy is cheap and means the same way.
#[derive(Clone)]
pub struct Nav(Entity<History>);

/// Notifies whoever observes it when another page opens.
pub struct History {
    /// Layout space occupied by the floating player on this navigation host.
    player_inset: Pixels,
    /// Never empty. The last one is open.
    places: VecDeque<Place>,
}

struct Place {
    route: Route,
    kept: HashMap<(&'static str, TypeId), Box<dyn Any>>,
}

impl Place {
    fn new(route: Route) -> Self {
        Self {
            route,
            kept: HashMap::new(),
        }
    }
}

impl Nav {
    pub fn new(first: Route, cx: &mut App) -> Self {
        Self(cx.new(|_| History {
            player_inset: Pixels::default(),
            places: VecDeque::from([Place::new(first)]),
        }))
    }

    /// Opens a page. The one that is open already stays as it is.
    pub fn go(&self, route: Route, cx: &mut App) {
        self.0.update(cx, |history, cx| {
            if history.open().route == route {
                return;
            }
            if history.places.len() == LONGEST {
                history.places.pop_front();
            }
            history.places.push_back(Place::new(route));
            cx.notify();
        });
    }

    /// Back to the page before. On the first one nothing happens.
    pub fn back(&self, cx: &mut App) {
        self.0.update(cx, |history, cx| {
            if history.places.len() > 1 {
                history.places.pop_back();
                cx.notify();
            }
        });
    }

    pub fn can_go_back(&self, cx: &App) -> bool {
        self.0.read(cx).places.len() > 1
    }

    pub fn current(&self, cx: &App) -> Route {
        self.0.read(cx).open().route.clone()
    }

    /// A full-bleed page paints behind the strip, but its controls stay above it.
    pub fn player_inset(&self, cx: &App) -> Pixels {
        self.0.read(cx).player_inset
    }

    /// Set during shell layout, before rendering the page. This isn't navigation
    /// and must not invalidate the history or reset the forward stack.
    pub fn set_player_inset(&self, inset: Pixels, cx: &mut App) {
        if self.player_inset(cx) != inset {
            self.0.update(cx, |history, _| history.player_inset = inset);
        }
    }

    /// Something that belongs to this visit of the page, like where its list is scrolled to. It is there again when the user
    /// comes back, and new when they open the page anew. Ask for a `ScrollHandle` or the handle of a virtual list:
    ///
    /// ```ignore
    /// let scroll: ScrollHandle = nav.keep("songs", cx);
    /// ```
    pub fn keep<T: Clone + Default + 'static>(&self, name: &'static str, cx: &mut App) -> T {
        self.0.update(cx, |history, _| {
            let place = history.open_mut();
            let kept = place
                .kept
                .entry((name, TypeId::of::<T>()))
                .or_insert_with(|| Box::new(T::default()));
            kept.downcast_ref::<T>().cloned().unwrap_or_default()
        })
    }

    /// To be told about every new page: `cx.observe(nav.history(), …)`.
    pub fn history(&self) -> &Entity<History> {
        &self.0
    }
}

impl History {
    fn open(&self) -> &Place {
        &self.places[self.places.len() - 1]
    }

    fn open_mut(&mut self) -> &mut Place {
        let last = self.places.len() - 1;
        &mut self.places[last]
    }
}

/// The lobby is where everything begins.
pub fn home() -> Route {
    Route {
        kind: RouteKind::Home,
        id: None,
        text: None,
    }
}
