//! A local animation set belongs to one portrait. Keep its original art as
//! the fallback and use the document's existing reactions for all three clips.
use std::path::Path;

use au_contracts::home::{Hero, Trigger};
use au_ui_kit::t;
use gpui_kit::Context;

use super::{ArtRef, Stage};

const TRIGGERS: [Trigger; 4] = [Trigger::Playing, Trigger::Paused, Trigger::Tap, Trigger::Hold];

fn role(path: &Path) -> Option<usize> {
    match path.file_stem()?.to_str()?.to_ascii_lowercase().as_str() {
        "idle" => Some(0),
        "touch" | "interact" => Some(1),
        "special" => Some(2),
        _ => None,
    }
}

// Only detach an intact group created by this picker. Never clear a user's
// individual actions, gesture regions or other reactions on a character swap.
pub(in crate::editor) fn attached(hero: &Hero) -> bool {
    let [.., playing, paused, touch, special] = hero.reactions.as_slice() else {
        return false;
    };
    let Some(ArtRef::File { path: idle }) = &playing.clip else {
        return false;
    };
    if playing.clip != paused.clip {
        return false;
    }
    [playing, paused, touch, special]
        .into_iter()
        .zip(TRIGGERS)
        .zip([0, 0, 1, 2])
        .all(|((r, when), index)| {
            r.when == when
                && r.spot.is_none()
                && r.gesture.is_none()
                && r.say.is_none()
                && r.sound.is_none()
                && r.action.is_none()
                && matches!(&r.clip, Some(ArtRef::File { path })
                    if role(Path::new(path)) == Some(index) && Path::new(path).parent() == Path::new(idle).parent())
        })
}

pub(super) fn detach(hero: &mut Hero) {
    if attached(hero) {
        hero.reactions.truncate(hero.reactions.len() - TRIGGERS.len());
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
mod local {
    use std::io::Read as _;
    use std::path::PathBuf;

    use au_contracts::home::{ArtProblem, Reaction};

    use super::*;

    fn ordered(paths: &[PathBuf]) -> Option<[&Path; 3]> {
        let mut clips = [None; 3];
        for path in paths {
            if path.parent() != paths.first()?.parent() || clips[role(path)?].replace(path.as_path()).is_some() {
                return None;
            }
        }
        let [idle, touch, special] = clips;
        Some([idle?, touch?, special?])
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

    fn attach(hero: &mut Hero, [idle, touch, special]: [ArtRef; 3]) -> bool {
        detach(hero);
        // Avoid truncating the document or masking a custom whole-portrait action.
        if hero.reactions.len() + TRIGGERS.len() > 24
            || hero
                .reactions
                .iter()
                .any(|r| r.spot.is_none() && TRIGGERS.contains(&r.when))
        {
            return false;
        }
        for (when, clip) in TRIGGERS.into_iter().zip([idle.clone(), idle, touch, special]) {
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

    impl Stage {
        pub(in crate::editor) fn choose_animations(&mut self, cx: &mut Context<Self>) {
            let original = self.ui.engine.slices().home.borrow().doc.clone();
            let picker = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
                files: true,
                directories: false,
                multiple: true,
                prompt: Some(t!("editor.pick-animations")),
            });
            let read = cx.background_executor().clone();
            self.editor.art.work = Some(cx.spawn(async move |stage, cx| {
                let Ok(Ok(Some(paths))) = picker.await else { return };
                let result = read
                    .spawn(async move {
                        let [idle, touch, special] = ordered(&paths).ok_or(ArtProblem::NotFound)?;
                        Ok::<_, ArtProblem>([probe(idle)?, probe(touch)?, probe(special)?])
                    })
                    .await;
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
                                stage.change_hero(&home.doc, hero, t!("editor.animations-added"), cx);
                                return;
                            }
                            t!("editor.animation-conflict")
                        }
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
            let paths = ["a/Special.png", "a/idle.webp", "a/Interact.gif"].map(PathBuf::from);
            assert_eq!(
                ordered(&paths),
                Some([paths[1].as_path(), paths[2].as_path(), paths[0].as_path()])
            );
            assert!(ordered(&paths[..2]).is_none());
            assert!(ordered(&["a/idle", "a/touch", "b/special"].map(PathBuf::from)).is_none());
            assert!(ordered(&["idle", "touch", "interact", "special"].map(PathBuf::from)).is_none());
        }

        #[test]
        fn changing_an_animation_set_preserves_the_portrait_and_other_reactions() {
            let doc = au_home::presets::builtin_presets().expect("presets").remove(0);
            let mut hero = doc.hero.expect("portrait");
            let original = hero.clone();
            let clips = |dir: &str| {
                ["idle", "touch", "special"].map(|name| ArtRef::File {
                    path: format!("{dir}/{name}.webp"),
                })
            };
            assert!(attach(&mut hero, clips("a")));
            assert!(attached(&hero));
            assert!(attach(&mut hero, clips("b")));
            assert_eq!(hero.reactions.len(), original.reactions.len() + 4);
            let trigger = |when| {
                let i = au_home::react::pick(&hero.reactions, when, None).expect("reaction");
                hero.reactions[i].clip.clone()
            };
            let [idle, touch, special] = clips("b");
            assert_eq!(trigger(Trigger::Playing), Some(idle.clone()));
            assert_eq!(trigger(Trigger::Paused), Some(idle));
            assert_eq!(trigger(Trigger::Tap), Some(touch));
            assert_eq!(trigger(Trigger::Hold), Some(special));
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
