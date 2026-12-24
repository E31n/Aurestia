# SPK-04 · Decoding, gapless joins, Opus, time-stretching

**Question:** Can one desktop audio path decode FLAC, MP3, Opus and AAC gaplessly, stretch speed and pitch without clicks, and play ten minutes through cpal under full CPU load; and which Opus decoder and stretcher should `au-audio`/`au-dsp` use?

**Answer:** Yes. Use **Symphonia 0.6.1** + **`opus-pure` 0.2.7** wrapped as a Symphonia `AudioDecoder` + **`timestretch` 0.17.0** + **cpal 0.18.2**. FLAC joins are bit-exact, MP3 (LAME) and Opus (pre-skip) joins are at frame 48,000 with no click, Opus decodes at **235.2× real time** (235–371× across runs) with **138.40 dB** SNR against ffmpeg and **0 allocations** in steady decode, `timestretch` keeps 440 Hz within **0.000 cents** with no doubled clicks, and 10 minutes of cpal playback under all-core load had **0 underruns**. `opus-decoder` is rejected (2.7× real time, 1.5 M allocations per 60 s); `signalsmith-stretch` is rejected (C++/bindgen requires libclang, fails `wasm32-unknown-unknown`, raw stream delay 5,760 frames vs `timestretch`'s 0).

**Measured** — Intel Core Ultra 5 225H (14 logical CPUs, 23.4 GiB RAM), Windows 11 10.0.26340 x64, Rust 1.100.1 (MSVC), ffmpeg 9.1, release build, shared `au-target` on D:. Output device: WASAPI `Headphones (Realtek(R) Audio)`, F32 stereo 48000 Hz, buffer 480 frames. The PC was shared with other build jobs; the final run is the source of the numbers below, with signalsmith feature-run numbers labelled separately.

| Target | Result |
|---|---|
| FLAC two halves: exact sample count, max error < 1e-4 | **96,000 / 96,000 frames, max error 0.000000000** |
| MP3 LAME two halves: join within 1 ms, no click | **join frame 48,000 (offset 0 samples), seam step 0.045813 vs local max 0.047758 (ratio 0.959)** |
| Opus pre-skip two halves: join within 1 ms, no click | **opus-pure: join 48,000 (offset 0), seam step 0.043370, local max 0.049752 (ratio 0.872)**; opus-decoder: ratio 0.872 |
| Opus 60 s @ 160 kbps, SNR vs ffmpeg ≥ 60 dB | **opus-pure 138.40 dB, max diff 0.000000**; opus-decoder 86.04 dB, max diff 0.000030 |
| Opus 60 s speed | **opus-pure 255.15 ms = 235.2× real time** (168.68–255.15 ms, 235–371× across runs); opus-decoder 22,022.89 ms = 2.7× real time (19.8–22.0 s, 2.7–3.1× across runs) |
| Opus allocations (mmap/alloc count per 60 s decode, after warm-up) | **opus-pure 0 allocations / 0 bytes**; opus-decoder **1,508,087 allocations / 315,272,176 bytes** |
| Opus decoded length vs ffmpeg (60 s) | both **2,880,000 frames**, 2 channels |
| Stretch 0.75× / 1.5× 440 Hz tone within 3 cents | **timestretch: 440.000 Hz (-0.000 / -0.000 cents)**; signalsmith: 439.997 Hz (-0.011) / 439.993 Hz (-0.029) |
| Click track, no doubled clicks (12 clicks, 0.75× / 1.5×) | **timestretch 12/12 and 12/12**; signalsmith 12/12 and 12/12 |
| Stretch speed on 5 s mono tone (0.75×) | **timestretch 89.22 ms = 56.0× real time** (41.3–59.8× in two feature runs); signalsmith 63.63 ms = 78.6× (78.6–115.3× across two runs) |
| Stretch output delay, positions correction | **timestretch: output delay 0 frames**, `startup_source_frames=2560` (53.3 ms source prefetch), `output_alignment_delay_frames=0`, `control_quantum_frames=12800`; signalsmith raw streaming delay 5,760 frames (120 ms = input_latency 2880 + output_latency 2880), measured onset 10560 from burst at 4800 |
| Speed+pitch change while playing: no click, delay | **timestretch: applied_at == requested_at (0 frames), audible threshold +512 frames (~10.7 ms), click ratio 0.985**, 439.99 → 493.89 Hz (target 493.88); signalsmith: click ratio 0.907, audible +2048 frames (~42.7 ms), 439.99 → 494.50 Hz |
| AAC iTunSMPB trim | **tagged/untagged decode 97,280 frames; tag says priming 1024, padding 256, original 96,000; hand-trim recovers 96,000, SNR 64.83 dB vs original**; without tag there are **+1,280 frames (26.667 ms)** extra |
| 10 min cpal playback, 0 underruns, all cores loaded | **600.03 s playback, 59,999 callbacks, 28,801,152/28,801,152 frames filled, 0 underrun events, 0 underrun frames, 0 cpal errors; normal-priority load exit 0, below-normal load exit 0** (details below) |
| wasm32-unknown-unknown without C toolchain | **builds and runs** (Node 24.6.0 WebAssembly export returned bits 15/15: timestretch render, opus-pure encode+decode, opus-decoder decode, Symphonia in-memory WAV probe+decode); **cpal 0.18.2 also compiles** (not browser-run); signalsmith fails (needs `clang++`) |
| aarch64-linux-android compile | **passes** for Symphonia 0.6.1, opus-pure 0.2.7, opus-decoder 0.1.1, timestretch 0.17.0 and cpal 0.18.2 |

## Environment, fixtures and sources

- Rust 1.100.1; `[toolchain]` component rustfmt/clippy; targets `wasm32-unknown-unknown` and `aarch64-linux-android` installed.
- Fixtures are made by [`spikes/SPK-04/fixtures.sh`](../spikes/SPK-04/fixtures.sh) with ffmpeg 9.1, then the script appends an iTunes `----`/`mean=com.apple.iTunes`/`name=iTunSMPB` atom to `aac_tagged.m4a` itself (`python3`/`python` needed); `ffmpeg` does not write `iTunSMPB` (it writes an `elst` edit list instead).
- The spike binary is a standalone workspace in `spikes/SPK-04/`; run with `cargo run --release --manifest-path spikes/SPK-04/Cargo.toml`. It creates and removes `D:/Files/Projects/au-tmp/SPK-04-<random>/` on every run.
- Licence review (all fit GPL-3.0-only): Symphonia 0.6.1 MPL-2.0 (`#![forbid(unsafe_code)]`); opus-pure 0.2.7 BSD-3-Clause; opus-decoder 0.1.1 MIT OR Apache-2.0 (`#![forbid(unsafe_code)]`); timestretch 0.17.0 MIT (`#![forbid(unsafe_code)]` in both `timestretch` and `timestretch-core`); cpal 0.18.2 Apache-2.0; signalsmith-stretch 0.1.3 MIT (but C++ behind unsafe FFI).
- `opus-pure` uses SIMD `unsafe` intrinsics on x86/x86_64/NEON (134 `unsafe` occurrences including tests; no C/FFI, no build script). There are non-test `unwrap`/`expect` calls in internal FFT/band code (e.g. `celt/kiss_fft.rs:1270`, `celt/mdct.rs:24,64`, `celt/bands.rs:1943`), but 414 malformed-packet fuzz cases and all broken fixtures produced 0 panics.
- `opus-decoder` has no `unsafe`, but its decoder allocates many temporary `Vec`s per packet (`celt/mod.rs`, `celt/bands.rs`, `celt/cwds.rs`, `lib.rs` transition/redundancy paths) and uses i16-quantised output; measured 1,508,087 allocations / 315 MB for one 60 s stereo pass, ~3× real time. It also has internal `panic!`/`unreachable!` (e.g. `silk/lpc.rs:19`, `silk/pitch.rs:41`) though our 414 malformed cases did not trigger them.
- `timestretch` keeps prepared sessions allocation-free during processing (its own allocator test covers controls, seek and EOF); construction allocates the FFT plans and buffers. It has `panic!`/`unreachable!` in validated internal geometry paths (`processor/tables.rs:19`, `processor/scheduling.rs`), not on public bad input (API returns `SessionError`).
- `signalsmith-stretch` 0.1.3 is a Rust wrapper around C++ `SignalsmithStretch` (`src/lib.rs` has raw pointers, `unsafe impl Send/Sync`, `debug_assert_eq!` on buffer alignment); `build.rs` runs `cc` and `bindgen`. On this PC without LLVM it fails with `Unable to find libclang`; with a temporary `libclang` wheel it builds natively, but `wasm32-unknown-unknown` fails with `cc-rs: failed to find tool "clang++": program not found`. Also a wrapper bug: `signalsmith_stretch_set_formant_base` calls `setFormantSemitones(frequency)` in `wrapper.cpp:101-102`.

## Symphonia 0.6 calls and observations

Probe/trim fields reported by the new API (mono fixtures, 48 kHz):

| File | Format / codec | sr/ch | num_frames | delay / padding | first packet pts, dur, trim_start, trim_end | iTunSMPB |
|---|---|---|---|---|---|---|
| `sine_full.wav` | wave / PCM | 48000 / 1 | 96000 | None / None | 0, 1152, 0, 0 | no |
| `half1.flac` | flac / FLAC | 48000 / 1 | 48000 | None / None | 0, 4096, 0, 0 | no |
| `half1.mp3` | mp3 / MP3 | 48000 / 1 | 48000 | 1105 / 431 | -1105, 1152, 1105, 0 | no |
| `half1.opus` | ogg / Opus | 48000 / 1 | 48312 | 312 / 648 | 0, 960, 0, 0 | no |
| `aac_tagged.m4a` | isomp4 / AAC | 48000 / 1 | 97280 | None / None | 0, 1024, 0, 0 | yes |

- **Probe:** `get_probe().probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())`; `Hint::with_extension("mp3")`; `format.default_track(TrackType::Audio)`; `track.codec_params.as_ref().and_then(|p| p.audio())`; `track.delay/padding/num_frames`.
- **Decode:** `get_codecs().make_audio_decoder(params, &AudioDecoderOptions::default())`. `AudioDecoderOptions::default()` has `gapless: true` (verified: MP3 `trim_start/trim_end` applied automatically by `MpaDecoder`). `format.next_packet()` now returns `Result<Option<Packet>>`; `Ok(None)` is EOF; `Err(Error::ResetRequired)` means reset the decoder; `Err(Error::DecodeError(_))`/`IoError` are skippable. `decoder.decode(&packet)` returns a `GenericAudioBufferRef`; use `buffer.samples_interleaved()` and `buffer.copy_to_slice_interleaved(&mut vec)`.
- **Seek:** `SeekMode::Accurate` + `SeekTo::Time { time: Time::try_from_secs_f64(0.5)?, track_id: Some(track.id) }` (or `SeekTo::Timestamp { ts: Timestamp::new(frame), track_id }`), then `decoder.reset()`. Accurate seek lands at a packet **at or before** the requested time; `SeekedTo.actual_ts` is the first packet's PTS (same as the next packet's `pts`), and the caller should discard `required_ts - actual_ts` frames. Measurements at 0.5 s (`required_ts = 24000`):
  - WAV: `actual_ts = 23040`, first dur 1152 → discard 960 frames (20.0 ms).
  - FLAC: `actual_ts = 20480`, first dur 4096 → discard 3520 frames (73.3 ms).
  - MP3: `actual_ts = 21935`, first dur 1152 → discard 2065 frames (43.0 ms); `trim_start/trim_end` were 0 after seek.
  - AAC: `actual_ts = 23552`, first dur 1024 → discard 448 frames (9.3 ms).
  - (We did not verify sample-exact alignment beyond timestamps; see Not checked.)
