//! What the screens offer: pages, settings and commands. They do not know each other, they meet here.

use std::collections::BTreeMap;
use std::sync::Arc;

use au_contracts::engine::{EngineApi, SettingKey};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::widget::Permission;
use gpui_kit::{AnyView, App, AppContext, Context, Global, IntoElement, ParentElement, Render, Styled, Window, div};

use crate::controls::empty_state;
use crate::icons::IconName;
use crate::nav::Nav;
use crate::t;

/// What every screen gets: the engine, and the way to other pages.
#[derive(Clone)]
pub struct UiCx {
    pub engine: Arc<dyn EngineApi>,
    pub nav: Nav,
}

struct Shared(UiCx);

impl Global for Shared {}

impl UiCx {
    /// Once, before the first window. For the few things that are drawn without a screen around them.
    pub fn share(&self, cx: &mut App) {
        cx.set_global(Shared(self.clone()));
    }

    pub fn shared(cx: &App) -> Option<&Self> {
        cx.try_global::<Shared>().map(|shared| &shared.0)
    }
}

pub type ViewFactory = fn(Route, UiCx, &mut Window, &mut App) -> AnyView;

pub struct SettingsPage {
    pub id: &'static str,
    /// The key of a text, like all `title`, `label` and `help` here.
    pub title: &'static str,
    /// The name of an icon.
    pub icon: &'static str,
    pub order: u16,
    pub rows: Vec<SettingRow>,
}

pub struct SettingRow {
    pub label: &'static str,
    pub help: &'static str,
    pub control: Control,
}

pub enum Control {
    /// Draws the right control for the type of this setting.
    Key(SettingKey),
    Custom(ViewFactory),
}

pub struct Command {
    pub id: &'static str,
    pub title: &'static str,
    pub section: &'static str,
    /// Like `ctrl-k`. The user can change them.
    pub keys: &'static [&'static str],
    /// The area a widget needs for it, like `library` for `do:library`. `None`: not for widgets.
    pub widgets: Option<&'static str>,
    pub run: fn(&UiCx, &mut App),
}

/// Why a command did not run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Nobody offers a command of this name.
    Unknown,
    /// A widget or an imported lobby asked for something it may not do.
    NotAllowed,
}

#[derive(Default)]
pub struct Registry {
    views: BTreeMap<RouteKind, ViewFactory>,
    pages: Vec<SettingsPage>,
    commands: Vec<Command>,
}

impl Global for Registry {}

impl Registry {
    /// Which view opens for a route. The first one wins, a second one is a mistake and is logged.
    pub fn view(&mut self, kind: RouteKind, factory: ViewFactory) {
        if self.views.contains_key(&kind) {
            tracing::error!(?kind, "two screens want this route");
            return;
        }
        self.views.insert(kind, factory);
    }

    pub fn settings(&mut self, page: SettingsPage) {
        if self.pages.iter().any(|other| other.id == page.id) {
            tracing::error!(page.id, "two settings pages have this name");
            return;
        }
        let at = self
            .pages
            .partition_point(|other| (other.order, other.id) < (page.order, page.id));
        self.pages.insert(at, page);
    }

    pub fn command(&mut self, command: Command) {
        if self.commands.iter().any(|other| other.id == command.id) {
            tracing::error!(command.id, "two commands have this name");
            return;
        }
        let place = |command: &Command| (command.section, command.id);
        let at = self.commands.partition_point(|other| place(other) < place(&command));
        self.commands.insert(at, command);
    }

    /// Once, after every crate has registered.
    pub fn install(self, cx: &mut App) {
        cx.set_global(self);
    }

    pub fn get(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    /// By section, then by name.
    pub fn commands(&self) -> &[Command] {
        &self.commands
    }

    /// In the order they are shown.
    pub fn pages(&self) -> &[SettingsPage] {
        &self.pages
    }

    /// Embedded views can omit an optional panel until its screen is registered.
    pub fn has_view(&self, kind: RouteKind) -> bool {
        self.views.contains_key(&kind)
    }

    /// The page for a route. One that nobody has written yet says so kindly.
    pub fn open(route: Route, ui: &UiCx, window: &mut Window, cx: &mut App) -> AnyView {
        match Self::get(cx).views.get(&route.kind).copied() {
            Some(factory) => factory(route, ui.clone(), window, cx),
            None => cx.new(|_| NotHereYet).into(),
        }
    }

    /// `grants` is `None` when the user of this device chose the command. A widget or an imported lobby may only do what its
    /// grants say, and only what is meant for widgets at all.
    pub fn run(id: &str, grants: Option<&[Permission]>, ui: &UiCx, cx: &mut App) -> Result<(), Refused> {
        let command = Self::get(cx)
            .commands
            .iter()
            .find(|command| command.id == id)
            .ok_or(Refused::Unknown)?;
        if let Some(grants) = grants {
            let area = command.widgets.ok_or(Refused::NotAllowed)?;
            let granted = |grant: &Permission| matches!(grant, Permission::Do { area: given } if given == area);
            if !grants.iter().any(granted) {
                return Err(Refused::NotAllowed);
            }
        }
        let run = command.run;
        run(ui, cx);
        Ok(())
    }
}

struct NotHereYet;

impl Render for NotHereYet {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(empty_state(
            IconName::Sledgehammer,
            t!("kit.not-here-title"),
            t!("kit.not-here-help"),
        ))
    }
}
