//! Shared layout and actions for library detail pages.
use au_contracts::engine::{Intent, PlayTarget, QueueIntent, ShuffleMode, Start};
use au_contracts::ids::CoverId;
use au_ui_kit::controls::{ButtonVariants as _, DropdownMenu as _, IconName, button, icon_button};
use au_ui_kit::cover::cover;
use au_ui_kit::track_list::Menu;
use au_ui_kit::{UiCx, t};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, Div, ElementId, FontWeight, IntoElement, ParentElement, Pixels, SharedString, Styled, div, px, text,
};

pub(crate) fn art_size(narrow: bool) -> Pixels {
    px(if narrow { 88. } else { 168. })
}

pub(crate) fn more(id: ElementId, ui: &UiCx, target: PlayTarget) -> AnyElement {
    let menu = Menu::collection(ui, target);
    icon_button(id, IconName::MenuDots, t!("kit.more"))
        .dropdown_menu(move |popup, window, cx| menu.clone().apply(popup, window, cx))
        .into_any_element()
}

pub(crate) fn playback_actions(prefix: &str, ui: &UiCx, target: &PlayTarget) -> Div {
    let play = |shuffle| {
        let engine = ui.engine.clone();
        let what = target.clone();
        move |_: &gpui_kit::ClickEvent, _: &mut gpui_kit::Window, _: &mut gpui_kit::App| {
            engine.dispatch(Intent::Queue(QueueIntent::Play {
                what: what.clone(),
                start: Start::First,
                shuffle,
            }));
        }
    };
    h_flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .pt(px(4.))
        .child(
            button(format!("{prefix}-play"), t!("library.play"))
                .primary()
                .icon(IconName::Play)
                .on_click(play(None)),
        )
        .child(
            button(format!("{prefix}-shuffle"), t!("library.shuffle"))
                .icon(IconName::Shuffle)
                .on_click(play(Some(ShuffleMode::Tracks))),
        )
}

pub(crate) fn header(
    ui: &UiCx,
    target: PlayTarget,
    cover_id: Option<CoverId>,
    title: SharedString,
    subtitle: Option<AnyElement>,
    meta: SharedString,
    narrow: bool,
) -> AnyElement {
    let artist = matches!(target, PlayTarget::Artist(_));
    let prefix = if artist { "artist" } else { "album" };
    let side = art_size(narrow);
    let art = cover(cover_id, side).round(if artist { side / 2. } else { px(12.) });
    let actions = playback_actions(prefix, ui, &target).child(more(format!("{prefix}-more").into(), ui, target));
    let info = v_flex()
        .min_w_0()
        .gap(px(8.))
        .child(
            div()
                .truncate()
                .text_size(px(if narrow { 22. } else { 28. }))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text!(title)),
        )
        .children(subtitle.map(|line| div().flex().min_w_0().child(line)))
        .child(div().text_size(px(14.)).opacity(0.78).child(text!(meta)))
        .child(actions);
    let info = info.flex_1();
    cover_and_info(art.into_any_element(), info.into_any_element(), narrow)
}

pub(crate) fn cover_and_info(art: AnyElement, info: AnyElement, narrow: bool) -> AnyElement {
    h_flex()
        .w_full()
        .flex_shrink_0()
        .items_center()
        .gap(px(if narrow { 12. } else { 20. }))
        .child(art)
        .child(info)
        .into_any_element()
}
