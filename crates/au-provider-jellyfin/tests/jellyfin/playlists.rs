//! Playlist listing and edits by entry id.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::{Arc, Mutex};

use au_contracts::error::ErrorCode;
use au_contracts::provider::{Capabilities, MediaProvider, PlaylistWrite};
use au_net::http::Method;
use serde_json::{Value, json};

use crate::support::{Answer, FakeJellyfin, TOKEN, fake_net, lock, page, token_header, token_provider};

fn items_page(entries: &[(String, String)]) -> Value {
    let items: Vec<Value> = entries
        .iter()
        .map(|(entry, item)| json!({ "Id": item.clone(), "PlaylistItemId": entry.clone() }))
        .collect();
    page(items)
}

fn mutations(fake: &FakeJellyfin) -> Vec<crate::support::Seen> {
    fake.seen()
        .into_iter()
        .filter(|seen| matches!(seen.method, Method::Post | Method::Delete))
        .collect()
}

struct EditPlaylist {
    name: String,
    entries: Vec<(String, String)>,
    version: u32,
    next_entry: u32,
}

#[test]
fn playlist_edit_uses_entry_ids() {
    let state = Arc::new(Mutex::new(EditPlaylist {
        name: "Road Trip".into(),
        entries: vec![
            ("e1".into(), "song-a".into()),
            ("e2".into(), "song-a".into()),
            ("e3".into(), "song-b".into()),
        ],
        version: 1,
        next_entry: 4,
    }));
    let handler_state = state.clone();
    let (rt, fake, net) = fake_net(move |seen| {
        let mut playlist = lock(&handler_state);
        match (seen.method, seen.path()) {
            (Method::Get, "/Items/pl-1") => Answer::json(json!({
                "Id": "pl-1",
                "Name": playlist.name.clone(),
                "Etag": format!("etag-{}", playlist.version),
                "CanDelete": true,
            })),
            (Method::Get, "/Playlists/pl-1/Items") => Answer::json(items_page(&playlist.entries)),
            (Method::Delete, "/Playlists/pl-1/Items") => {
                let ids: Vec<String> = seen
                    .query("entryIds")
                    .unwrap_or_default()
                    .split(',')
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned)
                    .collect();
                playlist.entries.retain(|(entry, _)| !ids.contains(entry));
                playlist.version += 1;
                Answer::status(204, Vec::new())
            }
            (Method::Post, "/Playlists/pl-1/Items") => {
                let ids: Vec<String> = seen
                    .query("ids")
                    .unwrap_or_default()
                    .split(',')
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned)
                    .collect();
                for item in ids {
                    let entry = format!("e{}", playlist.next_entry);
                    playlist.next_entry += 1;
                    playlist.entries.push((entry, item));
                }
                playlist.version += 1;
                Answer::status(204, Vec::new())
            }
            (Method::Post, path) if path.starts_with("/Playlists/pl-1/Items/") => {
                let rest = path.strip_prefix("/Playlists/pl-1/Items/").unwrap_or_default();
                let (entry_id, index) = rest.split_once("/Move/").unwrap_or((rest, "0"));
                let new_index: usize = index.parse().unwrap_or(0);
                if let Some(old) = playlist.entries.iter().position(|(entry, _)| entry == entry_id) {
                    let item = playlist.entries.remove(old);
                    let at = new_index.min(playlist.entries.len());
                    playlist.entries.insert(at, item);
                }
                playlist.version += 1;
                Answer::status(204, Vec::new())
            }
            _ => Answer::status(404, Vec::new()),
        }
    });
    let provider = token_provider(net, rt.clone());
    assert!(
        provider
            .capabilities()
            .contains(Capabilities::PLAYLISTS_READ | Capabilities::PLAYLISTS_WRITE)
    );

    let stale = rt
        .block_on(provider.write_playlist(&PlaylistWrite::Replace {
            key: "pl-1".into(),
            items: vec!["song-b".into(), "song-a".into()],
            base: Some("etag-0".into()),
        }))
        .expect_err("stale revision");
    assert_eq!(stale.code, ErrorCode::Conflict);
    assert!(mutations(&fake).is_empty(), "a stale edit sends no change");

    let reordered = rt
        .block_on(provider.write_playlist(&PlaylistWrite::Replace {
            key: "pl-1".into(),
            items: vec!["song-a".into(), "song-b".into(), "song-a".into()],
            base: Some("etag-1".into()),
        }))
        .expect("move between duplicates");
    assert_eq!(reordered.key, "pl-1");
    assert_eq!(reordered.name, "Road Trip");
    assert_eq!(
        reordered.items,
        vec!["song-a".to_owned(), "song-b".to_owned(), "song-a".to_owned()]
    );
    assert_eq!(reordered.revision.as_deref(), Some("etag-2"));
    assert!(reordered.writable);
    let moves: Vec<crate::support::Seen> = fake
        .seen()
        .into_iter()
        .filter(|seen| seen.path().contains("/Move/"))
        .collect();
    assert_eq!(moves.len(), 1, "one move, no remove or add");
    assert_eq!(moves[0].method, Method::Post);
    assert_eq!(moves[0].path(), "/Playlists/pl-1/Items/e3/Move/1");
    assert_eq!(
        lock(&state).entries,
        vec![
            ("e1".to_owned(), "song-a".to_owned()),
            ("e3".to_owned(), "song-b".to_owned()),
            ("e2".to_owned(), "song-a".to_owned()),
        ]
    );

    let before = fake.seen().len();
    let trimmed = rt
        .block_on(provider.write_playlist(&PlaylistWrite::Replace {
            key: "pl-1".into(),
            items: vec!["song-b".into(), "song-a".into()],
            base: Some("etag-2".into()),
        }))
        .expect("remove one duplicate");
    assert_eq!(trimmed.items, vec!["song-b".to_owned(), "song-a".to_owned()]);
    assert_eq!(trimmed.revision.as_deref(), Some("etag-4"));
    let seen_after = fake.seen();
    let calls = &seen_after[before..];
    let delete = calls
        .iter()
        .find(|seen| seen.method == Method::Delete)
        .expect("remove request");
    assert_eq!(delete.path(), "/Playlists/pl-1/Items");
    assert_eq!(delete.query("entryIds").as_deref(), Some("e2"));
    let expected_auth = token_header(TOKEN);
    assert_eq!(delete.header("authorization"), Some(expected_auth.as_str()));
    let moved = calls
        .iter()
        .find(|seen| seen.path() == "/Playlists/pl-1/Items/e3/Move/0")
        .expect("move to front");
    assert_eq!(moved.method, Method::Post);
    assert_eq!(
        lock(&state).entries,
        vec![
            ("e3".to_owned(), "song-b".to_owned()),
            ("e1".to_owned(), "song-a".to_owned()),
        ]
    );

    let before = fake.seen().len();
    let added = rt
        .block_on(provider.write_playlist(&PlaylistWrite::Replace {
            key: "pl-1".into(),
            items: vec!["song-b".into(), "song-a".into(), "song-c".into()],
            base: Some("etag-4".into()),
        }))
        .expect("append a song");
    assert_eq!(
        added.items,
        vec!["song-b".to_owned(), "song-a".to_owned(), "song-c".to_owned()]
    );
    assert_eq!(added.revision.as_deref(), Some("etag-5"));
    let seen_after = fake.seen();
    let calls = &seen_after[before..];
    let add = calls
        .iter()
        .find(|seen| seen.method == Method::Post && seen.path() == "/Playlists/pl-1/Items")
        .expect("add request");
    assert_eq!(add.query("ids").as_deref(), Some("song-c"));
    assert_eq!(add.query("userId").as_deref(), Some("user-1"));
    assert_eq!(add.header("authorization"), Some(expected_auth.as_str()));
    assert!(
        calls.iter().all(|seen| !seen.path().contains("/Move/")),
        "the appended song is already last"
    );
    assert_eq!(
        lock(&state).entries,
        vec![
            ("e3".to_owned(), "song-b".to_owned()),
            ("e1".to_owned(), "song-a".to_owned()),
            ("e4".to_owned(), "song-c".to_owned()),
        ]
    );
}

