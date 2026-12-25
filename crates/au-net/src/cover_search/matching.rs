//! Folding and matching of artist names, album titles and years.

use super::Wanted;

/// NFKC-like width folding, case folding, accent removal and single-space word joining.
pub(crate) fn fold(text: &str) -> String {
    let mapped: Vec<char> = text.chars().map(map_width).collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < mapped.len() {
        let mut ch = mapped[index];
        if let Some(&mark) = mapped.get(index + 1)
            && matches!(mark, '\u{3099}' | '\u{309A}')
            && let Some(composed) = compose_kana(ch, mark)
        {
            ch = composed;
            index += 1;
        }
        push_folded(ch, &mut out);
        index += 1;
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn map_width(ch: char) -> char {
    match ch {
        '\u{3000}' => ' ',
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(u32::from(ch) - 0xFEE0).unwrap_or(ch),
        '\u{FF61}' => '。',
        '\u{FF62}' => '「',
        '\u{FF63}' => '」',
        '\u{FF64}' => '、',
        '\u{FF65}' => '・',
        '\u{FF66}' => 'ヲ',
        '\u{FF67}' => 'ァ',
        '\u{FF68}' => 'ィ',
        '\u{FF69}' => 'ゥ',
        '\u{FF6A}' => 'ェ',
        '\u{FF6B}' => 'ォ',
        '\u{FF6C}' => 'ャ',
        '\u{FF6D}' => 'ュ',
        '\u{FF6E}' => 'ョ',
        '\u{FF6F}' => 'ッ',
        '\u{FF70}' => 'ー',
        '\u{FF71}' => 'ア',
        '\u{FF72}' => 'イ',
        '\u{FF73}' => 'ウ',
        '\u{FF74}' => 'エ',
        '\u{FF75}' => 'オ',
        '\u{FF76}' => 'カ',
        '\u{FF77}' => 'キ',
        '\u{FF78}' => 'ク',
        '\u{FF79}' => 'ケ',
        '\u{FF7A}' => 'コ',
        '\u{FF7B}' => 'サ',
        '\u{FF7C}' => 'シ',
        '\u{FF7D}' => 'ス',
        '\u{FF7E}' => 'セ',
        '\u{FF7F}' => 'ソ',
        '\u{FF80}' => 'タ',
        '\u{FF81}' => 'チ',
        '\u{FF82}' => 'ツ',
        '\u{FF83}' => 'テ',
        '\u{FF84}' => 'ト',
        '\u{FF85}' => 'ナ',
        '\u{FF86}' => 'ニ',
        '\u{FF87}' => 'ヌ',
        '\u{FF88}' => 'ネ',
        '\u{FF89}' => 'ノ',
        '\u{FF8A}' => 'ハ',
        '\u{FF8B}' => 'ヒ',
        '\u{FF8C}' => 'フ',
        '\u{FF8D}' => 'ヘ',
        '\u{FF8E}' => 'ホ',
        '\u{FF8F}' => 'マ',
        '\u{FF90}' => 'ミ',
        '\u{FF91}' => 'ム',
        '\u{FF92}' => 'メ',
        '\u{FF93}' => 'モ',
        '\u{FF94}' => 'ヤ',
        '\u{FF95}' => 'ユ',
        '\u{FF96}' => 'ヨ',
        '\u{FF97}' => 'ラ',
        '\u{FF98}' => 'リ',
        '\u{FF99}' => 'ル',
        '\u{FF9A}' => 'レ',
        '\u{FF9B}' => 'ロ',
        '\u{FF9C}' => 'ワ',
        '\u{FF9D}' => 'ン',
        '\u{FF9E}' => '\u{3099}',
        '\u{FF9F}' => '\u{309A}',
        other => other,
    }
}

fn compose_kana(base: char, mark: char) -> Option<char> {
    let dakuten = mark == '\u{3099}';
    let composed = match base {
        'う' if dakuten => 'ゔ',
        'か' if dakuten => 'が',
        'き' if dakuten => 'ぎ',
        'く' if dakuten => 'ぐ',
        'け' if dakuten => 'げ',
        'こ' if dakuten => 'ご',
        'さ' if dakuten => 'ざ',
        'し' if dakuten => 'じ',
        'す' if dakuten => 'ず',
        'せ' if dakuten => 'ぜ',
        'そ' if dakuten => 'ぞ',
        'た' if dakuten => 'だ',
        'ち' if dakuten => 'ぢ',
        'つ' if dakuten => 'づ',
        'て' if dakuten => 'で',
        'と' if dakuten => 'ど',
        'は' if dakuten => 'ば',
        'ひ' if dakuten => 'び',
        'ふ' if dakuten => 'ぶ',
        'へ' if dakuten => 'べ',
        'ほ' if dakuten => 'ぼ',
        'は' => 'ぱ',
        'ひ' => 'ぴ',
        'ふ' => 'ぷ',
        'へ' => 'ぺ',
        'ほ' => 'ぽ',
        'ウ' if dakuten => 'ヴ',
        'カ' if dakuten => 'ガ',
        'キ' if dakuten => 'ギ',
        'ク' if dakuten => 'グ',
        'ケ' if dakuten => 'ゲ',
        'コ' if dakuten => 'ゴ',
        'サ' if dakuten => 'ザ',
        'シ' if dakuten => 'ジ',
        'ス' if dakuten => 'ズ',
        'セ' if dakuten => 'ゼ',
        'ソ' if dakuten => 'ゾ',
        'タ' if dakuten => 'ダ',
        'チ' if dakuten => 'ヂ',
        'ツ' if dakuten => 'ヅ',
        'テ' if dakuten => 'デ',
        'ト' if dakuten => 'ド',
        'ハ' if dakuten => 'バ',
        'ヒ' if dakuten => 'ビ',
        'フ' if dakuten => 'ブ',
        'ヘ' if dakuten => 'ベ',
        'ホ' if dakuten => 'ボ',
        'ハ' => 'パ',
        'ヒ' => 'ピ',
        'フ' => 'プ',
        'ヘ' => 'ペ',
        'ホ' => 'ポ',
        'ワ' if dakuten => 'ヷ',
        'ヰ' if dakuten => 'ヸ',
        'ヱ' if dakuten => 'ヹ',
        'ヲ' if dakuten => 'ヺ',
        _ => return None,
    };
    Some(composed)
}

fn push_folded(ch: char, out: &mut String) {
    for lower in ch.to_lowercase() {
        if let Some(text) = latin_base(lower) {
            out.push_str(text);
        } else if is_mark(lower) {
            continue;
        } else if lower.is_alphanumeric() {
            out.push(lower);
        } else {
            out.push(' ');
        }
    }
}

fn is_mark(ch: char) -> bool {
    matches!(
        u32::from(ch),
        0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0x3099 | 0x309A | 0xFE20..=0xFE2F
    )
}

fn latin_base(ch: char) -> Option<&'static str> {
    match ch {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => Some("a"),
        'æ' => Some("ae"),
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => Some("c"),
        'ď' | 'đ' | 'ð' => Some("d"),
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => Some("e"),
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => Some("g"),
        'ĥ' | 'ħ' => Some("h"),
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => Some("i"),
        'ĳ' => Some("ij"),
        'ĵ' => Some("j"),
        'ķ' => Some("k"),
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => Some("l"),
        'ñ' | 'ń' | 'ņ' | 'ň' | 'ŉ' | 'ŋ' => Some("n"),
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => Some("o"),
        'œ' => Some("oe"),
        'ŕ' | 'ŗ' | 'ř' => Some("r"),
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => Some("s"),
        'ß' => Some("ss"),
        'ţ' | 'ť' | 'ŧ' | 'ț' => Some("t"),
        'þ' => Some("th"),
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => Some("u"),
        'ŵ' => Some("w"),
        'ý' | 'ÿ' | 'ŷ' => Some("y"),
        'ź' | 'ż' | 'ž' => Some("z"),
        _ => None,
    }
}

/// The artist names to search for, one per script, and whether the tag only names a channel.
pub(crate) struct ArtistNames {
    pub(crate) scripts: Vec<String>,
    pub(crate) channel: bool,
}

/// Cleans a video-site title into search words, and returns the artist scripts to try.
pub(crate) fn song_search_terms(wanted: &Wanted) -> Vec<(String, String)> {
    let names = artist_names(&wanted.artist);
    let title = clean_song_title(&wanted.title, &wanted.artist);
    if title.is_empty() {
        return Vec::new();
    }
    names
        .scripts
        .into_iter()
        .map(|artist| (artist, title.clone()))
        .collect()
}

/// The stores to ask, in order. The Japanese one knows its artists by the names they have in Japanese tags, the usual
/// one only by the names abroad.
pub(crate) fn stores(texts: &[&str]) -> &'static [Option<&'static str>] {
    if texts.iter().any(|text| text.chars().any(is_east_asian)) {
        &[Some("JP"), None]
    } else {
        &[None]
    }
}

