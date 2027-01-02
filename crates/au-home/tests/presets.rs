//! The lobbies that come with the app.
#![cfg(test)]

use std::collections::BTreeSet;

use au_contracts::home::{ArtRef, HomeDoc, Idle, Tile};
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
fn lower_left_cards_leave_room_for_the_cover_and_titles() {
    for doc in presets() {
        let landscape = &doc.layouts.landscape.tiles;
        for card in landscape.iter().filter(|tile| {
            tile.rect.x < 10.0 && tile.rect.y > 60.0 && matches!(tile.widget.as_str(), "news" | "top" | "artists")
        }) {
            let r = card.rect;
            assert!(r.w >= 34.0, "{}: {}", doc.name, card.id);
            if card.widget == "news" {
                // The medium carousel uses a 14-unit square for every cover.
                assert_eq!(card.style.pad, Some((r.h - 14.0) / 2.0), "{}", doc.name);
            }
            for other in landscape {
                let b = other.rect;
                if b.x > r.x && b.y < r.y + r.h && b.y + b.h > r.y {
                    assert!(b.x >= r.x + r.w + 1.0, "{}: {} too close", doc.name, other.id);
                }
            }
        }
    }
}

#[test]
fn favourites_and_bookmark_shortcuts_share_a_column() {
    for doc in presets() {
        let tiles = &doc.layouts.landscape.tiles;
        // Some themes put Favourites above Bookmarks, others pair one of
        // them with Stats or Sleep. Shelf mirrors the column on the right.
        let mut pair = tiles
            .iter()
            .filter(|tile| matches!(tile.widget.as_str(), "favourites" | "bookmarks" | "stats" | "sleep"))
            .collect::<Vec<_>>();
        pair.sort_by(|a, b| a.rect.y.total_cmp(&b.rect.y));
        let [upper, lower] = pair.as_slice() else {
            panic!("{}: expected two stacked shortcuts", doc.name);
        };
        assert_eq!(upper.rect.x, lower.rect.x, "{}: left edge", doc.name);
        assert_eq!(upper.rect.w, lower.rect.w, "{}: width", doc.name);
        assert!(upper.rect.y + upper.rect.h < lower.rect.y, "{}: missing gap", doc.name);
    }
}

#[test]
fn every_link_is_checked_art_with_a_fallback() {
    // Only hosts that answer quickly and never change what is behind an address.
    let check = |name: &str, url: &str| {
        assert!(
            [
                "https://assets.arkpedia.net/",
                "https://cdn.jsdelivr.net/gh/arkpedia/",
                // The official site. These file names contain a hash of the picture.
                "https://web-static.hg-cdn.com/endfield/official-v4/_next/static/media/",
            ]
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

/// A computer draws a breathing or swaying picture as eight planes over each other, thirty times a second. That is too
/// much for the large pictures of these lobbies, and it makes them soft.
#[test]
fn characters_stand_still() {
    for doc in presets() {
        assert_eq!(
            doc.hero.as_ref().expect("a character").idle,
            Idle::Still,
            "{}",
            doc.name
        );
    }
}

#[test]
fn cards_stand_upright() {
    for doc in presets() {
        assert!(tiles(&doc).all(|tile| tile.style.lean.is_none()), "{}", doc.name);
    }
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