struct NewPlaylist {
    name: String,
    etag: String,
    deleted: bool,
}

#[test]
fn playlists_list_and_mutate() {
    let state = Arc::new(Mutex::new(NewPlaylist {
        name: String::new(),
        etag: String::new(),
        deleted: false,
    }));
    let handler_state = state.clone();
    let (rt, fake, net) = fake_net(move |seen| {
        if seen.method == Method::Get && seen.path() == "/Items" {
            return Answer::json(page(vec![
                json!({ "Id": "pl-own", "Name": "Road Trip", "Etag": "etag-own", "CanDelete": true }),
                json!({ "Id": "pl-shared", "Name": "Shared Mix", "Etag": "etag-shared", "CanDelete": false }),
            ]));
        }
        match (seen.method, seen.path()) {
            (Method::Get, "/Playlists/pl-own/Items") => Answer::json(items_page(&[
                ("e1".into(), "song-a".into()),
                ("e2".into(), "song-b".into()),
            ])),
            (Method::Get, "/Playlists/pl-shared/Items") => Answer::json(items_page(&[("e3".into(), "song-c".into())])),
            (Method::Get, "/Playlists/pl-shared") => Answer::json(json!({
                "Shares": [{ "UserId": "user-1", "CanEdit": false }],
            })),
            (Method::Post, "/Playlists") => {
                let body = seen.json_body();
                let mut created = lock(&handler_state);
                created.name = body["Name"].as_str().unwrap_or("").to_owned();
                created.etag = "etag-new".into();
                Answer::json(json!({ "Id": "pl-new" }))
            }
            (Method::Get, "/Items/pl-new") => {
                let created = lock(&handler_state);
                if created.deleted {
                    Answer::status(404, Vec::new())
                } else {
                    Answer::json(json!({
                        "Id": "pl-new",
                        "Name": created.name.clone(),
                        "Etag": created.etag.clone(),
                        "CanDelete": true,
                    }))
                }
            }
            (Method::Get, "/Playlists/pl-new/Items") => Answer::json(items_page(&[("en1".into(), "song-a".into())])),
            (Method::Post, "/Playlists/pl-new") => {
                let body = seen.json_body();
                let mut created = lock(&handler_state);
                if let Some(name) = body["Name"].as_str() {
                    created.name = name.to_owned();
                }
                created.etag = "etag-renamed".into();
                Answer::status(204, Vec::new())
            }
            (Method::Delete, "/Items/pl-new") => {
                let mut created = lock(&handler_state);
                created.deleted = true;
                Answer::status(204, Vec::new())
            }
            _ => Answer::status(404, Vec::new()),
        }
    });
    let provider = token_provider(net, rt.clone());

    let rows = rt.block_on(provider.playlists()).expect("list playlists");
    assert_eq!(rows.len(), 2);
    let own = rows.iter().find(|row| row.key == "pl-own").expect("own playlist");
    assert_eq!(own.name, "Road Trip");
    assert_eq!(own.items, vec!["song-a".to_owned(), "song-b".to_owned()]);
    assert_eq!(own.revision.as_deref(), Some("etag-own"));
    assert!(own.writable);
    let shared = rows.iter().find(|row| row.key == "pl-shared").expect("shared playlist");
    assert_eq!(shared.name, "Shared Mix");
    assert_eq!(shared.items, vec!["song-c".to_owned()]);
    assert_eq!(shared.revision.as_deref(), Some("etag-shared"));
    assert!(!shared.writable);
    let seen = fake.seen();
    let expected_auth = token_header(TOKEN);
    let list = seen
        .iter()
        .find(|request| request.path() == "/Items")
        .expect("list request");
    assert_eq!(list.method, Method::Get);
    assert_eq!(list.query("userId").as_deref(), Some("user-1"));
    assert_eq!(list.query("recursive").as_deref(), Some("true"));
    assert_eq!(list.query("includeItemTypes").as_deref(), Some("Playlist"));
    assert_eq!(list.query("limit").as_deref(), Some("500"));
    let fields = list.query("fields").expect("fields");
    assert!(fields.split(',').any(|field| field == "Etag"));
    assert!(fields.split(',').any(|field| field == "CanDelete"));
    assert_eq!(list.header("authorization"), Some(expected_auth.as_str()));
    assert!(seen.iter().any(|request| request.path() == "/Playlists/pl-shared"));
    assert!(
        seen.iter().all(|request| request.path() != "/Playlists/pl-own"),
        "an owner playlist needs no share lookup"
    );
    let entries = seen
        .iter()
        .find(|request| request.path() == "/Playlists/pl-own/Items")
        .expect("playlist items request");
    assert_eq!(entries.query("userId").as_deref(), Some("user-1"));
    assert_eq!(entries.query("enableImages").as_deref(), Some("false"));
    assert_eq!(entries.query("enableUserData").as_deref(), Some("false"));

    let created = rt
        .block_on(provider.write_playlist(&PlaylistWrite::Create {
            name: "Fresh".into(),
            items: vec!["song-a".into()],
        }))
        .expect("create playlist");
    assert_eq!(created.key, "pl-new");
    assert_eq!(created.name, "Fresh");
    assert_eq!(created.items, vec!["song-a".to_owned()]);
    assert_eq!(created.revision.as_deref(), Some("etag-new"));
    assert!(created.writable);
    let create = fake
        .seen()
        .into_iter()
        .find(|request| request.method == Method::Post && request.path() == "/Playlists")
        .expect("create request");
    let body = create.json_body();
    assert_eq!(body["Name"].as_str(), Some("Fresh"));
    assert_eq!(body["Ids"], json!(["song-a"]));
    assert_eq!(body["UserId"].as_str(), Some("user-1"));
    assert_eq!(body["MediaType"].as_str(), Some("Audio"));
    assert_eq!(create.header("authorization"), Some(expected_auth.as_str()));

    let before = fake.seen().len();
    let stale = rt
        .block_on(provider.write_playlist(&PlaylistWrite::Rename {
            key: "pl-new".into(),
            name: "Renamed".into(),
            base: Some("etag-wrong".into()),
        }))
        .expect_err("stale rename");
    assert_eq!(stale.code, ErrorCode::Conflict);
    assert!(
        fake.seen()[before..]
            .iter()
            .all(|request| request.method == Method::Get),
        "a stale rename sends no update"
    );
    let renamed = rt
        .block_on(provider.write_playlist(&PlaylistWrite::Rename {
            key: "pl-new".into(),
            name: "Renamed".into(),
            base: Some("etag-new".into()),
        }))
        .expect("rename");
    assert_eq!(renamed.key, "pl-new");
    assert_eq!(renamed.name, "Renamed");
    assert_eq!(renamed.items, vec!["song-a".to_owned()]);
    assert_eq!(renamed.revision.as_deref(), Some("etag-renamed"));
    let rename = fake
        .seen()
        .into_iter()
        .rfind(|request| request.method == Method::Post && request.path() == "/Playlists/pl-new")
        .expect("rename request");
    assert_eq!(rename.json_body()["Name"].as_str(), Some("Renamed"));
    assert_eq!(rename.header("authorization"), Some(expected_auth.as_str()));

    let before = fake.seen().len();
    let stale = rt
        .block_on(provider.write_playlist(&PlaylistWrite::Delete {
            key: "pl-new".into(),
            base: Some("etag-new".into()),
        }))
        .expect_err("stale delete");
    assert_eq!(stale.code, ErrorCode::Conflict);
    assert!(
        fake.seen()[before..]
            .iter()
            .all(|request| request.method == Method::Get)
    );

    let deleted = rt
        .block_on(provider.write_playlist(&PlaylistWrite::Delete {
            key: "pl-new".into(),
            base: Some("etag-renamed".into()),
        }))
        .expect("delete");
    assert_eq!(deleted.key, "pl-new");
    assert_eq!(deleted.name, "Renamed");
    assert!(deleted.items.is_empty());
    assert!(deleted.revision.is_none());
    assert!(!deleted.writable);
    let delete = fake
        .seen()
        .into_iter()
        .rfind(|request| request.method == Method::Delete && request.path() == "/Items/pl-new")
        .expect("delete request");
    assert_eq!(delete.header("authorization"), Some(expected_auth.as_str()));
    assert!(lock(&state).deleted);
}
