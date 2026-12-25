//! Revised Romanization of Korean. Resolve sound changes between adjacent syllables
//! before spelling their initials and finals in Latin letters.

use std::str::Chars;

const ONSETS: [char; 19] = [
    'ㄱ', 'ㄲ', 'ㄴ', 'ㄷ', 'ㄸ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅃ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅉ', 'ㅊ', 'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ',
];
const VOWELS: [&str; 21] = [
    "a", "ae", "ya", "yae", "eo", "e", "yeo", "ye", "o", "wa", "wae", "oe", "yo", "u", "wo", "we", "wi", "yu", "eu",
    "ui", "i",
];
const NONE: char = '\0';
// Initial ㄹ is normally r, but becomes l after another liquid.
const LATERAL: char = 'l';
const CODAS: [char; 28] = [
    NONE, 'ㄱ', 'ㄲ', 'ㄳ', 'ㄴ', 'ㄵ', 'ㄶ', 'ㄷ', 'ㄹ', 'ㄺ', 'ㄻ', 'ㄼ', 'ㄽ', 'ㄾ', 'ㄿ', 'ㅀ', 'ㅁ', 'ㅂ', 'ㅄ',
    'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅊ', 'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ',
];

struct Syllable {
    onset: char,
    vowel: &'static str,
    coda: char,
}

impl Syllable {
    /// Also consume modern conjoining jamo when the input is decomposed Unicode.
    fn read(first: char, rest: &mut Chars<'_>) -> Option<Self> {
        let (onset, vowel, coda) = match first {
            '가'..='힣' => {
                let n = first as usize - '가' as usize;
                (n / 28 / 21, n / 28 % 21, n % 28)
            }
            'ᄀ'..='ᄒ' => {
                let vowel @ 'ᅡ'..='ᅵ' = rest.clone().next()? else {
                    return None;
                };
                rest.next();
                let coda = match rest.clone().next() {
                    Some(c @ 'ᆨ'..='ᇂ') => {
                        rest.next();
                        c as usize - 0x11a7
                    }
                    _ => 0,
                };
                (first as usize - 0x1100, vowel as usize - 0x1161, coda)
            }
            _ => return None,
        };
        Some(Self {
            onset: ONSETS[onset],
            vowel: VOWELS[vowel],
            coda: CODAS[coda],
        })
    }

    fn write(&self, out: &mut String) {
        out.push_str(match self.onset {
            'ㄱ' => "g",
            'ㄲ' => "kk",
            'ㄴ' => "n",
            'ㄷ' => "d",
            'ㄸ' => "tt",
            'ㄹ' => "r",
            LATERAL => "l",
            'ㅁ' => "m",
            'ㅂ' => "b",
            'ㅃ' => "pp",
            'ㅅ' => "s",
            'ㅆ' => "ss",
            'ㅈ' => "j",
            'ㅉ' => "jj",
            'ㅊ' => "ch",
            'ㅋ' => "k",
            'ㅌ' => "t",
            'ㅍ' => "p",
            'ㅎ' => "h",
            _ => "",
        });
        out.push_str(self.vowel);
        out.push_str(match final_sound(self.coda) {
            'ㄱ' => "k",
            'ㄴ' => "n",
            'ㄷ' => "t",
            'ㄹ' => "l",
            'ㅁ' => "m",
            'ㅂ' => "p",
            'ㅇ' => "ng",
            _ => "",
        });
    }
}

/// Only seven sounds can close a syllable before a pause or consonant.
fn final_sound(coda: char) -> char {
    match coda {
        'ㄲ' | 'ㄳ' | 'ㄺ' | 'ㅋ' => 'ㄱ',
        'ㄵ' | 'ㄶ' => 'ㄴ',
        'ㅅ' | 'ㅆ' | 'ㅈ' | 'ㅊ' | 'ㅌ' | 'ㅎ' => 'ㄷ',
        'ㄼ' | 'ㄽ' | 'ㄾ' | 'ㅀ' => 'ㄹ',
        'ㄻ' => 'ㅁ',
        'ㄿ' | 'ㅄ' | 'ㅍ' => 'ㅂ',
        _ => coda,
    }
}

