//! The same player on different outputs, with the same database across restarts.
#![cfg(test)]

use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use au_contracts::audio::{DspSettings, EqCurve, EqShape, GainMode, OutputDevice, OutputKind};
use au_contracts::engine::{
    EngineApi, EqOrigin, Intent, Notice, PlaybackIntent, Quality, Query, QueryResult, SettingKey, SettingsIntent,
    SoundIntent, SoundSlice,
};
use au_contracts::ids::EqProfileId;
use au_contracts::platform::Files;
use au_engine::{Engine, EngineBuilder};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::settings::SettingsRepo;
use au_testkit::{AudioCall, FakeAudio, FakeFiles, FakePlatform, FakeRuntime};

struct Kit {
    rt: Arc<FakeRuntime>,
    db: Db,
    files: Arc<FakeFiles>,
    audio: Arc<FakeAudio>,
    engine: Engine,
}

fn outputs(default: &str) -> Vec<OutputDevice> {
    [
        ("desk", OutputKind::Speakers),
        ("phones", OutputKind::Headphones),
        ("cast:room", OutputKind::Cast),
    ]
    .into_iter()
    .map(|(key, kind)| OutputDevice {
        key: key.into(),
        name: format!("My {key}"),
        kind,
        is_default: default == key,
        sample_rate_hz: None,
    })
    .collect()
}

fn curve() -> EqCurve {
    let mut curve = EqCurve::flat();
    curve.bands[1].gain_db = -5.0;
    curve
}

impl Kit {
    fn new() -> Self {
        let rt = FakeRuntime::new();
        let db = rt
            .block_on(Db::open(
                DbConfig {
                    location: DbLocation::Memory,
                    readers: 1,
                },
                rt.clone(),
            ))
            .expect("open database");
        Self::open(rt, db, "desk")
    }

    fn open(rt: Arc<FakeRuntime>, db: Db, default: &str) -> Self {
        let files = FakeFiles::new();
        let audio = FakeAudio::new(rt.clone());
        audio.set_outputs(outputs(default));
        let engine = EngineBuilder {
            rt: rt.clone(),
            platform: FakePlatform::new(),
            files: files.clone(),
            db: Some(db.clone()),
            net: None,
            audio: audio.clone(),
            factories: Default::default(),
            hooks: Default::default(),
        }
        .build();
        rt.block_on(engine.ready());
        rt.run_until_idle();
        Self {
            rt,
            db,
            files,
            audio,
            engine,
        }
    }

    fn restart(self, default: &str) -> Self {
        self.rt.block_on(self.engine.shutdown());
        Self::open(self.rt, self.db, default)
    }

    fn play(&self, intent: PlaybackIntent) {
        self.engine.dispatch(Intent::Playback(intent));
        self.rt.run_until_idle();
    }

    fn sound(&self, intent: SoundIntent) {
        self.engine.dispatch(Intent::Sound(intent));
        self.rt.run_until_idle();
    }

    fn select(&self, key: &str) {
        self.play(PlaybackIntent::SelectOutput {
            device: Some(key.into()),
        });
    }

    fn remember(&self, key: &str) {
        self.sound(SoundIntent::SaveDevice { device: key.into() });
    }

    fn dsp(&self) -> DspSettings {
        self.engine.slices().playback.borrow().dsp.clone()
    }

    fn slice(&self) -> Arc<SoundSlice> {
        self.engine.slices().sound.borrow().clone()
    }

    fn notices(&self) -> Vec<Notice> {
        let mut notices = Vec::new();
        while let Poll::Ready(notice) = self
            .engine
            .next_notice()
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            notices.push(notice);
        }
        notices
    }

    fn save_curve(&self) -> EqProfileId {
        self.sound(SoundIntent::SaveEq {
            id: None,
            name: "Early".into(),
            curve: curve(),
        });
        self.slice().active_eq.expect("saved EQ selected")
    }
}

