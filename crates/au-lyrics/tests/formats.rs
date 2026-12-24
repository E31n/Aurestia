use au_contracts::error::ErrorCode;
use au_contracts::lyrics::{LyricsFormat, LyricsLayer, RawLyrics, SyncLevel, Voice};
use au_lyrics::lrc::parse_lrc;
use au_lyrics::lyricsfile::parse_lyricsfile;
use au_lyrics::structured::from_structured;
use au_lyrics::ttml::parse_ttml;

fn raw_structured(layer: LyricsLayer, lang: Option<&str>, body: &str) -> RawLyrics {
    RawLyrics {
        format: LyricsFormat::Structured,
        lang: lang.map(str::to_owned),
        body: body.to_owned(),
        layer,
    }
}

#[test]
fn ttml_words_voices_background() {
    let ttml = r#"<?xml version="1.0" encoding="UTF-8"?>
<tt xmlns="http://www.w3.org/ns/ttml"
    xmlns:ttm="http://www.w3.org/ns/ttml#metadata"
    xmlns:itunes="http://music.apple.com/lyric-ttml-internal"
    xmlns:amll="http://www.example.com/ns/amll"
    xml:lang="en"
    itunes:timing="Word">
  <head>
    <metadata>
      <ttm:agent type="person" xml:id="v1">
        <ttm:name type="full">Lead</ttm:name>
      </ttm:agent>
      <ttm:agent type="person" xml:id="v2"/>
    </metadata>
  </head>
  <body>
    <div begin="00:00:00.000" end="00:01:00.000">
      <p begin="00:01.000" end="00:03.000" ttm:agent="v1" itunes:key="L1">
        <span begin="00:01.000" end="00:01.500">first </span>
        <span begin="00:01.500" end="00:02.000">line</span>
        <span ttm:role="x-translation" xml:lang="en">made up words</span>
        <span ttm:role="x-roman" xml:lang="ja-Latn">fake reading</span>
        <span ttm:role="x-bg" begin="00:02.000" end="00:02.800">
          <span begin="00:02.000" end="00:02.400">in </span>
          <span begin="00:02.400" end="00:02.800">echo</span>
          <span ttm:role="x-translation" xml:lang="en">echo words</span>
        </span>
      </p>
      <p begin="1:02.345" end="62.900s" ttm:agent="v2" itunes:key="L2">
        <span begin="62345ms" end="62400ms">second </span>
        <span begin="62.400s" end="62.500s">voice</span>
      </p>
    </div>
  </body>
</tt>"#;
    let doc = parse_ttml(ttml).unwrap();
    assert_eq!(doc.sync, SyncLevel::Word);
    assert_eq!(doc.lang.as_deref(), Some("en"));
    assert_eq!(doc.lines.len(), 3);

    let main = &doc.lines[0];
    assert_eq!(main.start_ms, 1_000);
    assert_eq!(main.end_ms, 3_000);
    assert_eq!(main.text, "first line");
    assert_eq!(main.voice, Voice::Main);
    assert_eq!(main.translation.as_deref(), Some("made up words"));
    assert_eq!(main.romanized.as_deref(), Some("fake reading"));
    assert_eq!(main.words.len(), 2);
    assert_eq!((main.words[0].start_ms, main.words[0].end_ms), (1_000, 1_500));
    assert_eq!((main.words[0].from, main.words[0].to), (0, 6));
    assert_eq!((main.words[1].from, main.words[1].to), (6, 10));

    let background = &doc.lines[1];
    assert_eq!(background.text, "in echo");
    assert_eq!(background.voice, Voice::Background);
    assert_eq!(background.start_ms, 2_000);
    assert_eq!(background.end_ms, 2_800);
    assert_eq!(background.translation.as_deref(), Some("echo words"));
    assert_eq!(background.words.len(), 2);

    let second = &doc.lines[2];
    assert_eq!(second.text, "second voice");
    assert_eq!(second.voice, Voice::Second);
    assert_eq!(second.start_ms, 62_345);
    assert_eq!(second.end_ms, 62_900);
    assert_eq!(second.words.len(), 2);
    assert_eq!((second.words[0].start_ms, second.words[0].end_ms), (62_345, 62_400));
    assert_eq!((second.words[1].start_ms, second.words[1].end_ms), (62_400, 62_500));
}