- **Metadata:** raw MP4 free-form tags are exposed in `format.metadata()` (`revision.media.tags`) with key **`com.apple.iTunes:iTunSMPB`** and value `RawValue::String`; read with `format.metadata().skip_to_latest()`/`current()`.
- **AAC/MP4 gapless:** `elst` is read but not applied; untagged and tagged files both decode 97,280 frames for a 96,000-frame source. Parse `iTunSMPB` (hex fields: reserved, priming, padding, original) and trim: `start = priming * channels`, `end = start + original * channels`; recovered 96,000 frames, SNR 64.83 dB vs the 24-bit original. Without the tag the player emits 1,024 priming + 256 padding extra frames (26.667 ms); priming RMS was 0.000564 and trailing RMS 0.000635, so it is not safely silent. `spikes/SPK-04/fixtures.sh` computes the values from ffprobe and writes the `----` atom.
- **MP3/LAME:** the probe values above are the LAME encoder delay/padding (1,105 / 431 samples at 48 kHz). Symphonia reports `track.delay/padding`, starts the first packet at `pts = -delay`, sets `trim_start = 1105`, and its MP3 decoder trims both ends when gapless is on. No manual LAME parsing was needed.
- **Opus:** Symphonia 0.6.1 has no Opus decoder. Its Ogg demuxer recognizes Opus and gives `track.delay = 312` and packet `trim_start = 0`/`trim_end = 648` on the final packet (the pre-skip is in `Track.delay`, not packet `trim_start`). Wrap `opus-pure::OpusDecoder` as an `AudioDecoder`; read pre-skip and gain from `AudioCodecParameters.extra_data` (the complete raw `OpusHead` packet: `[9]` channels, `[10..12]` little-endian pre-skip, `[16..18]` little-endian output gain, `[18]` mapping family must be 0). In `decode_ref`: decode into a 5,760 × channels scratch buffer, drop `pre_skip_remaining` frames (first packets only), then `packet.trim_start` and `packet.trim_end` frames, and copy the remaining interleaved samples into an `AudioBuffer<f32>` (`AudioSpec::new(48_000, channels)`). `reset()` must reset the codec and clear `pre_skip_remaining` (a seek has already passed the pre-skip). This wrapper produces **exactly 48,000 frames** for the 1 s halves and `max_diff = 0.000000000` against the raw `OggOpusReader` + `Trim` path (`packets=51`, `decode_errors=0`, `track_delay=Some(312)`) for both decoders. Raw path: `OggOpusReader::new_strict(file)`, `head.decoder(48_000)?` (sets header output gain), `Trim::new(head, 48_000, channels)?`, `decode(&packet.data, MAX_PACKET_SAMPLES, &mut block)` (5,760 = 120 ms at 48 kHz), `trim.keep(&packet, &block[..n * channels])`; for a streaming device use `read_packet_into(&mut packet)` once (reuses buffer) + `trim.keep_range(&packet, n * channels)`. `MAX_PACKET_SAMPLES`/`MAX_PACKET_BYTES` are exported. `new_strict` requires an EOS page; `new` tolerates live/truncated page boundaries. For looping a seekable file call `reader.rewind()`, `decoder.reset_state()`, a fresh `Trim`, and reset playlist gain.