/// Split a final cluster before liaison or aspiration.
fn split(coda: char) -> (char, char) {
    match coda {
        'ㄳ' => ('ㄱ', 'ㅅ'),
        'ㄵ' => ('ㄴ', 'ㅈ'),
        'ㄶ' => ('ㄴ', 'ㅎ'),
        'ㄺ' => ('ㄹ', 'ㄱ'),
        'ㄻ' => ('ㄹ', 'ㅁ'),
        'ㄼ' => ('ㄹ', 'ㅂ'),
        'ㄽ' => ('ㄹ', 'ㅅ'),
        'ㄾ' => ('ㄹ', 'ㅌ'),
        'ㄿ' => ('ㄹ', 'ㅍ'),
        'ㅀ' => ('ㄹ', 'ㅎ'),
        'ㅄ' => ('ㅂ', 'ㅅ'),
        _ => (NONE, coda),
    }
}

fn aspirate(sound: char) -> Option<char> {
    match sound {
        'ㄱ' => Some('ㅋ'),
        'ㄷ' => Some('ㅌ'),
        'ㅂ' => Some('ㅍ'),
        'ㅈ' => Some('ㅊ'),
        _ => None,
    }
}

fn palatalize(sound: char, vowel: &str) -> char {
    match (sound, vowel) {
        ('ㄷ', "i") => 'ㅈ',
        ('ㅌ', "i") => 'ㅊ',
        _ => sound,
    }
}

fn join(left: &mut Syllable, right: &mut Syllable) {
    if left.coda == NONE {
        return;
    }
    let (keep, last) = split(left.coda);
    if right.onset == 'ㅇ' {
        // Final ㅇ stays in place. ㅎ falls away before a vowel.
        if last != 'ㅇ' {
            let (coda, onset) = if last == 'ㅎ' { (NONE, keep) } else { (keep, last) };
            left.coda = coda;
            right.onset = palatalize(onset, right.vowel);
        }
        return;
    }
    if last == 'ㅎ' {
        left.coda = keep;
        if let Some(onset) = aspirate(right.onset) {
            right.onset = onset;
            return;
        }
        if keep == NONE && right.onset == 'ㄴ' {
            left.coda = 'ㄴ';
        }
    } else if right.onset == 'ㅎ'
        && let Some(onset) = aspirate(last)
    {
        left.coda = keep;
        right.onset = palatalize(onset, right.vowel);
        return;
    }

    let coda = final_sound(left.coda);
    if matches!((coda, right.onset), ('ㄴ' | 'ㄹ', 'ㄹ') | ('ㄹ', 'ㄴ')) {
        left.coda = 'ㄹ';
        right.onset = LATERAL;
        return;
    }
    if right.onset == 'ㄹ' && coda != NONE {
        right.onset = 'ㄴ';
    }
    if matches!(right.onset, 'ㄴ' | 'ㅁ') {
        left.coda = match coda {
            'ㄱ' => 'ㅇ',
            'ㄷ' => 'ㄴ',
            'ㅂ' => 'ㅁ',
            _ => coda,
        };
    }
}

/// Romanize each run of Hangul, leaving the rest of the line intact.
pub fn romaja(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    let mut pending: Option<Syllable> = None;
    while let Some(ch) = chars.next() {
        let mut next = Syllable::read(ch, &mut chars);
        if let Some(mut left) = pending {
            if let Some(right) = &mut next {
                join(&mut left, right);
            }
            left.write(&mut out);
        }
        if next.is_none() {
            out.push(ch);
        }
        pending = next;
    }
    if let Some(last) = pending {
        last.write(&mut out);
    }
    out
}

/// Include Latin parts of a mixed title in the same lower-case reading.
pub fn for_search(text: &str) -> String {
    romaja(text).to_lowercase()
}
