//! One history per active document. Only an explicit save or a quiet interval writes edits.

use au_contracts::engine::{HomeSlice, NoticeLevel, SettingKey};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::{EditOp, HomeDoc, LayoutKind, PresetSummary};
use au_contracts::ids::PresetId;
use au_contracts::json::Problem;
use au_home::doc::{self, Opened};
use au_home::edit::{History, apply};
use au_home::presets;
use au_store::settings::SettingsRepo;

use crate::spine::{EngineCx, notice};

const PAUSE_MS: u64 = 800;
// SQLite assigns positive ids. Keep the first edit off disk too, even when it creates a copy.
const DRAFT: PresetId = PresetId(0);

pub(super) struct Documents {
    repo: SettingsRepo,
    history: History,
    active: PresetId,
    presets: Vec<PresetSummary>,
    notes: Vec<Problem>,
    protected: bool,
    drag: Option<(LayoutKind, Vec<String>)>,
    dirty: bool,
    pub(super) deadline: Option<u64>,
}

impl Documents {
    pub(super) async fn restore(cx: &EngineCx) -> Result<Self, CoreError> {
        let repo = SettingsRepo::new(cx.db()?.clone());
        install(cx, &repo).await?;
        let mut presets = repo.available_presets(au_theme::skin::bundled_presets()).await?;
        let selected = presets.iter().find(|row| row.active).map(|row| row.id);
        if let Some(id) = selected
            && let Some(opened) = read(cx, &repo, id).await?
        {
            return Ok(Self::new(repo, presets, id, opened));
        }
        for row in &presets {
            if row.builtin
                && Some(row.id) != selected
                && let Some(opened) = read(cx, &repo, row.id).await?
            {
                let id = row.id;
                repo.activate_preset(id).await?;
                return Ok(Self::new(repo, presets, id, opened));
            }
        }

        // No built-in lobby could be read. Never upsert over a damaged one.
        let mut key = "aurestia.signal".to_owned();
        if presets.iter().any(|row| row.builtin) {
            key = format!("aurestia.recovery.{}", presets.last().map_or(0, |row| row.id.0));
        }
        let doc = HomeDoc {
            id: key.clone(),
            name: "Signal".into(),
            ..HomeDoc::default()
        };
        let id = repo
            .save_preset(None, doc.name.clone(), doc.clone(), Some(key), cx.rt.unix_ms())
            .await?;
        if selected.is_some() {
            repo.activate_preset(id).await?;
        }
        presets.push(summary(id, &doc, true));
        Ok(Self::new(
            repo,
            presets,
            id,
            Opened {
                doc,
                notes: Vec::new(),
                copy_on_edit: true,
            },
        ))
    }

    fn new(repo: SettingsRepo, mut presets: Vec<PresetSummary>, active: PresetId, mut opened: Opened) -> Self {
        for row in &mut presets {
            row.active = row.id == active;
            if row.active {
                opened.copy_on_edit |= row.builtin;
                opened.doc.name.clone_from(&row.name);
                row.skin.clone_from(&opened.doc.skin.id);
            }
        }
        Self {
            repo,
            history: History::new(opened.doc),
            active,
            presets,
            notes: opened.notes,
            protected: opened.copy_on_edit,
            drag: None,
            dirty: false,
            deadline: None,
        }
    }

    pub(super) fn current(&self) -> &HomeDoc {
        self.history.current()
    }

    fn document(&self) -> HomeDoc {
        let mut doc = self.current().clone();
        // Renaming belongs to the preset, so undoing an edit never undoes a rename.
        if let Some(row) = self.presets.iter().find(|row| row.active) {
            doc.name.clone_from(&row.name);
        }
        doc
    }

    pub(super) fn show(&self, slice: &mut HomeSlice) {
        slice.doc = self.document().into();
        slice.presets.clone_from(&self.presets);
        slice.copy_on_edit = self.protected;
        slice.problems.clone_from(&self.notes);
        slice.can_undo = self.history.can_undo();
        slice.can_redo = self.history.can_redo();
    }

    fn copy(&self, cx: &EngineCx, name: String) -> HomeDoc {
        let serial = self.presets.last().map_or(0, |row| row.id.0);
        HomeDoc {
            id: format!("user.{}.{serial}", cx.rt.unix_ms()),
            name,
            schema: HomeDoc::SCHEMA,
            ..self.current().clone()
        }
    }