#[test]
fn ttml_split_syllables_have_no_space() {
    let ttml = r#"<tt>
  <body>
    <div>
      <p begin="0:05.000" end="0:06.500"><span begin="0:05.000" end="0:05.400">won</span><span begin="0:05.400" end="0:05.900">der</span><span begin="0:05.900" end="0:06.500">ful</span></p>
      <p begin="0:07.000" end="0:08.000"><span>two</span> <span>words</span></p>
      <p begin="0:09.000" dur="1.250s"><span>tail </span><span>line</span></p>
    </div>
  </body>
</tt>"#;
    let doc = parse_ttml(ttml).unwrap();
    assert_eq!(doc.sync, SyncLevel::Word);
    assert_eq!(doc.lines.len(), 3);

    let split = &doc.lines[0];
    assert_eq!(split.text, "wonderful");
    assert_eq!(split.words.len(), 3);
    let ranges: Vec<(u32, u32)> = split.words.iter().map(|word| (word.from, word.to)).collect();
    assert_eq!(ranges, [(0, 3), (3, 6), (6, 9)]);
    let times: Vec<(u32, u32)> = split.words.iter().map(|word| (word.start_ms, word.end_ms)).collect();
    assert_eq!(times, [(5_000, 5_400), (5_400, 5_900), (5_900, 6_500)]);
    assert_eq!(&split.text[0..3], "won");
    assert_eq!(&split.text[3..6], "der");
    assert_eq!(&split.text[6..9], "ful");

    let spaced = &doc.lines[1];
    assert_eq!(spaced.text, "two words");
    assert!(spaced.words.is_empty());

    let with_dur = &doc.lines[2];
    assert_eq!(with_dur.text, "tail line");
    assert_eq!(with_dur.start_ms, 9_000);
    assert_eq!(with_dur.end_ms, 10_250);
    assert!(with_dur.words.is_empty());
}

#[test]
fn lyricsfile_v1() {
    let yaml = concat!(
        "version: '1.0'\n",
        "metadata:\n",
        "  title: 'Lanterns'\n",
        "  artist: 'Example'\n",
        "  language: 'en'\n",
        "  instrumental: false\n",
        "lines:\n",
        "  - text: 'Hold the evening close'\n",
        "    start_ms: 1200\n",
        "    end_ms: 2800\n",
        "    words:\n",
        "      - text: 'Hold '\n",
        "        start_ms: 1200\n",
        "        end_ms: 1600\n",
        "      - text: 'the '\n",
        "        start_ms: 1600\n",
        "        end_ms: 1900\n",
        "      - text: 'evening '\n",
        "        start_ms: 1900\n",
        "        end_ms: 2400\n",
        "      - text: 'close'\n",
        "        start_ms: 2400\n",
        "        end_ms: 2800\n",
        "  - text: 'Another made up line'\n",
        "    start_ms: 3000\n",
        "plain: |\n",
        "  Hold the evening close\n",
        "  Another made up line\n",
    );
    let doc = parse_lyricsfile(yaml).unwrap();
    assert_eq!(doc.sync, SyncLevel::Word);
    assert_eq!(doc.lang.as_deref(), Some("en"));
    assert_eq!(doc.lines.len(), 2);

    let first = &doc.lines[0];
    assert_eq!(first.start_ms, 1_200);
    assert_eq!(first.end_ms, 2_800);
    assert_eq!(first.text, "Hold the evening close");
    assert_eq!(first.words.len(), 4);
    let ranges: Vec<(u32, u32)> = first.words.iter().map(|word| (word.from, word.to)).collect();
    assert_eq!(ranges, [(0, 5), (5, 9), (9, 17), (17, 22)]);
    assert_eq!((first.words[0].start_ms, first.words[0].end_ms), (1_200, 1_600));
    assert_eq!((first.words[3].start_ms, first.words[3].end_ms), (2_400, 2_800));

    let second = &doc.lines[1];
    assert_eq!(second.text, "Another made up line");
    assert_eq!(second.start_ms, 3_000);
    assert_eq!(second.end_ms, 13_000);
    assert!(second.words.is_empty());

    let future = concat!(
        "version: '2.0'\n",
        "metadata:\n",
        "  title: 'Future'\n",
        "  artist: 'Example'\n",
        "lines:\n",
        "  - text: 'first of two'\n",
        "    start_ms: 1000\n",
        "  - text: 'second of two'\n",
        "    start_ms: 2000\n",
    );
    let error = parse_lyricsfile(future).unwrap_err();
    assert_eq!(error.code, ErrorCode::Unsupported);

    // lrclib also sends syncedLyrics as LRC; an unsupported lyricsfile version falls back to it.
    let synced_lyrics = "[00:01.00]first of two\n[00:02.00]second of two";
    let fallback = parse_lrc(synced_lyrics);
    assert_eq!(fallback.sync, SyncLevel::Line);
    assert_eq!(fallback.lines.len(), 2);
    assert_eq!(fallback.lines[0].text, "first of two");
    assert_eq!(fallback.lines[1].text, "second of two");
}