## Opus decoder comparison (60 s, 160 kbps, stereo)

Timing is decode + trim + copy into a preallocated output Vec (Ogg read 6.56 ms and file read excluded; output capacity reserved before the timed loop); three passes after warm-up, median shown. Allocation count is a second pass after warm-up with a counting global allocator (`start_alloc_count`). ffmpeg 9.1 `-f f32le -ac 2 -ar 48000` gave 2,880,000 reference frames. The shared PC made speed vary across runs (opus-pure 168.68–255.15 ms; opus-decoder 19.8–22.0 s); the final `cargo run --release` produced the primary numbers below.

- **Choose `opus-pure` 0.2.7**: 235.2× real time (255.15 ms for 60 s; 235–371× across runs), 138.40 dB SNR against ffmpeg, zero allocations in steady decode, no panics in fuzz; BSD-3-Clause; pure Rust (SIMD unsafe intrinsics only, no FFI); builds/runs WASM and compiles Android.
- **Reject `opus-decoder` 0.1.1**: 2.7× real time (22,022.89 ms for 60 s; 2.7–3.1× across runs), 86.04 dB SNR (i16-quantised float output, max abs diff 0.000030), 1,508,087 allocations / 315,272,176 bytes during the allocation pass. Its per-packet `vec!` allocations are unsuitable on the audio path and its ~3× headroom is too thin for 2–4× playback plus a loaded CPU. It also has internal `panic!` paths and no output-gain handling; its 86 dB is over the 60 dB bar on this signal but far behind opus-pure.
- Both decoded lengths were exactly 2,880,000 frames; both decoded the 1 s Opus halves to exactly 48,000 frames and the join offset was 0 samples.

