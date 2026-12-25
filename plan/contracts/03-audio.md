# 03 · Audio

## Backend

Desktop and web implement this in `au-audio`. On Android Kotlin does the work on Media3, behind an adapter in `au-ffi`; that is why events are pushed and nothing here is generic or borrowed. Android's `tap()` is `None`; its visualisers feed the analyser from Kotlin (AND-07).

```rust
pub struct PlayToken(pub u64);         // unique per load; every event carries it, stale tokens are ignored
pub struct PlayItem { pub token: PlayToken, pub track: TrackId, pub source: StreamSource, pub format: AudioFormat,
                      pub gain: ReplayGain, pub trim: Trim, pub duration_ms: u32, pub album: Option<AlbumId> /* of the version that plays */, pub mix: Option<MixPlan> }
pub struct MixPlan { pub out_ms: u32 /* in the previous track */, pub in_ms: u32 /* in this one */, pub length_ms: u32, pub tempo_ratio: f32, pub pitch_semitones: f32, pub bass_swap_ms: u32 }

pub trait AudioEvents: MaybeSend + MaybeSync { fn on(&self, event: AudioEvent); }     // the engine's ear. Returns at once, keeps the order, drops nothing. Only the sending end of a queue, so nothing holds itself alive
pub trait AudioBackend: MaybeSend + MaybeSync {
    fn start(&self, events: Arc<dyn AudioEvents>);        // once, before anything else
    fn load(&self, item: PlayItem, start_ms: u32, autoplay: bool);
    fn preload_next(&self, item: Option<PlayItem>);      // None clears it
    fn play(&self); fn pause(&self); fn stop(&self);
    fn seek(&self, token: PlayToken, ms: u32, seq: u32);  // in this song and no other: another one may just have begun. seq counts up from 1 for every load
    fn set_dsp(&self, dsp: DspSettings);                  // whole value, applied atomically at a buffer boundary
    fn set_loop(&self, range: Option<Span>);
    fn set_ambient(&self, layers: Vec<AmbientLayer>);
    fn sound(&self, path: String, volume: f32);           // a short one over the music: skins and living art. Also while paused
    fn set_output(&self, device: Option<String>);         // None = follow the system default
    fn outputs(&self) -> Vec<OutputDevice>;
    fn tap(&self) -> Option<Arc<dyn PcmTap>>;             // None when the platform cannot provide samples
}
pub enum AudioEvent {
    Loaded { token: PlayToken, format: AudioFormat, duration_ms: u32 }, Started { token: PlayToken }, Paused { token: PlayToken },
    Position { token: PlayToken, seq: u32, ms: u32, at_mono_ms: u64, heard_ms: u32 },     // 4 per second. seq = the newest seek this already contains, 0 = none
    Waiting { token: PlayToken, on: bool } /* no data to play */, Buffered { token: PlayToken, spans: Vec<Span> } /* once a second at most, up to 16 */, Advanced { from: PlayToken, to: PlayToken, heard_ms: u32 /* of `from` */ },   // gapless or crossfade hand-over
    Ended { token: PlayToken, heard_ms: u32 }, Failed { token: PlayToken, error: CoreError }, Stored { token: PlayToken, path: String },      // the whole stream is on disk, untouched
    OutputsChanged { devices: Vec<OutputDevice> }, OutputLost { device: String },
}
pub struct OutputDevice { pub key: String, pub name: String, pub kind: OutputKind, pub is_default: bool, pub sample_rate_hz: Option<u32> }
pub enum OutputKind { Speakers, Headphones, Bluetooth, Usb, Hdmi, Cast, Unknown }
pub struct Span { pub start_ms: u32, pub end_ms: u32 }
pub struct AmbientLayer { pub sound: String, pub volume: f32 }
pub trait PcmTap: MaybeSend + MaybeSync { fn latest(&self, out: &mut [f32]) -> TapInfo; }   // newest mono samples before the volume, lock-free
pub struct TapInfo { pub sample_rate_hz: u32, pub written: u32, pub playing: bool }
```

