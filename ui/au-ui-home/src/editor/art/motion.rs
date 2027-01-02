//! A local animation set belongs to one portrait. Keep its original art as
//! the fallback and use the document's existing reactions for its clips.
use std::path::Path;

use au_contracts::home::{Hero, Reaction, Trigger};
use au_ui_kit::t;
use gpui_kit::Context;

use super::{ArtRef, Stage};

/// Position in a set: idle, touch, special, intro. Only idle is required.
const IDLE: usize = 0;
const TOUCH: usize = 1;
const SPECIAL: usize = 2;
const INTRO: usize = 3;
/// The reactions of a set in the order they are saved.
const PARTS: [(Trigger, usize); 5] = [
    (Trigger::Playing, IDLE),
    (Trigger::Paused, IDLE),
    (Trigger::Tap, TOUCH),
    (Trigger::Hold, SPECIAL),
    (Trigger::Open, INTRO),
];

fn role(path: &Path) -> Option<usize> {
    match path.file_stem()?.to_str()?.to_ascii_lowercase().as_str() {
        "idle" => Some(IDLE),
        "touch" | "interact" => Some(TOUCH),
        "special" => Some(SPECIAL),
        "intro" | "enter" => Some(INTRO),
        _ => None,
    }
}

fn file(reaction: &Reaction) -> Option<&Path> {
    let plain = reaction.spot.is_none()
        && reaction.gesture.is_none()
        && reaction.say.is_none()
        && reaction.sound.is_none()
        && reaction.action.is_none();
    match &reaction.clip {
        Some(ArtRef::File { path }) if plain => Some(Path::new(path)),
        _ => None,
    }
}

// Only detach an intact group created by this picker. Never clear a user's
// individual actions, gesture regions or other reactions on a character swap.
fn group(hero: &Hero) -> Option<usize> {
    let start = hero.reactions.iter().rposition(|r| r.when == Trigger::Playing)?;
    let set = &hero.reactions[start..];
    let idle = file(set.first()?)?;
    if set.get(1)?.when != Trigger::Paused || set[0].clip != set[1].clip {
        return None;
    }
    let spine = set[0].clip.as_ref().and_then(au_home::react::spine_path).is_some();
    if spine && set.len() != 4 {
        return None;
    }
    let mut parts = PARTS.iter();
    let intact = set.iter().all(|reaction| {
        let Some((_, part)) = parts.find(|(when, _)| *when == reaction.when) else {
            return false;
        };
        file(reaction).is_some_and(|path| {
            if spine {
                path == idle
            } else {
                // A single clip may have any name. A set is told apart by its names.
                (set.len() == 2 || role(path) == Some(*part)) && path.parent() == idle.parent()
            }
        })
    });
    intact.then_some(set.len())
}

pub(in crate::editor) fn attached(hero: &Hero) -> bool {
    group(hero).is_some()
}

pub(super) fn detach(hero: &mut Hero) {
    if let Some(count) = group(hero) {
        hero.reactions.truncate(hero.reactions.len() - count);
    }
}

impl Stage {
    pub(in crate::editor) fn remove_animations(&mut self, cx: &mut Context<Self>) {
        let home = self.ui.engine.slices().home.borrow().clone();
        if let Some(mut hero) = self.editor.art.hero(&home.doc)
            && attached(&hero)
        {
            detach(&mut hero);
            self.change_hero(&home.doc, hero, t!("editor.animations-removed"), cx);
        }
    }
}

#[cfg(not(target_family = "wasm"))]
#[derive(Clone, Copy)]
pub(in crate::editor) enum Import {
    Clips,
    Skeleton,
    Folder,
}

#[cfg(not(target_family = "wasm"))]
mod local {
    use std::io::Read as _;
    use std::path::PathBuf;

    use au_contracts::home::ArtProblem;

    use super::*;

    fn ordered(paths: &[PathBuf]) -> Option<[Option<&Path>; 4]> {
        let mut clips = [None; 4];
        if let [only] = paths {
            clips[IDLE] = Some(only.as_path());
            return Some(clips);
        }
        for path in paths {
            if path.parent() != paths.first()?.parent() || clips[role(path)?].replace(path.as_path()).is_some() {
                return None;
            }
        }
        clips[IDLE].is_some().then_some(clips)
    }