## Broken input (no panic, no endless loop)

All file cases ran in a worker thread with a 5 s timeout and `catch_unwind`; attempts include Symphonia probe/decode and, for `.opus`, both raw `OggOpusReader` decoders and both Symphonia Ogg wrapper decoders. **0 timeouts, 0 panics across all 16 files.**

| Input | Result |
|---|---|
| empty `.flac/.mp3/.m4a` | probe `Unsupported` (no format reader) |
| empty `.opus` | `new_strict`: `invalid stream: missing Ogg end-of-stream page`; Symphonia probe `Unsupported` |
| wrong header `.flac/.mp3/.m4a` | probe `Unsupported` |
| wrong header `.opus` | `invalid stream: stream ends inside a page header`; Symphonia probe `Unsupported` |
| truncated `half1.flac` | `unexpected end of file` |
| truncated `half1.mp3` | `ok(21935 frames)` (partial MP3 stream decodes to EOF) |
| truncated `half1.opus` | raw `missing Ogg end-of-stream page`/stream inside page; Symphonia wrapper `unexpected end of file` |
| truncated `aac_tagged.m4a` | `unsupported feature: isomp4: missing moov atom` |
| `half1.flac` + `half2.mp3` | `unexpected end of file` |
| `half1.mp3` + `half1.flac` | `ok(48000 frames)` (stops after MP3 stream; trailing FLAC ignored) |
| `half1.opus` + `half1.mp3` | `ok(48000 frames)` all four Opus paths (Ogg EOS respected; trailing bytes ignored) |
| half `aac_tagged.m4a` + `half1.wav` | `isomp4: missing moov atom` |

Raw Opus packet fuzz (414 variants of first/middle/last packets: truncations 0/1/2/3/5/10/20 bytes, TOC bit flips, mid-body XOR, deterministic random 0–63 bytes) fed fresh decoders: **opus-pure 330 ok / 84 errors / 0 non-finite / 0 panics; opus-decoder 330 ok / 84 errors / 0 non-finite / 0 panics.**

## Stretchers

Measurements at 48 kHz mono, 440 Hz tone (5 s = 240,000 frames, amplitude 0.5) and click track (6 s = 288,000 frames, 12 bursts at 0.5 s spacing).

  - **Choose `timestretch` 0.17.0**: MIT, `#![forbid(unsafe_code)]`, pure Rust, builds and runs on `wasm32-unknown-unknown`, compiles for `aarch64-linux-android`, deterministic `Backend::Portable`, host-driven scheduling for the audio thread, 0.000 cents error on the tone at both speeds, 12/12 click events, 56.0× real time (5 s mono, 0.75×; 41–60× across runs), output alignment 0 frames, no click on speed+pitch change (0.985 ratio).
  - Static API: `timestretch::render(&input, SessionConfig { source_sample_rate: 48_000, output_sample_rate: 48_000, channels, backend: Backend::Portable, parameters: Parameters { tempo: TempoRate::new(0.75)?, pitch: PitchRatio::from_semitones(0.0)?, constraint: RatioConstraint::PreservePitch }, ..Default::default() })` returns `RenderedAudio { samples, report }`; `report.parameters.achieved_stretch/achieved_pitch` are the applied (quantised) values.
  - Streaming API (`TsStream` in `spikes/SPK-04/src/stretch.rs`): `PreparedSession::new(SessionConfig { source_sample_rate, output_sample_rate, channels, backend: Backend::Portable, parameters, ..Default::default() })?.activate()`; loop `session.advance(64)` → on `ProcessStatus::NeedSource` get `session.source_request()`, call `session.supply(request, &input[used..used+n])` (any nonempty prefix), on output call `session.read_output(&mut out)` then `session.acknowledge(stamp.consumed(stamp.frames)?)`, drain `session.next_applied()` every iteration; `Fault` is reported via `session.fault()`. Changes: `session.schedule(command_id, at_output_frame, parameters)?`; `AppliedParameters` gives `achieved_stretch`, `achieved_pitch`, `requested_at`, `applied_at`. `set_transport(Transport::Paused/Playing)` pauses; `finish_input()` at EOF; `seek`/`set_loop` return a new `Epoch` (ack receipts from older epochs are ignored). Input/output passed to `supply`/`read_output` must be frame-aligned.
  - **Gotcha — tempo quantisation:** requested 0.75× yields `achieved_stretch = 1.332031` (vs 1.333333) and 319,688 output frames for 240,000 input (expected 320,000; −0.1%); 1.5× yields `achieved_stretch = 0.666016` and 159,844 frames (expected 160,000). Use `achieved_stretch`/`achieved_pitch` and the session's reported position for UI/seek agreement, not the requested ratio. Pitch is preserved exactly (`achieved_pitch = 1.0`).
  - **Delay:** `TimingInfo { startup_source_frames: 2560, output_alignment_delay_frames: 0, control_quantum_frames: 12800, ... }`. A 200-frame 1 kHz burst at source frame 4,800 appeared at output frame 4,800: **output delay 0 frames**. `startup_source_frames = 2560` (53.3 ms at 48 kHz) is source lookahead that must be decoded/prefilled before the first output block, not an output-position offset. `Stretch::delay_frames()` can return `output_alignment_delay_frames` (0); separately report/expose the 2,560-frame startup prefill to the engine/UI latency budget.
  - **Live speed+pitch change:** start 1.0×/0 semitones, schedule speed 0.75× and pitch +2 semitones while playing (`requested_at = 100350`): `applied_at = 100350` (0-frame scheduling delay), first frequency-threshold crossing 512 frames (~10.7 ms) later, max adjacent step 0.031577 vs natural 0.032070 (**click ratio 0.985**), 439.99 → 493.89 Hz (target 493.88 Hz). The library's internal ramp is 20 ms; the audible crossing depends on the detector window.
