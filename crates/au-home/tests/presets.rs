//! The lobbies that come with the app.
#![cfg(test)]

use std::collections::BTreeSet;

use au_contracts::home::{ArtRef, HomeDoc, Tile};
use au_home::doc::validate;
use au_home::presets::{builtin_presets, edition};

fn presets() -> Vec<HomeDoc> {
    builtin_presets().expect("readable lobbies")
}

fn tiles(doc: &HomeDoc) -> impl Iterator<Item = &Tile> {
    doc.layouts.landscape.tiles.iter().chain(&doc.layouts.portrait.tiles)
}

#[test]
fn presets_are_valid_without_fixes() {
    let docs = presets();
    let ids: BTreeSet<_> = docs.iter().map(|doc| doc.id.as_str()).collect();
    assert_eq!(ids.len(), docs.len(), "every lobby has its own id");
    for doc in &docs {
        assert!(
            validate(doc).notes.is_empty(),
            "{}: {:?}",
            doc.name,
            validate(doc).notes
        );
        for (layout, w, h) in [
            (&doc.layouts.landscape, 160.0, 90.0),
            (&doc.layouts.portrait, 90.0, 160.0),
        ] {
            assert!(!layout.tiles.is_empty(), "{} has both orientations", doc.name);
            for tile in &layout.tiles {
                let r = tile.rect;
                assert!(
                    r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= w && r.y + r.h <= h,
                    "{}: {} leaves the canvas",
                    doc.name,
                    tile.id
                );
            }
        }
    }
}

#[test]
fn every_link_is_checked_art_with_a_fallback() {
    // Only hosts that answer quickly and never change what is behind an address.
    let check = |name: &str, url: &str| {
        assert!(
            ["https://assets.arkpedia.net/", "https://cdn.jsdelivr.net/gh/arkpedia/"]
                .iter()
                .any(|host| url.starts_with(host)),
            "{name}: {url}"
        );
    };
    for doc in presets() {
        match &doc.scene.art {
            ArtRef::Cover => {}
            ArtRef::Link { url, fallback } => {
                check(&doc.name, url);
                assert_eq!(fallback, "dawn-relay");
            }
            other => panic!("{}: {other:?}", doc.name),
        }
        let hero = doc.hero.as_ref().expect("a character");
        match &hero.art {
            ArtRef::Link { url, fallback } => {
                check(&doc.name, url);
                assert_eq!(fallback, "muse-01");
            }
            other => panic!("{}: {other:?}", doc.name),
        }
    }
}

#[test]
fn tiles_do_not_cover_each_other() {
    for doc in presets() {
        for layout in [&doc.layouts.landscape, &doc.layouts.portrait] {
            for (i, a) in layout.tiles.iter().enumerate() {
                for b in &layout.tiles[i + 1..] {
                    // What has no box of its own may lie behind something.
                    if [a, b]
                        .iter()
                        .any(|t| ["visualizer", "clock", "ring"].contains(&t.widget.as_str()))
                    {
                        continue;
                    }
                    let (a, b, names) = (a.rect, b.rect, (&a.id, &b.id));
                    let apart = a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
                    assert!(apart, "{}: {names:?}", doc.name);
                }
            }
        }
    }
}

/// The corners of a card, clockwise from the top left.
fn card(tile: &Tile) -> [(f32, f32); 4] {
    let r = tile.rect;
    let lean = tile.style.lean.unwrap_or_default();
    let at = [(r.x, r.y), (r.x + r.w, r.y), (r.x + r.w, r.y + r.h), (r.x, r.y + r.h)];
    std::array::from_fn(|i| (at[i].0 + lean[i].x, at[i].1 + lean[i].y))
}

/// Convex shapes are apart exactly when all of one lies beyond an edge of the other.
fn apart(a: &[(f32, f32); 4], b: &[(f32, f32); 4]) -> bool {
    [(a, b), (b, a)].into_iter().any(|(a, b)| {
        (0..4).any(|i| {
            let (p, q) = (a[i], a[(i + 1) % 4]);
            b.iter()
                .all(|c| (q.0 - p.0) * (c.1 - p.1) - (q.1 - p.1) * (c.0 - p.0) <= 0.01)
        })
    })
}

#[test]
fn leaning_cards_do_not_touch() {
    let mut leaning = 0;
    for doc in presets() {
        for layout in [&doc.layouts.landscape, &doc.layouts.portrait] {
            let cards: Vec<_> = layout
                .tiles
                .iter()
                .filter(|tile| tile.style.lean.is_some())
                .map(|tile| (&tile.id, card(tile)))
                .collect();
            leaning += cards.len();
            for (i, (name, a)) in cards.iter().enumerate() {
                for (other, b) in &cards[i + 1..] {
                    assert!(apart(a, b), "{}: {name} and {other}", doc.name);
                }
            }
        }
    }
    assert!(leaning > 0, "some lobbies are walls of leaning cards");
}

#[test]
fn no_lobby_shows_lyrics_or_a_greeting() {
    for doc in presets() {
        assert!(tiles(&doc).all(|tile| !["lyrics", "greeting"].contains(&tile.widget.as_str())));
        assert!(
            tiles(&doc).any(|tile| tile.widget == "hud-actions"),
            "a way to the settings"
        );
        assert!(tiles(&doc).any(|tile| tile.widget == "now-playing"));
    }
    assert_eq!(edition().len(), 16);
}
