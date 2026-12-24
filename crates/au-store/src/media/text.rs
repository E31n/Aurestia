//! Plain text of stored lyrics, for the search index.

/// The words of a stored lyrics row without time stamps and markup.
pub(super) fn searchable_text(format: &str, body: &str) -> String {
    match format {
        "lrc" | "enhancedLrc" => strip_lrc(body),
        "ttml" => strip_markup(body),
        "lyricsFile" => strip_lyricsfile(body),
        "structured" => strip_structured(body),
        _ => body.to_owned(),
    }
}

fn strip_lrc(body: &str) -> String {
    let mut lines = Vec::new();
    for raw in body.split(['\n', '\r']) {
        let mut line = raw.trim();
        while let Some(rest) = line.strip_prefix('[') {
            let Some((tag, after)) = rest.split_once(']') else {
                break;
            };
            if !is_lrc_tag(tag) {
                break;
            }
            line = after.trim_start();
        }
        let text = strip_angle_tags(line);
        let text = text.trim();
        if !text.is_empty() {
            lines.push(text.to_owned());
        }
    }
    lines.join("\n")
}

fn is_lrc_tag(tag: &str) -> bool {
    // Time stamps (`mm:ss.xx`, `hh:mm:ss.xx`) and metadata (`ar:...`, `offset:...`) both carry a colon.
    tag.contains(':')
        && tag
            .bytes()
            .any(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'+')
}

fn strip_angle_tags(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('>') else {
            out.push_str(&rest[open..]);
            return out;
        };
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    out
}

fn strip_markup(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut index = 0usize;
    while index < body.len() {
        let rest = &body[index..];
        let Some(ch) = rest.chars().next() else {
            break;
        };
        match ch {
            '<' => {
                if rest.starts_with("<!--")
                    && let Some(end) = rest.find("-->")
                {
                    index += end + 3;
                } else if rest.starts_with("<?")
                    && let Some(end) = rest.find("?>")
                {
                    index += end + 2;
                } else if rest.starts_with("<![CDATA[")
                    && let Some(end) = rest.find("]]>")
                {
                    out.push_str(&rest[9..end]);
                    index += end + 3;
                } else if rest.starts_with("<!--")
                    || rest.starts_with("<?")
                    || rest.starts_with("<![CDATA[")
                {
                    break;
                } else if let Some(end) = rest.find('>') {
                    let inside = &rest[1..end];
                    let closing = inside.starts_with('/');
                    let self_closing = inside.trim_end().ends_with('/');
                    let name = tag_name(inside);
                    if !closing
                        && !self_closing
                        && name == "head"
                        && let Some(head_end) = find_tag_close(&rest[end + 1..], "head")
                    {
                        index += end + 1 + head_end;
                    } else if !closing && !self_closing && name == "head" {
                        break;
                    } else if matches!(name.as_str(), "p" | "br" | "div") {
                        out.push('\n');
                        index += end + 1;
                    } else {
                        index += end + 1;
                    }
                } else {
                    break;
                }
            }
            '&' => {
                if let Some((decoded, consumed)) = decode_entity(rest) {
                    out.push(decoded);
                    index += consumed;
                } else {
                    out.push('&');
                    index += 1;
                }
            }
            _ => {
                out.push(ch);
                index += ch.len_utf8();
            }
        }
    }
    normalize_whitespace(&out)
}

fn tag_name(inside: &str) -> String {
    let trimmed = inside.trim_start_matches('/').trim();
    let end = trimmed
        .find(|ch: char| ch.is_whitespace() || matches!(ch, '/' | '>'))
        .unwrap_or(trimmed.len());
    trimmed[..end].to_ascii_lowercase()
}

fn find_tag_close(rest: &str, tag: &str) -> Option<usize> {
    let lower = rest.to_ascii_lowercase();
    let needle = format!("</{tag}");
    let start = lower.find(&needle)?;
    let after = &rest[start..];
    let end = after.find('>')?;
    Some(start + end + 1)
}

fn decode_entity(rest: &str) -> Option<(char, usize)> {
    let after = rest.strip_prefix('&')?;
    let semi = after.find(';')?;
    if semi == 0 || semi > 12 {
        return None;
    }
    let name = &after[..semi];
    let decoded = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        other => {
            let value = if let Some(hex) = other
                .strip_prefix("#x")
                .or_else(|| other.strip_prefix("#X"))
            {
                u32::from_str_radix(hex, 16).ok()?
            } else if let Some(decimal) = other.strip_prefix('#') {
                decimal.parse::<u32>().ok()?
            } else {
                return None;
            };
            char::from_u32(value)?
        }
    };
    Some((decoded, semi + 2))
}

fn normalize_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

fn strip_lyricsfile(body: &str) -> String {
    let mut lines = Vec::new();
    let mut in_plain = false;
    let mut plain_indent = 0usize;
    for raw in body.split(['\n', '\r']) {
        if in_plain {
            if raw.trim().is_empty() {
                continue;
            }
            let indent = raw.len() - raw.trim_start().len();
            if indent >= plain_indent {
                lines.push(raw.trim().to_owned());
                continue;
            }
            in_plain = false;
        }
        let trimmed = raw.trim();
        if matches!(trimmed, "plain: |" | "plain: |-" | "plain: |+") {
            in_plain = true;
            plain_indent = raw.len() - raw.trim_start().len() + 2;
            continue;
        }
        if let Some(value) = yaml_text_value(trimmed).filter(|value| !value.is_empty()) {
            lines.push(value);
        }
    }
    lines.join("\n")
}

fn yaml_text_value(line: &str) -> Option<String> {
    let after_dash = line.strip_prefix("- ").unwrap_or(line);
    let value = after_dash.strip_prefix("text:")?.trim();
    let value = if let Some(inner) = value.strip_prefix('\'').and_then(|inner| inner.strip_suffix('\'')) {
        inner.replace("''", "'")
    } else if let Some(inner) = value.strip_prefix('"').and_then(|inner| inner.strip_suffix('"')) {
        inner.replace("\\\"", "\"")
    } else {
        value.to_owned()
    };
    Some(value)
}

fn strip_structured(body: &str) -> String {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return String::new();
    };
    let mut parts = Vec::new();
    collect_json_text(&value, &mut parts);
    parts.join("\n")
}

fn collect_json_text(value: &serde_json::Value, out: &mut Vec<String>) {
    match value {
        serde_json::Value::Object(object) => {
            for (key, item) in object {
                if (key.eq_ignore_ascii_case("value") || key.eq_ignore_ascii_case("text"))
                    && let Some(text) = item.as_str()
                {
                    let text = text.trim();
                    if !text.is_empty() {
                        out.push(text.to_owned());
                    }
                    continue;
                }
                collect_json_text(item, out);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                collect_json_text(item, out);
            }
        }
        _ => {}
    }
}