- **Reject `signalsmith-stretch` 0.1.3 (tested with a temporary libclang 18.1.1 wheel and `LIBCLANG_PATH` + `--features signalsmith`)**: native build fails out-of-the-box here (`Unable to find libclang`; its `build.rs` uses bindgen + `cc`), and `wasm32-unknown-unknown` fails with `cc-rs: failed to find tool "clang++": program not found`; it needs a C++ toolchain and LLVM that are not in the dependency plan. With a temporary libclang it produced: 0.75× 320,000 frames, 439.997 Hz (−0.011 cents), 12/12 clicks; 1.5× 160,000 frames, 439.993 Hz (−0.029 cents), 12/12 clicks; 78.6× real time (63.63 ms for 5 s; 78.6–115.3× across runs vs timestretch 41.3–59.8×). Raw streaming latency: `input_latency = 2880` + `output_latency = 2880` = **5,760 frames (120 ms)** measured; `exact()` compensates output latency internally. Live change: audible threshold +2048 frames (~42.7 ms), click ratio 0.907, 439.99 → 494.50 Hz. Its C++ wrapper has `unsafe impl Send/Sync`, raw pointers, no error `Result`, a wrong `set_formant_base` binding, and a C++ exception can cross FFI; speed advantage does not outweigh the build/portability/FFI risk.

## cpal 0.18.2 and soak

- Probe (`cpal::default_host()`, `default_output_device()`, `default_output_config()`, `supported_output_configs()`): WASAPI host, default device `Headphones (Realtek(R) Audio)`, `DeviceId(Wasapi, "{0.0.0.00000000}.{0edd28b2-a37e-4763-994c-2a786bd98408}")`, 4 output devices; default config `f32 2 ch, 48000 Hz, buffer Range { min: 480, max: 480 }`; all sample formats (u8/i16/i24/i32/i64/f32/f64) are reported at discrete standard rates per format.
- **Default-device change/disappear on Windows (cpal 0.18.2 source):** WASAPI default-device streams register an `IMMNotificationClient` (`src/host/wasapi/stream.rs:121-178`, `270-290`). On a default change to a replacement, the stream error callback receives **`ErrorKind::StreamInvalidated`**; when there is no default device (removed/unplugged/disabled without replacement), it receives **`ErrorKind::DeviceNotAvailable`** (`stream.rs:730-735, 774-782`). WASAPI **never reports `DeviceChanged`** (0.18.2 comment: "WASAPI never rebinds the IAudioClient") and does not silently move the stream to the new default; the app must rebuild and re-open the stream and re-enumerate devices. A stream built from a specific device has no default monitor; a lost device surfaces as `DeviceNotAvailable` from `AUDCLNT_E_DEVICE_INVALIDATED`/endpoint errors (`host/wasapi/mod.rs:62-65`, `error.rs:15-24`). Callback errors are delivered asynchronously by the WASAPI worker; treat both as `OutputLost`/`OutputsChanged` and rebuild. We did not physically change the default device because the owner rule forbids doing so; this is source-verified, not runtime-triggered.
- **Soak:** the producer thread decodes `opus_60s.opus` in a loop with `opus-pure`, trims with `Trim`, stretches 0.75× through `TsStream`, and fills a lock-free 262,144-sample ring (~2.73 s at 48 kHz stereo); the cpal callback reads the chain output and multiplies every sample by `0.0_f32` immediately before writing to the device (non-finite guard writes 0.0; buffer remainder zero). Before playback, 120 s of normal-priority `--burn` runs on all 14 logical CPUs; during the 600 s soak a below-normal-priority (`ProcessPriorityClass.BelowNormal`, verified separately) burn load runs on all 14 CPUs. Device config F32 2 ch 48000 Hz, negotiated buffer 480 frames (10 ms).
  - **Result:** elapsed 600.03 s; **59,999 callbacks**; frames requested = frames filled = **28,801,152**; **underrun events 0, underrun frames 0**; `cpal_errors = []`; producer blocks 28,254, producer samples 57,863,500; `producer_error = None`; normal-priority load exit 0; below-normal load exit 0.
  - No underruns, no cpal error callbacks, producer error `None`; cpal stream was paused after 600 s and producer joined.

