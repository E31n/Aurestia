//! A shareable list contains display metadata only. File export can include private paths.

use au_contracts::engine::{EngineApi, NoticeLevel, Query, QueryResult};
use au_contracts::ids::PlaylistId;
use au_ui_kit::UiCx;
use gpui_kit::{App, ClipboardItem, Window};

use super::logic::PAGE_SIZE;

pub(super) fn copy(ui: &UiCx, id: PlaylistId, count: u32, window: &mut Window, cx: &mut App) {
    let ui = ui.clone();
    window
        .spawn(cx, async move |cx| {
            let text = track_list(ui.engine.as_ref(), id, count).await;
            let _ = cx.update(|window, cx| {
                let (level, key) = if let Some(text) = text {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    (NoticeLevel::Success, "playlists.share-copied")
                } else {
                    (NoticeLevel::Error, "playlists.share-failed")
                };
                super::common::say(&ui, level, key, window, cx);
            });
        })
        .detach();
}

async fn track_list(engine: &dyn EngineApi, id: PlaylistId, count: u32) -> Option<String> {
    let revision = engine.slices().library.borrow().revision;
    let mut lines = Vec::new();
    while lines.len() < count as usize {
        let offset = lines.len() as u32;
        let query = Query::PlaylistItems {
            id,
            offset,
            limit: PAGE_SIZE,
        };
        let Ok(QueryResult::Tracks(page)) = engine.query(query).await else {
            return None;
        };
        if page.total != count || page.offset != offset || page.items.len() != (count - offset).min(PAGE_SIZE) as usize
        {
            return None;
        }
        for track in page.items {
            if private_metadata(&track.title) || track.artists.iter().any(|a| private_metadata(&a.name)) {
                return None;
            }
            let artists = track
                .artists
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let line = if artists.is_empty() {
                track.title
            } else {
                format!("{artists} - {}", track.title)
            };
            lines.push(line.replace(['\r', '\n'], " "));
        }
    }
    (engine.slices().library.borrow().revision == revision && !lines.is_empty()).then(|| lines.join("\n"))
}

// Providers can fall back to a file path or a signed URL when tags are missing.
fn private_metadata(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    lower.contains('\\')
        || lower.starts_with('/')
        || lower.contains(":/")
        || lower.contains(" /") && !lower.contains(" / ")
        || lower.contains("../")
        || lower.contains("~/")
        || lower.matches('/').count() > 1
        || lower.rsplit_once('/').is_some_and(|(_, file)| file.contains('.'))
        || lower.contains("token=")
        || lower.contains("api_key=")
        || lower.contains("apikey=")
        || lower.contains("password=")
        || lower.contains("bearer ")
}
