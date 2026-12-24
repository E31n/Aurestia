//! Every control of the kit in every state. `main.rs` shows it, and the tests look at it.

use au_ui_kit::Tokens;
use au_ui_kit::controls::{
    ButtonVariants, ContextMenuExt, Disableable, DropdownMenu, IconName, SliderEvent, SliderState, button, card, chip,
    empty_state, field, field_state, icon, icon_button, icon_toggle, menu_item, segmented, skeleton, slider,
    slider_state, switch,
};
use au_ui_kit::motion::{Preset, spring};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    App, AppContext, ClickEvent, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Styled,
    Subscription, Window, div, px,
};

pub struct Gallery {
    pub volume: Entity<SliderState>,
    pub time: Entity<SliderState>,
    /// Of another device, so it cannot be moved here.
    pub other: Entity<SliderState>,
    pub name: Entity<InputState>,
    /// What the volume slider has said, and whether that was the end of it.
    pub said: Vec<(f32, bool)>,
    pub repeat: usize,
    pub gapless: bool,
    pub rock: bool,
    pub presses: usize,
    /// The part on the right.
    pub open: bool,
    _listens: Subscription,
}

impl Gallery {
    pub fn new(window: &mut Window, cx: &mut App) -> Entity<Self> {
        let volume = slider_state(0.0, 100.0, 60.0, cx);
        let time = slider_state(0.0, 252.0, 96.0, cx);
        let other = slider_state(0.0, 252.0, 30.0, cx);
        let name = field_state("Name of the playlist", window, cx);
        cx.new(|cx| Self {
            _listens: cx.subscribe(&volume, |gallery: &mut Self, _, event, cx| {
                gallery.said.push(match event {
                    SliderEvent::Change(value) => (value.end(), false),
                    SliderEvent::Release(value) => (value.end(), true),
                });
                cx.notify();
            }),
            volume,
            time,
            other,
            name,
            said: Vec::new(),
            repeat: 1,
            gapless: true,
            rock: true,
            presses: 0,
            open: true,
        })
    }

    fn buttons(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let press = cx.listener(|gallery, _: &ClickEvent, _, cx| {
            gallery.presses += 1;
            cx.notify();
        });
        h_flex()
            .gap_2()
            .flex_wrap()
            .child(
                button("play-all", "Play all")
                    .primary()
                    .icon(IconName::Play)
                    .on_click(press),
            )
            .child(button("shuffle", "Shuffle").icon(icon("shuffle")))
            .child(button("delete", "Delete").danger())
            .child(button("off", "Not now").disabled(true))
            .child(icon_button("previous", IconName::SkipPrevious, "Previous song"))
            .child(icon_button("next", IconName::SkipNext, "Next song"))
            .child(icon_toggle("like", IconName::Heart, "Like", true))
            .child(icon_toggle("mix", IconName::Shuffle, "Shuffle", false))
            .child(icon_button("cast", IconName::Screencast, "Play on another device").disabled(true))
            .child(
                icon_button("more", IconName::MenuDots, "More").dropdown_menu(|menu, _, _| {
                    menu.item(menu_item("Play next", IconName::ListArrowUp, |_, _| {}))
                        .separator()
                        .item(menu_item("Go to the album", IconName::Vinyl, |_, _| {}))
                }),
            )
    }

    fn choices(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let choose = cx.listener(|gallery, index: &usize, _, cx| {
            gallery.repeat = *index;
            cx.notify();
        });
        let turn = cx.listener(|gallery, on: &bool, _, cx| {
            gallery.gapless = *on;
            cx.notify();
        });
        let filter = cx.listener(|gallery, _: &ClickEvent, _, cx| {
            gallery.rock = !gallery.rock;
            cx.notify();
        });
        h_flex()
            .gap_4()
            .flex_wrap()
            .child(
                segmented("repeat", "Repeat", ["Off", "All", "One"], self.repeat)
                    .on_choose(move |index, window, cx| choose(&index, window, cx)),
            )
            .child(switch("gapless", "Gapless", self.gapless).on_change(turn))
            .child(switch("exclusive", "Exclusive mode", false).disabled(true))
            .child(chip("rock", "Rock", self.rock).on_click(filter))
            .child(chip("jazz", "Jazz", false))
    }