## WASM and Android

- Temp probe workspace (not in the repo): `symphonia = "=0.6.1"` with the same 11 features, `opus-pure = "=0.2.7"`, `opus-decoder = "=0.1.1"`, `timestretch = "=0.17.0"` (default features).
  - `cargo build --release --target wasm32-unknown-unknown`: **success** (`spk04_probe_audio.wasm`, 3,561,448 bytes). Node v24.6.0 instantiated it with no imports and called `probe()`; returned **15 (0b1111)**: (1) `timestretch::render` on a 0.1 s 440 Hz tone at 0.75×, (2) `opus-pure` encode+decode 960 frames, (3) `opus-decoder` decode the same packet, (4) Symphonia probe+decode an in-memory PCM WAV. No C toolchain was used.
  - `cargo check --release --target aarch64-linux-android`: **success** (19.9 s).
  - `signalsmith-stretch` probe `cargo check --target wasm32-unknown-unknown`: **failure** — `cc-rs: failed to find tool "clang++": program not found`; native build also needs libclang.
  - Separate `probe-cpal` with `cpal = "=0.18.2"` default features: `cargo check --release --target wasm32-unknown-unknown` **passes** (28.7 s) and `cargo check --release --target aarch64-linux-android` **passes** (29.5 s). It was compile-checked only; SPK-02 owns the cpal web backend choice and browser AudioWorklet playback was not run.

## Decision

Confirms **ADR-11** (one desktop/web audio engine: Symphonia + `au-dsp` + cpal). Proposed decision row for `plan/decisions.md`:

| # | Decision | Why | Rejected |
|---|---|---|---|
| ADR-27 | Desktop and web audio use **`opus-pure` 0.2.7** for Opus and **`timestretch` 0.17.0** for speed/pitch | Opus-pure is pure Rust, builds/runs on WASM and Android, 235–371× real time (235.2× final), 138.4 dB SNR vs ffmpeg (≥60 dB required), 0 steady allocations, no panics on broken input. timestretch is pure Rust with `#![forbid(unsafe_code)]`, builds/runs on WASM and Android, keeps pitch exact, click-free speed/pitch changes, output delay 0. | `opus-decoder` 0.1.1 (2.7–3.1× real time, 1.5 M allocations/315 MB per 60 s, i16 output); `signalsmith-stretch` 0.1.3 (C++/bindgen needs libclang, fails WASM, unsafe FFI; raw delay 5,760 frames) |

## Working calls (tested in this spike)

Symphonia probe/decode (new 0.6 API):

```rust
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, TrackType, probe::Hint};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

let mss = MediaSourceStream::new(Box::new(std::fs::File::open(path)?), Default::default());
let mut hint = Hint::new();
hint.with_extension(ext);
let mut format = symphonia::default::get_probe().probe(
    &hint,
    mss,
    FormatOptions::default(),
    MetadataOptions::default(),
)?;
let track = format.default_track(TrackType::Audio).cloned().ok_or("no audio track")?;
let params = track
    .codec_params
    .as_ref()
    .and_then(|p| p.audio())
    .cloned()
    .ok_or("no audio codec parameters")?;
let opts = AudioDecoderOptions::default(); // gapless: true; MP3 trims from the LAME tag
let mut decoder = symphonia::default::get_codecs().make_audio_decoder(&params, &opts)?;
let mut pcm: Vec<f32> = Vec::new();
loop {
    match format.next_packet() {
        Ok(Some(packet)) => {
            if packet.track_id != track.id {
                continue;
            }
            match decoder.decode(&packet) {
                Ok(buf) => {
                    let start = pcm.len();
                    pcm.resize(start + buf.samples_interleaved(), 0.0);
                    buf.copy_to_slice_interleaved(&mut pcm[start..]);
                }
                Err(SymError::DecodeError(_)) | Err(SymError::IoError(_)) => continue,
                Err(SymError::ResetRequired) => decoder.reset(),
                Err(e) => return Err(e.into()),
            }
        }
        Ok(None) => break,
        Err(SymError::ResetRequired) => decoder.reset(),
        Err(e) => return Err(e.into()),
    }
}
```

Seek and discard:

```rust
use symphonia::core::formats::{SeekMode, SeekTo};
use symphonia::core::units::Time;

let seeked = format.seek(
    SeekMode::Accurate,
    SeekTo::Time {
        time: Time::try_from_secs_f64(target_secs).ok_or("bad seek time")?,
        track_id: Some(track.id),
    },
)?;
decoder.reset();
let skip_frames = seeked
    .required_ts
    .get()
    .saturating_sub(seeked.actual_ts.get()) as usize;
// Decode the next packet; discard `skip_frames` frames before returning audio.
```

AAC iTunSMPB read and trim:

