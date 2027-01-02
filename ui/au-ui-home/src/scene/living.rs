//! Resolve against the pictures as they were painted at pointer-down. A double or hold
//! can belong to the scene even when the character handles a tap at that location.

use std::sync::Arc;
use std::time::Duration;

use au_contracts::engine::{HomeIntent, HomeSlice, Intent, PlayStatus, PlaybackSlice};
use au_contracts::home::{ArtProblem, HomeDoc, Point, Reaction, Trigger};
use au_home::react::{Press, pick};
use au_ui_kit::{UiCx, windows_covered};
use gpui_kit::{App, FocusHandle, MouseButton, MouseDownEvent, Pixels, Point as Position, Task, Window, px};

use super::feedback::Feedback;
use super::moving::Player;
use super::{State, picture_point};
use crate::{Hit, StageArea};

type At = Position<Pixels>;

fn list(doc: &HomeDoc, hero: bool) -> &[Reaction] {
    if hero {
        doc.hero.as_ref().map_or(&[], |h| &h.reactions)
    } else {
        &doc.scene.reactions
    }
}

#[derive(Clone, Copy)]
struct Contact {
    position: At,
    hero: Option<Point>,
    scene: Option<Point>,
}

impl Contact {
    fn new(doc: &HomeDoc, area: &StageArea, position: At, touch: bool) -> Option<Self> {
        let hero = match area.hit(position, touch)? {
            Hit::Tile { .. } => return None,
            Hit::Character => picture_point(area.character?, position, doc.hero.as_ref()?.flip),
            Hit::Scene => None,
        };
        Some(Self {
            position,
            hero,
            scene: picture_point(area.scene, position, false),
        })
    }

    fn target(self, doc: &HomeDoc, when: Trigger) -> Option<(bool, usize)> {
        [(true, self.hero), (false, self.scene)]
            .into_iter()
            .find_map(|(hero, at)| pick(list(doc, hero), when, Some(at?)).map(|index| (hero, index)))
    }
}

#[derive(Default)]
pub(super) struct Living {
    doc: Option<Arc<HomeDoc>>,
    last: Option<(bool, u64, bool)>,
    hover: Option<(bool, usize)>,
    has_hover: bool,
    press: Press,
    wake: Option<(u64, Task<()>)>,
    contact: Option<Contact>,
    held: bool,
    covered: bool,
    /// What wants to sound, move or speak while something covers the lobby. Its clip loads already.
    unseen: Vec<(bool, Reaction)>,
    #[cfg(not(target_family = "wasm"))]
    auto_hero: bool,
    pub focus: Option<FocusHandle>,
    pub frost: super::finish::Finish,
    pub sky: Player,
    pub muse: Player,
    pub feedback: Feedback,
}

fn playback(slice: &PlaybackSlice) -> (bool, u64, bool) {
    (
        slice.status == PlayStatus::Playing,
        slice.play,
        slice.track.as_ref().is_some_and(|t| t.state.liked),
    )
}

impl Living {
    fn fire(&mut self, hero: bool, when: Trigger, contact: Option<Contact>, ui: &UiCx) -> bool {
        let Some(doc) = self.doc.as_deref() else { return false };
        let player = if hero { &mut self.muse } else { &mut self.sky };
        let at = contact.and_then(|c| if hero { c.hero } else { c.scene });
        let Some(answer) = player.stage.fire(list(doc, hero), when, at).cloned() else {
            return false;
        };
        if answer.clip.is_some() {
            player.problem = None;
        }
        if self.covered {
            self.unseen.push((hero, answer));
            return true;
        }
        self.respond(hero, &answer, contact, ui);
        if matches!(when, Trigger::Tap | Trigger::Double | Trigger::Hold)
            && let Some(action) = answer.action
        {
            ui.engine.dispatch(Intent::Home(HomeIntent::Act { action }));
        }
        true
    }

    /// Everything but its clip and its action.
    fn respond(&mut self, hero: bool, answer: &Reaction, contact: Option<Contact>, ui: &UiCx) {
        if let Some(sound) = &answer.sound {
            ui.engine
                .dispatch(Intent::Home(HomeIntent::Sound { sound: sound.clone() }));
        }
        self.feedback
            .start(hero, answer, contact.map(|c| c.position), ui.engine.mono_ms());
    }

    fn automatic(&mut self, when: Trigger, ui: &UiCx) {
        self.fire(false, when, None, ui);
        self.fire(true, when, None, ui);
    }