#[test]
fn structured_layers_are_joined() {
    let main = r#"{
      "kind": "main",
      "lang": "en",
      "synced": true,
      "line": [
        {"start": 1000, "end": 2000, "value": "first made up line"},
        {"start": 3000, "end": 4000, "value": "second made up line"}
      ]
    }"#;
    let translation = r#"{
      "lang": "fr",
      "synced": true,
      "line": [
        {"start": 1000, "value": "premiere ligne inventee"},
        {"start": 3000, "value": "deuxieme ligne inventee"}
      ]
    }"#;
    let reading = r#"{
      "kind": "pronunciation",
      "lang": "en-Latn",
      "synced": true,
      "line": [
        {"start": 1000, "value": "first meid up line"},
        {"start": 3000, "value": "second meid up line"}
      ]
    }"#;
    let doc = from_structured(&[
        raw_structured(LyricsLayer::Main, Some("en"), main),
        raw_structured(LyricsLayer::Translation, Some("fr"), translation),
        raw_structured(LyricsLayer::Reading, Some("en-Latn"), reading),
    ])
    .unwrap();
    assert_eq!(doc.sync, SyncLevel::Line);
    assert_eq!(doc.lang.as_deref(), Some("en"));
    assert_eq!(doc.lines.len(), 2);
    assert_eq!(doc.lines[0].text, "first made up line");
    assert_eq!(doc.lines[0].translation.as_deref(), Some("premiere ligne inventee"));
    assert_eq!(doc.lines[0].romanized.as_deref(), Some("first meid up line"));
    assert_eq!(doc.lines[1].text, "second made up line");
    assert_eq!(doc.lines[1].translation.as_deref(), Some("deuxieme ligne inventee"));
    assert_eq!(doc.lines[1].romanized.as_deref(), Some("second meid up line"));

    let main_three = r#"{
      "lang": "en",
      "synced": true,
      "line": [
        {"start": 1000, "end": 1800, "value": "line one"},
        {"start": 5000, "end": 5800, "value": "line two"},
        {"start": 9000, "end": 9800, "value": "line three"}
      ]
    }"#;
    let translation_two = r#"{
      "lang": "fr",
      "synced": true,
      "line": [
        {"start": 1000, "end": 1800, "value": "trad one"},
        {"start": 9000, "end": 9800, "value": "trad three"}
      ]
    }"#;
    let sparse = from_structured(&[
        raw_structured(LyricsLayer::Main, Some("en"), main_three),
        raw_structured(LyricsLayer::Translation, Some("fr"), translation_two),
    ])
    .unwrap();
    assert_eq!(sparse.sync, SyncLevel::Line);
    assert_eq!(sparse.lines.len(), 3);
    assert_eq!(sparse.lines[0].translation.as_deref(), Some("trad one"));
    assert_eq!(sparse.lines[1].translation, None);
    assert_eq!(sparse.lines[2].translation.as_deref(), Some("trad three"));
}

