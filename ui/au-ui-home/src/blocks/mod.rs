//! The temporary text renderer and its hit map. Replace both together when blocks get their full layout.

use au_contracts::widget::{Block, Node, TextValue, WidgetFrame};
use au_ui_kit::Registry;
use gpui_kit::{App, Bounds, Div, ParentElement as _, Pixels, Point, Styled as _, div, text};

pub fn register(_: &mut Registry) {}

#[derive(Clone, Debug)]
pub struct Line {
    pub text: String,
    pub press: Option<String>,
    pub hold: Option<String>,
}

fn collect(node: &Node, press: Option<&String>, hold: Option<&String>, lines: &mut Vec<Line>) {
    let press = node.common.press.as_ref().or(press);
    let hold = node.common.hold.as_ref().or(hold);
    let value = match &node.block {
        Block::Column { children, .. }
        | Block::Row { children, .. }
        | Block::Stack { children }
        | Block::Grid { children, .. }
        | Block::Scroll { children }
        | Block::Carousel { children, .. }
        | Block::Ring { children, .. } => {
            for child in children {
                collect(child, press, hold, lines);
            }
            return;
        }
        Block::Text {
            value: TextValue::Fixed(value),
            ..
        } => Some(value),
        Block::Button { text: Some(value), .. } => Some(value),
        _ => node.common.label.as_ref(),
    };
    if let Some(value) = value {
        lines.push(Line {
            text: value.clone(),
            press: press.cloned(),
            hold: hold.cloned(),
        });
    }
}

pub fn lines(frame: &WidgetFrame) -> Vec<Line> {
    let mut lines = Vec::new();
    collect(&frame.root, None, None, &mut lines);
    lines
}

pub fn hit(lines: &[Line], area: Bounds<Pixels>, at: Point<Pixels>, hold: bool) -> Option<&str> {
    if lines.is_empty() || !area.contains(&at) || area.size.height.as_f32() <= 0. {
        return None;
    }
    let y = (at.y - area.origin.y).as_f32() / area.size.height.as_f32();
    let line = lines.get((y * lines.len() as f32) as usize)?;
    if hold {
        line.hold.as_deref()
    } else {
        line.press.as_deref()
    }
}

pub fn draw(frame: &[Line], area: Bounds<Pixels>, _: &App) -> Div {
    let mut body = div().size_full().flex().flex_col().overflow_hidden();
    for (index, line) in frame.iter().enumerate() {
        body = body.child(
            div()
                .w_full()
                .h(area.size.height / frame.len() as f32)
                .flex_shrink_0()
                .flex()
                .items_center()
                .overflow_hidden()
                .whitespace_nowrap()
                .child(text!(id = ("line", index), line.text.clone())),
        );
    }
    body
}