```rust
// format.metadata() exposes the raw free-form tag under this key:
let rev = format.metadata().skip_to_latest();
let tag = rev
    .and_then(|r| r.media.tags.iter().find(|t| {
        t.raw.key == "iTunSMPB" || t.raw.key.ends_with(":iTunSMPB")
    }))
    .ok_or("no iTunSMPB tag")?;
let text = match &tag.raw.value {
    symphonia::core::meta::RawValue::String(s) => s.as_str(),
    _ => return Err("iTunSMPB is not a string".into()),
};
// split_whitespace(): [0] reserved, [1] priming (hex), [2] padding (hex),
// [3] original frames (hex 64-bit).
let fields: Vec<&str> = text.split_whitespace().collect();
let priming = usize::from_str_radix(fields[1], 16)?;
let original = usize::from_str_radix(fields[3], 16)?;
let trimmed = &pcm[priming * channels..(priming + original) * channels];
```

Opus `AudioDecoder` wrapper core (raw `OpusHead` is in `params.extra_data`):

```rust
use opus_pure::{OpusDecoder, MAX_PACKET_SAMPLES}; // MAX_PACKET_SAMPLES = 5760 at 48 kHz

let extra = params.extra_data.as_deref().ok_or("missing OpusHead")?;
if extra.len() < 19 || &extra[..8] != b"OpusHead" || extra[18] != 0 {
    return Err("only Opus mapping family 0 (mono/stereo) is supported".into());
}
let channels = extra[9] as usize;
let pre_skip = u16::from_le_bytes([extra[10], extra[11]]) as usize;
let gain_q8 = i16::from_le_bytes([extra[16], extra[17]]);
let mut decoder = OpusDecoder::new(48_000, channels)?;
decoder.gain_q8 = i32::from(gain_q8); // carry header output gain

// Inside AudioDecoder::decode_ref(packet):
let n = decoder.decode(packet.data, MAX_PACKET_SAMPLES, &mut scratch)?; // per-channel frames
let end = n.saturating_sub(packet.trim_end.get() as usize);
let skip = self.pre_skip_remaining.min(end);
self.pre_skip_remaining -= skip;
let start = (skip + packet.trim_start.get() as usize).min(end);
// Copy scratch[start * channels .. end * channels] into an AudioBuffer<f32>
// with AudioSpec::new(48_000, channels); return &AudioBuffer as GenericAudioBufferRef::F32.
// reset(): decoder.reset_state()?; self.pre_skip_remaining = 0;
```

Raw Ogg + `Trim` equivalent (used to compare the decoders):

```rust
use opus_pure::{MAX_PACKET_SAMPLES, OggOpusReader, Trim};

let file = std::io::BufReader::new(std::fs::File::open(path)?);
let mut reader = OggOpusReader::new_strict(file)?; // file: EOS page required; live: new()
let channels = reader.head().channel_count as usize;
let mut decoder = reader.head().decoder(48_000)?; // includes header gain
let mut trim = Trim::new(reader.head(), 48_000, channels)?;
let mut block = vec![0.0f32; MAX_PACKET_SAMPLES * channels];
let mut pcm = Vec::new();
let mut packet = opus_pure::OggPacket::default();
while reader.read_packet_into(&mut packet)? { // reuses packet.data
    let n = decoder.decode(&packet.data, MAX_PACKET_SAMPLES, &mut block)?;
    pcm.extend_from_slice(trim.keep(&packet, &block[..n * channels]));
}
// Device-paced: trim.keep_range(&packet, n * channels) keeps the range across fills.
// Loop a seekable file: reader.rewind()?, decoder.reset_state()?, fresh Trim::new(...)?.
```

Timestretch host-driven driver:

```rust
use timestretch::{
    Backend, Parameters, PitchRatio, PreparedSession, ProcessStatus, RatioConstraint,
    SessionConfig, TempoRate,
};

let params = Parameters {
    tempo: TempoRate::new(speed as f64)?,
    pitch: PitchRatio::from_semitones(semitones as f64)?,
    constraint: RatioConstraint::PreservePitch,
};
let mut session = PreparedSession::new(SessionConfig {
    source_sample_rate: 48_000,
    output_sample_rate: out_rate,
    channels,
    backend: Backend::Portable,
    parameters: params,
    ..Default::default()
})?
.activate();
// per process(input, output):
// loop {
//   let report = session.advance(64);
//   match report.status {
//     ProcessStatus::Fault => return Err(session.fault().ok_or(...)?),
//     ProcessStatus::NeedSource if used < in_frames => {
//       let request = session.source_request().ok_or(...)?;
//       let n = request.frames.min(in_frames - used);
//       session.supply(request, &input[used * channels..(used + n) * channels])?;
//       used += n;
//     }
//     _ => {}
//   }
//   while let Some(applied) = session.next_applied() { /* applied_at, achieved_stretch, achieved_pitch */ }
//   if session.output_ready() > 0 && made < out_cap {
//     let stamp = session.read_output(&mut output[made * channels..])?;
//     session.acknowledge(stamp.consumed(stamp.frames)?)?;
//     made += stamp.frames;
//   }
//   if no progress { break; }
// }
// live change: session.schedule(id, at_output_frame, new_params)?;
```

## For the next task (copy these; exact versions and features)

Add to the dependency set exactly: `symphonia = "=0.6.1"` features `aac aiff alac flac isomp4 mkv mp3 ogg pcm vorbis wav`; `opus-pure = "=0.2.7"`; `timestretch = "=0.17.0"`; `cpal = "=0.18.2"` (cpal 0.18 `default_output_config()` now prefers 48 kHz and `build_output_stream` takes `StreamConfig` by value; streams start paused, call `play()`; error callback gets `ErrorKind::Xrun`/`DeviceNotAvailable`/`StreamInvalidated`). No `opus-decoder`, no `signalsmith-stretch`. `opus-pure`'s float `decode` can slightly exceed ±1 (libopus float path); `decode_s16` soft-clips, so on the contract's float chain keep the limiter after the mix (or apply `opus_pure::SoftClip` if a sample must be clamped earlier). `timestretch`'s default features build on WASM; `Backend::Portable` is deterministic (Auto resolves to Accelerate only on macOS when available).