    fn probe(path: &Path) -> Result<ArtRef, ArtProblem> {
        use super::super::MOST_BYTES;

        let file = std::fs::File::open(path).map_err(|_| ArtProblem::NotFound)?;
        if !file.metadata().is_ok_and(|info| info.is_file()) {
            return Err(ArtProblem::NotAnImage);
        }
        let mut bytes = Vec::new();
        file.take(MOST_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| ArtProblem::NotFound)?;
        if bytes.len() as u64 > MOST_BYTES {
            return Err(ArtProblem::TooLarge);
        }
        au_ui_kit::clip::check_animation(bytes)?;
        Ok(ArtRef::File {
            path: path.to_str().ok_or(ArtProblem::NotFound)?.to_owned(),
        })
    }

    fn attach(hero: &mut Hero, clips: [Option<ArtRef>; 4]) -> bool {
        detach(hero);
        let added: Vec<_> = PARTS
            .into_iter()
            .filter_map(|(when, part)| Some((when, clips[part].clone()?)))
            .collect();
        // Avoid truncating the document or masking a custom whole-portrait action.
        if hero.reactions.len() + added.len() > 24
            || hero
                .reactions
                .iter()
                .any(|r| r.spot.is_none() && added.iter().any(|(when, _)| *when == r.when))
        {
            return false;
        }
        for (when, clip) in added {
            hero.reactions.push(Reaction {
                when,
                clip: Some(clip),
                spot: None,
                gesture: None,
                say: None,
                sound: None,
                action: None,
            });
        }
        true
    }

    fn inspect(import: Import, paths: &[PathBuf]) -> Result<[Option<ArtRef>; 4], ArtProblem> {
        if matches!(import, Import::Clips) {
            let mut clips = [const { None }; 4];
            for (clip, path) in clips.iter_mut().zip(ordered(paths).ok_or(ArtProblem::NotFound)?) {
                *clip = path.map(probe).transpose()?;
            }
            return Ok(clips);
        }
        let [selected] = paths else {
            return Err(ArtProblem::NotFound);
        };
        let file = crate::spine::probe(selected).ok_or(ArtProblem::NotAnImage)?;
        let path = file.into_os_string().into_string().map_err(|_| ArtProblem::NotFound)?;
        let skeleton = ArtRef::File { path };
        Ok(std::array::from_fn(|part| (part != INTRO).then(|| skeleton.clone())))
    }

    impl Stage {
        pub(in crate::editor) fn choose_animations(&mut self, import: Import, cx: &mut Context<Self>) {
            let original = self.ui.engine.slices().home.borrow().doc.clone();
            let folder = matches!(import, Import::Folder);
            let picker = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
                files: !folder,
                directories: folder,
                multiple: matches!(import, Import::Clips),
                prompt: Some(match import {
                    Import::Clips => t!("editor.pick-animations"),
                    Import::Skeleton => t!("editor.pick-spine"),
                    Import::Folder => t!("editor.spine-folder"),
                }),
            });
            let read = cx.background_executor().clone();
            self.editor.art.work = Some(cx.spawn(async move |stage, cx| {
                let Ok(Ok(Some(paths))) = picker.await else { return };
                let result = read.spawn(async move { inspect(import, &paths) }).await;
                let _ = stage.update(cx, |stage, cx| {
                    let home = stage.ui.engine.slices().home.borrow().clone();
                    if !stage.editor.loose || home.doc.id != original.id || home.doc.hero != original.hero {
                        return;
                    }
                    let Some(mut hero) = stage.editor.art.hero(&home.doc) else {
                        return;
                    };
                    let message = match result {
                        Ok(clips) => {
                            if attach(&mut hero, clips) {
                                let message = if matches!(import, Import::Clips) {
                                    t!("editor.animations-added")
                                } else {
                                    t!("editor.spine-added")
                                };
                                stage.change_hero(&home.doc, hero, message, cx);
                                return;
                            }
                            t!("editor.animation-conflict")
                        }
                        Err(_) if !matches!(import, Import::Clips) => t!("editor.spine-format"),
                        Err(ArtProblem::TooLarge) => t!("editor.animation-limit"),
                        Err(ArtProblem::NotFound) => t!("editor.animation-files"),
                        Err(_) => t!("editor.animation-format"),
                    };
                    stage.note(message, cx);
                });
            }));
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_set_is_one_character_and_does_not_depend_on_selection_order() {
            let paths = ["a/Special.png", "a/idle.webp", "a/Interact.gif", "a/Enter.webp"].map(PathBuf::from);
            let found = [&paths[1], &paths[2], &paths[0], &paths[3]].map(|p| Some(p.as_path()));
            assert_eq!(ordered(&paths), Some(found));
            assert!(ordered(&["a/idle", "a/touch", "b/special"].map(PathBuf::from)).is_none());
            assert!(ordered(&["idle", "touch", "interact", "special"].map(PathBuf::from)).is_none());
            assert!(ordered(&["a/intro", "a/touch"].map(PathBuf::from)).is_none());
            assert!(ordered(&[]).is_none());
        }

