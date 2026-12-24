//! OpenSubsonic structured lyrics.

use std::collections::BTreeMap;

use au_contracts::error::CoreError;
use au_contracts::lyrics::{LyricsLayer, Voice};
use serde_json::Value;

use super::json::{get_array, get_i64, get_str, inclusive_byte_range, sanitize_lang};
use super::{DraftLine, DraftWord, ParsedLayer, invalid};

struct BaseLine {
    text: String,
    start_ms: Option<u32>,
    end_ms: Option<u32>,
}

struct CueLine {
    index: Option<usize>,
    agent_id: Option<String>,
    line: DraftLine,
}

pub(super) fn parse_entry(
    value: &Value,
    fallback_layer: LyricsLayer,
    fallback_lang: Option<String>,
) -> Result<ParsedLayer, CoreError> {
    if !value.is_object() {
        return Err(invalid("not structured lyrics"));
    }
    let layer = layer_from_kind(get_str(value, "kind"), fallback_layer);
    let lang = sanitize_lang(get_str(value, "lang")).or(fallback_lang);
    let offset = get_i64(value, "offset").unwrap_or(0);
    let agents = parse_agents(value);
    let mut base_lines = Vec::new();
    if let Some(lines) = get_array(value, "line") {
        for item in lines {
            base_lines.push(BaseLine {
                text: get_str(item, "value").unwrap_or_default().to_owned(),
                start_ms: shifted_ms(get_i64(item, "start"), offset),
                end_ms: shifted_ms(get_i64(item, "end"), offset),
            });
        }
    }
    let mut cue_lines = Vec::new();
    if let Some(lines) = get_array(value, "cueLine") {
        for item in lines {
            cue_lines.push(parse_cue_line(item, offset));
        }
    }
    let lines = build_lines(base_lines, cue_lines, &agents);
    Ok(ParsedLayer { layer, lang, lines })
}

fn layer_from_kind(kind: Option<&str>, fallback: LyricsLayer) -> LyricsLayer {
    match kind.map(|kind| kind.trim().to_ascii_lowercase()).as_deref() {
        Some("main") => LyricsLayer::Main,
        Some("translation") => LyricsLayer::Translation,
        Some("pronunciation") | Some("phonetic") | Some("romanization") | Some("reading") => LyricsLayer::Reading,
        _ => fallback,
    }
}

fn shifted_ms(value: Option<i64>, offset: i64) -> Option<u32> {
    let raw = value?;
    let shifted = raw.saturating_sub(offset);
    Some(u32::try_from(shifted.max(0)).unwrap_or(u32::MAX))
}

fn parse_agents(value: &Value) -> BTreeMap<String, Voice> {
    let mut agents = BTreeMap::new();
    let Some(items) = get_array(value, "agents") else {
        return agents;
    };
    for item in items {
        let Some(id) = get_str(item, "id").map(str::trim).filter(|id| !id.is_empty()) else {
            continue;
        };
        let role = get_str(item, "role").unwrap_or_default().trim();
        let voice = if role.eq_ignore_ascii_case("main") {
            Voice::Main
        } else if role.eq_ignore_ascii_case("bg")
            || role.eq_ignore_ascii_case("background")
            || role.eq_ignore_ascii_case("group")
            || role.eq_ignore_ascii_case("choir")
        {
            Voice::Background
        } else {
            Voice::Second
        };
        agents.entry(id.to_owned()).or_insert(voice);
    }
    agents
}

fn parse_cue_line(item: &Value, offset: i64) -> CueLine {
    let text = get_str(item, "value").unwrap_or_default().to_owned();
    let start_ms = shifted_ms(get_i64(item, "start"), offset);
    let end_ms = shifted_ms(get_i64(item, "end"), offset);
    let index = get_i64(item, "index").and_then(|index| usize::try_from(index).ok());
    let agent_id = get_str(item, "agentId").map(str::to_owned);
    let mut words = Vec::new();
    let mut search_cursor = 0usize;
    if let Some(cues) = get_array(item, "cue") {
        for cue in cues {
            let cue_start = shifted_ms(get_i64(cue, "start"), offset);
            let cue_end = shifted_ms(get_i64(cue, "end"), offset);
            let cue_text = get_str(cue, "value");
            let range = match (get_i64(cue, "byteStart"), get_i64(cue, "byteEnd")) {
                (Some(start), Some(end)) => inclusive_byte_range(&text, start, end),
                _ => None,
            };
            let range = range.or_else(|| {
                let cue_text = cue_text?;
                if cue_text.is_empty() {
                    return None;
                }
                let relative = text.get(search_cursor..)?.find(cue_text)?;
                let from = search_cursor + relative;
                Some((from, from + cue_text.len()))
            });
            if let Some((from, to)) = range {
                search_cursor = search_cursor.max(to);
                words.push(DraftWord {
                    start_ms: cue_start,
                    end_ms: cue_end,
                    from,
                    to,
                });
            }
        }
    }
    CueLine {
        index,
        agent_id,
        line: DraftLine {
            text,
            start_ms,
            end_ms,
            words,
            voice: Voice::Main,
            translation: None,
            romanized: None,
        },
    }
}