**AUD-01 — probing, Symphonia decode, trim, Opus wrapper:** use the exact probe/decode calls above. Read `Track.delay/padding/num_frames` and the first packet's `pts/dur/trim_start/trim_end`; apply LAME/MP3 trimming via `AudioDecoderOptions::default()`; for AAC read raw tag `com.apple.iTunes:iTunSMPB` from `format.metadata()`, parse the whitespace-separated hex fields `[0]=reserved, [1]=priming, [2]=padding, [3]=original`, then drop `priming*channels` and keep `original*channels` samples after Symphonia decode (Symphonia ignores the MP4 edit list and the tag). For Opus, use the wrapper snippet above: `params.extra_data` = full `OpusHead` (`[9]` channels, `[10..12]` pre-skip LE, `[16..18]` gain Q8 LE, `[18]` mapping family 0 only); decode at 48,000 Hz with `opus_pure::OpusDecoder::new(48_000, channels)?`, set `decoder.gain_q8 = i32::from(gain_q8)`, pass `5760` as frame size, trim pre-skip on the first packets and `packet.trim_start/trim_end` afterwards, return `AudioBuffer<f32>` (`AudioSpec::new(48_000, channels)`); reset the codec and clear pre-skip in `reset()`. Raw path equivalent: `OggOpusReader::new_strict`, `head.decoder(48_000)`, `Trim::new(head, 48_000, channels)`, `read_packet_into` reuse, `trim.keep_range`. Use `new_strict` for files and `new` for live/truncated streams.

**AUD-02 — seeking:** call `format.seek(SeekMode::Accurate, SeekTo::Time { time: Time::try_from_secs_f64(target_secs)?, track_id: Some(track_id) })?` (or `SeekTo::Timestamp { ts: Timestamp::new(frame), track_id }`), then `decoder.reset()`. Use `SeekedTo.actual_ts` (and `required_ts`) to discard `required_ts - actual_ts` decoded frames; accurate seek lands at a packet boundary at or before the target (measured WAV −960, FLAC −3520, MP3 −2065, AAC −448 frames at 0.5 s). After a seek, `AudioDecoder::reset()` must clear any pre-skip/gapless state; for Opus after a seek `packet.trim_start`/`trim_end` are applied normally. For raw Ogg files `OggOpusReader::rewind()` restarts a seekable file; use fresh `Trim` + `decoder.reset_state()`.

**DSP-04 — stretch adapter:** wrap `timestretch::StreamSession` with `PreparedSession::new(SessionConfig { source_sample_rate, output_sample_rate, channels, backend: Backend::Portable, parameters, ..Default::default() })?.activate()`. `Parameters { tempo: TempoRate::new(speed as f64)?, pitch: PitchRatio::from_semitones(semitones as f64)?, constraint: RatioConstraint::PreservePitch }` (for keylock use `Parameters::keylock(tempo)`; `TempoRate` is source/output so 0.75 = slower); bounds: tempo 1/32..4, pitch 0.25..4, combined pitch/tempo 0.25..32; return `SessionError`/`Fault` rather than panicking. Drive with `advance(quota)`/`NeedSource`→`source_request`+`supply`/`read_output`+`acknowledge`, drain `next_applied()`; keep input/output frame aligned. Schedule live changes with `session.schedule(id, at_output_frame, new_params)`; use `AppliedParameters.applied_at/achieved_stretch/achieved_pitch` for positions (tempo is hop-quantised by ~0.1%; 0.75→1.332031, 1.5→0.666016). Set `delay_frames()` from `output_alignment_delay_frames` (0) and account `startup_source_frames` (2560 at 48 kHz = 53.3 ms) as source prefetch before the first output; the 20 ms internal ramp plus output delivery gives an observed parameter-change threshold crossing ~10.7 ms after `applied_at` with no click (ratio 0.985). `TsStream` in `spikes/SPK-04/src/stretch.rs` is a working reference implementation (not product code).

**Fixture takeover (FND-04):** `fixtures.sh <dir>` needs `ffmpeg`, `ffprobe` and `python3`/`python` on PATH; it synthesises everything, writes the AAC tag atom, and makes the broken-input set. It writes only inside `<dir>`. The 60 s Opus and AAC fixtures are ~2 MB and ~46 KB; all fixture generation took ~3 s.

**Not checked / limits:** no real default-device switch or unplug was performed (owner rule; source analysis only; runtime callback behaviour of `StreamInvalidated`/`DeviceNotAvailable` remains to be exercised by ENG-05/AUD tests); no listening test (all device output was multiplied by zero); WASM was built and run as a Node WebAssembly export, not in a browser/AudioWorklet; Android only compiled (`cargo check`), not linked/run on a device; cpal compiled for WASM/Android but was not browser-run; Opus multichannel mapping-family-1/multistream and HE-AAC are outside this spike; seek sample-alignment beyond returned timestamps was not measured.