    pub(super) fn edit(&mut self, cx: &EngineCx, op: EditOp) -> Result<(), CoreError> {
        let mut next =
            apply(self.current(), &op).map_err(|error| CoreError::new(ErrorCode::InvalidInput, error.to_string()))?;
        if next == *self.current() {
            return Ok(());
        }
        if self.protected {
            let base = self.copy(cx, format!("{} (2)", self.current().name));
            next.id.clone_from(&base.id);
            next.name.clone_from(&base.name);
            next.schema = base.schema;
            self.presets.push(summary(DRAFT, &base, false));
            for row in &mut self.presets {
                row.active = row.id == DRAFT;
            }
            self.active = DRAFT;
            self.history = History::new(base);
            self.protected = false;
            self.notes.clear();
        }

        // EditOp has no pointer-up marker. A different selection, operation or pause ends a drag.
        let drag = drag_target(self.current(), &op);
        if drag != self.drag {
            self.end_drag();
            if drag.is_some() {
                self.history.begin_drag();
                self.drag = drag;
            }
        }
        self.history.push(next);
        self.changed(cx);
        Ok(())
    }

    fn end_drag(&mut self) {
        if self.drag.take().is_some() {
            self.history.end_drag();
        }
    }

    pub(super) fn step(&mut self, cx: &EngineCx, redo: bool) {
        self.end_drag();
        let moved = if redo { self.history.redo() } else { self.history.undo() };
        if moved.is_some() {
            self.changed(cx);
        }
    }

    fn changed(&mut self, cx: &EngineCx) {
        self.dirty = true;
        self.deadline = Some(cx.rt.mono_ms().saturating_add(PAUSE_MS));
        if let Some(row) = self.presets.iter_mut().find(|row| row.active) {
            row.skin.clone_from(&self.history.current().skin.id);
        }
    }

    pub(super) async fn flush(&mut self, cx: &EngineCx) -> Result<(), CoreError> {
        self.end_drag();
        self.deadline = None;
        if !self.dirty {
            return Ok(());
        }
        let doc = self.document();
        if self.active == DRAFT {
            self.active = self.repo.create_active_preset(doc, cx.rt.unix_ms()).await?;
            if let Some(row) = self.presets.iter_mut().find(|row| row.active) {
                row.id = self.active;
            }
        } else {
            self.repo
                .save_preset(Some(self.active), doc.name.clone(), doc, None, cx.rt.unix_ms())
                .await?;
        }
        self.dirty = false;
        Ok(())
    }

    pub(super) fn import(&mut self, id: PresetId, doc: HomeDoc, warnings: &[String]) {
        self.presets.push(summary(id, &doc, false));
        let copy_on_edit = doc.schema > HomeDoc::SCHEMA || !warnings.is_empty();
        let notes = warnings
            .iter()
            .map(|message| Problem {
                path: "pack".into(),
                message: message.clone(),
            })
            .collect();
        let opened = Opened {
            doc,
            notes,
            copy_on_edit,
        };
        *self = Self::new(self.repo.clone(), std::mem::take(&mut self.presets), id, opened);
    }

    pub(super) async fn save_as(&mut self, cx: &EngineCx, name: String) -> Result<(), CoreError> {
        check_name(&name)?;
        self.flush(cx).await?;
        let doc = self.copy(cx, name);
        let id = self.repo.create_active_preset(doc.clone(), cx.rt.unix_ms()).await?;
        self.presets.push(summary(id, &doc, false));
        let opened = Opened {
            doc,
            notes: Vec::new(),
            copy_on_edit: false,
        };
        *self = Self::new(self.repo.clone(), std::mem::take(&mut self.presets), id, opened);
        Ok(())
    }

    pub(super) async fn select(&mut self, cx: &EngineCx, id: PresetId) -> Result<(), CoreError> {
        if id == self.active {
            return Ok(());
        }
        self.find(id)?;
        self.flush(cx).await?;
        let Some(opened) = read(cx, &self.repo, id).await? else {
            return Err(CoreError::new(ErrorCode::Corrupt, "unreadable lobby"));
        };
        self.repo.activate_preset(id).await?;
        *self = Self::new(self.repo.clone(), std::mem::take(&mut self.presets), id, opened);
        Ok(())
    }

