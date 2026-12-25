# Design language

Two moods share one set of tokens: the **lobby** is a stage, the **app** is a tool.

| | Lobby | App (library, page of the current song, settings, search) |
|---|---|---|
| Feels like | A game's home screen: bold, dense, alive | T3 Code: quiet, dense, quick |
| Type | Condensed display from the skin | One neutral UI face |
| Colour | Skin plus album accent | Neutral surfaces with one accent, or Material You from the cover (ADR-63); frosted sheets over the blurred cover |
| Motion | Something always moves a little | Under 180 ms, or none |

## What makes the lobby alive

The owner's measure is the Arknights home screen: "see how full of life it is. I want you to create such UIs" (2026-12-24). We take the principles and invent every shape.

1. **Every tile has an emblem of its own**, from the world of sound: records, grooves, faders, pads, cables, waves. Several layers, and at least one of them moves.
2. **Ornament means something.** Ticks of a level scale, strobe dots of a platter, a row of teeth over what never ends. Small and sharp, never under text.
3. **Some things cross the edges:** the strings, a tag, the burst around the cover.
4. **One loud colour**, taken from the cover, on black, white and grey. The accent row glows from below.
5. **Numbers and pictures are real data.** They count, change and slide.
6. **Everything breathes:** particles drift through the scene, emblems turn with the beat, light walks over the tiles, the art answers a touch.
7. **The big tile is dense, the small ones are read at a glance.** Text keeps 4.5 : 1 and nothing covers it.

## References

- **Arknights home screen:** the model for *how much* people can change: scene, character, whole themes. We also like its composition: a character, one big tile, one coloured row, small status chips. We do not copy its tilted look (ADR-21). Its logos, names, icons, fonts and artwork are not ours and never enter this repository.
- **T3 Code (MIT):** semantic tokens, compact geometry, palette-first navigation, themes from a small palette with the rest derived, custom themes that can always be undone, indicators that do not repaint every frame.
- **sympHH (GPL-3.0):** focus layout, furigana above and translation below, a ring visualiser around the cover, bar smoothing with a longer bass window.

## Icons

- Filled, in one colour: the set **Solar**, style Bold (ADR-47). Never outlines next to them.
- One meaning has one icon in the whole app. The table is in [ui/README.md](../../ui/README.md#icons).
- On or off is said by the colour: accent or muted. A shape never changes for it.
- A Solar icon that nobody would understand at 16 px is replaced by one of our own in the same manner: `search` is one.
- Emblems of the lobby are no icons. They are drawn for each widget and move.

## Tokens

- Colour tokens: [10-ui](../contracts/10-ui.md#theme-tokens). Seeded from the album cover with `material-colors`, or from a fixed accent.
- Brand accent until there is a logo: `#E9B44C` (gold) on `#0F1117`. Used when nothing plays.
- Spacing: 4, 8, 12, 16, 24, 32. Radius: 8 controls, 12 cards, 16 sheets. Skins may override radius inside the lobby only.
- Type sizes: 12, 13, 14, 16, 20, 28, 40. Numbers are tabular.
- UI face: Inter. Lobby faces come from the skin. Every font is openly licensed. CJK uses system fonts on desktop and Android; the web loads a CJK pack on first need.

## Motion

- Springs only: `Snappy`, `Smooth`, `Soft`. One idea per transition.
- Lobby entrance: blocks slide 6 units from their edge, tiles follow 35 ms apart, 420 ms in total. Coming back from another page: 160 ms, no stagger.
- Beat pulse: emblems, accent bars and gauges, at most 8 % size and 12 % brightness, driven by the low band. Text never pulses.
- Idle motion: slow (a round takes 4 to 60 beats), and never two fast things next to each other.
- Reduced motion: no parallax, no beat, no idle motion, no entrance; fades of 120 ms.
- Music paused: what follows the beat comes to rest, the scene drifts on slowly. Window hidden or minimised: nothing moves.

## Voice

- Short and plain. "Can't reach Navidrome. Playing from cache." Not "An error occurred".
- Say what happened, then what the person can do.
