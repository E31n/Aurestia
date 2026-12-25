# 08 · Lyrics

```rust
pub struct LyricsDoc { pub origin: LyricsOrigin, pub sync: SyncLevel, pub lang: Option<String>, pub lines: Vec<LyricLine>, pub credits: Vec<String> }
pub enum SyncLevel { None, Line, Word }
pub enum LyricsOrigin { Embedded, Sidecar, Server { source: SourceId }, Lrclib, User }
pub struct LyricLine { pub start_ms: u32, pub end_ms: u32, pub text: String, pub words: Vec<LyricWord>, pub voice: Voice, pub ruby: Vec<Ruby>, pub romanized: Option<String>, pub translation: Option<String> }
pub struct LyricWord { pub start_ms: u32, pub end_ms: u32, pub from: u32, pub to: u32 }      // byte range into `text`, half-open
pub struct Ruby { pub from: u32, pub to: u32, pub reading: String }                            // byte range into `text`
pub enum Voice { Main, Second, Background }
pub struct RawLyrics { pub format: LyricsFormat, pub lang: Option<String>, pub body: String, pub layer: LyricsLayer }
pub enum LyricsFormat { Plain, Lrc, EnhancedLrc, Ttml, LyricsFile, Structured }    pub enum LyricsLayer { Main, Translation, Reading }
pub struct LyricsChoice { pub key: String /* names it for `LyricsIntent::Select`, whatever the order */, pub origin: LyricsOrigin, pub sync: SyncLevel, pub lang: Option<String>, pub found_as: Option<String> /* artist and title of a search hit */ }
pub enum LyricsState { None, Loading, Ready, NotFound, Instrumental }
pub struct LyricLayers { pub reading: bool, pub romanized: bool, pub translation: bool }
pub struct Cursor { pub line: Option<u32>, pub word: Option<u32>, pub word_progress: f32 }
```

- Byte offsets always sit on character boundaries. OpenSubsonic's `byteEnd` is inclusive; convert it.
- Lines are sorted by `start_ms`. A missing end is the next line's start, capped at start + 10 s.

## Choosing lyrics

1. Embedded tags → 2. sidecar (`.ttml`, `.lrc`, `.txt`) → 3. the track's server → 4. lrclib.net (only when `lyrics.online`).
2. A higher sync level from a later step replaces a lower one from an earlier step: word beats line beats none. The user's manual choice always wins and is remembered.
3. Results are cached, including "not found" (retry after 14 days).

## lrclib.net (checked 2026-12-24)

- `GET /api/get?artist_name=&track_name=&album_name=&duration=`. Fields: `plainLyrics`, `syncedLyrics` (LRC), `hasWordSync`, `lyricsfile` (YAML 1.0: `lines[].{text,start_ms,end_ms,words[]}`), `instrumental`.
- Prefer `lyricsfile` when `hasWordSync` is true.
- Lines of another version: when a title says slowed, sped up, nightcore or the like, the plain title is searched too. Lines with the times of a version of another length keep only their words, and so do lines that go on after the song has ended.
- A song somebody listens to and that has no lyrics is looked up once in Apple's catalogue (`itunes.apple.com`): the same recording may have another title in Japan, Korea, Taiwan or Hong Kong, and lyrics are filed under that one. Only for these genres, never while the library is read in the background, and off together with `lyrics.online`.
- It asks clients to name themselves: `User-Agent: Aurestia/<version>`, in the browser, where that is not possible, the header `Lrclib-Client` with the same text. A homepage is added once the project has a public one.
- On 404, one `GET /api/search` and accept a hit only when title and artist match after normalisation and duration differs by at most 2 s.

## Readings

- Japanese: `lindera` with IPADIC for furigana (`ruby`, kanji only) and Hepburn `romanized`. The dictionary is large, so it is a separate download on web and Android, and embedded on desktop.
- Chinese: `pinyin` with tone marks. Korean: Revised Romanization, computed from jamo.
- A line containing kana is Japanese even when it also has kanji. A line of only Han characters uses the song's majority language.

## Translation

- Only when the user asks, or when they turned on "always translate". Never in the background by default.
- Order: translation layer from the server → lrclib entry in the target language → the configured translation service. Cache per track and language.
