//! Local names are ready as soon as the sheet opens. Library hits retain the engine's order.

use std::cell::RefCell;
use std::cmp::Reverse;
use std::rc::Rc;

use au_contracts::engine::{HomeIntent, Intent, PlayTarget, QueueIntent, SearchHits, Start};
use au_contracts::ids::{PresetId, TrackId};
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::{IconName, Registry, UiCx, t};
use gpui_kit::{App, SharedString};
use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

use crate::{keymap, nav};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Group {
    Recent,
    Commands,
    Settings,
    Presets,
    Tracks,
    Albums,
    Artists,
    Playlists,
}

impl Group {
    pub fn title(self) -> SharedString {
        match self {
            Self::Recent => t!("palette.recent"),
            Self::Commands => t!("palette.commands"),
            Self::Settings => t!("palette.settings"),
            Self::Presets => t!("palette.presets"),
            Self::Tracks => t!("palette.tracks"),
            Self::Albums => t!("palette.albums"),
            Self::Artists => t!("palette.artists"),
            Self::Playlists => t!("palette.playlists"),
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::Recent => IconName::ClockCircle,
            Self::Commands => IconName::Command,
            Self::Settings => IconName::Settings,
            Self::Presets => IconName::StarsMinimalistic,
            Self::Tracks => IconName::MusicNote,
            Self::Albums => IconName::Vinyl,
            Self::Artists => IconName::User,
            Self::Playlists => IconName::Playlist2,
        }
    }
}

#[derive(Clone, PartialEq)]
pub(super) enum Action {
    Command(&'static str),
    Open(Route),
    Preset(PresetId),
    Play(TrackId),
}

impl Action {
    pub fn run(self, ui: &UiCx, cx: &mut App) {
        match self {
            Self::Command(id) => {
                let _ = Registry::run(id, None, ui, cx);
            }
            Self::Open(route) => ui.nav.go(route, cx),
            Self::Preset(preset) => ui.engine.dispatch(Intent::Home(HomeIntent::Apply { preset })),
            Self::Play(id) => ui.engine.dispatch(Intent::Queue(QueueIntent::Play {
                what: PlayTarget::Tracks(vec![id]),
                start: Start::First,
                shuffle: None,
            })),
        }
    }
}

#[derive(Clone)]
pub(super) struct Item {
    pub title: SharedString,
    pub action: Action,
}

impl Item {
    fn detail(title: String, kind: RouteKind, id: i64) -> Self {
        Self {
            title: title.into(),
            action: Action::Open(Route {
                kind,
                id: Some(id),
                text: None,
            }),
        }
    }

    fn setting(title: &'static str, target: &'static str) -> Self {
        let mut route = nav::route(RouteKind::Settings);
        route.text = Some(target.into());
        Self {
            title: t!(title),
            action: Action::Open(route),
        }
    }
}

pub(super) enum Row {
    Heading(Group),
    Choice(Group, Item),
}

impl Row {
    pub fn item(&self) -> Option<&Item> {
        match self {
            Self::Heading(_) => None,
            Self::Choice(_, item) => Some(item),
        }
    }
}

#[derive(Default, Clone)]
pub(crate) struct Recent(Rc<RefCell<Vec<Item>>>);

impl Recent {
    pub(super) fn remember(&self, item: Item) {
        let mut items = self.0.borrow_mut();
        items.retain(|other| other.action != item.action);
        items.insert(0, item);
        items.truncate(6);
    }
}

#[derive(Clone, Copy)]
pub(super) struct Filter<'a> {
    group: Option<Group>,
    pub text: &'a str,
}

impl<'a> Filter<'a> {
    pub fn new(input: &'a str, help: bool) -> Self {
        let input = input.trim();
        if help {
            return Self {
                group: Some(Group::Commands),
                text: input,
            };
        }
        let group = match input.chars().next() {
            Some('>') => Group::Commands,
            Some(':') => Group::Settings,
            Some('@') => Group::Artists,
            Some('#') => Group::Playlists,
            _ => {
                return Self {
                    group: None,
                    text: input,
                };
            }
        };
        Self {
            group: Some(group),
            text: input[1..].trim_start(),
        }
    }

