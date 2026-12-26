#![cfg(test)]

use au_contracts::lyrics::{LyricWord, SyncLevel, Voice};
use au_lyrics::lrc::parse_lrc;

#[test]
fn simple_and_repeated_stamps() {
    let doc = parse_lrc("[00:10.00][01:10.00]la la");
    assert_eq!(doc.sync, SyncLevel::Line);
    assert_eq!(doc.lines.len(), 2);
    assert_eq!(doc.lines[0].start_ms, 10_000);
    assert_eq!(doc.lines[0].end_ms, 20_000);
    assert_eq!(doc.lines[0].text, "la la");
    assert_eq!(doc.lines[1].start_ms, 70_000);
    assert_eq!(doc.lines[1].end_ms, 80_000);
    assert_eq!(doc.lines[1].text, "la la");
    assert!(
        doc.lines
            .iter()
            .all(|line| line.words.is_empty() && line.voice == Voice::Main)
    );
}

#[test]
fn repeated_enhanced_stamps_move_word_times_and_the_explicit_end() {
    let doc = parse_lrc("[offset:200]\n[00:05][01:05]<00:05>A<00:05.50>B<00:06>");
    assert_eq!(doc.lines.len(), 2);
    let line = &doc.lines[1];
    assert_eq!((line.start_ms, line.end_ms), (64_800, 65_800));
    assert_eq!((line.words[0].start_ms, line.words[0].end_ms), (64_800, 65_300));
    assert_eq!((line.words[1].start_ms, line.words[1].end_ms), (65_300, 65_800));
}

#[test]
fn repeated_stamps_cannot_expand_a_small_file_without_limit() {
    let body = format!("{}{}\n[00:10]last", "[00:01]".repeat(1024), "a".repeat(20_000));
    let doc = parse_lrc(&body);
    assert!(doc.lines.len() < 1024);
    assert_eq!(doc.lines.last().unwrap().text, "last");
}

#[test]
fn enhanced_words() {
    let doc = parse_lrc("[00:10.00]<00:10.00>Hel<00:10.40>lo <00:10.90>you");
    assert_eq!(doc.sync, SyncLevel::Word);
    assert_eq!(doc.lines.len(), 1);
    let line = &doc.lines[0];
    assert_eq!(line.text, "Hello you");
    assert_eq!(line.start_ms, 10_000);
    assert_eq!(line.end_ms, 20_000);
    assert_eq!(
        line.words,
        vec![
            LyricWord {
                start_ms: 10_000,
                end_ms: 10_400,
                from: 0,
                to: 3,
            },
            LyricWord {
                start_ms: 10_400,
                end_ms: 10_900,
                from: 3,
                to: 6,
            },
            LyricWord {
                start_ms: 10_900,
                end_ms: 20_000,
                from: 6,
                to: 9,
            },
        ]
    );
    assert_eq!(&line.text[0..3], "Hel");
    assert_eq!(&line.text[3..6], "lo ");
    assert_eq!(&line.text[6..9], "you");
}

#[test]
fn messy_files() {
    let body = concat!(
        "\u{feff}[ti:Paper Lanterns]\r\n",
        "[offset:-200]\r\n",
        "[00:10,50]second line\r\n",
        "\r\n",
        "[00:00.00]\r\n",
        "untagged note\r\n",
        "[00:01:50]third line\r\n",
        "[0:1.5]first line\r\n",
    );
    let doc = parse_lrc(body);
    assert_eq!(doc.sync, SyncLevel::Line);
    let starts: Vec<u32> = doc.lines.iter().map(|line| line.start_ms).collect();
    assert_eq!(starts, [200, 1_700, 10_700, 110_200]);
    let texts: Vec<&str> = doc.lines.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(texts, ["", "first line", "second line", "third line"]);
    let ends: Vec<u32> = doc.lines.iter().map(|line| line.end_ms).collect();
    assert_eq!(ends, [1_700, 10_700, 20_700, 120_200]);
    assert!(doc.lines.iter().all(|line| line.words.is_empty()));
}

#[test]
fn not_lrc_is_plain() {
    let doc = parse_lrc("first line\n\n  second line  \nthird line\n");
    assert_eq!(doc.sync, SyncLevel::None);
    let texts: Vec<&str> = doc.lines.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(texts, ["first line", "second line", "third line"]);
    assert!(
        doc.lines
            .iter()
            .all(|line| line.start_ms == 0 && line.end_ms == 0 && line.words.is_empty())
    );
}

#[test]
fn translation_pairs() {
    let doc = parse_lrc(concat!(
        "[00:10.00]よるのうた\n",
        "[00:10.00]night song\n",
        "[00:20.00]あさのうた\n",
        "[00:20.00]morning song\n",
    ));
    assert_eq!(doc.sync, SyncLevel::Line);
    assert_eq!(doc.lines.len(), 2);
    assert_eq!(doc.lines[0].start_ms, 10_000);
    assert_eq!(doc.lines[0].end_ms, 20_000);
    assert_eq!(doc.lines[0].text, "よるのうた");
    assert_eq!(doc.lines[0].translation.as_deref(), Some("night song"));
    assert_eq!(doc.lines[1].start_ms, 20_000);
    assert_eq!(doc.lines[1].end_ms, 30_000);
    assert_eq!(doc.lines[1].text, "あさのうた");
    assert_eq!(doc.lines[1].translation.as_deref(), Some("morning song"));
}