#[test]
fn inclusive_offsets_and_multibyte() {
    let body = r#"{
      "kind": "main",
      "lang": "ja",
      "synced": true,
      "offset": 250,
      "line": [
        {"start": 1000, "end": 2500, "value": "さくら"}
      ],
      "cueLine": [
        {
          "index": 0,
          "start": 1000,
          "end": 2500,
          "value": "さくら",
          "cue": [
            {"start": 1000, "end": 1500, "value": "さ", "byteStart": 0, "byteEnd": 2},
            {"start": 1500, "end": 2000, "value": "く", "byteStart": 3, "byteEnd": 5},
            {"start": 2000, "end": 2500, "value": "ら", "byteStart": 6, "byteEnd": 8}
          ]
        }
      ]
    }"#;
    let doc = from_structured(&[raw_structured(LyricsLayer::Main, Some("ja"), body)]).unwrap();
    assert_eq!(doc.sync, SyncLevel::Word);
    assert_eq!(doc.lang.as_deref(), Some("ja"));
    assert_eq!(doc.lines.len(), 1);
    let line = &doc.lines[0];
    assert_eq!(line.text, "さくら");
    assert_eq!(line.start_ms, 750);
    assert_eq!(line.end_ms, 2_250);
    assert_eq!(line.words.len(), 3);
    assert_eq!((line.words[0].from, line.words[0].to), (0, 3));
    assert_eq!((line.words[1].from, line.words[1].to), (3, 6));
    assert_eq!((line.words[2].from, line.words[2].to), (6, 9));
    assert_eq!((line.words[0].start_ms, line.words[0].end_ms), (750, 1_250));
    assert_eq!((line.words[1].start_ms, line.words[1].end_ms), (1_250, 1_750));
    assert_eq!((line.words[2].start_ms, line.words[2].end_ms), (1_750, 2_250));
    assert_eq!(&line.text[0..3], "さ");
    assert_eq!(&line.text[3..6], "く");
    assert_eq!(&line.text[6..9], "ら");
}

