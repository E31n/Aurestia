//! Sources overview and navigation between the list, chooser and source forms.

use au_contracts::engine::{Intent, SourceIntent, SourceStatus};
use au_contracts::ids::SourceId;
use au_contracts::nav::RouteKind;
use au_contracts::provider::{SourceConfig, SourceKind};
use au_ui_kit::controls::{ButtonVariants as _, Sizable as _, button, empty_state};
use au_ui_kit::{IconName, Tokens, UiCx, follow, t};
use gpui_kit::base::GlobalState;
use gpui_kit::component::button::Button;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, WindowExt as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, FocusHandle, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, px, text,
};

use super::form::{FormEvent, SourceForm};
use super::model::{is_opened_files, kind_icon, sorted_indices};

mod details;
mod libraries;
mod panels;
mod rows;

fn source_icon(kind: SourceKind, enabled: bool, tokens: Tokens) -> impl IntoElement {
    let tile = div()
        .size(px(38.0))
        .flex_shrink_0()
        .rounded(px(11.0))
        .flex()
        .items_center()
        .justify_center();
    let tile = if enabled {
        tile.bg(tokens.accent_soft_fill())
    } else {
        tile.bg(tokens.surface_raised)
    };
    tile.child(Icon::new(kind_icon(kind)).with_size(px(20.0)).text_color(if enabled {
        tokens.accent_soft_ink
    } else {
        tokens.ink_muted
    }))
}

enum Panel {
    Overview,
    PickKind,
    Form {
        form: Entity<SourceForm>,
        _sub: Subscription,
    },
    Remove(RemoveConfirm),
}

struct RemoveConfirm {
    id: SourceId,
    name: SharedString,
}

pub(super) struct SourcesView {
    ui: UiCx,
    panel: Panel,
    picker_error: Option<SharedString>,
    expanded: Vec<SourceId>,
    libraries: Option<libraries::Picker>,
    overview_scroll: ScrollHandle,
    panel_scroll: ScrollHandle,
    add_focus: FocusHandle,
    panel_focus: FocusHandle,
    _keys: Subscription,
}

impl SourcesView {
    pub(super) fn new(ui: UiCx, window: &Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            follow(&ui.engine.slices().sources, cx, |view: &mut Self, slice, _| {
                view.expanded
                    .retain(|id| slice.sources.iter().any(|s| s.config.id == *id));
                if let Some(picker) = &view.libraries
                    && !slice
                        .sources
                        .iter()
                        .any(|s| s.config.enabled && picker.matches(&s.config))
                {
                    view.libraries = None;
                }
            });

            // The trigger can disappear, and a focused input handles Escape before a bubbling key event.
            let handle = window.window_handle();
            let weak = cx.weak_entity();
            let keys = cx.intercept_keystrokes(move |event, window, cx| {
                if event.keystroke.key != "escape"
                    || event.keystroke.modifiers.modified()
                    || window.window_handle() != handle
                    || window.default_prevented()
                    || window.has_active_dialog(cx)
                    || window.has_active_sheet(cx)
                    || GlobalState::is_in_deferred_context(cx)
                    || event.context_stack.iter().any(|context| context.contains("PopupMenu"))
                {
                    return;
                }
                let _ = weak.update(cx, |view: &mut Self, cx| {
                    if view.ui.nav.current(cx).kind == RouteKind::Sources && view.dismiss_inner(window, cx) {
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                });
            });

            Self {
                ui,
                panel: Panel::Overview,
                picker_error: None,
                expanded: Vec::new(),
                libraries: None,
                overview_scroll: ScrollHandle::default(),
                panel_scroll: ScrollHandle::default(),
                add_focus: cx.focus_handle(),
                panel_focus: cx.focus_handle(),
                _keys: keys,
            }
        })
    }

    fn dismiss_inner(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match &self.panel {
            Panel::Form { form, .. } => form.update(cx, |form, cx| form.cancel(window, cx)),
            Panel::PickKind | Panel::Remove(_) => self.show_overview(window, cx),
            Panel::Overview => {
                if self.libraries.take().is_none() && self.expanded.pop().is_none() {
                    return false;
                }
                cx.notify();
            }
        }
        true
    }

    fn show_overview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel = Panel::Overview;
        self.add_focus.focus(window, cx);
        cx.notify();
    }

    fn show_panel(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        self.panel = panel;
        self.picker_error = None;
        self.panel_scroll.set_offset(Default::default());
        self.panel_focus.focus(window, cx);
        cx.notify();
    }

    fn open_add_form(&mut self, kind: SourceKind, window: &mut Window, cx: &mut Context<Self>) {
        let form = SourceForm::new_create(self.ui.clone(), kind, true, window, cx);
        self.show_form(form, window, cx);
    }

    fn open_edit_form(&mut self, config: SourceConfig, window: &mut Window, cx: &mut Context<Self>) {
        if !is_opened_files(&config) {
            let form = SourceForm::new_edit(self.ui.clone(), config, window, cx);
            self.show_form(form, window, cx);
        }
    }

    fn show_form(&mut self, form: Entity<SourceForm>, window: &mut Window, cx: &mut Context<Self>) {
        self.panel_scroll.set_offset(Default::default());
        form.update(cx, |form, cx| form.focus_first_field(window, cx));
        self.picker_error = None;
        let sub = cx.subscribe_in(
            &form,
            window,
            |view: &mut Self, _, event: &FormEvent, window, cx| match event {
                FormEvent::Saved | FormEvent::Cancelled => {
                    view.show_overview(window, cx);
                }
                FormEvent::SwitchToServer => view.open_add_form(SourceKind::Subsonic, window, cx),
            },
        );
        self.panel = Panel::Form { form, _sub: sub };
        cx.notify();
    }

    fn confirm_remove_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Panel::Remove(target) = &self.panel {
            self.ui
                .engine
                .dispatch(Intent::Source(SourceIntent::Remove { id: target.id }));
            self.show_overview(window, cx);
        }
    }

    fn add_button(&self, cx: &mut Context<Self>) -> Button {
        button("sources-add-button", t!("sources.add-source"))
            .primary()
            .icon(Icon::new(IconName::Add))
            .track_focus(&self.add_focus)
            .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                view.show_panel(Panel::PickKind, window, cx);
            }))
    }

    fn overview(&self, sources: &[SourceStatus], tokens: Tokens, cx: &mut Context<Self>) -> AnyElement {
        if sources.is_empty() {
            return div()
                .id("sources-empty-add")
                .w_full()
                .h(px(300.0))
                .rounded(px(16.0))
                .bg(tokens.accent_tint(tokens.surface, 0.05))
                .child(
                    empty_state(IconName::MusicNote, t!("sources.empty-title"), t!("sources.empty-help"))
                        .action(self.add_button(cx)),
                )
                .into_any_element();
        }

        let mut list = div()
            .id("sources-list")
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(16.0))
            .border_1()
            .border_color(tokens.border)
            .bg(tokens.surface);
        // Local and remote sources share one priority order, including the menu's move actions.
        for (position, index) in sorted_indices(sources).into_iter().enumerate() {
            list = list.child(self.render_source_card(&sources[index], position, sources.len(), tokens, cx));
        }
        list.into_any_element()
    }
}

