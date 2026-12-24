//! Reading the words, voices and layers of a TTML file.

use std::collections::BTreeMap;

use au_contracts::error::CoreError;
use au_contracts::lyrics::{LyricsDoc, Voice};

use super::content::{ContentBuilder, DraftLine, LineExtras, collect_children, collect_text, element_timing};
use super::finish::{finalize, finish_trimmed};
use super::tree::{Element, Node, build_tree};

/// Reads TTML lyrics, with or without namespaces, into a document.
///
/// Timed spans become words, `ttm:agent` picks the voice, `x-bg` spans become
/// background lines, and `x-translation`/`x-roman` spans or the head metadata
/// fill the translation and romanized layers.
pub fn parse_ttml(body: &str) -> Result<LyricsDoc, CoreError> {
    let root = build_tree(body)?;
    let mut head = Head::default();
    if let Some(element) = find_descendant(&root, "head") {
        walk_head(element, &mut head, None);
    }
    let lang = sanitize_lang(root.attrs.lang.as_deref());
    let mut drafts = Vec::new();
    if let Some(body_element) = find_descendant(&root, "body") {
        collect_body(body_element, &head, &mut drafts);
    } else {
        collect_body(&root, &head, &mut drafts);
    }
    Ok(finalize(drafts, lang))
}

#[derive(Default)]
struct Head {
    voices: BTreeMap<String, Voice>,
    persons_declared: usize,
    translations: BTreeMap<String, String>,
    transliterations: BTreeMap<String, String>,
}

#[derive(Clone, Copy)]
enum SidecarKind {
    Translation,
    Transliteration,
}

fn find_descendant<'a>(element: &'a Element, name: &str) -> Option<&'a Element> {
    if element.name == name {
        return Some(element);
    }
    for node in &element.children {
        if let Node::Element(child) = node
            && let Some(found) = find_descendant(child, name)
        {
            return Some(found);
        }
    }
    None
}

fn walk_head(element: &Element, head: &mut Head, sidecar: Option<SidecarKind>) {
    let next = match element.name.as_str() {
        "agent" => {
            register_agent(element, head);
            sidecar
        }
        "translations" => Some(SidecarKind::Translation),
        "transliterations" => Some(SidecarKind::Transliteration),
        "text" => {
            if let (Some(kind), Some(target)) = (sidecar, element.attrs.target.as_deref())
                && !target.trim().is_empty()
            {
                let text = collect_text(element);
                if !text.is_empty() {
                    let entries = match kind {
                        SidecarKind::Translation => &mut head.translations,
                        SidecarKind::Transliteration => &mut head.transliterations,
                    };
                    entries.entry(target.trim().to_owned()).or_insert(text);
                }
            }
            return;
        }
        _ => sidecar,
    };
    for node in &element.children {
        if let Node::Element(child) = node {
            walk_head(child, head, next);
        }
    }
}

fn register_agent(element: &Element, head: &mut Head) {
    let Some(id) = element
        .attrs
        .id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    else {
        return;
    };
    let type_name = element.attrs.type_name.as_deref().unwrap_or_default().trim();
    let lower_id = id.to_ascii_lowercase();
    let voice = if type_name.eq_ignore_ascii_case("group") || type_name.eq_ignore_ascii_case("choir") {
        Voice::Background
    } else if type_name.eq_ignore_ascii_case("other") {
        Voice::Second
    } else if lower_id == "v1" {
        head.persons_declared += 1;
        Voice::Main
    } else if lower_id == "v2" {
        head.persons_declared += 1;
        Voice::Second
    } else if head.persons_declared == 0 {
        head.persons_declared = 1;
        Voice::Main
    } else {
        head.persons_declared += 1;
        Voice::Second
    };
    head.voices.entry(id.to_owned()).or_insert(voice);
}

fn voice_for_agent(id: Option<&str>, head: &Head) -> Voice {
    let Some(id) = id.map(str::trim).filter(|id| !id.is_empty()) else {
        return Voice::Main;
    };
    if let Some(voice) = head.voices.get(id) {
        return *voice;
    }
    let lower = id.to_ascii_lowercase();
    match lower.as_str() {
        "v1" | "main" | "lead" => Voice::Main,
        "v2" | "second" => Voice::Second,
        "v1000" | "group" | "bg" | "background" | "choir" => Voice::Background,
        _ => match lower.strip_prefix('v').and_then(|rest| rest.parse::<u32>().ok()) {
            Some(1) => Voice::Main,
            Some(number) if number >= 1000 => Voice::Background,
            Some(_) => Voice::Second,
            None => Voice::Main,
        },
    }
}

fn collect_body(element: &Element, head: &Head, out: &mut Vec<DraftLine>) {
    if element.name == "p" {
        build_paragraph(element, head, out);
        return;
    }
    for node in &element.children {
        if let Node::Element(child) = node {
            match child.name.as_str() {
                "p" => build_paragraph(child, head, out),
                "head" => {}
                _ => collect_body(child, head, out),
            }
        }
    }
}

fn build_paragraph(paragraph: &Element, head: &Head, out: &mut Vec<DraftLine>) {
    let timing = element_timing(paragraph);
    let begin = timing.as_ref().and_then(|timing| timing.begin);
    let declared_end = timing.as_ref().and_then(|timing| timing.end);
    let voice = voice_for_agent(paragraph.attrs.agent.as_deref(), head);
    let key = paragraph
        .attrs
        .key
        .as_deref()
        .or(paragraph.attrs.id.as_deref())
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(str::to_owned);
    let mut builder = ContentBuilder::default();
    let mut extras = LineExtras::default();
    collect_children(&paragraph.children, &mut builder, &mut extras);
    let LineExtras {
        translation,
        romanized,
        mut backgrounds,
    } = extras;
    let translation = translation.or_else(|| {
        key.as_deref()
            .and_then(|key| head.translations.get(key))
            .cloned()
    });
    let romanized = romanized.or_else(|| {
        key.as_deref()
            .and_then(|key| head.transliterations.get(key))
            .cloned()
    });
    let first_word_start = builder.first_word_start();
    let last_word_end = builder.last_word_end();
    let start_ms = begin.or(first_word_start);
    let end_ms = declared_end.or(last_word_end);
    for line in &mut backgrounds {
        if line.start_ms.is_none() {
            line.start_ms = start_ms;
        }
        if line.end_ms.is_none() {
            line.end_ms = end_ms;
        }
    }
    let line = finish_trimmed(builder, start_ms, end_ms, voice, translation, romanized);
    out.push(line);
    out.extend(backgrounds);
}
