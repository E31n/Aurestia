# Design language

Two moods share one set of tokens: the **lobby** is a stage, the **app** is a tool.

| | Lobby | App (library, settings, search) |
|---|---|---|
| Feels like | A game's home screen: bold, layered, alive | T3 Code: quiet, dense, quick |
| Type | Condensed display from the skin | One neutral UI face |
| Colour | Skin plus album accent | Neutral surfaces, accent only for state |
| Motion | Entrance, parallax, beat | Under 180 ms, or none |

## References

- **Arknights home screen:** the model for *how much* people can change: scene, character, whole themes. We also like its composition: a character, one big tile, one coloured row, small status chips. We do not copy its tilted look (ADR-21). Its logos, names, icons, fonts and artwork are not ours and never enter this repository.
- **T3 Code (MIT):** semantic tokens, compact geometry, palette-first navigation, themes from a small palette with the rest derived, custom themes that can always be undone, indicators that do not repaint every frame.
- **sympHH (GPL-3.0):** focus layout, furigana above and translation below, a ring visualiser around the cover, bar smoothing with a longer bass window.

## Tokens

- Colour tokens: [10-ui](../contracts/10-ui.md#theme-tokens). Seeded from the album cover with `material-colors`, or from a fixed accent.
- Brand accent until there is a logo: `#E9B44C` (gold) on `#0F1117`. Used when nothing plays.
- Spacing: 4, 8, 12, 16, 24, 32. Radius: 8 controls, 12 cards, 16 sheets. Skins may override radius inside the lobby only.
- Type sizes: 12, 13, 14, 16, 20, 28, 40. Numbers are tabular.
- UI face: Inter. Lobby faces come from the skin. Every font is openly licensed. CJK uses system fonts on desktop and Android; the web loads a CJK pack on first need.

## Motion

- Springs only: `Snappy`, `Smooth`, `Soft`. One idea per transition.
- Lobby entrance: blocks slide 6 units from their edge, tiles follow 35 ms apart, 420 ms in total. Coming back from another page: 160 ms, no stagger.
- Beat pulse: accent bars and gauges only, at most 6 % size and 12 % brightness, driven by the low band.
- Reduced motion: no parallax, no beat, no entrance; fades of 120 ms.
- Hidden window or paused music: nothing moves.

## Voice

- Short and plain. "Can't reach Navidrome. Playing from cache." Not "An error occurred".
- Say what happened, then what the person can do.
