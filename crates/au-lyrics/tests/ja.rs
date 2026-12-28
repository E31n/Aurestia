//! Japanese readings: furigana over kanji, Hepburn romaji and search text.
#![cfg(test)]
#![cfg(feature = "ja")]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use au_lyrics::ja::{DictSource, Japanese, align_reading, kana_to_romaji, particle_romaji, romanize_kana, to_search};
use lindera::dictionary::{DictionaryBuilder, Metadata};

const CHAR_DEF: &str = "\
DEFAULT 0 1 0
KANJI 0 0 2
SPACE 0 0 0
0x4E00..0x9FFF KANJI
0x0020..0x0020 SPACE
0x3000..0x3000 SPACE
";

const UNK_DEF: &str = "\
DEFAULT,0,0,10000,名詞,一般,*,*,*,*,*,*,*
KANJI,0,0,10000,名詞,一般,*,*,*,*,*,*,*
SPACE,0,0,10000,記号,空白,*,*,*,*,*,*,*
";

const MATRIX_DEF: &str = "1 1\n0 0 0\n";

const LEX_CSV: &str = "\
食べる,0,0,100,動詞,自立,*,*,一段,基本形,食べる,タベル,タベル
今日,0,0,100,名詞,副詞可能,*,*,*,*,今日,キョウ,キョウ
私,0,0,100,名詞,代名詞,一般,*,*,*,私,ワタシ,ワタシ
は,0,0,100,助詞,係助詞,*,*,*,*,は,ハ,ワ
家,0,0,100,名詞,一般,*,*,*,*,家,イエ,イエ
へ,0,0,100,助詞,格助詞,一般,*,*,*,へ,ヘ,エ
本,0,0,100,名詞,一般,*,*,*,*,本,ホン,ホン
を,0,0,100,助詞,格助詞,一般,*,*,*,を,ヲ,オ
送る,0,0,100,動詞,自立,*,*,五段・ラ行,基本形,送る,オクル,オクル
東京,0,0,100,名詞,固有名詞,地域,一般,*,*,東京,トウキョウ,トーキョー
東京!,0,0,1,名詞,一般,*,*,*,*,東京!,トウキョウビックリ,トーキョービックリ
ロック,0,0,100,名詞,一般,*,*,*,*,ロック,ロック,ロック
一,0,0,100,名詞,数,*,*,*,*,一,イチ,イチ
二,0,0,100,名詞,数,*,*,*,*,二,ニ,ニ
人,0,0,100,名詞,接尾,助数詞,*,*,*,人,ニン,ニン
マッチ,0,0,100,名詞,一般,*,*,*,*,マッチ,マッチ,マッチ
夜,0,0,100,名詞,一般,*,*,*,*,夜,ヨル,ヨル
に,0,0,100,助詞,格助詞,一般,*,*,*,に,ニ,ニ
駆ける,0,0,100,動詞,自立,*,*,一段,基本形,駆ける,カケル,カケル
";

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn temp_dir(tag: &str) -> TempDir {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("au-lyrics-ja-{}-{}-{}", std::process::id(), tag, n));
    fs::create_dir_all(&dir).expect("create temp dir");
    TempDir(dir)
}

fn write_source(dir: &Path) {
    fs::write(dir.join("char.def"), CHAR_DEF).expect("char.def");
    fs::write(dir.join("unk.def"), UNK_DEF).expect("unk.def");
    fs::write(dir.join("lex.csv"), LEX_CSV).expect("lex.csv");
    fs::write(dir.join("matrix.def"), MATRIX_DEF).expect("matrix.def");
}

struct Fixture {
    japanese: Japanese,
    _output: TempDir,
}

fn test_japanese() -> Fixture {
    let input = temp_dir("in");
    let output = temp_dir("out");
    write_source(&input.0);
    let builder = DictionaryBuilder::new(Metadata::default());
    builder.build_dictionary(&input.0, &output.0).expect("build dictionary");
    let source = DictSource::Directory(output.0.clone());
    let japanese = Japanese::load(source).expect("load dictionary");
    Fixture {
        japanese,
        _output: output,
    }
}