- Backend methods never block and never fail; failures arrive as events. The path of a `sound` is one of [`Files`](01-core.md#platform). One that cannot be played is silence. It never touches the music, its position or the visualisers.
- The engine ignores a `Position` whose `seq` is older than its last seek, so the time never jumps back.
- `Failed` with the token of the preloaded song means: it will not follow. The engine resolves it again or takes another version while the current one plays on. It changes nothing about the playing song and is none of the three failures that stop playback.
- A stream that fails after its `expires_at` is resolved anew and loaded at the same position. That is no failure either. The backend itself never asks for a new address.
- A stream is loaded half a minute ahead. On a network that is not metered it is loaded to its end, after every other stream has its half minute, so that `Stored` comes early.
- `heard_ms` is how much of the song has reached the output since `load`, in song time: at half speed 60 s of listening are 30 s. The backend counts it, because only it sees every turn of a loop. Seeks, pauses and skipped silence add nothing.
- `Advanced` is the only way the engine learns that the preloaded track started: its first frame has reached the output, after every delay in the chain. The engine then moves the queue and preloads again.
- `OutputLost` pauses playback. It never jumps to loudspeakers on its own. The next `play` opens the wished output again, or the default one when that is not there.
- `Paused` comes only after `pause` or `OutputLost`: it counts as the wish of the user. Missing data is `Waiting`.
- `OutputDevice.key` stays the same after reconnecting and restarting. Cast devices are outputs too, with keys like `cast:<id>` (CON-05).
- `PlayItem.mix` says how to blend the previous track into this one. `None`: gapless, or the crossfade from the settings. Only automix (DIS-06) fills it.
- `AmbientLayer.sound`: `rain`, `brown-noise`, `vinyl`, `cafe`, `fire`, `wind`, `train`, `waves`.

## DSP settings

```rust
pub struct DspSettings { pub volume: f32, pub muted: bool, pub gain_mode: GainMode, pub preamp_db: f32, pub eq: Option<EqCurve>,
    pub crossfade_ms: u32, pub speed: f32, pub pitch_semitones: f32, pub balance: f32, pub mono: bool, pub skip_silence: bool,
    pub crossfade_on_skip: bool, pub fade_on_pause: bool }
pub enum GainMode { Off, Track, Album, Auto }     // Auto = Album when the neighbour is from the same album, else Track
pub struct EqCurve { pub preamp_db: f32, pub bands: Vec<EqBand> }   // exactly 10
pub struct EqBand { pub shape: EqShape, pub freq_hz: f32, pub gain_db: f32, pub q: f32, pub on: bool }
pub enum EqShape { Peak, LowShelf, HighShelf }
```

| Field | Range | Default |
|---|---|---|
| `volume` | 0 to 1 (slider position; amplitude = `v^3`) | 0.8 |
| `preamp_db`, band `gain_db` | -15 to +15 | 0 |
| `crossfade_ms` | 0 to 12000 (0 = gapless) | 0 |
| `speed` | 0.5 to 2.0, pitch preserved | 1.0 |
| `pitch_semitones` | -12 to +12 | 0 |
| `balance` | -1 to +1 | 0 |

- Default band centres: 31.5, 63, 125, 250, 500, 1000, 2000, 4000, 8000, 16000 Hz, Q 1.41.
- With `fade_on_pause` (on by default), pausing fades the song out over 30 ms, otherwise it stops at once.
- With `crossfade_on_skip` (off by default), a skip during playback uses an equal-power fade limited to the shortest of `crossfade_ms`, the decoded audio left and four seconds.
- Crossfade is skipped between two consecutive tracks of the same album (it would break gapless albums).
- Processing order: decode → trim → skip silence → stretch (speed, pitch) → replay gain → EQ → crossfade mix → ambient mix → balance and mono → volume → limiter (-1 dBFS) → output.

## Chain interface (`au-dsp`)

```rust
pub struct Block<'a> { pub samples: &'a mut [f32], pub channels: usize, pub sample_rate: u32 }   // interleaved
pub trait Node: Send { fn configure(&mut self, dsp: &DspSettings, sample_rate: u32, channels: usize); fn process(&mut self, block: Block<'_>); fn reset(&mut self); }
pub trait LengthNode: Send {                    // skipping silence, and speed with pitch: the two steps that change the length
    fn configure(&mut self, dsp: &DspSettings, sample_rate: u32, channels: usize);
    fn process(&mut self, input: &[f32], output: &mut [f32]) -> Moved;     // one straight piece of the song: it either passes frames on or skips some (made = 0), never both
    fn finish(&mut self, output: &mut [f32]) -> usize;     // nothing follows: hands out what is still inside, until it says 0
    fn delay_frames(&self) -> usize;            // positions are corrected by this
    fn reset(&mut self);
}
pub struct Moved { pub used: usize, pub made: usize }      // frames read from `input`, frames written to `output`
```

- Position is counted in frames of the song: what the first `LengthNode` has used, minus what still waits behind it, in song time. So it stays right at any speed, and jumps over silence that was skipped. Because a call never mixes passing and skipping, every frame that is heard has one place in the song.
- A new speed or pitch keeps what a node holds in its delay line, also across the join of two songs.

- `process` runs on the audio thread: no allocation, no lock, no logging, no panic.
- Parameter changes ramp over 20 ms, so nothing clicks.

## Verified library facts (2026-12-24)

- Symphonia 0.6.1 has **no Opus decoder** and **no gapless support for AAC/MP4**. Opus comes from `opus-pure`, wrapped as a Symphonia decoder; AAC trims come from the `iTunSMPB` tag. An exact seek in Opus begins 400 ms earlier. The calls that work: [SPK-04](../spikes/SPK-04.md).
- `symphonia-adapter-fdk-aac` links Fraunhofer FDK AAC, whose licence is not GPL-compatible. Never add it. HE-AAC is `Unsupported` locally and is requested transcoded from servers.
- cpal 0.18 on the web has two backends: Web Audio (stable Rust, main thread) and `audioworklet` (nightly, needs atomics and cross-origin isolation). SPK-02 picks one.
