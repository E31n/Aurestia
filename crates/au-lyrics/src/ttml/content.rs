//! Collecting words, ruby and auxiliary layers from TTML nodes.

use au_contracts::lyrics::Voice;

use super::finish::finish_trimmed;
use super::time::parse_time;
use super::tree::{Element, Node};

pub(super) struct Timing {
    pub(super) begin: Option<u32>,
    pub(super) end: Option<u32>,
}

pub(super) struct DraftWord {
    pub(super) start_ms: Option<u32>,
    pub(super) end_ms: Option<u32>,
    pub(super) from: usize,
    pub(super) to: usize,
}

pub(super) struct DraftRuby {
    pub(super) from: usize,
    pub(super) to: usize,
    pub(super) reading: String,
}

pub(super) struct DraftLine {
    pub(super) text: String,
    pub(super) words: Vec<DraftWord>,
    pub(super) ruby: Vec<DraftRuby>,
    pub(super) start_ms: Option<u32>,
    pub(super) end_ms: Option<u32>,
    pub(super) voice: Voice,
    pub(super) translation: Option<String>,
    pub(super) romanized: Option<String>,
}

#[derive(Default)]
pub(super) struct ContentBuilder {
    pub(super) text: String,
    pub(super) words: Vec<DraftWord>,
    pub(super) ruby: Vec<DraftRuby>,
}

#[derive(Default)]
pub(super) struct LineExtras {
    pub(super) translation: Option<String>,
    pub(super) romanized: Option<String>,
    pub(super) backgrounds: Vec<DraftLine>,
}

impl ContentBuilder {
    pub(super) fn first_word_start(&self) -> Option<u32> {
        self.words.iter().filter_map(|word| word.start_ms).min()
    }

    pub(super) fn last_word_end(&self) -> Option<u32> {
        self.words.iter().filter_map(|word| word.end_ms).max()
    }

    fn push_text(&mut self, raw: &str) {
        for character in raw.chars() {
            if is_xml_space(character) {
                if !self.text.is_empty() && !self.text.ends_with(' ') {
                    self.text.push(' ');
                }
            } else {
                self.text.push(character);
            }
        }
    }
}

pub(super) fn element_timing(element: &Element) -> Option<Timing> {
    let begin = element.attrs.begin.as_deref().and_then(parse_time);
    let explicit_end = element.attrs.end.as_deref().and_then(parse_time);
    let dur = element.attrs.dur.as_deref().and_then(parse_time);
    if begin.is_none() && explicit_end.is_none() && dur.is_none() {
        return None;
    }
    let end = explicit_end.or_else(|| begin.and_then(|start| dur.map(|length| start.saturating_add(length))));
    Some(Timing { begin, end })
}

pub(super) fn collect_children(nodes: &[Node], builder: &mut ContentBuilder, extras: &mut LineExtras) {
    for node in nodes {
        match node {
            Node::Text(text) => builder.push_text(text),
            Node::Element(child) => collect_element(child, builder, extras),
        }
    }
}

fn collect_element(element: &Element, builder: &mut ContentBuilder, extras: &mut LineExtras) {
    if role_is(element, "x-bg") {
        extras.backgrounds.extend(build_backgrounds(element));
        return;
    }
    if role_is(element, "x-translation") {
        set_aux(&mut extras.translation, collect_text(element));
        return;
    }
    if role_is(element, "x-roman") {
        set_aux(&mut extras.romanized, collect_text(element));
        return;
    }
    if is_ruby_container(element) {
        collect_ruby(element, builder);
        return;
    }
    if let Some(timing) = element_timing(element)
        && !has_timed_content(element)
    {
        let from = builder.text.len();
        push_plain_children(&element.children, builder);
        let to = builder.text.len();
        if to > from {
            builder.words.push(DraftWord {
                start_ms: timing.begin,
                end_ms: timing.end,
                from,
                to,
            });
        }
        return;
    }
    collect_children(&element.children, builder, extras);
}

fn push_plain_children(nodes: &[Node], builder: &mut ContentBuilder) {
    for node in nodes {
        match node {
            Node::Text(text) => builder.push_text(text),
            Node::Element(child) => {
                if role_is(child, "x-bg") || role_is(child, "x-translation") || role_is(child, "x-roman") {
                    continue;
                }
                if is_ruby_container(child) {
                    collect_ruby(child, builder);
                } else {
                    push_plain_children(&child.children, builder);
                }
            }
        }
    }
}