#[test]
fn setting_volume_unmutes_at_the_requested_level_in_one_step() {
    let k = Kit::new();
    k.play(PlaybackIntent::SetVolume { value: 0.67 });
    for value in [0.67, 0.23] {
        k.play(PlaybackIntent::SetMuted { on: true });
        let from = k.audio.calls().len();
        k.play(PlaybackIntent::SetVolume { value });
        assert!(!k.dsp().muted);
        assert_eq!(k.dsp().volume, value);
        assert_eq!(&k.audio.calls()[from..], &[AudioCall::Dsp(k.dsp())]);
    }
}

#[test]
fn unmute_remembers_the_last_positive_level_and_handles_a_silent_start() {
    let k = Kit::new();
    k.play(PlaybackIntent::SetVolume { value: 0.34 });
    k.play(PlaybackIntent::SetMuted { on: true });
    k.play(PlaybackIntent::SetMuted { on: false });
    assert_eq!(k.dsp().volume, 0.34);
    k.play(PlaybackIntent::SetVolume { value: 0.0 });
    assert_eq!(k.dsp().volume, 0.0);
    k.play(PlaybackIntent::SetMuted { on: false });
    assert_eq!(k.dsp().volume, 0.34);
    k.play(PlaybackIntent::SetVolume { value: 0.0 });
    let k = k.restart("desk");
    assert_eq!(k.dsp().volume, 0.0);
    k.play(PlaybackIntent::SetMuted { on: false });
    assert_eq!(k.dsp().volume, 0.1);
    assert!(!k.dsp().muted);
}

#[test]
fn unmute_does_not_restore_the_previous_outputs_volume() {
    let k = Kit::new();
    k.play(PlaybackIntent::SetVolume { value: 0.85 });
    k.play(PlaybackIntent::SetVolume { value: 0.0 });
    k.select("phones");
    assert_eq!(k.dsp().volume, 0.0);
    k.play(PlaybackIntent::SetMuted { on: false });
    assert_eq!(k.dsp().volume, 0.1);
}

#[test]
fn profile_applies_before_the_first_sound() {
    let k = Kit::new();
    k.select("phones");
    k.remember("phones");
    k.play(PlaybackIntent::SetVolume { value: 0.17 });
    k.save_curve();
    let expected = k.dsp();
    k.select("desk");
    assert_ne!(k.dsp(), expected);
    let from = k.audio.calls().len();
    k.select("phones");
    assert_eq!(
        &k.audio.calls()[from..],
        &[
            AudioCall::Dsp(expected.clone()),
            AudioCall::Output(Some("phones".into()))
        ]
    );
    let k = k.restart("phones");
    assert_eq!(k.audio.calls().first(), Some(&AudioCall::Dsp(expected.clone())));
    assert_eq!(k.dsp(), expected);
    k.audio.set_outputs(outputs("desk"));
    k.rt.run_until_idle();
    assert_eq!(k.dsp(), DspSettings::default());
}

#[test]
fn unknown_device_uses_default() {
    let k = Kit::new();
    assert!(k.notices().iter().all(|n| n.key != "sound.offer"), "the first device");
    k.play(PlaybackIntent::SetVolume { value: 0.47 });
    k.remember("desk");
    k.play(PlaybackIntent::SetVolume { value: 0.22 });
    k.notices();
    k.select("phones");
    assert_eq!(k.dsp().volume, 0.47);
    k.select("desk");
    k.select("phones");
    let offers: Vec<_> = k.notices().into_iter().filter(|n| n.key == "sound.offer").collect();
    assert_eq!(offers.len(), 1);
    assert!(matches!(
        &offers[0].action,
        Some(Intent::Sound(SoundIntent::SaveDevice { device })) if device == "phones"
    ));
    assert_eq!(offers[0].args["name"], "My phones");

    // Asked once is enough, also after a restart.
    let k = k.restart("desk");
    k.select("phones");
    assert!(k.notices().iter().all(|n| n.key != "sound.offer"));
}