        #[test]
        fn one_video_of_any_name_is_enough_and_an_intro_is_optional() {
            let only = ["a/Warm up.webp"].map(PathBuf::from);
            assert_eq!(ordered(&only), Some([Some(only[0].as_path()), None, None, None]));
            let pair = ["a/intro.webp", "a/idle.webp"].map(PathBuf::from);
            let found = [Some(pair[1].as_path()), None, None, Some(pair[0].as_path())];
            assert_eq!(ordered(&pair), Some(found));

            let doc = au_home::presets::builtin_presets().expect("presets").remove(0);
            let original = doc.hero.expect("portrait");
            for paths in [&only[..], &pair[..]] {
                let mut hero = original.clone();
                let clips = ordered(paths).expect("set").map(|path| {
                    path.map(|path| ArtRef::File {
                        path: path.to_str().expect("name").to_owned(),
                    })
                });
                assert!(attach(&mut hero, clips.clone()));
                assert!(attached(&hero));
                let clip = |when| {
                    let index = au_home::react::pick(&hero.reactions, when, None)?;
                    hero.reactions[index].clip.clone()
                };
                assert_eq!(clip(Trigger::Playing), clips[IDLE]);
                assert_eq!(clip(Trigger::Paused), clips[IDLE]);
                assert_eq!(clip(Trigger::Open), clips[INTRO]);
                assert_eq!(hero.reactions.len(), original.reactions.len() + 1 + paths.len());
                detach(&mut hero);
                assert_eq!(hero, original);
            }
        }

        #[test]
        fn skeleton_references_round_trip_without_replacing_the_portrait() {
            let doc = au_home::presets::builtin_presets().expect("presets").remove(0);
            let original = doc.hero.expect("portrait");
            let mut hero = original.clone();
            for path in ["skin/hero.SKEL", "skin/rig.json"] {
                let file = ArtRef::File { path: path.into() };
                let clips = [Some(file.clone()), Some(file.clone()), Some(file.clone()), None];
                assert!(attach(&mut hero, clips));
                let data = serde_json::to_vec(&hero).expect("saved hero");
                hero = serde_json::from_slice(&data).expect("restored hero");
                assert!(attached(&hero));
                assert_eq!(hero.art, original.art);
                for (when, _) in &PARTS[..4] {
                    let index = au_home::react::pick(&hero.reactions, *when, None).expect("cue");
                    assert_eq!(hero.reactions[index].clip.as_ref(), Some(&file));
                }
            }
            let mut edited = hero.clone();
            edited.reactions.last_mut().expect("hold").clip = None;
            assert!(!attached(&edited));
            detach(&mut hero);
            assert_eq!(hero, original);
        }

        #[test]
        fn changing_an_animation_set_preserves_the_portrait_and_other_reactions() {
            let doc = au_home::presets::builtin_presets().expect("presets").remove(0);
            let mut hero = doc.hero.expect("portrait");
            let original = hero.clone();
            let clips = |dir: &str| {
                ["idle", "touch", "special", "intro"].map(|name| {
                    Some(ArtRef::File {
                        path: format!("{dir}/{name}.webp"),
                    })
                })
            };
            assert!(attach(&mut hero, clips("a")));
            assert!(attached(&hero));
            assert!(attach(&mut hero, clips("b")));
            assert_eq!(hero.reactions.len(), original.reactions.len() + 5);
            let trigger = |when| {
                let i = au_home::react::pick(&hero.reactions, when, None).expect("reaction");
                hero.reactions[i].clip.clone()
            };
            let [idle, touch, special, intro] = clips("b");
            assert_eq!(trigger(Trigger::Playing), idle.clone());
            assert_eq!(trigger(Trigger::Paused), idle);
            assert_eq!(trigger(Trigger::Tap), touch);
            assert_eq!(trigger(Trigger::Hold), special);
            assert_eq!(trigger(Trigger::Open), intro);
            detach(&mut hero);
            assert_eq!(hero, original);

            // A manually configured action must not be taken over on import.
            hero.reactions[0].when = Trigger::Tap;
            let custom = hero.clone();
            assert!(!attach(&mut hero, clips("c")));
            assert_eq!(hero, custom);
        }
    }
}