#[test]
fn ruby_only_over_kanji() {
    let fixture = test_japanese();
    let j = &fixture.japanese;
    let rubies = j.ruby("食べる");
    assert_eq!(rubies.len(), 1);
    assert_eq!((rubies[0].from, rubies[0].to, rubies[0].reading.as_str()), (0, 3, "た"));
    let rubies = j.ruby("今日");
    assert_eq!(rubies.len(), 1);
    assert_eq!(
        (rubies[0].from, rubies[0].to, rubies[0].reading.as_str()),
        (0, 6, "きょう")
    );
}

#[test]
fn one_and_two_people() {
    let fixture = test_japanese();
    let j = &fixture.japanese;
    assert_eq!(j.romaji("二人は"), "futari wa");
    let rubies = j.ruby("私は一人");
    assert_eq!(rubies.len(), 2);
    assert_eq!(
        (rubies[1].from, rubies[1].to, rubies[1].reading.as_str()),
        (6, 12, "ひとり")
    );
}

#[test]
fn romaji_particles() {
    let fixture = test_japanese();
    let j = &fixture.japanese;
    assert_eq!(j.romaji("私は家へ本を送る"), "watashi wa ie e hon o okuru");
    assert_eq!(j.romaji("東京"), "tōkyō");
    assert_eq!(j.reading_for_search("東京"), "tokyo");
}

#[test]
fn katakana_and_small_tsu() {
    let fixture = test_japanese();
    let j = &fixture.japanese;
    assert_eq!(j.romaji("ロック"), "rokku");
    assert_eq!(j.romaji("マッチ"), "matchi");
}

#[test]
fn mixed_line_keeps_latin() {
    let fixture = test_japanese();
    let j = &fixture.japanese;
    let line = "Hello 東京 2026 🎵 食べる";
    let tokyo = line.find("東京").expect("東京");
    let food = line.find("食").expect("食");
    let rubies = j.ruby(line);
    assert_eq!(rubies.len(), 2);
    assert_eq!(
        (rubies[0].from, rubies[0].to, rubies[0].reading.as_str()),
        (tokyo as u32, (tokyo + "東京".len()) as u32, "とうきょう")
    );
    assert_eq!(
        (rubies[1].from, rubies[1].to, rubies[1].reading.as_str()),
        (food as u32, (food + "食".len()) as u32, "た")
    );
    assert_eq!(j.romaji(line), "Hello tōkyō 2026 🎵 taberu");
    assert_eq!(j.reading_for_search(line), "hello tokyo 2026 🎵 taberu");
}

#[test]
fn ascii_punctuation_stays_out_of_dictionary_words() {
    // The fixture offers a cheaper compound that would pronounce the exclamation mark.
    let fixture = test_japanese();
    let j = &fixture.japanese;
    let line = "(東京!?)/食べる...";
    assert_eq!(j.romaji(line), "(tōkyō!?)/taberu...");
    assert_eq!(j.reading_for_search(line), "(tokyo!?)/taberu...");
    let ruby = j.ruby(line);
    let spans: Vec<_> = ruby
        .iter()
        .map(|r| (&line[r.from as usize..r.to as usize], r.reading.as_str()))
        .collect();
    assert_eq!(spans, [("東京", "とうきょう"), ("食", "た")]);
}

#[test]
fn search_reading() {
    let fixture = test_japanese();
    let j = &fixture.japanese;
    assert_eq!(j.reading_for_search("夜に駆ける"), "yoru ni kakeru");
    assert_eq!(j.romaji("夜に駆ける"), "yoru ni kakeru");
}