fn is_east_asian(ch: char) -> bool {
    matches!(u32::from(map_width(ch)), 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF)
}

/// Every name of a credit such as "First, Second & Third".
fn credited(artist: &str) -> impl Iterator<Item = String> + '_ {
    artist.split([',', '&', '、', '，']).map(fold)
}

/// One name has letters of East Asia and the other has none: 希林娜依高 is Curley G, and no rule can tell.
fn different_letters(wanted: &str, found: &str) -> bool {
    wanted.chars().any(is_east_asian) != found.chars().any(is_east_asian)
}

/// Whether a song result has the right title, and the artist or (for a name that cannot be compared) the length.
pub(crate) fn matches_song(wanted: &Wanted, artist: &str, title: &str, duration_ms: Option<u32>) -> bool {
    let wanted_title = fold(&clean_song_title(&wanted.title, &wanted.artist));
    let found_title = fold(&clean_song_title(title, artist));
    if wanted_title.is_empty() || wanted_title != found_title || forbidden(artist, title) {
        return false;
    }
    let wanted_names = artist_names(&wanted.artist);
    let found_names = artist_names(artist);
    let artist_matches = wanted_names.scripts.iter().any(|wanted_name| {
        let wanted_folded = fold(wanted_name);
        !wanted_folded.is_empty()
            && (found_names
                .scripts
                .iter()
                .any(|found_name| fold(found_name) == wanted_folded)
                || credited(artist).any(|name| name == wanted_folded))
    });
    if artist_matches {
        return true;
    }
    if !wanted_names.channel && !found_names.channel && !different_letters(&wanted.artist, artist) {
        return false;
    }
    match (wanted.duration_ms, duration_ms) {
        (Some(wanted), Some(found)) => wanted.abs_diff(found) <= 3_000,
        _ => false,
    }
}

