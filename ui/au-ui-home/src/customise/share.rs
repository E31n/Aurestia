//! Exporting a saved lobby with everything it shows through the engine and the platform save dialog.

#[cfg(not(target_family = "wasm"))]
mod native {
    use std::path::PathBuf;
    use std::sync::Arc;

    use au_contracts::engine::{EngineApi, Query, QueryResult};
    use au_contracts::ids::PresetId;
    use au_ui_kit::t;
    use gpui_kit::{Context, Task};

    use super::super::Lobbies;

    pub(in crate::customise) fn start(
        engine: Arc<dyn EngineApi>,
        preset: PresetId,
        name: String,
        cx: &mut Context<Lobbies>,
    ) -> Task<()> {
        let suggested = format!("{}.{}", file_stem(&name), au_home::pack::EXTENSION);
        let directory = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        cx.spawn(async move |view, cx| {
            let bytes = match engine.query(Query::ExportPack { preset }).await {
                Ok(QueryResult::Bytes(bytes)) => bytes,
                Ok(_) => {
                    let _ = view.update(cx, |this, cx| {
                        this.set_notice(t!("customise.export-failed"), cx);
                    });
                    return;
                }
                Err(error) => {
                    let _ = view.update(cx, |this, cx| {
                        this.set_notice(t!("customise.share-failed", reason = error.message.as_str()), cx);
                    });
                    return;
                }
            };
            let picker = cx.update(|cx| cx.prompt_for_new_path(&directory, Some(&suggested)));
            let target = match picker.await {
                Ok(Ok(Some(path))) => path,
                Ok(Ok(None)) => return,
                Ok(Err(error)) => {
                    let _ = view.update(cx, |this, cx| {
                        this.set_notice(t!("customise.share-failed", reason = error.to_string()), cx);
                    });
                    return;
                }
                Err(_) => return,
            };
            let write = cx
                .background_executor()
                .spawn(async move { std::fs::write(&target, &bytes) });
            let message = match write.await {
                Ok(()) => t!("customise.shared"),
                Err(error) => t!("customise.share-failed", reason = error.to_string()),
            };
            let _ = view.update(cx, |this, cx| this.set_notice(message, cx));
        })
    }

    fn file_stem(name: &str) -> String {
        let cleaned: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let trimmed = cleaned.trim_matches('-');
        if trimmed.is_empty() {
            "lobby".to_owned()
        } else {
            trimmed.to_owned()
        }
    }
}

#[cfg(not(target_family = "wasm"))]
pub(super) use self::native::start;
