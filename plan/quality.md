# Quality

## Budgets

Measured by REL-04 on the owner's PC (Core Ultra 5 225H, Arc 130T, Windows 11), release build, 50 000 tracks. These are proposed targets; REL-04 records the first real numbers and the owner confirms or changes them.

| What | Budget |
|---|---|
| Search: index lookup / full fuzzy result | p95 5 ms / 16 ms |
| Start to usable window | 1.0 s |
| Click play to sound: local / server | 100 ms / 700 ms + one round trip |
| Seek: local or buffered / not buffered | 80 ms / 500 ms + one round trip |
| Gapless FLAC join | 0 samples inserted or lost |
| Lobby frame time, 1080p, everything moving | 8 ms CPU, 60 fps |
| Memory, playing with the lobby open | 350 MB |
| CPU: playing, window hidden | 1.5 % |
| CPU: paused, window hidden | 0.2 % |
| First scan of 10 000 local files (SSD) | 60 s |
| Web: compressed download / first usable screen on 20 Mbit/s | 12 MB / 6 s |

## Tests

| Kind | Where | Runs |
|---|---|---|
| Unit and property | Next to the code | Every task |
| Integration | `crates/*/tests/<module>.rs`, one file per task | Every task |
| Golden: projection, themes, widgets, lyrics | `plan/contracts/golden/`, `crates/*/tests/golden/` | Every task that touches them |
| UI | `#[gpui::test]` with `FakeEngine`, headless pictures | UI tasks |
| Android | JUnit + Compose tests, `FakeCore` | AND tasks |
| Real servers | Navidrome and Jellyfin containers (REL-03) | Nightly |
| Performance | `tools/perf` (REL-04) | Weekly and at milestones |

- Test audio is synthesised (sines, clicks, silence). A gapless test cuts one continuous sine into files and checks the joined output against the original.
- No test touches the internet. Server replies are recorded fixtures with invented names.

## CI

- Every pull request and push to `critical` (Linux): format, clippy, tests of changed crates, layer check, `plan.py check`, `cargo deny`, and a WASM type check of the shared crates.
- Nightly: Windows and macOS builds, Android build and unit tests, real-server tests, web bundle size.
- Private repositories have a limited number of free Actions minutes, and macOS and Windows minutes cost more than Linux ones `[verify]`. That is why the heavy jobs are nightly.

## Milestone gates

| M | Finished when | Owner checks |
|---|---|---|
| M0 | Workspace builds on Windows and for WASM; contracts merged; all spikes reported; lobby mockup approved | The look; web yes or no (SPK-02) |
| M1 | On Windows: add a folder, browse, search, play gaplessly, restart and continue where it stopped, use media keys | Use it for a day |
| M2 | Navidrome and Jellyfin play on desktop and in the browser. On the desktop, likes, playlists, downloads and scrobbles survive going offline | Connect your own server |
| M3 | Lobby, skins, art links, editor, widgets, lyrics, visualisers, mixes, bookmarks and statistics on desktop and web. **First public release** | Build your own lobby |
| M4 | Android app with the same library, lyrics and lobby | Use it on your phone |
| M5 | Sound, smart playlists, Vibe Radio, practice tools | Listen |
| M6 | Handoff, rooms, casting, command line | Two devices |
| M7 | Automix, video canvas, Android Auto | Listen to ten transitions |

## What usually breaks

The brief implies these but does not spell them out. Each has a named test.

| Situation | What a person expects | Test |
|---|---|---|
| Server drops out in the middle of a song | Plays what is buffered, pauses with a message, continues when it is back | AUD-04 `stall_then_resume`, ENG-05 `offline_mid_track_pauses_then_recovers` |
| Headphones unplugged | Music pauses. It never jumps to loudspeakers | ENG-05 `output_lost_pauses` |
| Files with missing or broken tags, emoji names, very long Windows paths | They still show up, named after the file | SRC-02 `broken_tags_fall_back_to_filename`, SRC-03 `long_and_unicode_paths` |
| The same song from three sources, plus a live version | One entry for the song, a separate one for the live version | LIB-08 `live_never_merges_with_studio` |
| A pasted art link is dead, huge, or a web page; or the first start is offline | Fallback art and a clear reason. Never an empty lobby | SRC-13 `bad_links_fall_back`, HOM-11 `never_blank` |