pub(crate) fn artist_names(raw: &str) -> ArtistNames {
    let mut channel = false;
    let mut text = raw.trim();
    if let Some(left) = strip_topic_suffix(text) {
        channel = true;
        text = left;
    } else if text.to_ascii_lowercase().ends_with("vevo") {
        channel = true;
    }
    let pieces = split_scripts(text);
    let mut scripts = Vec::new();
    for piece in pieces {
        let without_brackets = drop_all_brackets(piece);
        let piece = strip_topic_suffix(without_brackets.trim())
            .map(str::to_owned)
            .unwrap_or_else(|| without_brackets.trim().to_owned());
        let piece = collapse(&piece);
        if !piece.is_empty() && !scripts.contains(&piece) {
            scripts.push(piece);
        }
    }
    if scripts.is_empty() {
        let fallback = collapse(text);
        if !fallback.is_empty() {
            scripts.push(fallback);
        }
    }
    ArtistNames { scripts, channel }
}

fn clean_song_title(title: &str, artist: &str) -> String {
    let mut text = drop_noise_brackets(title);
    if let Some(rest) = strip_artist_prefix(&text, artist) {
        text = rest;
    }
    text = strip_noise_suffixes(&text);
    let text = collapse(&text);
    if text.is_empty() { collapse(title) } else { text }
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn split_scripts(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut after_space = false;
    for (index, ch) in text.char_indices() {
        let next_space = text[index + ch.len_utf8()..]
            .chars()
            .next()
            .is_some_and(char::is_whitespace);
        let split =
            matches!(ch, '⧸' | '⁄' | '／' | '｜' | '|' | '\n' | '\r') || (ch == '/' && (after_space || next_space));
        if split {
            let piece = text[start..index].trim();
            if !piece.is_empty() {
                out.push(piece);
            }
            start = index + ch.len_utf8();
        }
        after_space = ch.is_whitespace();
    }
    let piece = text[start..].trim();
    if !piece.is_empty() {
        out.push(piece);
    }
    out
}

fn strip_topic_suffix(text: &str) -> Option<&str> {
    let (left, right) = split_last_dash(text)?;
    if right.trim().eq_ignore_ascii_case("topic") {
        Some(left.trim_end())
    } else {
        None
    }
}

fn strip_artist_prefix(text: &str, artist: &str) -> Option<String> {
    let names = artist_names(artist);
    let mut names: Vec<&str> = names.scripts.iter().map(String::as_str).collect();
    names.sort_by_key(|name| std::cmp::Reverse(name.len()));
    for name in names {
        if let Some(rest) = strip_name_prefix(text, name) {
            return Some(rest);
        }
    }
    None
}

fn strip_name_prefix(text: &str, name: &str) -> Option<String> {
    let target = fold(name);
    if target.is_empty() {
        return None;
    }
    let mapped: Vec<char> = text.chars().map(map_width).collect();
    let mut normalized = String::new();
    let mut byte_index = 0usize;
    for ch in mapped {
        let ch_len = if byte_index < text.len() {
            text[byte_index..].chars().next().map_or(0, char::len_utf8)
        } else {
            0
        };
        push_folded(ch, &mut normalized);
        byte_index += ch_len;
        let compact = collapse(&normalized);
        if compact == target {
            let rest = text.get(byte_index..)?.trim_start();
            let next = rest.chars().next()?;
            if !next.is_whitespace()
                && !is_dash(next)
                && !matches!(next, ':' | '：' | '|' | '｜' | '/' | '／' | '⧸' | '⁄' | ',')
            {
                return None;
            }
            let rest = rest.trim_start_matches(|c: char| {
                c.is_whitespace() || is_dash(c) || matches!(c, ':' | '：' | '|' | '｜' | '/' | '／' | '⧸' | '⁄' | ',')
            });
            return (!rest.is_empty()).then(|| rest.to_owned());
        }
        if !compact.is_empty() && !target.starts_with(&compact) {
            return None;
        }
    }
    None
}

fn drop_all_brackets(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    while index < text.len() {
        let Some(ch) = text[index..].chars().next() else {
            break;
        };
        let ch_len = ch.len_utf8();
        if let Some(close) = bracket_close(ch) {
            let content_start = index + ch_len;
            if let Some((close_at, close_len)) = find_close(text, content_start, close) {
                out.push(' ');
                index = close_at + close_len;
                continue;
            }
        }
        if !matches!(ch, '[' | ']' | '［' | '］') {
            out.push(ch);
        }
        index += ch_len;
    }
    collapse(&out)
}

fn drop_noise_brackets(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    let mut text_start = 0usize;
    while cursor < text.len() {
        let Some(ch) = text[cursor..].chars().next() else {
            break;
        };
        let ch_len = ch.len_utf8();
        let Some(close) = bracket_close(ch) else {
            cursor += ch_len;
            continue;
        };
        let content_start = cursor + ch_len;
        let Some((close_at, close_len)) = find_close(text, content_start, close) else {
            cursor += ch_len;
            continue;
        };
        out.push_str(&text[text_start..cursor]);
        out.push(' ');
        if let Some(kept) = keep_bracket(&text[content_start..close_at]) {
            out.push_str(&kept);
            out.push(' ');
        }
        cursor = close_at + close_len;
        text_start = cursor;
    }
    out.push_str(&text[text_start..]);
    out
}

fn find_close(text: &str, start: usize, close: char) -> Option<(usize, usize)> {
    let mut stack = vec![close];
    let mut cursor = start;
    while cursor < text.len() {
        let ch = text[cursor..].chars().next()?;
        let ch_len = ch.len_utf8();
        if let Some(inner_close) = bracket_close(ch) {
            stack.push(inner_close);
        } else if let Some(depth) = stack.iter().rposition(|&c| c == ch) {
            stack.truncate(depth);
            if stack.is_empty() {
                return Some((cursor, ch_len));
            }
        }
        cursor += ch_len;
    }
    None
}

fn bracket_close(open: char) -> Option<char> {
    Some(match open {
        '(' | '（' => ')',
        '[' | '［' => ']',
        '{' | '｛' => '}',
        '【' => '】',
        '「' => '」',
        '『' => '』',
        '《' => '》',
        '〈' => '〉',
        '〔' => '〕',
        _ => return None,
    })
}

fn keep_bracket(content: &str) -> Option<String> {
    let folded = fold(content);
    let tokens: Vec<&str> = folded.split_whitespace().collect();
    if tokens.is_empty() || matches!(tokens[0], "feat" | "ft" | "featuring") {
        return None;
    }
    let kept: Vec<&str> = tokens
        .into_iter()
        .filter(|token| !is_noise_word(token) && !is_cosmetic_word(token) && !is_filler_word(token))
        .collect();
    (!kept.is_empty()).then(|| kept.join(" "))
}

fn strip_noise_suffixes(text: &str) -> String {
    let mut current = text.trim().to_owned();
    while let Some((left, right)) = split_last_dash(&current) {
        if keep_bracket(right).is_some() {
            break;
        }
        let next = left.trim_end().to_owned();
        current = next;
    }
    current
}

fn split_last_dash(text: &str) -> Option<(&str, &str)> {
    let mut found = None;
    for (index, ch) in text.char_indices() {
        if !is_dash(ch) {
            continue;
        }
        let after = index + ch.len_utf8();
        let left_space = text[..index].chars().next_back().is_some_and(char::is_whitespace);
        let right_space = text[after..].chars().next().is_some_and(char::is_whitespace);
        if left_space && right_space {
            found = Some((index, after));
        }
    }
    let (start, after) = found?;
    let left = text[..start].trim_end();
    let right = text[after..].trim();
    (!left.is_empty() && !right.is_empty()).then_some((left, right))
}

fn is_dash(ch: char) -> bool {
    matches!(
        ch,
        '-' | '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2212}'
    )
}

fn is_noise_word(token: &str) -> bool {
    matches!(
        token,
        "official"
            | "video"
            | "videos"
            | "lyric"
            | "lyrics"
            | "audio"
            | "visualizer"
            | "visualiser"
            | "music"
            | "clip"
            | "clips"
            | "full"
            | "hd"
            | "hq"
            | "uhd"
            | "4k"
            | "8k"
            | "1080p"
            | "720p"
            | "480p"
            | "360p"
            | "mv"
            | "topic"
            | "vevo"
    )
}

fn is_cosmetic_word(token: &str) -> bool {
    token == "explicit" || token.starts_with("remaster")
}

fn is_filler_word(token: &str) -> bool {
    matches!(
        token,
        "version"
            | "versions"
            | "edition"
            | "editions"
            | "digital"
            | "digitally"
            | "album"
            | "track"
            | "the"
            | "a"
            | "an"
    ) || token.chars().all(|ch| ch.is_ascii_digit())
}

/// Whether a result names this album by this artist, at about this year, and is not a karaoke or tribute copy.
pub(crate) fn matches(wanted: &Wanted, artist: &str, title: &str, year: Option<u16>) -> bool {
    if forbidden(artist, title) {
        return false;
    }
    let wanted_artist = fold(&wanted.artist);
    let found_artist = fold(artist);
    if wanted_artist.is_empty() || wanted_artist != found_artist {
        return false;
    }
    let wanted_title = fold(wanted.subject());
    let found_title = fold(title);
    if wanted_title.is_empty() || wanted_title != found_title {
        return false;
    }
    year_matches(wanted.year, year)
}

fn year_matches(wanted: Option<u16>, found: Option<u16>) -> bool {
    match (wanted, found) {
        (Some(wanted), Some(found)) => wanted.abs_diff(found) <= 1,
        _ => true,
    }
}

pub(crate) fn parse_year(date: &str) -> Option<u16> {
    date.trim().get(..4)?.parse().ok()
}

fn forbidden(artist: &str, title: &str) -> bool {
    let text = format!(" {} {} ", fold(artist), fold(title));
    [
        " karaoke ",
        " tribute ",
        " originally performed ",
        " made famous ",
        " in the style of ",
        " cover version ",
    ]
    .iter()
    .any(|phrase| text.contains(phrase))
}