#[test]
fn change_while_on_device_saves_to_it() {
    let k = Kit::new();
    k.remember("desk");
    k.play(PlaybackIntent::SetVolume { value: 0.31 });
    k.select("phones");
    k.play(PlaybackIntent::SetVolume { value: 0.52 });
    k.select("desk");
    assert_eq!(k.dsp().volume, 0.31);
    let k = k.restart("desk");
    assert_eq!(k.dsp().volume, 0.31);
    k.select("phones");
    assert_eq!(k.dsp().volume, 0.52);
    k.select("desk");
    k.sound(SoundIntent::ForgetDevice { device: "desk".into() });
    assert_eq!(k.dsp().volume, 0.52);
    assert!(k.slice().devices.is_empty());
}

#[test]
fn holds_eq_gain_quality_volume() {
    let k = Kit::new();
    k.remember("desk");
    let id = k.save_curve();
    k.play(PlaybackIntent::SetGainMode { mode: GainMode::Track });
    k.play(PlaybackIntent::SetVolume { value: 0.26 });
    k.engine.dispatch(Intent::Settings(SettingsIntent::Set {
        key: SettingKey::PlaybackQualityWifi,
        value: serde_json::json!(Quality::Kbps128),
    }));
    k.rt.run_until_idle();
    k.play(PlaybackIntent::SetMono { on: true });
    let k = k.restart("phones");
    let profile = &k.slice().devices[0];
    assert_eq!(profile.device, "desk");
    assert_eq!(profile.name, "My desk");
    assert_eq!(profile.eq, Some(id));
    assert_eq!(profile.gain_mode, Some(GainMode::Track));
    assert_eq!(profile.quality, Some(Quality::Kbps128));
    assert_eq!(profile.volume, Some(0.26));
    assert_eq!(k.engine.slices().settings.borrow().quality_wifi(), Quality::Original);
    assert_eq!(k.dsp().eq, None);
    k.select("desk");
    assert_eq!(k.engine.slices().settings.borrow().quality_wifi(), Quality::Kbps128);
    assert_eq!(k.engine.slices().settings.borrow().quality_metered(), Quality::Kbps128);
    assert_eq!(k.dsp().eq, Some(curve()));
    assert_eq!(k.dsp().gain_mode, GainMode::Track);
    assert_eq!(k.dsp().volume, 0.26);
    assert!(k.dsp().mono);
    k.remember("cast:room");
    k.select("cast:room");
    k.play(PlaybackIntent::SetEq { curve: Some(curve()) });
    assert_eq!(k.dsp().eq, None);
    assert_eq!(k.slice().active_eq, None);
    assert_eq!(k.dsp().volume, 0.26);
    assert_eq!(
        k.slice().devices.iter().find(|p| p.device == "cast:room").unwrap().eq,
        None
    );
}

#[test]
fn restoring_network_defaults_preserves_the_active_device_limit() {
    let k = Kit::new();
    let set = |key, quality: Quality| {
        k.engine.dispatch(Intent::Settings(SettingsIntent::Set {
            key,
            value: serde_json::json!(quality),
        }));
        k.rt.run_until_idle();
    };
    let export = || {
        let QueryResult::PreferencesBackup(data) = k.rt.block_on(k.engine.query(Query::ExportPreferences)).unwrap()
        else {
            panic!("expected backup")
        };
        data
    };
    let restore = |data: au_contracts::platform::Private| {
        k.rt.block_on(k.engine.query(Query::PreviewRestore { data: data.clone() }))
            .unwrap();
        k.engine
            .dispatch(Intent::Settings(SettingsIntent::RestorePreferences { data }));
        k.rt.run_until_idle();
        assert!(k.notices().iter().any(|n| n.key == "sources.preferences-restored"));
        assert_eq!(k.slice().devices[0].quality, Some(Quality::Kbps128));
        assert_eq!(k.engine.slices().settings.borrow().quality_wifi(), Quality::Kbps128);
        assert_eq!(k.engine.slices().settings.borrow().quality_metered(), Quality::Kbps128);
    };

    set(SettingKey::PlaybackQualityMetered, Quality::Kbps96);
    let metered_only = export();
    set(SettingKey::PlaybackQualityMetered, Quality::Kbps192);
    k.remember("desk");
    set(SettingKey::PlaybackQualityWifi, Quality::Kbps128);
    let original = export();
    restore(original.clone());

    // A missing Wi-Fi key keeps the network default, even while the device masks it.
    k.select("phones");
    set(SettingKey::PlaybackQualityWifi, Quality::Kbps320);
    k.select("desk");
    restore(metered_only);
    k.select("phones");
    assert_eq!(k.engine.slices().settings.borrow().quality_wifi(), Quality::Kbps320);
    assert_eq!(k.engine.slices().settings.borrow().quality_metered(), Quality::Kbps96);
    k.select("desk");
    restore(original);
    let k = k.restart("desk");
    assert_eq!(k.engine.slices().settings.borrow().quality_wifi(), Quality::Kbps128);
    k.select("phones");
    assert_eq!(k.engine.slices().settings.borrow().quality_wifi(), Quality::Original);
    assert_eq!(k.engine.slices().settings.borrow().quality_metered(), Quality::Kbps192);
}