impl Render for SourcesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let slice = self.ui.engine.slices().sources.borrow().clone();
        let compact = f32::from(window.viewport_size().width) < 640.0;
        let overview = matches!(self.panel, Panel::Overview);
        let heading = div().flex().flex_1().min_w(px(120.0));
        let mut heading = if compact {
            heading.flex_col().gap_1()
        } else {
            heading.flex_wrap().items_center().gap_3()
        };
        heading = heading.child(
            div()
                .id("sources-page-title")
                .text_size(px(if compact { 24.0 } else { 28.0 }))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text!(t!("sources.page-title"))),
        );

        let show_add = overview && !slice.sources.is_empty();
        if show_add {
            let local = slice
                .sources
                .iter()
                .filter(|s| s.config.kind == SourceKind::Local)
                .count();
            let summary = t!(
                "sources.page-subtitle",
                local = local as u32,
                remote = (slice.sources.len() - local) as u32
            );
            heading = heading.child(
                div()
                    .id("sources-page-subtitle")
                    .text_size(px(13.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(summary)),
            );
        }
        let mut header = div().flex().items_center().flex_wrap().gap_3().child(heading);
        if show_add {
            header = header.child(self.add_button(cx));
        }

        let mut body = div()
            .w_full()
            .max_w(px(if matches!(self.panel, Panel::Form { .. } | Panel::Remove(_)) {
                620.0
            } else {
                920.0
            }))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_4()
            .child(header);
        if let Some(error) = &self.picker_error {
            body = body.child(
                div()
                    .id("sources-picker-error")
                    .text_size(px(13.0))
                    .text_color(tokens.danger)
                    .child(text!(error.clone())),
            );
        }
        let content = match &self.panel {
            Panel::Overview => self.overview(&slice.sources, tokens, cx),
            Panel::PickKind => self.render_kind_picker(tokens, cx),
            Panel::Form { form, .. } => form.clone().into_any_element(),
            Panel::Remove(target) => self.render_remove_confirm(target, tokens, cx),
        };

        let scroll = if overview {
            &self.overview_scroll
        } else {
            &self.panel_scroll
        };
        let scroller = div()
            .id("sources-page")
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .track_scroll(scroll)
            .overflow_y_scroll()
            .px(px(if compact { 12.0 } else { 28.0 }))
            .py_6()
            .child(body.child(content));
        div()
            .relative()
            .size_full()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .child(scroller)
            .vertical_scrollbar(scroll)
    }
}
