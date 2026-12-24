+++
id = "LYR-06"
title = "Translation"
milestone = "M3"
size = "S"
role = "developer"
review = "standard"
gate = "none"
depends = ["LYR-03"]
resources = ["crates/au-lyrics/src/translate/", "crates/au-lyrics/tests/translate.rs"]
requirements = ["R-LYR-05"]
+++

# LYR-06 · Translation

**Goal:** English under each line when the user asks, once per song.

**Read:** [08-lyrics](../contracts/08-lyrics.md), [risks](../risks.md)

## Interfaces

`trait Translator { fn translate(&self, lines: &[String], from: Option<&str>, to: &str) -> BoxFut<Result<Vec<String>, CoreError>>; }`, `MyMemory`, and `LibreTranslate` with the user's own address.

## Tests first

- `free_sources_first`: a translation layer or an lrclib entry in the target language is used without calling a service.
- `line_count_always_matches`; repeated lines are sent once.
- `cached_forever_per_language`.
- `daily_limit_is_explained` and not retried until tomorrow.
- `never_without_asking`: nothing is sent while the setting is off and the button was not pressed.

## Build

- Settings: `lyrics.translate_service`, `lyrics.translate_to`, `lyrics.translate_always`. Which service is the default is the owner's choice (see risks). Until then, MyMemory only when the button is pressed.

## Verify

```sh
cargo test -p au-lyrics --locked --test translate
```

## Done when

- Works with fixtures.