#[test]
fn deleted_eq_falls_back() {
    let k = Kit::new();
    k.remember("desk");
    let id = k.save_curve();
    k.play(PlaybackIntent::SetVolume { value: 0.4 });
    k.play(PlaybackIntent::SetGainMode { mode: GainMode::Album });
    let mut expected = k.slice().devices[0].clone();
    assert_eq!(expected.eq.take(), Some(id));
    k.sound(SoundIntent::DeleteEq { id });
    assert_eq!(k.slice().active_eq, None);
    assert_eq!(k.dsp().eq, None);
    assert_eq!(k.slice().devices, [expected.clone()]);
    let repo = SettingsRepo::new(k.db.clone());
    assert_eq!(k.rt.block_on(repo.device_profiles()).unwrap(), [expected]);
    k.select("phones");
    k.select("desk");
    assert_eq!(k.dsp().eq, None);
    assert_eq!(k.dsp().volume, 0.4);
}

#[test]
fn import_reads_autoeq_and_equalizer_apo() {
    let k = Kit::new();
    let import = |name: &str, text: &str| {
        k.sound(SoundIntent::ImportEq {
            name: name.into(),
            text: text.into(),
        });
    };
    import("Auto", "Preamp: -4 dB\nFilter 1: ON PK Fc 700 Hz Gain 4 dB Q 1.5");
    let auto = k.dsp().eq.unwrap();
    assert_eq!(auto.preamp_db, -4.0);
    assert_eq!(auto.bands[0].freq_hz, 700.0);
    assert_eq!(auto.bands[0].q, 1.5);
    import(
        "APO",
        "Filter: ON LS Fc 50 Hz Gain 1 dB\nFilter: OFF HS Fc 5000 Hz Gain -2 dB",
    );
    let apo = k.dsp().eq.unwrap();
    assert_eq!(apo.bands[0].shape, EqShape::LowShelf);
    assert!(!apo.bands[1].on);
    assert_eq!(
        k.slice()
            .eq_profiles
            .iter()
            .filter(|p| p.origin == EqOrigin::Imported)
            .count(),
        2
    );
    k.notices();
    import("Broken", "# header\nPreamp: -2 dB\nFilter: ON XYZ");
    let error = k.notices().into_iter().find(|n| n.key == "sound.invalid-line").unwrap();
    assert_eq!(error.args["line"], "3");
    assert_eq!(k.dsp().eq, Some(apo));
    import("Long", &"Filter: ON PK Fc 200 Hz Gain 1 dB Q 1\n".repeat(12));
    let warning = k.notices().into_iter().find(|n| n.key == "sound.omitted").unwrap();
    assert_eq!(warning.args["count"], "2");
}

