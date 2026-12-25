//! Read only the two metadata tags needed for resolution. Never fetch a page's resources.

use au_contracts::home::ArtProblem;

#[derive(Default)]
pub(super) struct Metadata {
    pub image: Option<String>,
    pub edit_uri: Option<String>,
}

pub(super) fn metadata(bytes: &[u8]) -> Result<Metadata, ArtProblem> {
    let text = std::str::from_utf8(bytes).map_err(|_| ArtProblem::NotAnImage)?;
    let mut rest = text.trim_start_matches('\u{feff}').trim_start();
    if !rest.starts_with('<') {
        return Err(ArtProblem::NotAnImage);
    }
    let mut result = Metadata::default();
    let mut skip: Option<&str> = None;
    while let Some((_, tag)) = rest.split_once('<') {
        if let Some(end) = skip {
            rest = tag;
            if !tag.get(..end.len()).is_some_and(|s| s.eq_ignore_ascii_case(end))
                || !tag
                    .as_bytes()
                    .get(end.len())
                    .is_some_and(|b| *b == b'>' || b.is_ascii_whitespace())
            {
                continue;
            }
            skip = None;
        }
        if let Some(comment) = tag.strip_prefix("!--") {
            rest = comment.split_once("-->").map_or("", |(_, tail)| tail);
            continue;
        }
        let mut quote = None;
        let Some(i) = tag.find(|c| {
            if quote == Some(c) {
                quote = None;
            } else if quote.is_none() {
                match c {
                    '\'' | '"' => quote = Some(c),
                    '>' => return true,
                    _ => {}
                }
            }
            false
        }) else {
            break;
        };
        rest = &tag[i + 1..];
        let mut attrs = &tag[..i];
        let name = word(&mut attrs).to_ascii_lowercase();
        match name.as_str() {
            "script" => skip = Some("/script"),
            "style" => skip = Some("/style"),
            "svg" if result.image.is_none() && result.edit_uri.is_none() => return Err(ArtProblem::NotAnImage),
            "svg" => skip = Some("/svg"),
            "meta" | "input" | "link" => {
                let mut kind = "";
                let mut value = "";
                while let Some((key, val)) = attribute(&mut attrs) {
                    match key.to_ascii_lowercase().as_str() {
                        "property" | "name" if name == "meta" => kind = val,
                        "rel" if name == "link" => kind = val,
                        "type" if name == "input" => kind = val,
                        "content" if name == "meta" => value = val,
                        "href" if name == "link" => value = val,
                        _ => {}
                    }
                }
                if name == "input" && kind.eq_ignore_ascii_case("password") {
                    return Err(ArtProblem::Blocked);
                }
                if value.is_empty() {
                    continue;
                }
                if name == "meta" && kind.eq_ignore_ascii_case("og:image") && result.image.is_none() {
                    result.image = Some(unescape(value));
                }
                if name == "link" && kind.eq_ignore_ascii_case("EditURI") {
                    result.edit_uri = Some(unescape(value));
                }
            }
            _ => {}
        }
    }
    Ok(result)
}

fn word<'a>(s: &mut &'a str) -> &'a str {
    let n = s
        .find(|c: char| c.is_ascii_whitespace() || c == '=' || c == '/')
        .unwrap_or(s.len());
    let (word, rest) = s.split_at(n);
    *s = rest.trim_start();
    word
}

fn attribute<'a>(s: &mut &'a str) -> Option<(&'a str, &'a str)> {
    let name = word(s);
    if name.is_empty() {
        return None;
    }
    let Some(value) = s.strip_prefix('=') else {
        return Some((name, ""));
    };
    let value = value.trim_start();
    let (part, tail) = match value.chars().next()? {
        q @ ('\'' | '"') => value[1..].split_once(q)?,
        _ => value.split_at(value.find(char::is_whitespace).unwrap_or(value.len())),
    };
    *s = tail.trim_start();
    Some((name, part))
}

fn unescape(value: &str) -> String {
    value
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#38;", "&")
        .replace("&amp;", "&")
}