    fn sliders(&self) -> impl IntoElement + use<> {
        v_flex()
            .gap_3()
            .child(div().w(px(240.0)).child(slider(&self.volume, "Volume")))
            .child(slider(&self.time, "Time").buffered([(0.0, 0.55), (0.7, 0.8)]))
            .child(slider(&self.other, "Time of another device").disabled(true))
    }

    fn colours(cx: &App) -> impl IntoElement + use<> {
        let tokens = Tokens::get(cx);
        let one = |name: &'static str, colour| {
            let square = div()
                .size(px(28.0))
                .rounded(px(6.0))
                .bg(colour)
                .border_1()
                .border_color(tokens.border);
            v_flex()
                .w(px(76.0))
                .gap_1()
                .child(square)
                .child(div().text_size(px(12.0)).child(name))
        };
        h_flex().gap_2().flex_wrap().text_color(tokens.ink_muted).children([
            one("background", tokens.background),
            one("surface", tokens.surface),
            one("raised", tokens.surface_raised),
            one("overlay", tokens.overlay),
            one("border", tokens.border_strong),
            one("ink", tokens.ink),
            one("ink muted", tokens.ink_muted),
            one("ink subtle", tokens.ink_subtle),
            one("accent", tokens.accent),
            one("accent soft", tokens.accent_soft),
            one("positive", tokens.positive),
            one("warning", tokens.warning),
            one("danger", tokens.danger),
        ])
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let title = |text: &'static str| div().text_size(px(12.0)).text_color(tokens.ink_subtle).child(text);
        let width = spring(
            "panel",
            if self.open { px(260.0) } else { px(0.0) },
            Preset::Smooth,
            window,
            cx,
        );
        let volume = self.said.last().map_or(60.0, |(value, _)| *value);
        let state = format!("Pressed {} times, volume {volume:.0}", self.presses);
        let left = v_flex()
            .flex_1()
            .min_w_0()
            .gap_3()
            .child(div().text_size(px(28.0)).child("Aurestia"))
            .child(title("Buttons"))
            .child(self.buttons(cx))
            .child(title("Choices"))
            .child(self.choices(cx))
            .child(title("Sliders"))
            .child(self.sliders())
            .child(title("Text"))
            .child(div().w(px(320.0)).child(field(&self.name, "Name")))
            .child(title("Colours"))
            .child(Self::colours(cx));
        let right = v_flex()
            .w(width)
            .flex_shrink_0()
            .overflow_hidden()
            .gap_3()
            .child(
                card(cx)
                    .id("card")
                    .child("A card")
                    .child(title("Click it with the right button"))
                    .context_menu(|menu, _, _| {
                        menu.item(menu_item("Take it away", IconName::TrashBinTrash, |_, _| {}))
                    }),
            )
            .child(
                h_flex().gap_2().child(skeleton(px(44.0), px(44.0))).child(
                    v_flex()
                        .gap_2()
                        .child(skeleton(px(150.0), px(12.0)))
                        .child(skeleton(px(90.0), px(12.0))),
                ),
            )
            .child(
                div().h(px(230.0)).child(
                    empty_state(
                        IconName::MusicNote,
                        "No songs yet",
                        "Choose the folder with your music.",
                    )
                    .action(button("choose", "Choose a folder").primary()),
                ),
            )
            .child(div().text_color(tokens.ink_muted).child(state));
        div()
            .size_full()
            .relative()
            .flex()
            .gap_6()
            .p_6()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .text_size(px(14.0))
            .child(left)
            .child(right)
    }
}