#[test]
fn kana_hepburn() {
    assert_eq!(kana_to_romaji("あいうえお"), "aiueo");
    assert_eq!(kana_to_romaji("かきくけこ"), "kakikukeko");
    assert_eq!(kana_to_romaji("しちつふじ"), "shichitsufuji");
    assert_eq!(kana_to_romaji("きゃきゅきょ"), "kyakyukyo");
    assert_eq!(kana_to_romaji("しゃしゅしょ"), "shashusho");
    assert_eq!(kana_to_romaji("ちゃちゅちょ"), "chachucho");
    assert_eq!(kana_to_romaji("じゃじゅじょ"), "jajujo");
    assert_eq!(kana_to_romaji("ティファ"), "tifa");
    assert_eq!(kana_to_romaji("ヴァイオリン"), "vaiorin");
    assert_eq!(kana_to_romaji("を"), "o");
    assert_eq!(kana_to_romaji("はな"), "hana");
    assert_eq!(kana_to_romaji("へい"), "hei");
}

#[test]
fn kana_long_vowels() {
    assert_eq!(kana_to_romaji("とうきょう"), "tōkyō");
    assert_eq!(kana_to_romaji("トウキョウ"), "tōkyō");
    assert_eq!(kana_to_romaji("コーヒー"), "kōhī");
    assert_eq!(kana_to_romaji("おおきい"), "ōkii");
    assert_eq!(kana_to_romaji("せんせい"), "sensei");
    assert_eq!(to_search("tōkyō"), "tokyo");
    assert_eq!(to_search("Tōkyō"), "tokyo");
}

#[test]
fn kana_small_tsu() {
    assert_eq!(kana_to_romaji("がっこう"), "gakkō");
    assert_eq!(kana_to_romaji("いっしょ"), "issho");
    assert_eq!(kana_to_romaji("まっちゃ"), "matcha");
    assert_eq!(kana_to_romaji("はっぴょう"), "happyō");
    assert_eq!(kana_to_romaji("ロック"), "rokku");
    assert_eq!(kana_to_romaji("マッチ"), "matchi");
}

#[test]
fn kana_n_rules() {
    assert_eq!(kana_to_romaji("しんぶん"), "shimbun");
    assert_eq!(kana_to_romaji("てんぷら"), "tempura");
    assert_eq!(kana_to_romaji("さんま"), "samma");
    assert_eq!(kana_to_romaji("しんいち"), "shin'ichi");
    assert_eq!(kana_to_romaji("こんや"), "kon'ya");
    assert_eq!(kana_to_romaji("こんにち"), "konnichi");
    assert_eq!(kana_to_romaji("ほん"), "hon");
}

#[test]
fn kana_particles() {
    assert_eq!(particle_romaji("は"), Some("wa"));
    assert_eq!(particle_romaji("へ"), Some("e"));
    assert_eq!(particle_romaji("を"), Some("o"));
    assert_eq!(particle_romaji("が"), None);
    assert_eq!(romanize_kana("は", true), "wa");
    assert_eq!(romanize_kana("へ", true), "e");
    assert_eq!(romanize_kana("を", true), "o");
    assert_eq!(romanize_kana("は", false), "ha");
    assert_eq!(romanize_kana("へ", false), "he");
}

#[test]
fn reading_alignment() {
    let spans = align_reading("食べる", "たべる");
    assert_eq!(spans.len(), 1);
    assert_eq!((spans[0].from, spans[0].to, spans[0].reading.as_str()), (0, 3, "た"));
    let spans = align_reading("食べる", "タベル");
    assert_eq!(spans.len(), 1);
    assert_eq!((spans[0].from, spans[0].to, spans[0].reading.as_str()), (0, 3, "た"));
    let spans = align_reading("今日", "きょう");
    assert_eq!(spans.len(), 1);
    assert_eq!(
        (spans[0].from, spans[0].to, spans[0].reading.as_str()),
        (0, 6, "きょう")
    );
    let spans = align_reading("お腹", "おなか");
    assert_eq!(spans.len(), 1);
    assert_eq!((spans[0].from, spans[0].to, spans[0].reading.as_str()), (3, 6, "なか"));
    let spans = align_reading("申し込む", "もうしこむ");
    assert_eq!(spans.len(), 2);
    assert_eq!((spans[0].from, spans[0].to, spans[0].reading.as_str()), (0, 3, "もう"));
    assert_eq!((spans[1].from, spans[1].to, spans[1].reading.as_str()), (6, 9, "こ"));
    assert!(align_reading("ロック", "ロック").is_empty());
    let spans = align_reading("夜に駆ける", "よるにかける");
    assert_eq!(spans.len(), 2);
    assert_eq!((spans[0].from, spans[0].to, spans[0].reading.as_str()), (0, 3, "よる"));
    assert_eq!((spans[1].from, spans[1].to, spans[1].reading.as_str()), (6, 9, "か"));
}