#[test]
fn structured_jellyfin_ticks() {
    let synced = r#"{
      "Metadata": {"Offset": 0, "IsSynced": true},
      "Lyrics": [
        {
          "Text": "a made up song",
          "Start": 10000000,
          "Cues": [
            {"Position": 0, "EndPosition": 10, "Start": 10000000, "End": 12000000},
            {"Position": 10, "EndPosition": 14, "Start": 12000000, "End": 14000000}
          ]
        }
      ]
    }"#;
    let doc = from_structured(&[raw_structured(LyricsLayer::Main, Some("en"), synced)]).unwrap();
    assert_eq!(doc.sync, SyncLevel::Word);
    assert_eq!(doc.lines.len(), 1);
    let line = &doc.lines[0];
    assert_eq!(line.text, "a made up song");
    assert_eq!(line.start_ms, 1_000);
    assert_eq!(line.end_ms, 11_000);
    assert_eq!(line.words.len(), 2);
    assert_eq!((line.words[0].from, line.words[0].to), (0, 10));
    assert_eq!((line.words[1].from, line.words[1].to), (10, 14));
    assert_eq!((line.words[0].start_ms, line.words[0].end_ms), (1_000, 1_200));
    assert_eq!((line.words[1].start_ms, line.words[1].end_ms), (1_200, 1_400));

    let unsynced = r#"{
      "Lyrics": [
        {"Text": "one made up line"},
        {"Text": "two made up line"}
      ]
    }"#;
    let plain = from_structured(&[raw_structured(LyricsLayer::Main, None, unsynced)]).unwrap();
    assert_eq!(plain.sync, SyncLevel::None);
    assert_eq!(plain.lines.len(), 2);
    assert_eq!(plain.lines[0].text, "one made up line");
    assert_eq!(plain.lines[1].text, "two made up line");
    assert!(
        plain
            .lines
            .iter()
            .all(|line| line.start_ms == 0 && line.end_ms == 0 && line.words.is_empty())
    );

    let tracks = r#"{
      "Tracks": [
        {
          "Type": "Main",
          "Language": "en",
          "Lines": [
            {
              "Text": "echo da capo",
              "Start": 50000000,
              "End": 70000000,
              "Syllables": [
                {"Text": "echo ", "Start": 50000000, "End": 60000000},
                {"Text": "da capo", "Start": 60000000, "End": 70000000}
              ]
            }
          ]
        }
      ]
    }"#;
    let tracked = from_structured(&[raw_structured(LyricsLayer::Main, None, tracks)]).unwrap();
    assert_eq!(tracked.sync, SyncLevel::Word);
    assert_eq!(tracked.lang.as_deref(), Some("en"));
    let line = &tracked.lines[0];
    assert_eq!(line.text, "echo da capo");
    assert_eq!(line.start_ms, 5_000);
    assert_eq!(line.end_ms, 7_000);
    assert_eq!((line.words[0].from, line.words[0].to), (0, 5));
    assert_eq!((line.words[1].from, line.words[1].to), (5, 12));
    assert_eq!((line.words[0].start_ms, line.words[0].end_ms), (5_000, 6_000));
    assert_eq!((line.words[1].start_ms, line.words[1].end_ms), (6_000, 7_000));
}

#[test]
fn xml_bombs_fail_fast() {
    let bomb = concat!(
        "<?xml version=\"1.0\"?>\n",
        "<!DOCTYPE tt [\n",
        "  <!ENTITY a \"aaaaaaaaaa\">\n",
        "  <!ENTITY b \"&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;\">\n",
        "  <!ENTITY c \"&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;\">\n",
        "  <!ENTITY d \"&c;&c;&c;&c;&c;&c;&c;&c;&c;&c;\">\n",
        "  <!ENTITY e \"&d;&d;&d;&d;&d;&d;&d;&d;&d;&d;\">\n",
        "  <!ENTITY f \"&e;&e;&e;&e;&e;&e;&e;&e;&e;&e;\">\n",
        "  <!ENTITY g \"&f;&f;&f;&f;&f;&f;&f;&f;&f;&f;\">\n",
        "  <!ENTITY h \"&g;&g;&g;&g;&g;&g;&g;&g;&g;&g;\">\n",
        "]>\n",
        "<tt><body><p begin=\"0s\" end=\"10s\">&h;</p></body></tt>",
    );
    let started = std::time::Instant::now();
    assert!(parse_ttml(bomb).is_err());
    assert!(started.elapsed() < std::time::Duration::from_secs(2));

    let mut nested = String::from("<tt><body><p begin=\"0s\" end=\"10s\">");
    for _ in 0..2_000 {
        nested.push_str("<span>");
    }
    nested.push('x');
    for _ in 0..2_000 {
        nested.push_str("</span>");
    }
    nested.push_str("</p></body></tt>");
    assert!(parse_ttml(&nested).is_err());

    assert!(parse_ttml("<tt><body><p begin=\"0s\" end=\"10s\">cut").is_err());
    let unknown = "<tt><body><p begin=\"0s\" end=\"10s\">&mystery;</p></body></tt>";
    assert!(parse_ttml(unknown).is_err());
}