    fn find(&self, id: PresetId) -> Result<&PresetSummary, CoreError> {
        self.presets
            .iter()
            .find(|row| row.id == id)
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "unknown preset"))
    }

    pub(super) async fn rename(&mut self, id: PresetId, name: String) -> Result<(), CoreError> {
        check_name(&name)?;
        if self.find(id)?.builtin {
            return Err(CoreError::new(ErrorCode::Conflict, "cannot rename a built-in preset"));
        }
        if id != DRAFT {
            self.repo.rename_preset(id, name.clone()).await?;
        }
        if let Some(row) = self.presets.iter_mut().find(|row| row.id == id) {
            row.name = name;
        }
        Ok(())
    }

    /// Gives back what was deleted.
    pub(super) async fn delete(&mut self, id: PresetId) -> Result<HomeDoc, CoreError> {
        if self.find(id)?.builtin || id == self.active {
            return Err(CoreError::new(
                ErrorCode::Conflict,
                "cannot delete the active or a built-in preset",
            ));
        }
        // One that cannot be read can still be deleted.
        let doc = self.repo.preset(id).await.unwrap_or_default();
        self.repo.delete_preset(id).await?;
        self.presets.retain(|row| row.id != id);
        Ok(doc)
    }
}

/// Puts the lobbies of this version of the app into the store, once per version. A built-in one never holds changes of
/// the user, since the first change makes a copy.
async fn install(cx: &EngineCx, repo: &SettingsRepo) -> Result<(), CoreError> {
    let key = || SettingKey::Ui("engine.home.presets".into());
    let installed = au_theme::skin::bundled_presets();
    let edition = if let Some(ids) = installed {
        serde_json::json!([presets::edition(), ids])
    } else {
        serde_json::json!(presets::edition())
    };
    if repo.get(key()).await? == edition {
        return Ok(());
    }
    let docs = match presets::builtin_presets() {
        Ok(docs) => docs,
        Err(problems) => {
            tracing::error!(?problems, "the built-in lobbies could not be read");
            return Ok(());
        }
    };
    for doc in docs {
        if installed.is_some_and(|ids| !ids.contains(&doc.id)) {
            continue;
        }
        let id = doc.id.clone();
        repo.save_preset(None, doc.name.clone(), doc, Some(id), cx.rt.unix_ms())
            .await?;
    }
    repo.set(key(), edition).await
}

fn drag_target(doc: &HomeDoc, op: &EditOp) -> Option<(LayoutKind, Vec<String>)> {
    match op {
        EditOp::MoveTiles { layout, tiles } => {
            let mut ids: Vec<_> = tiles.iter().map(|item| item.id.clone()).collect();
            ids.sort_unstable();
            Some((*layout, ids))
        }
        EditOp::SetTile { layout, tile } => {
            // A resize can also arrive as a replacement tile. Style, actions and widget
            // settings are separate edits even when the same tile is still selected.
            let target = match layout {
                LayoutKind::Landscape => &doc.layouts.landscape,
                LayoutKind::Portrait => &doc.layouts.portrait,
                _ => return None,
            };
            let mut old = target.tiles.iter().find(|old| old.id == tile.id)?.clone();
            old.rect = tile.rect;
            (old == *tile).then(|| (*layout, vec![tile.id.clone()]))
        }
        _ => None,
    }
}

fn check_name(name: &str) -> Result<(), CoreError> {
    if name.trim().is_empty() {
        return Err(CoreError::new(ErrorCode::InvalidInput, "a lobby needs a name"));
    }
    Ok(())
}

fn summary(id: PresetId, doc: &HomeDoc, builtin: bool) -> PresetSummary {
    PresetSummary {
        id,
        name: doc.name.clone(),
        builtin,
        active: true,
        skin: doc.skin.id.clone(),
    }
}

async fn read(cx: &EngineCx, repo: &SettingsRepo, id: PresetId) -> Result<Option<Opened>, CoreError> {
    let text = repo.preset_json(id).await?;
    if let Ok(value) = serde_json::from_str(&text)
        && let Ok(opened) = doc::open(value)
    {
        return Ok(Some(opened));
    }
    let path = format!(
        "{}/home/broken-{}-{}.json",
        cx.platform.dirs().data,
        id.0,
        cx.rt.unix_ms()
    );
    // Even on a full disk the original row survives and the screen can still use another lobby.
    match cx.files.write(&path, text.into_bytes()).await {
        Ok(()) => cx.notice(notice(NoticeLevel::Warning, "home.recovered")),
        Err(error) => cx.report(&error),
    }
    Ok(None)
}