    // Placement, scale and widget edits create a fresh document. They must not
    // drop the decoded atlas, current frame, in-flight job or animation clock.
    fn set_document(&mut self, doc: &Arc<HomeDoc>) -> bool {
        if self.doc.as_ref().is_some_and(|old| Arc::ptr_eq(old, doc)) {
            return false;
        }
        let opened = self.doc.as_ref().is_none_or(|old| old.id != doc.id);
        let same_character = !opened
            && self.doc.as_ref().is_some_and(|old| {
                old.hero.as_ref().map(|h| (&h.art, &h.reactions)) == doc.hero.as_ref().map(|h| (&h.art, &h.reactions))
            });
        if same_character
            && self
                .doc
                .as_ref()
                .is_some_and(|old| old.scene.art == doc.scene.art && old.scene.reactions == doc.scene.reactions)
        {
            self.doc = Some(doc.clone());
            return false;
        }
        *self = Self {
            has_hover: [false, true]
                .into_iter()
                .any(|hero| list(doc, hero).iter().any(|reaction| reaction.when == Trigger::Hover)),
            doc: Some(doc.clone()),
            focus: self.focus.take(),
            muse: if same_character {
                std::mem::take(&mut self.muse)
            } else {
                Player::default()
            },
            ..Default::default()
        };
        opened
    }

    pub fn update(&mut self, home: &HomeSlice, ui: &UiCx, cx: &App) {
        let opened = self.set_document(&home.doc);
        self.covered = windows_covered(cx);
        if !self.covered {
            for (hero, answer) in std::mem::take(&mut self.unseen) {
                self.respond(hero, &answer, None, ui);
            }
        }
        if opened {
            self.automatic(Trigger::Open, ui);
        }
        let next = playback(&ui.engine.slices().playback.borrow());
        let last = self.last.replace(next);
        if last.is_none_or(|old| old.0 != next.0) {
            self.automatic(if next.0 { Trigger::Playing } else { Trigger::Paused }, ui);
        }
        if let Some(old) = last {
            if old.1 != next.1 && next.1 != 0 {
                self.automatic(Trigger::Song, ui);
            } else if !old.2 && next.2 {
                self.automatic(Trigger::Like, ui);
            }
        }
        if let Some((when, _)) = self.press.tick(ui.engine.mono_ms()) {
            self.dispatch(when, ui);
            self.contact = None;
            self.held = false;
        }
        if let Some(deadline) = self.press.deadline() {
            if self
                .wake
                .as_ref()
                .is_none_or(|(time, task)| *time != deadline || task.is_ready())
            {
                let delay = Duration::from_millis(deadline.saturating_sub(ui.engine.mono_ms()));
                let timer = cx.background_executor().timer(delay);
                self.wake = Some((
                    deadline,
                    cx.spawn(async move |cx| {
                        timer.await;
                        cx.refresh();
                    }),
                ));
            }
        } else {
            self.wake = None;
            if !self.held {
                self.contact = None;
            }
        }
    }

    fn dispatch(&mut self, when: Trigger, ui: &UiCx) -> bool {
        let Some(contact) = self.contact else { return false };
        if let Some((hero, _)) = self.doc.as_ref().and_then(|doc| contact.target(doc, when)) {
            return self.fire(hero, when, Some(contact), ui);
        }
        #[cfg(not(target_family = "wasm"))]
        if self.auto_hero && contact.hero.is_some() && matches!(when, Trigger::Tap | Trigger::Hold) {
            return self.muse.trigger_rig(when == Trigger::Hold);
        }
        false
    }
}

impl State {
    pub fn has_hero_rig(&self) -> bool {
        self.living.muse.has_rig()
    }

    /// Decode failures of resolved files. Fetch failures are already in HomeSlice::pictures.
    pub fn clip_problem(&self, hero: bool) -> Option<(usize, ArtProblem)> {
        if hero {
            self.living.muse.problem
        } else {
            self.living.sky.problem
        }
    }

    pub(crate) fn enter(&mut self, hold: bool, ui: &UiCx) {
        if hold {
            if !self.living.fire(true, Trigger::Hold, None, ui) {
                #[cfg(not(target_family = "wasm"))]
                if self.living.muse.trigger_rig(true) {
                    return;
                }
                self.living.fire(true, Trigger::Tap, None, ui);
            }
        } else if !self.living.fire(true, Trigger::Tap, None, ui) {
            #[cfg(not(target_family = "wasm"))]
            let _ = self.living.muse.trigger_rig(false);
        }
    }

    pub(crate) fn hold(&mut self, area: &StageArea, at: At, ui: &UiCx) -> bool {
        let Some(doc) = self.living.doc.as_deref() else {
            return false;
        };
        let Some(contact) = Contact::new(doc, area, at, true) else {
            return false;
        };
        if let Some((hero, _)) = contact.target(doc, Trigger::Hold) {
            self.cancel();
            return self.living.fire(hero, Trigger::Hold, Some(contact), ui);
        }
        #[cfg(not(target_family = "wasm"))]
        if contact.hero.is_some() && self.living.muse.trigger_rig(true) {
            self.cancel();
            return true;
        }
        false
    }