fn build_lines(base_lines: Vec<BaseLine>, cue_lines: Vec<CueLine>, agents: &BTreeMap<String, Voice>) -> Vec<DraftLine> {
    if cue_lines.is_empty() {
        return base_lines
            .into_iter()
            .map(|base| DraftLine {
                text: base.text,
                start_ms: base.start_ms,
                end_ms: base.end_ms,
                words: Vec::new(),
                voice: Voice::Main,
                translation: None,
                romanized: None,
            })
            .collect();
    }
    if base_lines.is_empty() {
        let mut groups: BTreeMap<usize, Vec<CueLine>> = BTreeMap::new();
        for (position, cue_line) in cue_lines.into_iter().enumerate() {
            let key = cue_line.index.unwrap_or(position);
            groups.entry(key).or_default().push(cue_line);
        }
        let mut result = Vec::new();
        for group in groups.into_values() {
            emit_group(&mut result, None, group, agents);
        }
        return result;
    }
    let mut groups: BTreeMap<usize, Vec<CueLine>> = BTreeMap::new();
    for cue_line in cue_lines {
        let target = match cue_line.index {
            Some(index) if index < base_lines.len() => index,
            _ => nearest_base(&base_lines, cue_line.line.start_ms),
        };
        groups.entry(target).or_default().push(cue_line);
    }
    let mut result = Vec::new();
    for (index, base) in base_lines.iter().enumerate() {
        match groups.remove(&index) {
            Some(group) => emit_group(&mut result, Some(base), group, agents),
            None => result.push(DraftLine {
                text: base.text.clone(),
                start_ms: base.start_ms,
                end_ms: base.end_ms,
                words: Vec::new(),
                voice: Voice::Main,
                translation: None,
                romanized: None,
            }),
        }
    }
    result
}

fn nearest_base(base_lines: &[BaseLine], start_ms: Option<u32>) -> usize {
    let start = start_ms.unwrap_or(0);
    base_lines
        .iter()
        .enumerate()
        .min_by_key(|(_, base)| {
            base.start_ms
                .map_or(u32::MAX, |base_start| base_start.abs_diff(start))
        })
        .map_or(0, |(index, _)| index)
}

fn emit_group(
    result: &mut Vec<DraftLine>,
    base: Option<&BaseLine>,
    mut group: Vec<CueLine>,
    agents: &BTreeMap<String, Voice>,
) {
    let primary_index = group
        .iter()
        .position(|cue_line| {
            cue_line
                .agent_id
                .as_deref()
                .and_then(|id| agents.get(id).copied())
                == Some(Voice::Main)
        })
        .unwrap_or(0);
    let primary = group.remove(primary_index);
    let primary_voice = primary
        .agent_id
        .as_deref()
        .and_then(|id| agents.get(id).copied())
        .unwrap_or(Voice::Main);
    push_cue_line(result, base, primary, primary_voice);
    for cue_line in group {
        let voice = match cue_line
            .agent_id
            .as_deref()
            .and_then(|id| agents.get(id).copied())
        {
            Some(Voice::Main) => Voice::Second,
            Some(voice) => voice,
            None => Voice::Background,
        };
        push_cue_line(result, base, cue_line, voice);
    }
}

fn push_cue_line(result: &mut Vec<DraftLine>, base: Option<&BaseLine>, cue_line: CueLine, voice: Voice) {
    let mut line = cue_line.line;
    if let Some(base) = base {
        if line.text.is_empty() {
            line.text = base.text.clone();
            line.words.clear();
        }
        line.start_ms = line.start_ms.or(base.start_ms);
        line.end_ms = line.end_ms.or(base.end_ms);
    }
    line.voice = voice;
    result.push(line);
}