fn build_backgrounds(span: &Element) -> Vec<DraftLine> {
    let mut builder = ContentBuilder::default();
    let mut extras = LineExtras::default();
    collect_children(&span.children, &mut builder, &mut extras);
    let LineExtras {
        translation,
        romanized,
        backgrounds,
    } = extras;
    let timing = element_timing(span);
    let begin = timing.as_ref().and_then(|timing| timing.begin);
    let declared_end = timing.as_ref().and_then(|timing| timing.end);
    let first_word_start = builder.first_word_start();
    let last_word_end = builder.last_word_end();
    let line = finish_trimmed(
        builder,
        begin.or(first_word_start),
        declared_end.or(last_word_end),
        Voice::Background,
        translation,
        romanized,
    );
    let mut lines = Vec::new();
    if !line.text.is_empty() || !line.words.is_empty() {
        lines.push(line);
    }
    lines.extend(backgrounds);
    lines
}

fn role_is(element: &Element, wanted: &str) -> bool {
    element
        .attrs
        .role
        .as_deref()
        .is_some_and(|role| role.trim().eq_ignore_ascii_case(wanted))
}

fn set_aux(slot: &mut Option<String>, text: String) {
    if !text.is_empty() && slot.is_none() {
        *slot = Some(text);
    }
}

fn ruby_value(element: &Element) -> Option<&str> {
    element.attrs.ruby.as_deref().map(str::trim)
}

fn is_ruby_container(element: &Element) -> bool {
    ruby_value(element).is_some_and(|value| value.eq_ignore_ascii_case("container"))
}

fn collect_ruby(container: &Element, builder: &mut ContentBuilder) {
    let mut base = String::new();
    let mut reading = String::new();
    collect_ruby_parts(&container.children, &mut base, &mut reading);
    let from = builder.text.len();
    builder.push_text(base.trim());
    let to = builder.text.len();
    let reading: String = reading.chars().filter(|character| !is_xml_space(*character)).collect();
    if to > from && !reading.is_empty() {
        builder.ruby.push(DraftRuby { from, to, reading });
    }
}

fn collect_ruby_parts(nodes: &[Node], base: &mut String, reading: &mut String) {
    for node in nodes {
        match node {
            Node::Text(text) => base.push_str(text),
            Node::Element(child) => {
                let value = ruby_value(child);
                if value.is_some_and(|value| value.eq_ignore_ascii_case("base")) {
                    collect_raw_text(child, base);
                } else if value.is_some_and(|value| value.eq_ignore_ascii_case("textcontainer")) {
                    collect_ruby_reading(&child.children, reading);
                } else if value.is_some_and(|value| value.eq_ignore_ascii_case("text")) {
                    collect_raw_text(child, reading);
                } else {
                    collect_ruby_parts(&child.children, base, reading);
                }
            }
        }
    }
}

fn collect_ruby_reading(nodes: &[Node], reading: &mut String) {
    for node in nodes {
        match node {
            Node::Text(text) => reading.push_str(text),
            Node::Element(child) => {
                if ruby_value(child).is_some_and(|value| value.eq_ignore_ascii_case("text")) {
                    collect_raw_text(child, reading);
                } else {
                    collect_ruby_reading(&child.children, reading);
                }
            }
        }
    }
}

fn has_timed_content(element: &Element) -> bool {
    element.children.iter().any(|node| match node {
        Node::Text(_) => false,
        Node::Element(child) => {
            if role_is(child, "x-bg")
                || role_is(child, "x-translation")
                || role_is(child, "x-roman")
                || is_ruby_container(child)
            {
                return false;
            }
            element_timing(child).is_some() || has_timed_content(child)
        }
    })
}

pub(super) fn collect_text(element: &Element) -> String {
    let mut raw = String::new();
    collect_raw_text(element, &mut raw);
    normalize_text(&raw)
}

fn collect_raw_text(element: &Element, out: &mut String) {
    for node in &element.children {
        match node {
            Node::Text(text) => out.push_str(text),
            Node::Element(child) => collect_raw_text(child, out),
        }
    }
}

fn normalize_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for character in raw.chars() {
        if is_xml_space(character) {
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            out.push(character);
        }
    }
    while out.ends_with(' ') {
        out.pop();
    }
    out
}

fn is_xml_space(character: char) -> bool {
    matches!(character, ' ' | '\t' | '\n' | '\r')
}
