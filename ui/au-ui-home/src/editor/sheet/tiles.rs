//! A stable symbol and the installed name are enough to identify a tile before it has data.
use au_contracts::widget::WidgetInfo;
use au_ui_kit::{IconName, Tokens};
use gpui_kit::component::Icon;
use gpui_kit::{
    AccessibleAction, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, text,
};

use super::{BoxPx, Sheet, Stage};

fn symbol(id: &str) -> IconName {
    match id {
        "ambient" => IconName::CloudRain,
        "artists" => IconName::UserRounded,
        "bookmarks" => IconName::Bookmark,
        "clock" => IconName::ClockCircle,
        "downloads" => IconName::Download,
        "favourites" => IconName::Heart,
        "greeting" => IconName::HomeSmile,
        "hud-actions" => IconName::Tuning2,
        "hud-status" => IconName::VolumeLoud,
        "library" => IconName::Library,
        "mixes" => IconName::Shuffle,
        "news" => IconName::DocumentText,
        "now-playing" => IconName::PlayCircle,
        "picture" => IconName::Gallery,
        "playlists" => IconName::Playlist2,
        "queues" => IconName::ListArrowDown,
        "radio" => IconName::Radio,
        "recent" => IconName::History,
        "ring" => IconName::Vinyl,
        "shortcut" => IconName::SquareTopUp,
        "sleep" => IconName::MoonSleep,
        "sources" => IconName::Server,
        "stats" => IconName::Chart2,
        "top" => IconName::Repeat,
        "visualizer" => IconName::Soundwave,
        _ => IconName::Widget,
    }
}

impl Sheet {
    pub(super) fn card(
        &self,
        info: &WidgetInfo,
        bounds: BoxPx,
        active: bool,
        cx: &Context<Stage>,
    ) -> impl IntoElement + use<> {
        let t = *Tokens::get(cx);
        let id = &info.id.0;
        let widget = id.clone();
        let page = cx.weak_entity();
        let group = SharedString::from(format!("sheet-{id}"));
        let compact = bounds.size.height < px(106.);
        let badge = if compact {
            px(32.)
        } else {
            (bounds.size.height * 0.38).min(px(60.))
        };
        let mut add = div()
            .absolute()
            .right(px(12.))
            .top(px(12.))
            .text_color(t.accent_soft_ink)
            .child(Icon::new(IconName::Add).size(px(16.)));
        if !active {
            add = add.invisible().group_hover(group.clone(), |style| style.visible());
        }
        let mut card = div()
            .relative()
            .size_full()
            .id(group.clone())
            .group(group)
            .debug_selector(|| format!("card-{id}"))
            .role(Role::Button)
            .aria_label(info.name.clone())
            .aria_selected(active)
            .cursor(gpui_kit::CursorStyle::OpenHand)
            .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                let _ = page.update(cx, |stage, cx| {
                    if let Some(area) = stage.area.clone() {
                        stage.close_sheet(window, cx);
                        stage.add(&area, &widget, None, cx);
                    }
                });
            })
            .rounded(px(14.))
            .border_1()
            .border_color(t.border)
            .bg(t.surface_raised)
            .hover(move |style| style.bg(t.pressable(0.12)))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(if compact { px(5.) } else { px(12.) })
            .px(px(12.))
            .child(
                div()
                    .debug_selector(|| format!("card-icon-{id}"))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(badge)
                    .rounded(badge * 0.3)
                    .bg(if active { t.accent_fill() } else { t.accent_soft_fill() })
                    .text_color(if active { t.accent_ink } else { t.accent_soft_ink })
                    .child(Icon::new(symbol(id)).size(badge * 0.53)),
            )
            .child(
                div()
                    .debug_selector(|| format!("card-label-{id}"))
                    .w_full()
                    .text_center()
                    .text_color(t.ink)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(15.))
                    .line_height(px(20.))
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(text!(info.name.clone())),
            )
            .child(add);
        if active && let Some(search) = &self.search {
            card = card.track_focus(&search.grid).border_2().border_color(t.focus);
        }
        card
    }
}