#[test]
fn song_text_gets_its_readings() {
    use au_contracts::library::Readings as _;
    use au_contracts::lyrics::{LyricLine, LyricsDoc, LyricsOrigin, SyncLevel, Voice};

    let line = |text: &str| LyricLine {
        start_ms: 0,
        end_ms: 1_000,
        text: text.to_owned(),
        words: Vec::new(),
        voice: Voice::default(),
        ruby: Vec::new(),
        romanized: None,
        translation: None,
    };
    let doc = |lang: Option<&str>, lines: Vec<LyricLine>| LyricsDoc {
        origin: LyricsOrigin::Lrclib,
        sync: SyncLevel::Line,
        lang: lang.map(str::to_owned),
        lines,
        credits: Vec::new(),
    };
    let fixture = test_japanese();
    let j = &fixture.japanese;

    let mut kana = line("わたしは");
    au_lyrics::ja::annotate_kana(&mut kana);
    assert_eq!(kana.romanized.as_deref(), Some("watashi wa"));
    let mut punctuated = line("(わたしは!?)");
    au_lyrics::ja::annotate_kana(&mut punctuated);
    assert_eq!(punctuated.romanized.as_deref(), Some("(watashi wa!?)"));
    let mut leaf = line("葉");
    leaf.ruby.push(au_contracts::lyrics::Ruby {
        from: 0,
        to: 3,
        reading: "は".into(),
    });
    au_lyrics::ja::annotate_kana(&mut leaf);
    assert_eq!(leaf.romanized.as_deref(), Some("ha"));
    leaf.romanized = None;
    j.annotate_line(&mut leaf);
    assert_eq!(leaf.romanized.as_deref(), Some("ha"));
    let mut supplied = line("彼方 東京");
    supplied.ruby.push(au_contracts::lyrics::Ruby {
        from: 0,
        to: 6,
        reading: "あちら".into(),
    });
    j.annotate_line(&mut supplied);
    assert_eq!(supplied.romanized.as_deref(), Some("achira tōkyō"));
    assert_eq!(supplied.ruby[0].reading, "あちら");
    assert_eq!(supplied.ruby[1].from, 7);

    let mut song = doc(None, vec![line("本を食べる"), line("oh yeah"), line("東京")]);
    song.lines[0].romanized = Some("  ".into());
    song.lines[2].romanized = Some("from the file".to_owned());
    j.annotate(&mut song);
    assert_eq!(song.lines[0].romanized.as_deref(), Some("hon o taberu"));
    assert_eq!(song.lines[0].ruby.len(), 2);
    assert_eq!(song.lines[1], line("oh yeah"));
    assert_eq!(song.lines[2].romanized.as_deref(), Some("from the file"));

    for (lang, text) in [(Some("zh"), "東京"), (None, "東京")] {
        let mut chinese = doc(lang, vec![line(text)]);
        j.annotate(&mut chinese);
        assert_eq!(chinese.lines, [line(text)], "{lang:?}");
    }
    let mut said = doc(Some("ja-JP"), vec![line("東京")]);
    j.annotate(&mut said);
    assert_eq!(said.lines[0].ruby.len(), 1);
}