#[test]
fn builtin_presets_cannot_be_changed() {
    let k = Kit::new();
    let bass = k.slice().eq_profiles.iter().find(|p| p.name == "bass").unwrap().clone();
    assert_eq!(bass.origin, EqOrigin::Builtin);
    k.sound(SoundIntent::DeleteEq { id: bass.id });
    k.sound(SoundIntent::SaveEq {
        id: Some(bass.id),
        name: bass.name.clone(),
        curve: curve(),
    });
    let copy = k.slice().active_eq.expect("copy");
    assert_ne!(copy, bass.id);
    let k = k.restart("desk");
    let slice = k.slice();
    assert!(slice.eq_profiles.contains(&bass));
    let saved = slice.eq_profiles.iter().find(|p| p.id == copy).unwrap();
    assert_eq!(saved.origin, EqOrigin::User);
    assert_eq!(saved.curve, curve());
    k.play(PlaybackIntent::SetEq {
        curve: Some(bass.curve),
    });
    k.remember("desk");
    let k = k.restart("desk");
    assert_eq!(k.slice().active_eq, Some(bass.id));
}

#[test]
fn optional_headphone_index() {
    let k = Kit::new();
    let search = || {
        let query = Query::Headphones {
            text: "mx100".into(),
            limit: 1,
        };
        let QueryResult::Headphones(hits) = k.rt.block_on(k.engine.query(query)).unwrap() else {
            panic!("expected headphone results");
        };
        hits
    };
    assert!(search().is_empty());
    k.sound(SoundIntent::UseHeadphones { key: "a".into() });
    assert!(k.notices().iter().any(|n| n.key == "sound.no-index"));
    let data = b"AUEQ1\na\tMX-100\tLab\tPreamp: -3 dB\nb\tMX-100\tLab 2\tPreamp: -4 dB\n";
    k.rt.block_on(k.files.write("/data/headphones.aueq", data.to_vec()))
        .unwrap();
    let hits = search();
    assert_eq!(hits.len(), 1);
    k.sound(SoundIntent::UseHeadphones {
        key: hits[0].key.clone(),
    });
    assert_eq!(k.dsp().eq.unwrap().preamp_db, -3.0);
    assert!(k.slice().eq_profiles.iter().any(|p| p.origin == EqOrigin::Headphones));
}

#[test]
fn unsaved_curve_stays_on_its_device() {
    let k = Kit::new();
    k.remember("desk");
    k.play(PlaybackIntent::SetEq { curve: Some(curve()) });
    assert_eq!(k.slice().active_eq, None);
    k.remember("desk");
    k.select("phones");
    assert_eq!(k.dsp().eq, None);
    let k = k.restart("desk");
    assert_eq!(k.dsp().eq, Some(curve()));
    k.play(PlaybackIntent::SetEq { curve: None });
    let k = k.restart("desk");
    assert_eq!(k.dsp().eq, None);
}

#[test]
fn deleting_a_copy_does_not_delete_the_default() {
    let k = Kit::new();
    let original = k.save_curve();
    k.remember("desk");
    k.sound(SoundIntent::SaveEq {
        id: None,
        name: "Copy".into(),
        curve: curve(),
    });
    let copy = k.slice().active_eq.unwrap();
    assert_ne!(original, copy);
    k.sound(SoundIntent::DeleteEq { id: copy });
    assert_eq!(k.dsp().eq, None);
    k.select("phones");
    assert_eq!(k.slice().active_eq, Some(original));
    assert_eq!(k.dsp().eq, Some(curve()));
}

#[test]
fn failed_save_keeps_the_last_sound() {
    let k = Kit::new();
    let original = k.save_curve();
    let from = k.audio.calls().len();
    k.notices();
    k.sound(SoundIntent::SaveEq {
        id: None,
        name: "Early".into(),
        curve: EqCurve::flat(),
    });
    assert!(k.notices().iter().any(|n| n.key == "spine.conflict"));
    assert_eq!(k.audio.calls().len(), from);
    assert_eq!(k.slice().active_eq, Some(original));
    assert_eq!(k.dsp().eq, Some(curve()));
    k.play(PlaybackIntent::SetVolume { value: 0.39 });
    assert_eq!(k.dsp().volume, 0.39);
}
