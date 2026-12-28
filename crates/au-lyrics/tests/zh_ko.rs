//! Line languages, Mandarin tone marks and Korean sound changes.
#![cfg(test)]

use au_lyrics::detect::{Lang, annotate, detect};
use au_lyrics::ko::{self, romaja};
use au_lyrics::lrc::parse_lrc;
use au_lyrics::zh::{self, pinyin};

#[test]
fn pinyin_with_tones() {
    assert_eq!(pinyin("山水"), "shānshuǐ");
    assert_eq!(pinyin("Hi 银行，行走！🎵"), "Hi yínháng，xíngzǒu！🎵");
    assert_eq!(pinyin("音乐 快乐"), "yīnyuè kuàilè");
    assert_eq!(pinyin(""), "");
}

#[test]
fn common_two_readings() {
    for (text, reading) in [
        ("银行", "yínháng"),
        ("行走", "xíngzǒu"),
        ("音乐", "yīnyuè"),
        ("快乐", "kuàilè"),
        ("重来", "chónglái"),
        ("重要", "zhòngyào"),
        ("长大", "zhǎngdà"),
        ("长江", "chángjiāng"),
        ("音樂銀行", "yīnyuèyínháng"),
    ] {
        assert_eq!(pinyin(text), reading, "{text}");
    }
}

#[test]
fn romaja_sound_changes() {
    for (text, reading) in [
        ("독립", "dongnip"),
        ("같이", "gachi"),
        ("신라", "silla"),
        ("국물", "gungmul"),
        ("설날", "seollal"),
        ("앞문", "ammun"),
        ("굳이", "guji"),
        ("좋다", "jota"),
        ("꽃이", "kkochi"),
        ("한글", "hangeul"),
        ("Hi! 독 립 🎵", "Hi! dok rip 🎵"),
        ("같이", "gachi"),
    ] {
        assert_eq!(romaja(text), reading, "{text}");
    }
}

#[test]
fn han_only_line_follows_the_song() {
    let japanese = parse_lrc("紙の駅\n石橋\n光る木\nHello");
    assert_eq!(detect(&japanese), [Lang::Ja, Lang::Ja, Lang::Ja, Lang::Other]);
    let chinese = parse_lrc("纸船\n石橋\n红色木门\n紙の駅");
    assert_eq!(detect(&chinese), [Lang::Zh, Lang::Zh, Lang::Zh, Lang::Ja]);
    let tagged = parse_lrc("[lang:JA_jp]\n石橋\n신라");
    assert_eq!(detect(&tagged), [Lang::Ja, Lang::Ko]);
    let tagged = parse_lrc("[lang:zh-Hant]\n石橋\n木の駅");
    assert_eq!(detect(&tagged), [Lang::Zh, Lang::Ja]);
}

#[test]
fn japanese_reading_prompt_follows_detection_and_individual_lines() {
    use au_lyrics::detect::needs_japanese_reading;

    let mut doc = parse_lrc("[00:01]木の駅\n[00:02]石橋\n[00:03]Hello");
    doc.lines[0].romanized = Some("ki no eki".into());
    assert!(needs_japanese_reading(&doc));
    doc.lines[1].romanized = Some("ishibashi".into());
    assert!(!needs_japanese_reading(&doc));
    assert!(!needs_japanese_reading(&parse_lrc("石橋\n신라\nHello")));
    assert!(needs_japanese_reading(&parse_lrc("[lang:ja-JP]\n石橋")));
}

#[test]
fn annotation_preserves_supplied_lines_and_other_scripts() {
    let mut doc = parse_lrc("[lang:zh]\n音乐\n같이\n木の駅\nHello\n快乐");
    doc.lines[0].romanized = Some(String::new());
    doc.lines[4].romanized = Some("supplied".to_owned());
    let mut expected = doc.clone();
    expected.lines[0].romanized = Some("yīnyuè".to_owned());
    expected.lines[1].romanized = Some("gachi".to_owned());
    annotate(&mut doc, |_| {});
    assert_eq!(doc, expected);
}

#[test]
fn search_uses_plain_letters() {
    assert_eq!(zh::for_search("快乐"), "kuaile");
    assert_eq!(zh::for_search("音乐 银行 MIX"), "yinyue yinhang mix");
    assert_eq!(zh::for_search("山水"), "shanshui");
    assert_eq!(ko::for_search("독립 MIX"), "dongnip mix");
}