#[test]
fn uncommon_words_keep_offsets_and_inflections() {
    let fixture = test_japanese();
    let j = &fixture.japanese;
    for (word, expected) in [
        ("此方", "kochira"),
        ("此れ", "kore"),
        ("遙か", "haruka"),
        ("倖せ", "shiawase"),
        ("嗤う", "warau"),
        ("所謂", "iwayuru"),
        ("或る", "aru"),
        ("兎に角", "tonikaku"),
        ("其方", "sochira"),
        ("其処", "soko"),
        ("此奴", "koitsu"),
        ("檸檬", "remon"),
        ("嗤えば", "waraeba"),
        ("彷徨わず", "samayowazu"),
        ("貴女", "anata"),
        ("彷徨う", "samayō"),
        ("彷徨って", "samayotte"),
        ("彷徨わない", "samayowanai"),
        ("彷徨いた", "urotsuita"),
        ("彼方", "kanata"),
    ] {
        assert_eq!(j.romaji(word), expected, "{word}");
    }
    assert_eq!(j.romaji("彼方へ此方へ"), "achira e kochira e");
    let ruby = j.ruby("此方へ遙か");
    assert_eq!((ruby[1].from, ruby[1].to, ruby[1].reading.as_str()), (9, 12, "はる"));
}

#[test]
fn sudachi_reads_the_right_columns_and_distinguishes_particles() {
    let input = temp_dir("sudachi-in");
    let output = temp_dir("sudachi-out");
    write_source(&input.0);
    let mut lex = String::new();
    for (surface, class, kind, reading) in [
        ("車", "名詞", "普通名詞", "クルマ"),
        ("で", "助詞", "格助詞", "デ"),
        ("泣い", "動詞", "一般", "ナイ"),
        ("けど", "助詞", "接続助詞", "ケド"),
        ("来", "動詞", "非自立可能", "キ"),
        ("た", "助動詞", "*", "タ"),
        ("歩い", "動詞", "一般", "アルイ"),
        ("て", "助詞", "接続助詞", "テ"),
        ("いる", "動詞", "非自立可能", "イル"),
        ("明日", "名詞", "普通名詞", "アス"),
        ("私", "代名詞", "*", "ワタクシ"),
        ("は", "助詞", "係助詞", "ハ"),
        ("何", "代名詞", "*", "ナン"),
        ("身体", "名詞", "普通名詞", "シンタイ"),
        ("灯火", "名詞", "普通名詞", "トウカ"),
        ("欠片", "名詞", "普通名詞", "ケッペン"),
        ("鏡", "接尾辞", "名詞的", "キョウ"),
        ("瞬く", "動詞", "一般", "シバタタク"),
        ("集い", "動詞", "一般", "スダイ"),
    ] {
        lex.push_str(&format!(
            "{surface},0,0,100,{surface},{class},{kind},*,*,*,*,{reading},{surface}\n"
        ));
    }
    fs::write(input.0.join("lex.csv"), lex).unwrap();
    let metadata = Metadata {
        name: "sudachidict".into(),
        ..Metadata::default()
    };
    DictionaryBuilder::new(metadata)
        .build_dictionary(&input.0, &output.0)
        .unwrap();
    let j = Japanese::load(DictSource::Directory(output.0.clone())).unwrap();
    for (text, expected) in [
        ("車で来た", "kuruma de kita"),
        ("泣いたけど来た", "naitakedo kita"),
        ("歩いている", "aruiteiru"),
        ("私は何", "watashi wa nani"),
        ("何で", "nan de"),
        ("明日", "ashita"),
        ("身体", "karada"),
        ("灯火", "tomoshibi"),
        ("欠片", "kakera"),
        ("鏡", "kagami"),
        ("瞬く", "matataku"),
        ("集い", "tsudoi"),
    ] {
        assert_eq!(j.romaji(text), expected, "{text}");
    }
}
