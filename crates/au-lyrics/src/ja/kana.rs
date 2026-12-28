//! Kana to Hepburn romaji and the plain form used for search.

/// Converts kana (hiragana or katakana) to Hepburn romaji.
pub fn kana_to_romaji(kana: &str) -> String {
    romanize_kana(kana, false)
}

/// The spoken romaji of a particle: は → wa, へ → e, を → o.
pub fn particle_romaji(kana: &str) -> Option<&'static str> {
    match kana {
        "は" => Some("wa"),
        "へ" => Some("e"),
        "を" => Some("o"),
        _ => None,
    }
}

/// Converts kana to Hepburn romaji; `particle` selects the particle readings of は, へ and を.
pub fn romanize_kana(kana: &str, particle: bool) -> String {
    if particle && let Some(reading) = particle_romaji(kana) {
        return reading.to_owned();
    }
    let chars: Vec<char> = kana.chars().collect();
    let mut out = String::with_capacity(kana.len() * 2);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == 'っ' || c == 'ッ' {
            if let Some((base, small, consumed)) = next_unit(&chars, i + 1) {
                let next = unit_romaji(base, small);
                append_geminate(&mut out, &next);
                i += 1 + consumed;
            } else {
                i += 1;
            }
            continue;
        }
        if c == 'ー' {
            extend_vowel(&mut out);
            i += 1;
            continue;
        }
        if c == 'ん' || c == 'ン' {
            let next = next_unit(&chars, i + 1).map(|(base, small, _)| unit_romaji(base, small));
            append_n(&mut out, next.as_deref());
            i += 1;
            continue;
        }
        if let Some((base, small, consumed)) = next_unit(&chars, i) {
            if consumed == 1 && base == 'う' {
                if out.ends_with('o') {
                    out.pop();
                    out.push('ō');
                    i += 1;
                    continue;
                }
                if out.ends_with('u') {
                    out.pop();
                    out.push('ū');
                    i += 1;
                    continue;
                }
            }
            if consumed == 1 && base == 'お' && out.ends_with('o') {
                out.pop();
                out.push('ō');
                i += 1;
                continue;
            }
            push_unit(&mut out, base, small);
            i += consumed;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Plain lower-case text for search: no macrons or apostrophes, single spaces.
pub fn to_search(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pending_space = false;
    for c in text.chars() {
        let c = match c {
            'ā' | 'â' | 'á' | 'à' => 'a',
            'ī' | 'î' | 'í' | 'ì' => 'i',
            'ū' | 'û' | 'ú' | 'ù' => 'u',
            'ē' | 'ê' | 'é' | 'è' => 'e',
            'ō' | 'ô' | 'ó' | 'ò' => 'o',
            '\'' | '’' => continue,
            _ => c,
        };
        if c.is_whitespace() {
            if !out.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        for lower in c.to_lowercase() {
            out.push(lower);
        }
    }
    out
}

/// Converts katakana to hiragana; other characters stay as they are.
pub(crate) fn to_hiragana(text: &str) -> String {
    text.chars().map(to_hiragana_char).collect()
}

pub(crate) fn to_hiragana_char(c: char) -> char {
    let code = c as u32;
    if (0x30A1..=0x30F6).contains(&code) {
        char::from_u32(code - 0x60).unwrap_or(c)
    } else {
        c
    }
}

pub(crate) fn is_kana(c: char) -> bool {
    matches!(c as u32, 0x3041..=0x309F | 0x30A1..=0x30FA | 0x30FC..=0x30FE)
}

pub(crate) fn is_kanji(c: char) -> bool {
    matches!(
        c as u32,
        0x3005..=0x3007 | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F | 0x30000..=0x3347F
    )
}

fn next_unit(chars: &[char], start: usize) -> Option<(char, Option<char>, usize)> {
    let base = *chars.get(start)?;
    let base = to_hiragana_char(base);
    if let Some(&next) = chars.get(start + 1) {
        let next = to_hiragana_char(next);
        if is_small_combining(next) && digraph(base, next).is_some() {
            return Some((base, Some(next), 2));
        }
    }
    Some((base, None, 1))
}

fn is_small_combining(c: char) -> bool {
    matches!(c, 'ゃ' | 'ゅ' | 'ょ' | 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'ゎ')
}

fn unit_romaji(base: char, small: Option<char>) -> String {
    let mut out = String::new();
    push_unit(&mut out, base, small);
    out
}

fn push_unit(out: &mut String, base: char, small: Option<char>) {
    if let Some(small) = small
        && let Some(value) = digraph(base, small)
    {
        out.push_str(value);
        return;
    }
    if let Some(value) = base_romaji(base) {
        out.push_str(value);
    } else {
        out.push(base);
    }
}

fn digraph(base: char, small: char) -> Option<&'static str> {
    let value = match (base, small) {
        ('き', 'ゃ') => "kya",
        ('き', 'ゅ') => "kyu",
        ('き', 'ょ') => "kyo",
        ('し', 'ゃ') => "sha",
        ('し', 'ゅ') => "shu",
        ('し', 'ょ') => "sho",
        ('ち', 'ゃ') => "cha",
        ('ち', 'ゅ') => "chu",
        ('ち', 'ょ') => "cho",
        ('に', 'ゃ') => "nya",
        ('に', 'ゅ') => "nyu",
        ('に', 'ょ') => "nyo",
        ('ひ', 'ゃ') => "hya",
        ('ひ', 'ゅ') => "hyu",
        ('ひ', 'ょ') => "hyo",
        ('み', 'ゃ') => "mya",
        ('み', 'ゅ') => "myu",
        ('み', 'ょ') => "myo",
        ('り', 'ゃ') => "rya",
        ('り', 'ゅ') => "ryu",
        ('り', 'ょ') => "ryo",
        ('ぎ', 'ゃ') => "gya",
        ('ぎ', 'ゅ') => "gyu",
        ('ぎ', 'ょ') => "gyo",
        ('じ', 'ゃ') => "ja",
        ('じ', 'ゅ') => "ju",
        ('じ', 'ょ') => "jo",
        ('ぢ', 'ゃ') => "ja",
        ('ぢ', 'ゅ') => "ju",
        ('ぢ', 'ょ') => "jo",
        ('び', 'ゃ') => "bya",
        ('び', 'ゅ') => "byu",
        ('び', 'ょ') => "byo",
        ('ぴ', 'ゃ') => "pya",
        ('ぴ', 'ゅ') => "pyu",
        ('ぴ', 'ょ') => "pyo",
        ('ふ', 'ぁ') => "fa",
        ('ふ', 'ぃ') => "fi",
        ('ふ', 'ぇ') => "fe",
        ('ふ', 'ぉ') => "fo",
        ('ふ', 'ゅ') => "fyu",
        ('て', 'ぃ') => "ti",
        ('て', 'ゅ') => "tyu",
        ('で', 'ぃ') => "di",
        ('で', 'ゅ') => "dyu",
        ('と', 'ぅ') => "tu",
        ('ど', 'ぅ') => "du",
        ('う', 'ぁ') => "wa",
        ('う', 'ぃ') => "wi",
        ('う', 'ぇ') => "we",
        ('う', 'ぉ') => "wo",
        ('ゔ', 'ぁ') => "va",
        ('ゔ', 'ぃ') => "vi",
        ('ゔ', 'ぇ') => "ve",
        ('ゔ', 'ぉ') => "vo",
        ('ゔ', 'ゅ') => "vyu",
        ('し', 'ぇ') => "she",
        ('じ', 'ぇ') => "je",
        ('ち', 'ぇ') => "che",
        ('つ', 'ぁ') => "tsa",
        ('つ', 'ぃ') => "tsi",
        ('つ', 'ぇ') => "tse",
        ('つ', 'ぉ') => "tso",
        ('く', 'ぁ') => "kwa",
        ('く', 'ぃ') => "kwi",
        ('く', 'ぇ') => "kwe",
        ('く', 'ぉ') => "kwo",
        ('ぐ', 'ぁ') => "gwa",
        ('ぐ', 'ぃ') => "gwi",
        ('ぐ', 'ぇ') => "gwe",
        ('ぐ', 'ぉ') => "gwo",
        ('い', 'ぇ') => "ye",
        ('き', 'ぇ') => "kye",
        ('ぎ', 'ぇ') => "gye",
        ('に', 'ぇ') => "nye",
        ('ひ', 'ぇ') => "hye",
        ('び', 'ぇ') => "bye",
        ('ぴ', 'ぇ') => "pye",
        ('み', 'ぇ') => "mye",
        ('り', 'ぇ') => "rye",
        ('す', 'ぃ') => "si",
        ('ず', 'ぃ') => "zi",
        _ => return None,
    };
    Some(value)
}

fn base_romaji(c: char) -> Option<&'static str> {
    let value = match c {
        'あ' => "a",
        'い' => "i",
        'う' => "u",
        'え' => "e",
        'お' => "o",
        'か' => "ka",
        'き' => "ki",
        'く' => "ku",
        'け' => "ke",
        'こ' => "ko",
        'さ' => "sa",
        'し' => "shi",
        'す' => "su",
        'せ' => "se",
        'そ' => "so",
        'た' => "ta",
        'ち' => "chi",
        'つ' => "tsu",
        'て' => "te",
        'と' => "to",
        'な' => "na",
        'に' => "ni",
        'ぬ' => "nu",
        'ね' => "ne",
        'の' => "no",
        'は' => "ha",
        'ひ' => "hi",
        'ふ' => "fu",
        'へ' => "he",
        'ほ' => "ho",
        'ま' => "ma",
        'み' => "mi",
        'む' => "mu",
        'め' => "me",
        'も' => "mo",
        'や' => "ya",
        'ゆ' => "yu",
        'よ' => "yo",
        'ら' => "ra",
        'り' => "ri",
        'る' => "ru",
        'れ' => "re",
        'ろ' => "ro",
        'わ' => "wa",
        'ゐ' => "i",
        'ゑ' => "e",
        'を' => "o",
        'が' => "ga",
        'ぎ' => "gi",
        'ぐ' => "gu",
        'げ' => "ge",
        'ご' => "go",
        'ざ' => "za",
        'じ' => "ji",
        'ず' => "zu",
        'ぜ' => "ze",
        'ぞ' => "zo",
        'だ' => "da",
        'ぢ' => "ji",
        'づ' => "zu",
        'で' => "de",
        'ど' => "do",
        'ば' => "ba",
        'び' => "bi",
        'ぶ' => "bu",
        'べ' => "be",
        'ぼ' => "bo",
        'ぱ' => "pa",
        'ぴ' => "pi",
        'ぷ' => "pu",
        'ぺ' => "pe",
        'ぽ' => "po",
        'ゔ' => "vu",
        'ぁ' => "a",
        'ぃ' => "i",
        'ぅ' => "u",
        'ぇ' => "e",
        'ぉ' => "o",
        'ゃ' => "ya",
        'ゅ' => "yu",
        'ょ' => "yo",
        'ゎ' => "wa",
        'ゕ' => "ka",
        'ゖ' => "ke",
        _ => return None,
    };
    Some(value)
}

fn append_geminate(out: &mut String, next: &str) {
    if next.starts_with("ch") {
        out.push('t');
        out.push_str(next);
    } else if next.starts_with("sh") {
        out.push('s');
        out.push_str(next);
    } else if next.starts_with("ts") {
        out.push('t');
        out.push_str(next);
    } else if next.starts_with('h') || next.starts_with('f') {
        out.push('p');
        out.push('p');
        out.push_str(&next[1..]);
    } else if let Some(first) = next.chars().next() {
        if !is_vowel(first) && first != 'n' {
            out.push(first);
            out.push_str(next);
        } else {
            out.push_str(next);
        }
    }
}

fn append_n(out: &mut String, next: Option<&str>) {
    match next.and_then(|s| s.chars().next()) {
        Some('b' | 'm' | 'p') => out.push('m'),
        Some('a' | 'i' | 'u' | 'e' | 'o' | 'y') => out.push_str("n'"),
        _ => out.push('n'),
    }
}

fn extend_vowel(out: &mut String) {
    let Some(last) = out.chars().next_back() else {
        return;
    };
    let replacement = match last {
        'a' => 'ā',
        'i' => 'ī',
        'u' => 'ū',
        'e' => 'ē',
        'o' => 'ō',
        _ => return,
    };
    out.pop();
    out.push(replacement);
}

fn is_vowel(c: char) -> bool {
    matches!(c, 'a' | 'i' | 'u' | 'e' | 'o')
}