    fn includes(&self, group: Group) -> bool {
        self.group.is_none_or(|only| only == group)
    }

    pub fn search_library(&self) -> bool {
        !self.text.is_empty() && !matches!(self.group, Some(Group::Commands | Group::Settings))
    }

    pub fn append(self, rows: &mut Vec<Row>, hits: SearchHits) {
        let mut add = |group, item| {
            if self.includes(group) {
                push(rows, group, item);
            }
        };
        for track in hits.tracks {
            add(
                Group::Tracks,
                Item {
                    title: track.title.into(),
                    action: Action::Play(track.id),
                },
            );
        }
        for album in hits.albums {
            add(Group::Albums, Item::detail(album.title, RouteKind::Album, album.id.0));
        }
        for artist in hits.artists {
            add(
                Group::Artists,
                Item::detail(artist.name, RouteKind::Artist, artist.id.0),
            );
        }
        for list in hits.playlists {
            add(
                Group::Playlists,
                Item::detail(list.name, RouteKind::Playlist, list.id.0),
            );
        }
    }
}

fn push(rows: &mut Vec<Row>, group: Group, item: Item) {
    if !matches!(rows.last(), Some(Row::Choice(previous, _)) if *previous == group) {
        rows.push(Row::Heading(group));
    }
    rows.push(Row::Choice(group, item));
}

pub(super) struct Catalog {
    groups: Vec<(Group, Vec<Item>)>,
    matcher: Matcher,
}

impl Catalog {
    pub fn new(ui: &UiCx, help: bool, cx: &App) -> Self {
        let reg = Registry::get(cx);
        let commands = keymap::shortcuts(reg)
            .filter(|entry| {
                help || (entry.id != keymap::PALETTE
                    && !au_ui_kit::player_keys::BINDINGS
                        .iter()
                        .any(|binding| binding.id == entry.id))
            })
            .map(|entry| Item {
                title: t!(entry.title),
                action: Action::Command(entry.id),
            })
            .collect();
        let mut groups = vec![(Group::Commands, commands)];
        if !help {
            let mut settings = Vec::new();
            for page in reg.pages() {
                settings.push(Item::setting(page.title, page.id));
                settings.extend(page.rows.iter().map(|row| Item::setting(row.label, row.label)));
            }
            groups.push((Group::Settings, settings));
            let presets = ui
                .engine
                .slices()
                .home
                .borrow()
                .presets
                .iter()
                .map(|preset| Item {
                    title: preset.name.clone().into(),
                    action: Action::Preset(preset.id),
                })
                .collect();
            groups.push((Group::Presets, presets));
        }
        Self {
            groups,
            matcher: Matcher::new(Config::DEFAULT),
        }
    }

    pub fn local(&mut self, filter: Filter<'_>, recent: &Recent) -> Vec<Row> {
        let mut rows = Vec::new();
        let show_recent = filter.group.is_none() && filter.text.is_empty();
        let recent = recent.0.borrow();
        if show_recent {
            for item in recent.iter() {
                push(&mut rows, Group::Recent, item.clone());
            }
        }
        let pattern = Pattern::new(filter.text, CaseMatching::Ignore, Normalization::Smart, AtomKind::Fuzzy);
        let mut buffer = Vec::new();
        for (group, items) in &self.groups {
            if !filter.includes(*group) {
                continue;
            }
            let mut found = Vec::new();
            for item in items {
                if show_recent && recent.iter().any(|last| last.action == item.action) {
                    continue;
                }
                let title = Utf32Str::new(&item.title, &mut buffer);
                if let Some(score) = pattern.score(title, &mut self.matcher) {
                    found.push((Reverse(score), item));
                }
            }
            found.sort_by_key(|(score, _)| *score);
            for (_, item) in found {
                push(&mut rows, *group, item.clone());
            }
        }
        rows
    }
}