    pub(crate) fn down(
        &mut self,
        area: &StageArea,
        e: &MouseDownEvent,
        ui: &UiCx,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let live = &mut self.living;
        let Some(doc) = live.doc.as_deref() else { return false };
        let Some(contact) = Contact::new(doc, area, e.position, window.last_input_was_touch()) else {
            return false;
        };
        if contact.hero.is_some()
            && let Some(focus) = &live.focus
        {
            focus.focus(window, cx);
        }
        if e.button == MouseButton::Right {
            if let Some((hero, _)) = contact.target(doc, Trigger::Hold) {
                self.cancel();
                return self.living.fire(hero, Trigger::Hold, Some(contact), ui);
            }
            #[cfg(not(target_family = "wasm"))]
            if contact.hero.is_some() && self.living.muse.trigger_rig(true) {
                self.cancel();
                return true;
            }
            return false;
        }
        // Press needs the availability of each trigger in one coordinate system.
        // Preserve the actual double target separately, including its picture.
        let double = contact.target(doc, Trigger::Double);
        let repeat = e.click_count == 2 && live.contact.and_then(|c| c.target(doc, Trigger::Double)) == double;
        let candidates: Vec<_> = [Trigger::Double, Trigger::Tap, Trigger::Hold]
            .into_iter()
            .filter_map(|when| {
                let (hero, index) = contact.target(doc, when)?;
                let mut answer = list(doc, hero)[index].clone();
                answer.spot = None;
                Some(answer)
            })
            .collect();
        #[cfg(not(target_family = "wasm"))]
        let candidates = {
            let mut candidates = candidates;
            live.auto_hero = contact.hero.is_some() && live.muse.has_rig();
            if live.auto_hero && candidates.is_empty() {
                for when in [Trigger::Tap, Trigger::Hold] {
                    candidates.push(Reaction {
                        when,
                        spot: None,
                        clip: None,
                        gesture: None,
                        say: None,
                        sound: None,
                        action: None,
                    });
                }
            }
            candidates
        };
        let pending = live
            .press
            .down(&candidates, Point::default(), ui.engine.mono_ms(), repeat);
        let flushed = pending.is_some_and(|(when, _)| live.dispatch(when, ui));
        live.held = !candidates.is_empty();
        live.contact = live.held.then_some(contact);
        live.held || flushed
    }

    pub(crate) fn awaiting_hold(&self) -> bool {
        self.living.held && self.living.press.deadline().is_some()
    }

    pub(crate) fn up(&mut self, at: At, ui: &UiCx) -> bool {
        self.drag(at);
        let live = &mut self.living;
        if !std::mem::take(&mut live.held) {
            return false;
        }
        if let Some((when, _)) = live.press.up(ui.engine.mono_ms()) {
            live.dispatch(when, ui);
        }
        if live.press.deadline().is_none() {
            live.contact = None;
        }
        true
    }

    pub(crate) fn cancel(&mut self) {
        self.living.press.cancel();
        self.living.wake = None;
        self.living.held = false;
        self.living.contact = None;
        #[cfg(not(target_family = "wasm"))]
        {
            self.living.auto_hero = false;
        }
    }

    fn drag(&mut self, at: At) {
        if self.living.held
            && let Some(contact) = self.living.contact
        {
            let d = at - contact.position;
            if d.x.abs() > px(6.) || d.y.abs() > px(6.) {
                self.cancel();
            }
        }
    }

    pub(crate) fn hover(&mut self, area: &StageArea, at: At, ui: &UiCx) -> bool {
        self.drag(at);
        let live = &mut self.living;
        let Some(doc) = live.doc.as_deref() else { return false };
        if !live.has_hover {
            return false;
        }
        let contact = Contact::new(doc, area, at, false);
        let target = contact.and_then(|c| c.target(doc, Trigger::Hover));
        if live.hover == target {
            return false;
        }
        live.hover = target;
        target.is_some_and(|(hero, _)| live.fire(hero, Trigger::Hover, contact, ui))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use au_home::react::Showing;

    #[test]
    fn editing_placement_keeps_the_active_character_until_media_changes() {
        let mut doc = HomeSlice::default().doc;
        Arc::make_mut(&mut doc).hero = Some(
            serde_json::from_value(serde_json::json!({
                "art":{"kind":"builtin","id":"muse-01"},
                "reactions":[{"when":"playing","clip":{"kind":"file","path":"test.skel"}}]
            }))
            .expect("hero"),
        );
        let mut live = Living::default();
        assert!(live.set_document(&doc));
        live.muse.stage.fire(list(&doc, true), Trigger::Playing, None);
        let cue = live.muse.stage.showing();
        assert!(matches!(cue, Showing::Lasting(_)));
        for h in [0.7, 1.1, 1.3] {
            Arc::make_mut(&mut doc).hero.as_mut().expect("hero").height = h;
            assert!(!live.set_document(&doc));
            assert_eq!(live.muse.stage.showing(), cue);
        }
        Arc::make_mut(&mut doc).hero.as_mut().expect("hero").reactions.clear();
        live.set_document(&doc);
        assert!(matches!(live.muse.stage.showing(), Showing::Loop));
    }
}
