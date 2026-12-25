//! Named curves, including optional headphone measurements.

use std::sync::Arc;

use au_contracts::audio::EqCurve;
use au_contracts::engine::{EqOrigin, EqProfile, NoticeLevel, QueryResult};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::EqProfileId;
use au_dsp::eq::{HeadphoneIndex, parse_autoeq_report};
use au_store::settings::SettingsRepo;
use tokio::sync::OnceCell;

use super::profiles::Profiles;
use super::store;
use crate::spine::{EngineCx, notice};

async fn index(cx: &EngineCx) -> Result<Option<Arc<HeadphoneIndex>>, CoreError> {
    // Missing files are not cached. A catalogue may be installed while the app runs.
    let cache = cx.state::<OnceCell<Arc<HeadphoneIndex>>>();
    let read = || async {
        let path = format!("{}/headphones.aueq", cx.platform.dirs().data);
        let bytes = cx.files.read(&path).await?;
        HeadphoneIndex::open(&bytes).map(Arc::new)
    };
    match cache.get_or_try_init(read).await {
        Ok(index) => Ok(Some(index.clone())),
        Err(error) if error.code == ErrorCode::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub(super) async fn search(cx: &EngineCx, text: &str, limit: u32) -> Result<QueryResult, CoreError> {
    let mut hits = index(cx).await?.map(|i| i.search(text)).unwrap_or_default();
    hits.truncate(limit.min(500) as usize);
    Ok(QueryResult::Headphones(hits))
}

pub(super) async fn headphones(cx: &EngineCx, profiles: &Profiles, key: String) -> Result<(), CoreError> {
    let Some(index) = index(cx).await? else {
        cx.notice(notice(NoticeLevel::Warning, "sound.no-index"));
        return Ok(());
    };
    let curve = index.curve(&key).ok_or_else(missing)?;
    let model = index
        .search("")
        .into_iter()
        .find(|h| h.key == key)
        .ok_or_else(missing)?;
    let name = format!("{} ({})", model.name, model.measured_by);
    let existing = profiles
        .book()
        .sound
        .eq_profiles
        .iter()
        .find(|p| p.origin == EqOrigin::Headphones && p.name == name && p.curve == curve)
        .map(|p| p.id);
    if let Some(id) = existing {
        profiles.book().set_eq(Some(id), Some(curve));
        return Ok(());
    }
    save(cx, profiles, None, name, EqOrigin::Headphones, curve).await
}

pub(super) async fn import(cx: &EngineCx, profiles: &Profiles, name: String, text: String) -> Result<(), CoreError> {
    // The DSP parser accepts both numbered AutoEq filters and unnumbered Equalizer APO directives.
    let report = match parse_autoeq_report(&text) {
        Ok(report) => report,
        Err(error) => {
            if let Some(line) = error.message.strip_prefix("invalid EQ setting on line ") {
                let mut problem = notice(NoticeLevel::Error, "sound.invalid-line");
                problem.args.insert("line".into(), line.into());
                cx.notice(problem);
                return Ok(());
            }
            return Err(error);
        }
    };
    save(cx, profiles, None, name, EqOrigin::Imported, report.curve).await?;
    if report.omitted > 0 {
        let mut warning = notice(NoticeLevel::Warning, "sound.omitted");
        warning.args.insert("count".into(), report.omitted.to_string());
        cx.notice(warning);
    }
    Ok(())
}

fn missing() -> CoreError {
    CoreError::new(ErrorCode::NotFound, "unknown EQ profile")
}

pub(super) async fn save(
    cx: &EngineCx,
    profiles: &Profiles,
    mut id: Option<EqProfileId>,
    name: String,
    origin: EqOrigin,
    curve: EqCurve,
) -> Result<(), CoreError> {
    store::validate(&curve)?;
    let mut name = name.trim().to_owned();
    if name.is_empty() {
        return Err(CoreError::new(ErrorCode::InvalidInput, "empty EQ profile name"));
    }
    {
        let book = profiles.book();
        let copy = match id {
            Some(id) => book.preset(id).ok_or_else(missing)?.origin == EqOrigin::Builtin,
            None => false,
        };
        if copy || origin == EqOrigin::Headphones {
            id = None;
            let base = name.clone();
            let mut n = 2;
            while book.sound.eq_profiles.iter().any(|p| p.name == name) {
                name = format!("{base} ({n})");
                n += 1;
            }
        }
    }
    let repo = SettingsRepo::new(cx.db()?.clone());
    let id = repo.save_eq_profile(id, name.clone(), origin, curve.clone()).await?;
    let preset = EqProfile {
        id,
        name,
        origin,
        curve: curve.clone(),
    };
    let mut book = profiles.book();
    if let Some(old) = book.sound.eq_profiles.iter_mut().find(|p| p.id == id) {
        *old = preset;
        if book.default_eq == Some(id) {
            book.default.eq = Some(curve.clone());
            book.pending.default = true;
        }
    } else {
        book.sound.eq_profiles.push(preset);
    }
    book.set_eq(Some(id), Some(curve));
    Ok(())
}

pub(super) async fn delete(cx: &EngineCx, profiles: &Profiles, id: EqProfileId) -> Result<(), CoreError> {
    let old = profiles.book().preset(id).ok_or_else(missing)?.clone();
    if old.origin == EqOrigin::Builtin {
        cx.notice(notice(NoticeLevel::Info, "sound.builtin"));
        return Ok(());
    }
    SettingsRepo::new(cx.db()?.clone()).delete_eq_profile(id).await?;
    let mut book = profiles.book();
    book.sound.eq_profiles.retain(|p| p.id != id);
    for profile in &mut book.sound.devices {
        if profile.eq == Some(id) {
            profile.eq = None;
        }
    }
    if book.default_eq == Some(id) {
        book.default_eq = None;
        book.default.eq = None;
        book.pending.default = true;
    }
    Ok(())
}
