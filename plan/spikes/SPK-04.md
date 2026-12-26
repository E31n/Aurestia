# SPK-04 · Decoding, gapless joins, Opus, time-stretching

**Question:** Can one desktop audio path decode FLAC, MP3, Opus and AAC gaplessly, seek correctly against uninterrupted decoding, stretch speed and pitch without clicks, and play ten minutes through cpal under all-core load; and which Opus decoder and stretcher should `au-audio`/`au-dsp` use?

**Answer:** Yes, with explicit limits. Use **Symphonia 0.6.1** + **`opus-pure` 0.2.7** wrapped as a Symphonia `AudioDecoder` + **`timestretch` 0.17.0** + **cpal 0.18.2**. FLAC joins are bit-exact; MP3 (LAME) and Opus joins land at frame 48,000 with no click; chained Opus now returns both streams (96,000 of 96,000 frames); seeks at 0, 0.5, 1.234 and 1.9 s match uninterrupted decoding sample-for-sample for FLAC/MP3/AAC and within 2.1e-6 for Opus with 400 ms pre-roll. `opus-pure` decodes at **312.4× real time** with **138.40 dB** SNR against ffmpeg, zero steady allocations, and **0 panics** in broken-input/fuzz tests. `opus-decoder` is rejected (3.3× real time, 1.5 M allocations per 60 s). `timestretch` is pure Rust, keeps a 440 Hz tone at **0.000 cents** across 0.5–2× and ±12 semitones, is click-free, reports **0 output delay**, and survives the 600 s cpal soak with **0 underruns**. **Human listening is still required** for final AUD-01/DSP-04 acceptance; all device output in the soak was multiplied by zero.

**Measured** — Intel Core Ultra 5 225H (14 logical CPUs, 23.4 GiB RAM), Windows 11 10.0.26340 x64, Rust 1.100.1 (MSVC), ffmpeg 9.1, release build, shared `au-target` on D:. Output device: WASAPI `Headphones (Realtek(R) Audio)`, F32 stereo 48000 Hz, negotiated buffer 480 frames (10 ms). The final run is the source of the numbers below; signalsmith feature-run numbers from round 1 are labelled separately. The final soak ran alone; the earlier exploratory runs shared the PC with other build jobs.

| Target | Result |
|---|---|
| FLAC two halves: exact count, max error < 1e-4 | **96,000 / 96,000 frames, max error 0.000000000** |
| MP3 LAME two halves: join within 1 ms, no click | **join frame 48,000 (offset 0 samples), seam step 0.044883 vs local max 0.047758 (ratio 0.940)**; half SNRs 30.48 / 30.44 dB |
| Opus pre-skip two halves: join within 1 ms, no click | **opus-pure: join 48,000 (offset 0), ratio 0.803**; opus-decoder: ratio 0.804; both 96,000 frames |
| Chained Ogg Opus (two logical streams, one file) | **wrapper: 96,000 frames, 102 packets, 0 decode errors, max diff 0 against independent halves**; raw strict reader sees only the first 48,000 (expected single-stream EOS) |
| Opus 60 s file (target 160 kbps, actually **249.52 kbps payload**, all **3,001 CELT packets**) | **opus-pure 138.40 dB, max diff 0.000000**; opus-decoder 86.04 dB, max diff 0.000030; both 2,880,000 frames / 2 ch |
| Opus 60 s speed | **opus-pure 192.08 ms median = 312.4× real time**; opus-decoder 18,109.50 ms = 3.3× |
| Opus allocations (after warm-up, 60 s decode) | **opus-pure 0 allocations / 0 bytes**; opus-decoder **1,508,087 allocations / 315,272,176 bytes** |
| Seek vs uninterrupted decode at 0, 0.5, 1.234, 1.9 s | FLAC, MP3, AAC: **max diff 0.000000000 at all four targets**; Opus: **0, 2.086e-6, 2.09e-7, 7.45e-7** (SNR ≥ 119.13 dB) using 400 ms pre-roll |
| Opus RFC 80 ms minimum pre-roll at 0.5 s | **max diff 0.096731, SNR 25.28 dB** — insufficient for sample-exact alignment; 400 ms adopted |
| AAC iTunSMPB trim | untagged/tagged decode 97,280 frames; tag says priming 1024, padding 256, original 96,000; hand-trim recovers **96,000, SNR 63.10 dB**; untagged adds **+1,280 frames (26.667 ms)** |
| Stretch 0.75–2× 440 Hz tone | **timestretch 0.5/0.75/1.5/2×: ≤ 0.001 cents**; length matches `achieved_stretch` |
| Click track (12 clicks, 0.75–2×) | **12/12 detected; all positions within tolerance**; low-threshold extra bursts at 0.5× documented below |
| Position constraint (60 s output) | 0.75× keylock `PreserveDuration`: **pos 45.000017 s (error 0.017 ms), pitch −1.691 cents**; `PreservePitch`: pos 45.043988 s (error 43.988 ms), pitch 0.001 cents. 1.9× + −12 st: `PreserveDuration` pos error 0.033 ms, pitch −9.492 cents; `PreservePitch` pitch 0.002 cents, pos error **626.867 ms** |
| Live speed+pitch change, non-ring | scheduled at `commit_horizon()` 96766 → applied 97278 (**+512 frames, 10.7 ms**); first confirmed frequency window **+512 frames**; single-period crossing +1510 frames (**31.46 ms**) from applied; click ratio **0.986**; 439.99 → 493.89 Hz |
| Call-to-sound at 200 ms ring | in=2048/out=1024: ring 9600 frames (200 ms), pending 126 frames, applied +512, audible window from call **+10750 frames = 223.96 ms**, single-period from call **244.48 ms**; in=240/out=480: **213.29 ms** window / **233.15 ms** single period |
| First stretch command allocations | **0 allocations / 0 bytes** |
| `SourceAccess::Seekable` adapter | seek(24000) mean **−0.5000**, 4096 samples; loop(0..24000) mean **0.5000**, 68608 samples |
| Music fixture (8 s stereo) | input voice 220.065 Hz (0.51 c), 12 transients, stereo diff 0.0481; 0.5×: 768,000 frames, 220.023 Hz, 14 detected transients (12 beat positions covered), stereo diff 0.0478; 2×: 192,000 frames, 220.127 Hz, 12 transients, 0.0487; −12 st: 384,000, 110.064 Hz (1.00 c), 0.0487; +12 st: 384,000, 440.087 Hz (0.34 c), 0.0478; stereo phase 90.00° at all four |
| Opus speech (6 s) | SILK-only: 301/301 SILK packets; hybrid: 301/301 hybrid; vs ffmpeg/libopus SILK **inf dB** (max diff 0), hybrid **90.25 dB** (max diff 0.000015); vs ffmpeg native decoder direct 20.99/21.07 dB, best offset 2 frames, aligned 44.89/43.15 dB |
| Stretch speed on 5 s mono tone (0.75×) | **timestretch 82.61 ms = 60.5× real time** (240,000 in → 319,688 out) |
| 10 min cpal soak | **600.02 s, 59,998 callbacks, 28,801,536 / 28,801,536 frames requested/filled, 0 underruns, 0 cpal errors; 200 ms ring (19,200 samples / 9,600 frames); producer blocks 60,002, samples 57,622,272, error None**; normal-priority load was **preplay 120 s** (exit 0), below-normal load **during** playback (exit 0) |
| WASM / Android (round-1 probe, dependencies unchanged and not rerun in round 2) | wasm32-unknown-unknown builds/runs; cpal compiles; aarch64-linux-android compiles; see the separate Signalsmith toolchain check below |
| Broken input | **0 timeouts, 0 panics across all 16 files**; packet fuzz: **both decoders 330 ok / 84 errors / 0 non-finite / 0 panics** |

## Environment, fixtures and sources

- Rust 1.100.1; `[toolchain]` rustfmt/clippy; targets `wasm32-unknown-unknown` and `aarch64-linux-android` installed.
- Fixtures are made by [`spikes/SPK-04/fixtures.sh`](../../spikes/SPK-04/fixtures.sh) with ffmpeg 9.1, then the script appends an iTunes `----`/`mean=com.apple.iTunes`/`name=iTunSMPB` atom to `aac_tagged.m4a` (`python3`/`python` needed); ffmpeg itself writes only an `elst` edit list for AAC. The script creates full FLAC/MP3/Opus halves, the chained Opus file, AAC tagged/untagged, 60 s stereo Opus, tone/clicks/stereo-phase, SILK and hybrid speech, the 8 s made-up stereo music, and the broken-input set.
- Run the standalone workspace with `cargo run --release --manifest-path spikes/SPK-04/Cargo.toml`. Each run creates and removes its own `SPK-04-<random>/` folder under `AU_TMP_DIR` or, by default, under `au-tmp/` next to the main checkout. The final run used no skip flags (opus 60 s and soak included).
- Licence review (all fit GPL-3.0-only): Symphonia 0.6.1 MPL-2.0 (`#![forbid(unsafe_code)]`); opus-pure 0.2.7 BSD-3-Clause; opus-decoder 0.1.1 MIT OR Apache-2.0 (`#![forbid(unsafe_code)]`); timestretch 0.17.0 MIT (`#![forbid(unsafe_code)]` in timestretch and timestretch-core); cpal 0.18.2 Apache-2.0; signalsmith-stretch 0.1.3 MIT (C++ behind unsafe FFI).
- `opus-pure` uses SIMD `unsafe` intrinsics on x86/x86_64/NEON (no C/FFI, no build script). It has non-test `unwrap`/`expect` in internal FFT/band code, but 414 malformed-packet cases and broken fixtures produced 0 panics. `opus-decoder` has no `unsafe` but allocates many temporary `Vec`s per packet and uses i16-quantised output; measured 1,508,087 allocations / 315 MB for one 60 s stereo pass. It also has internal `panic!`/`unreachable!` (e.g. `silk/lpc.rs`, `silk/pitch.rs`) though our cases did not trigger them.
- `timestretch` keeps prepared sessions allocation-free during processing (its own allocator test covers controls, seek and EOF); construction allocates FFT plans/buffers. It has `panic!`/`unreachable!` in validated internal geometry paths, not on public bad input (API returns `SessionError`). **Crate age/maintenance:** `timestretch` 0.17.0 had its first release in 2026-02 and has 20 releases; its README says it does **not** preserve formants. `opus-pure` 0.2.7 first released 2026-08 and has 9 releases. Both are pinned exactly (`=0.17.0`, `=0.2.7`); change only for a correctness/security fix or panic in a new release, a required API/performance/architecture improvement, a regression in our test matrix, or (for timestretch) a concrete formant-preservation requirement that our DSP tests ask for.
- `signalsmith-stretch` 0.1.3 is a Rust wrapper around C++ `SignalsmithStretch` (`src/lib.rs` has raw pointers, `unsafe impl Send/Sync`, `debug_assert_eq!`); `build.rs` runs `cc` and `bindgen`. The first probe could not locate the host library for `bindgen` or the `clang++` command for WebAssembly. The native timing run used a temporary `libclang` wheel. Its wrapper also calls `setFormantSemitones(frequency)` in `wrapper.cpp:101-102`. Default final build has the feature off; the final run prints `signalsmith-stretch: not built`.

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
- **Decode:** `get_codecs().make_audio_decoder(params, &AudioDecoderOptions::default())`. `AudioDecoderOptions::default()` has `gapless: true`; MP3 LAME trimming is automatic. `format.next_packet()` returns `Result<Option<Packet>>`; `Ok(None)` is EOF; `Err(ResetRequired)` means a chained/new logical stream: rebuild the track, codec parameters and decoder (`decode_stream` now does this); `DecodeError`/`IoError` are skippable. `decoder.decode(&packet)` returns `GenericAudioBufferRef`; use `samples_interleaved()` and `copy_to_slice_interleaved`.
- **Seek:** `SeekMode::Accurate` + `SeekTo::Time { time, track_id: Some(track.id) }`, then `decoder.reset()`. `seek_time_for_frames` uses `Time::try_from_nanos_u128` with checked arithmetic (the old `Timestamp::new` example was wrong for a `Time`-based seek). Accurate seek lands at a packet **at or before** the raw target; for sample alignment the wrapper computes a codec-specific raw target (AAC adds tag priming; Opus adds pre-skip), subtracts a safety/back-off offset (FLAC/WAV 0; MP3 one 1152-frame packet; AAC 1024; Opus 19,200 frames = 400 ms), decodes from `actual_ts`, and discards `desired_raw_target - (actual_ts + packet.trim_start + head_preroll)` frames. For Opus midstream seeks the head pre-skip is **not** added to `effective_start`; it is added only when `actual_ts <= 0` and the decoder reports a head packet. Seek results versus uninterrupted decode:

| File | 0 s max diff | 0.5 s max diff (skip) | 1.234 s max diff (skip) | 1.9 s max diff (skip) |
|---|---|---|---|---|
| `full.flac` | 0.000000000 (skip 0) | 0.000000000 (skip 3520) | 0.000000000 (skip 1888) | 0.000000000 (skip 1088) |
| `full.mp3` | 0.000000000 (skip 0; first pts −1105, trim 1105) | 0.000000000 (skip 3217) | 0.000000000 (skip 2737) | 0.000000000 (skip 2449) |
| `aac_tagged.m4a` | 0.000000000 (skip 1024) | 0.000000000 (skip 1472) | 0.000000000 (skip 1888) | 0.000000000 (skip 1088) |
| `full.opus` | 0.000000000 (skip 0) | 0.000002086 (skip 19512) | 0.000000209 (skip 19224) | 0.000000745 (skip 19512) |

  - `print_seeks` now runs FLAC, MP3, AAC and Opus at all four targets and compares against an uninterrupted decode of the same format. The old spike copied only returned timestamps and did not apply priming/trimming/history; those reference offsets (1,105 MP3 frames double-dropped, 312 Opus frames too many, AAC 1,024 early) are fixed by the raw-target and discard calculation above.
  - **Opus RFC 80 ms pre-roll:** `seek_check_with_preroll(..., OPUS_RFC_PREROLL_FRAMES = 3840)` at 0.5 s yields `actual_ts=20160`, `skip=4152`, **max diff 0.096731, SNR 25.28 dB**. 80 ms is the RFC 7845 §4.6 minimum for decoder convergence, not enough for sample-exact match with `opus-pure` here; the default uses `OPUS_SEEK_PREROLL_FRAMES = 19200` (400 ms), which reaches 2.086e-6. Keep the 80 ms minimum documented and use ≥400 ms when exact waveform match is required.
- **Metadata:** raw MP4 free-form tags are exposed in `format.metadata()` (`revision.media.tags`) with key **`com.apple.iTunes:iTunSMPB`** and `RawValue::String`. `read_itunsmpb` holds `let mut metadata = format.metadata()` while traversing `current()`/`pop()` (fixes the E0716 borrow example); parsing validates exactly the required four fields with `split_whitespace`, hex-digit checks, `u32::try_from` range checks and `u64` overflow checks. `trim_itunsmpb` uses checked `priming * channels`, `original * channels`, `checked_add`, and `samples.get(start..end)`; it returns errors for zero/unaligned channels, overflow and out-of-bounds lengths. Unit tests `parses_checked_itunsmpb_fields` and `trims_checked_itunsmpb_bounds` cover short tags, non-hex, 32/64-bit overflow, wrong alignment and impossible slices; the integration test enforces **SNR ≥ 60 dB** (measured 63.10 dB).
- **AAC/MP4 gapless:** `elst` is read but not applied; tagged and untagged files both decode 97,280 frames for the 96,000-frame source. Parse `iTunSMPB` hex fields (reserved, priming, padding, original) and trim `start = priming * channels`, `end = start + original * channels`; recovered 96,000 frames, SNR 63.10 dB vs the original. Untagged extras are 1,024 priming + 256 padding = 1,280 frames (26.667 ms); priming/trailing RMS are 0.000564 / 0.000406, so the extra frames are not safely silent.
- **MP3/LAME:** the probe values are LAME encoder delay/padding (1,105 / 431 samples at 48 kHz). Symphonia reports `track.delay/padding`, starts the first packet at `pts = -delay`, sets `trim_start = 1105`, and its MP3 decoder trims both ends when gapless is on. No manual LAME parsing was needed.
- **Opus:** Symphonia 0.6.1 has no Opus decoder. Its Ogg demuxer gives `track.delay = 312` and packet `trim_start/trim_end` (final packet `trim_end=648`); pre-skip is in `Track.delay`, not in the first packet's `trim_start`. The `opus-pure` wrapper reads `AudioCodecParameters.extra_data` (`OpusHead`: `[9]` channels, `[10..12]` LE pre-skip, `[16..18]` LE output gain, `[18]` mapping family must be 0), decodes into a `MAX_PACKET_SAMPLES` scratch buffer, drops head pre-skip only when the first packet after reset has `pts <= 0` (`first_packet_after_reset`), and applies `packet.trim_start`/`trim_end`. `reset()` clears decoder state, `pre_skip_remaining`, and output. At a seek, `decoder.reset()` is called; the wrapper only applies pre-skip at a head packet, so midstream seeks do not double-drop 312 frames. Raw Ogg `OggOpusReader::new_strict` requires an EOS page; `Trim::new` applies head pre-skip/padding for the direct comparison.
- **Chained Ogg Opus:** concatenating `half1.opus` + `half2.opus` makes one file with two complete logical Ogg streams. Symphonia's Ogg wrapper now follows `Err(ResetRequired)` by reading the new track/params and building a new decoder; result is **96,000 frames, 102 packets, 0 decode errors, max abs diff 0.000000000** vs independently decoded halves. Raw `OggOpusReader` returns only the first logical stream (48,000 frames) by design. This is the required `ResetRequired` semantics: new tracks and new decoders, never carry prior predictor/pre-skip state.

### Breakage and fuzz

All 16 broken file cases ran in a worker thread with a 5 s timeout and `catch_unwind`; `.opus` cases exercise both raw decoders and both Symphonia wrapper decoders. **0 timeouts, 0 panics.** Empty/wrong-header files are `Unsupported`/invalid-stream errors; truncated FLAC/Opus fail cleanly; truncated MP3 yields a short partial stream (`21935 frames`); mixed `half1.mp3`+`half1.flac` stops after the MP3 stream; mixed `.opus`+`.mp3` decodes 48,000 frames and ignores trailing bytes; half-AAC+WAV reports missing `moov`. Packet fuzz (414 variants: truncations 0/1/2/3/5/10/20 bytes, TOC bit flips, body XOR, random 0–63 bytes) on fresh decoders: **both `opus-pure` and `opus-decoder`: 330 ok, 84 errors, 0 non-finite, 0 panics**. `opus-pure` is accepted; defects found in `opus-decoder`'s malformed paths are reported but not relied on.

## Opus decoder comparison (60 s, stereo)

The fixture is encoded with ffmpeg `-b:a 160k -vbr on` **but its actual content is 1,871,411 payload bytes = 249.52 kbps payload (250.97 kbps including Ogg/container; 1,882,289 bytes)**, not 160 kbps; all **3,001 packets are CELT** (`silk=0, hybrid=0, celt=3001`). ffmpeg 9.1 `-f f32le -ac 2 -ar 48000` gives 2,880,000 reference frames. Timing is decode + trim + copy into a preallocated Vec after warm-up; allocation count is a second pass with a counting global allocator; median of three timing passes.

- **Choose `opus-pure` 0.2.7:** **192.08 ms median (312.4× real time)** for 60 s stereo, **138.40 dB** SNR vs ffmpeg (max abs diff 0.000000), **0 allocations / 0 bytes**, both streams 2,880,000 frames, pure Rust, builds/runs WASM and compiles Android. It is pinned exactly.
- **Reject `opus-decoder` 0.1.1:** **18,109.50 ms (3.3× real time)**, 86.04 dB SNR vs ffmpeg (max diff 0.000030; i16-quantised float output), **1,508,087 allocations / 315,272,176 bytes** during the allocation pass. Its per-packet temporary `Vec`s are unsuitable on the audio path, and ~3× headroom is too thin for 2–4× playback plus load. Both decoders returned exactly 2,880,000 frames and both decoded the 1 s halves to 48,000 frames with join offset 0.
- **Opus speech (6 s fixture, 301 packets each):** `speech_silk.opus` is **301/301 SILK packets** (`payload 16.05 kbps`, file 16.89); `speech_hybrid.opus` is **301/301 hybrid** (`payload 16.05 kbps`, file 16.89). Against `ffmpeg -c:a libopus` (6 s, 288,000 frames, mono): SILK **inf dB / max diff 0**, hybrid **90.25 dB / max diff 0.000015**. Against ffmpeg's native Opus decoder: SILK direct 20.99 dB, best offset +2 frames, aligned 44.89 dB; hybrid direct 21.07 dB, best offset +2, aligned 43.15 dB. The libopus comparison confirms the decoded stream; native-decoder difference is decoder/resampler behaviour, not a packet-mode failure. Human listening of SILK/hybrid speech remains an AUD-01 condition.

## Stretchers and adapter

Measurements at 48 kHz mono, 440 Hz tone (5 s = 240,000 frames, amplitude 0.5), click track (6 s = 288,000 frames, 12 bursts at 0.5 s spacing), and the 8 s stereo music fixture.

- **Choose `timestretch` 0.17.0:** MIT, `#![forbid(unsafe_code)]`, pure Rust, builds/runs on `wasm32-unknown-unknown` and compiles Android, deterministic `Backend::Portable`, host-driven scheduling, 0.000 cents tone error at 0.5/0.75/1.5/2× and ±12 semitones, 12/12 clicks at 0.5/0.75/1.5/2×, **60.5× real time** on 5 s mono at 0.75× (82.61 ms; 319,688 output frames), output alignment delay 0 frames.
- **Static API:** `timestretch::render(&input, SessionConfig { source_sample_rate, output_sample_rate, channels, backend: Backend::Portable, parameters: Parameters { tempo, pitch, constraint }, ..Default::default() })` returns `RenderedAudio { samples, report }`; `report.parameters.achieved_stretch/achieved_pitch` are the applied (quantised) values.
- **Tempo quantisation:** requested 0.75× gives `achieved_stretch = 1.332031` and 319,688 output frames for 240,000 input (333,333 expected at exact 4/3); 1.5× gives `0.666016` and 159,844 (160,000 expected); ±2 semitones give 239,926/239,707 frames. Use `achieved_stretch`/`achieved_pitch` and the session's reported position for UI/seek agreement, not the requested ratio. Pitch at speed 0.5/0.75/1.5/2× and ±12 semitones measures 0.000–0.001 cents.
- **Position vs pitch constraint (new):** measured 60 s of output with zero source (`stretch_constraint_metrics`, plus a 440 Hz tone for pitch):
  - 0.75× keylock: `PreserveDuration` → source position 45.000017 s, **error 0.017 ms** (budget 20 ms), pitch **−1.691 cents** (budget 3 c) → passes both; `PreservePitch` → position 45.043988 s, error 43.988 ms, pitch 0.001 c.
  - 1.9× at −12 semitones: `PreserveDuration` → position 114.000031 s, error 0.033 ms, pitch **−9.492 cents**; `PreservePitch` → position 114.626866 s, error **626.867 ms**, pitch 0.002 c.
  - **Limit/policy for DSP-04:** no single `RatioConstraint` can satisfy both 20 ms position and 3-cent pitch for extreme combined tempo+pitch. Use `PreserveDuration` for normal playback/keylock where `achieved_pitch` is within the pitch budget (0.75× passes both). When `achieved_pitch` exceeds the pitch budget (e.g. 1.9×/−12 st), either use `PreservePitch` and treat `session.position()` as authoritative with explicit resynchronisation at seeks/UI boundaries (accepting up to ~0.6 s drift over 60 s here), or cap/avoid combos that violate the 20 ms position budget. Report `achieved_pitch`/position and never claim both bounds at every combination.
- **Delay and change latency (corrected):**
  - `TimingInfo { api_input_latency: None, api_output_latency: None, startup_source_frames: 2560, output_alignment_delay_frames: 0, control_quantum_frames: 12800 }`. A 200-frame 1 kHz burst at source frame 4,800 appears at output frame 4,800: **output delay 0 frames**; `startup_source_frames = 2560` (53.3 ms) is source lookahead/prefill, not an output-position offset.
  - Non-ring change test: start 1×/0 st, schedule 0.75×/+2 st at `commit_horizon()` frame **96766**; `applied_at = 97278` (**+512 frames, 10.7 ms**), first confirmed 2048-sample frequency window at **+512 frames** from applied, single-period crossing at **+1510 frames (31.46 ms)**, click ratio **0.986** (max adjacent step 0.031605 vs natural 0.032055), 439.99 → 493.89 Hz. The old report's “0 frames” measured from a frame scheduled 4096 frames ahead and called the window start 10.7 ms; the separate schedule/apply, window-start, and single-period numbers above replace it.
  - With a **200 ms ring (19,200 stereo samples / 9,600 frames)**, schedule at `commit_horizon()` after the ring is filled: in=2048/out=1024 → ring 9,600 frames, pending_at_call 126, unack_at_call 9,600, call_consumed 0, applied_at call+512, audible window from call **10,750 frames = 223.96 ms**, single-period from call **11,735 frames = 244.48 ms**. in=240/480 → applied at call+0, audible window **10,238 frames = 213.29 ms**, single-period **11,191 frames = 233.15 ms**. The 200 ms ring is the dominant added latency; no 2.73 s queue remains.
- **Streaming adapter (`TsStream` in `spikes/SPK-04/src/stretch.rs`):**
  - Defaults to `source_access: SourceAccess::Seekable`; `seek(target_source_frame)` and `set_loop(region)` are implemented through the session epoch and honoured by `process` (which indexes the supplied full source buffer at each requested `start_frame`). Adapter probe: seek(24000) mean −0.5000 over 4096 samples; loop(0..24000) mean 0.5000 over 68608 samples.
  - `process` drains already-rendered output before asking for more, supplies at most `max_supply_frames` (2048) source frames per request, limits lookahead to caller output capacity + pending, and **never acknowledges output itself**; the host acknowledges only device-consumed frames (`acknowledge`/`acknowledge_frames`). `pending_frames()` = `output_ready()`; `unacknowledged_frames()` = `timing().unacknowledged_output_frames`; ring/queue lookahead is measured at call (126 pending frames = 2.625 ms, 9,600 ring frames = 200 ms).
  - First stretch command `schedule`/`applied` allocator check after warm-up: **0 allocations, 0 bytes**; `applied` Vec capacity is preallocated from `max_commands`.
- **Click detector limits:** at 0.5× the standard threshold (0.2, 10 ms silence) detects 12/12 clicks at expected positions; a low-threshold (0.05, 96 samples) scan detects **20 bursts from 12 clicks** because of secondary residuals. The standard 12/12 result and click ratio 0.986 support the “no doubled clicks” statement only at the standard threshold; low-threshold residuals and temporal quality still need human ears.
- **Music fixture results:** made-up 8 s stereo piece (sustained voice-like 220 Hz vibrato with harmonics for first 1.5 s, bass/pad from 1.5 s, 12 beat+noise transients from 2.0 s, stereo pads on different notes). Input: 384,000 frames, intro pitch 220.065 Hz (0.51 c), transients 12, stereo difference RMS 0.0481. 0.5× → 768,000 frames, stretch 2.000000, intro 220.023 Hz (0.18 c), **14 detected transients** (all 12 beat positions covered; two secondary beat residuals), stereo diff 0.0478, stereo phase 90.00°. 2× → 192,000 frames, 220.127 Hz (1.00 c), 12 transients, 0.0487, phase 90.00°. ±12 semitones at 1× → 384,000 frames; −12 st 110.064 Hz (1.00 c), 0.0487, phase 90.00°; +12 st 440.087 Hz (0.34 c), 0.0478, phase 90.00°. All outputs finite and length matches `achieved_stretch`; all beat event positions are checked within 768 frames. Opus speech results are above.
- **Reject `signalsmith-stretch` 0.1.3.** The native build needs libclang and C++. The WebAssembly build lacks the target C++ standard library. The wrapper also has a formant bug. The round-1 feature run (with temporary libclang) gave 0.75× 320,000 frames/−0.011 c, 1.5× 160,000/−0.029 c, 12/12 clicks, 78.6× real time, raw streaming delay 5,760 frames (120 ms = 2,880 input + 2,880 output), measured onset 10,560 from burst at 4,800. Not built in the final run.
- **Human ears — acceptance condition for AUD-01 and DSP-04:** automated tests cannot judge timbre, artifacts, formant quality (especially with no formant preservation in timestretch), musical transient/tonal balance, naturalness of SILK/hybrid speech, or audibility of low-threshold residuals. Before accepting AUD-01 and DSP-04, listen on speakers and headphones to Opus speech (SILK and hybrid), the music fixture at 0.5×/2×/±12 st, live change, seek transitions, and the click/AAC boundaries.

## cpal 0.18.2 and soak

- Probe: `cpal::default_host()`, `default_output_device()`, `default_output_config()`, `supported_output_configs()`: WASAPI host, default device `Headphones (Realtek(R) Audio)`, `DeviceId(Wasapi, "{0.0.0.00000000}.{0edd28b2-a37e-4763-994c-2a786bd98408}")`, 4 output devices; default config `f32 2 ch, 48000 Hz, buffer Range { min: 480, max: 480 }`. Supported config ranges report the standard sample formats/rates (probe printed 16 format-rate entries; all formats are available at discrete rates).
- **Default-device change/disappear on Windows (cpal 0.18.2 source):** WASAPI default-device streams register an `IMMNotificationClient` (`src/host/wasapi/stream.rs`). A default change to a replacement triggers `ErrorKind::StreamInvalidated`; a removed/unplugged/disabled device with no replacement triggers `ErrorKind::DeviceNotAvailable`. WASAPI never reports `DeviceChanged` and does not silently rebind; the app must rebuild/reopen the stream and re-enumerate devices. A stream built from a specific device has no default monitor. No real switch/unplug was performed (owner device rule); this is source analysis plus the compile-tested error paths.
- **Soak implementation:** producer decodes `opus_60s.opus` with `opus-pure`, loops the decoded stereo source (`set_loop(0..source_frames)`), stretches at 0.75× through `TsStream` (`SourceAccess::Seekable`), and pushes into a lock-free **200 ms ring** (19,200 samples = 9,600 stereo frames); cpal callback drains the ring and multiplies every sample by 0.0 immediately before writing to the device (non-finite guard writes 0.0). Producer acknowledges only consumed frames via `acknowledge_frames`; pending/unacknowledged counts are tracked. **Normal-priority load is 120 s of `--burn` BEFORE playback** (`preplay-120s`), not during it; during the 600 s soak a **below-normal-priority** (`ProcessPriorityClass.BelowNormal`, verified separately) 14-thread burn runs. Negotiated buffer 480 frames (10 ms).
- **Final soak result:** elapsed **600.02 s**; **59,998 callbacks**; frames requested = filled = **28,801,536** (expected ~28,800,914 at 600.02 s; validation tolerance 1%); **underrun events 0, underrun frames 0**; `cpal_errors=[]`; producer blocks 60,002, producer samples 57,622,272 (interleaved samples), `producer_error=None`; normal preplay exit code 0; below-normal load exit code 0. The ring is 200 ms and no 2.73 s queue is used.
- **Validation and failure handling (new tests):** `validate_soak_stats` rejects zero callbacks, zero requested/filled frames, underruns, cpal errors, producer errors, missing producer progress, frame counts that do not fit elapsed time (1% tolerance/sample-rate floor), and callback counts that do not fit `frames_requested / buffer_size` (2%/3-callback slack). The playback loop tracks steady callback progress and breaks with an error on producer failure or `>2 s` without frames; `run_soak_under_load` calls `terminate_child` (`taskkill /T /F` on Windows) on playback failure so load cannot outlive a failed soak. Unit tests `soak_validation_rejects_zero_callbacks_and_frame_mismatch` and `soak_ring_is_200ms_and_producer_streams_the_loop` pass (ring capacity 19,200 samples, producer fills/drains, consumed count advances).

## WASM and Android (round-1 probe; dependencies unchanged, not rerun in round 2)

- **Signalsmith toolchain check (Windows, 2026-12-24).** Run `& ./tools/enter.ps1` in the same PowerShell session as Cargo. On this PC, Android NDK 28.2.13676358 supplies LLVM 19.0.1 and Aurestia's local tools supply 64-bit libclang 18.1.1 for bindgen. See [the Windows setup](../COMMON.md#commands). `cargo build --locked --manifest-path spikes/SPK-04/Cargo.toml --features signalsmith` compiled and linked. With `cargo check` and `--target wasm32-unknown-unknown`, Clang ran and stopped at `#include <complex>` in `signalsmith-linear/fft.h`. This target needs C++ standard library headers. These were compile checks only. The audio measurements above remain from the original runs.
- Temp probe workspace: `symphonia = "=0.6.1"` same 11 features, `opus-pure = "=0.2.7"`, `opus-decoder = "=0.1.1"`, `timestretch = "=0.17.0"` default features. `cargo build --release --target wasm32-unknown-unknown`: success; Node v24.6.0 instantiated no-imports wasm and export returned 15/15 bits: timestretch render, opus-pure encode+decode, opus-decoder decode, Symphonia in-memory WAV probe+decode. No C toolchain used. `cargo check --release --target aarch64-linux-android`: success. cpal 0.18.2 compiles for both targets in a separate probe. The optional Signalsmith comparison has separate requirements. These are compile/Node-probe results, not browser AudioWorklet or Android device runs.

## Decision (proposed row; ADR-27 to ADR-29 are already taken)

Confirm **ADR-11** (one desktop/web audio engine: Symphonia + `au-dsp` + cpal). Proposed **Next** decision row for `plan/decisions.md`:

| # | Decision | Why | Rejected |
|---|---|---|---|
| Next | Desktop and web audio use **`opus-pure` 0.2.7** for Opus and **`timestretch` 0.17.0** for speed/pitch (both pinned exactly) | Opus-pure: pure Rust, WASM/Android-capable, 312.4× real time, 138.40 dB SNR vs ffmpeg, 0 steady allocations, 0 panics in broken-input/fuzz, chained streams fixed. timestretch: pure Rust `#![forbid(unsafe_code)]`, WASM/Android-capable, exact pitch at normal speed/pitch (0.000–0.001 c), click-free standard tests, 0 output delay, verified seek/loop adapter. | `opus-decoder` 0.1.1 (3.3× real time, 1.5 M allocations / 315 MB per 60 s, i16 output); `signalsmith-stretch` 0.1.3 (C++/bindgen needs libclang/C++, fails WASM, wrapper formant bug, raw delay 5,760 frames) |

**Open / limits:** human listening is still required for AUD-01/DSP-04 (see above); extreme combined tempo+pitch cannot meet both 20 ms position and 3-cent pitch in one constraint (policy in Stretchers); Opus seek needs ≥400 ms for sample-exact match (80 ms RFC minimum tested and documented as insufficient here); WASM/Android results are round-1 compile/Node probes and not rerun in round 2; WASM browser AudioWorklet/Android device not run; Opus multichannel mapping-family-1/HE-AAC outside scope; no real WASAPI default-device switch/unplug was performed; soak output is zeroed so listening remains open.

## Working calls (compiled snippets)

All code blocks below are verbatim excerpts/functions from the compiled spike sources; no untested pseudo-code is shown.

### Probe and decode (`src/symphonia_decode.rs`)

```rust
pub fn probe_reader(path: &Path, ext: &str) -> Result<Box<dyn FormatReader>> {
    let file = File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    hint.with_extension(ext);
    let format =
        symphonia::default::get_probe().probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())?;
    Ok(format)
}
```

```rust
        match format.next_packet() {
            Ok(Some(packet)) => {
                if packet.track_id != track.id {
                    continue;
                }
                packets += 1;
                match decoder.decode(&packet) {
                    Ok(buffer) => {
                        let interleaved = buffer.samples_interleaved();
                        let old = samples.len();
                        samples.resize(old + interleaved, 0.0);
                        buffer.copy_to_slice_interleaved(&mut samples[old..]);
                    }
                    Err(SymError::DecodeError(_)) | Err(SymError::IoError(_)) => {
                        decode_errors += 1;
                    }
                    Err(SymError::ResetRequired) => {
                        decoder.reset();
                    }
                    Err(other) => return Err(other.into()),
                }
            }
            Ok(None) => break,
            Err(SymError::ResetRequired) => {
                let new_track = audio_track(format.as_ref())?;
                let new_params = audio_params(&new_track)?;
                let new_channels = new_params.channels.as_ref().map(|c| c.count()).unwrap_or(0);
                if new_channels != channels {
                    return fail(format!(
                        "chained stream changes channel count ({channels} -> {new_channels})"
                    ));
                }
                decoder = build_decoder(&new_params, opus_kind, &opts)?;
                track = new_track;
            }
            Err(other) => return Err(other.into()),
        }
```

### Seek timing and discard (`src/symphonia_decode.rs`)

```rust
fn seek_time_for_frames(frame: u64, rate: u32) -> Result<symphonia::core::units::Time> {
    let total_nanos = (u128::from(frame) * 1_000_000_000 + u128::from(rate) / 2) / u128::from(rate);
    symphonia::core::units::Time::try_from_nanos_u128(total_nanos).ok_or_else(|| {
        Box::new(std::io::Error::other("seek frame count overflows Time")) as Box<dyn std::error::Error + Send + Sync>
    })
}
```

```rust
    let time = seek_time_for_frames(seek_target_frames, rate)?;
    let seeked = format.seek(
        SeekMode::Accurate,
        SeekTo::Time {
            time,
            track_id: Some(track.id),
        },
    )?;
    decoder.reset();
```

The discard and Opus head-preroll condition are compiled in `seek_check_with_preroll` (`src/symphonia_decode.rs`): `effective_start = actual_frames + packet.trim_start` (plus `pre_skip` only for Opus when `actual_frames <= 0`), then `skip = desired_raw_target - effective_start`; raw targets are `target` for MP3/FLAC/WAV, `target + tag.priming` for AAC, `target + pre_skip` for Opus, and the seek target backs off by `OggOpusReader` 400 ms (`OPUS_SEEK_PREROLL_FRAMES = 19_200`; `OPUS_RFC_PREROLL_FRAMES = 3_840` is the tested RFC 80 ms minimum).

### AAC iTunSMPB read and checked trim (`src/symphonia_decode.rs`, `src/fixtures.rs`)

```rust
pub fn read_itunsmpb(format: &mut dyn FormatReader) -> Result<Option<ItunSmpb>> {
    let mut found: Option<String> = None;
    let mut metadata = format.metadata();
    loop {
        if let Some(revision) = metadata.current() {
            for tag in &revision.media.tags {
                if tag.raw.key == "iTunSMPB" || tag.raw.key.ends_with(":iTunSMPB") || tag.raw.key.ends_with(":itunsmpb")
                {
                    match &tag.raw.value {
                        RawValue::String(text) => found = Some(text.to_string()),
                        other => {
                            return fail(format!("iTunSMPB is not a string: {other:?}"));
                        }
                    }
                }
            }
        }
        if metadata.pop().is_none() {
            break;
        }
    }
    found.as_deref().map(parse_itunsmpb).transpose()
}
```

```rust
pub fn trim_itunsmpb<'a>(samples: &'a [f32], channels: usize, tag: &ItunSmpb) -> Result<&'a [f32]> {
    if channels == 0 {
        return fail("iTunSMPB trim requires at least one channel");
    }
    if !samples.len().is_multiple_of(channels) {
        return fail("iTunSMPB trim input is not frame aligned");
    }
    let start = usize::try_from(tag.priming)
        .ok()
        .and_then(|frames| frames.checked_mul(channels))
        .ok_or_else(|| invalid_tag("iTunSMPB priming overflows sample offset"))?;
    let original = usize::try_from(tag.original)
        .ok()
        .and_then(|frames| frames.checked_mul(channels))
        .ok_or_else(|| invalid_tag("iTunSMPB original length overflows sample count"))?;
    let end = start
        .checked_add(original)
        .ok_or_else(|| invalid_tag("iTunSMPB trim range overflows"))?;
    samples.get(start..end).ok_or_else(|| {
        invalid_tag(format!(
            "iTunSMPB trim range {start}..{end} is outside {} decoded samples",
            samples.len()
        ))
    })
}
```

`parse_itunsmpb` (`src/fixtures.rs`) takes exactly the first four whitespace fields, rejects empty/non-hex/short tags, parses `reserved/priming/padding` through `u32::try_from(parse_hex_u64(...))` and `original` as `u64`; tests cover short fields, non-hex, 32-bit and 64-bit overflow, alignment and impossible slices.

### Opus wrapper and Ogg comparison (`src/symphonia_decode.rs`, `src/opus_cmp.rs`)

```rust
    fn decode_ref(&mut self, packet: &PacketRef<'_>) -> SymResult<GenericAudioBufferRef<'_>> {
        if packet.data.is_empty() {
            self.out.clear();
            return Err(SymError::DecodeError("opus: empty packet"));
        }
        let decoded = match self.decode_into_scratch(packet) {
            Ok(n) => n,
            Err(err) => {
                self.out.clear();
                return Err(err);
            }
        };
        if self.first_packet_after_reset {
            self.first_packet_after_reset = false;
            self.pre_skip_remaining = if self.gapless && packet.pts.get() <= 0 {
                self.pre_skip
            } else {
                0
            };
        }
        let (start, end) = if self.gapless {
            let trim_start = usize::try_from(packet.trim_start.get()).unwrap_or(usize::MAX);
            let trim_end = usize::try_from(packet.trim_end.get()).unwrap_or(usize::MAX);
            let end_no_padding = decoded.saturating_sub(trim_end);
            let skip = self.pre_skip_remaining.min(end_no_padding);
            self.pre_skip_remaining -= skip;
            (skip.saturating_add(trim_start).min(end_no_padding), end_no_padding)
        } else {
            (0, decoded)
        };
        if start >= end {
            self.out.clear();
        } else {
            self.fill_output(start, end);
        }
        Ok(self.out.as_generic_audio_buffer_ref())
    }
```

```rust
    let file = BufReader::new(File::open(path)?);
    let mut reader = OggOpusReader::new_strict(file)?;
    let channels = reader.head().channel_count as usize;
    if channels == 0 || channels > 2 {
        return fail(format!("unexpected Opus channel count {channels}"));
    }
    let mut trim = Trim::new(reader.head(), 48_000, channels)?;
    let mut pcm: Vec<f32> = Vec::new();
    let mut scratch = vec![0.0f32; MAX_PACKET_SAMPLES * channels];
    let mut packet = OggPacket::default();
    match kind {
        OpusKind::Pure => {
            let mut decoder = reader.head().decoder(48_000)?;
            while reader.read_packet_into(&mut packet)? {
                let n = decoder.decode(&packet.data, MAX_PACKET_SAMPLES, &mut scratch)?;
                pcm.extend_from_slice(trim.keep(&packet, &scratch[..n * channels]));
            }
        }
        OpusKind::Decoder => {
            let mut decoder = opus_decoder::OpusDecoder::new(48_000, channels)?;
            while reader.read_packet_into(&mut packet)? {
                let n = decoder.decode_float(&packet.data, &mut scratch, false)?;
                pcm.extend_from_slice(trim.keep(&packet, &scratch[..n * channels]));
            }
        }
    }
    Ok(pcm)
```

### Timestretch adapter (`src/stretch.rs`)

```rust
pub struct TsStream {
    pub session: StreamSession,
    pub channels: usize,
    pub initial_timing: TimingInfo,
    next_command: u64,
    pub applied: Vec<AppliedParameters>,
    max_supply_frames: usize,
    max_commands: usize,
}
```

```rust
        let config = SessionConfig {
            source_sample_rate: source_rate,
            output_sample_rate: output_rate,
            channels,
            backend: Backend::Portable,
            source_access: SourceAccess::Seekable,
            source_frames,
            parameters: timestretch_parameters(speed, pitch_semitones)?,
            ..Default::default()
        };
        let max_commands = config.max_commands;
        let prepared = PreparedSession::new(config)?;
        let initial_timing = prepared.timing();
        let session = prepared.activate();
        Ok(Self {
            session,
            channels,
            initial_timing,
            next_command: 1,
            applied: Vec::with_capacity(max_commands),
            max_supply_frames: 2048,
            max_commands,
        })
```

```rust
    pub fn set_loop(&mut self, region: Option<(u64, u64)>) -> Result<Epoch> {
        self.applied.clear();
        let epoch = self.session.set_loop(region)?;
        Ok(epoch)
    }

    pub fn commit_horizon(&self) -> u64 {
        self.session.commit_horizon()
    }

    pub fn pending_frames(&self) -> usize {
        self.session.output_ready()
    }

    pub fn unacknowledged_frames(&self) -> usize {
        self.session.timing().unacknowledged_output_frames
    }

    pub fn acknowledge_frames(&mut self, end_frame: u64) -> Result<bool> {
        let epoch = self.session.epoch();
        Ok(self.session.acknowledge(OutputConsumption { epoch, end_frame })?)
    }
```

`TsStream::process` (tested in the harness; full body in `src/stretch.rs`) supplies source at the requested `start_frame`, drains `output_ready()` before processing, limits supply to `max_supply_frames`, and never acknowledges. `timestretch_ring_change` models the 200 ms ring with `pump_ring`, acknowledges only drained frames, schedules at `commit_horizon()`, and reports ring, pending, unacknowledged, applied and audible/single-period latencies separately.

## Next task hand-off (copy these)

- **AUD-01:** use Symphonia 0.6.1 exactly as above; gapless default; for Opus use `opus-pure` 0.2.7 `=0.2.7` wrapper with mapping family 0 and `AudioDecoderOptions::default()`; treat `ResetRequired` as new track+decoder; read `com.apple.iTunes:iTunSMPB` with `let mut metadata = format.metadata()`, parse checked four fields, trim with checked arithmetic and slices; fall back to an explicit error/extra-frame policy when the tag is missing. **Human listening of Opus SILK/hybrid speech and AAC boundaries is a completion condition.**
- **AUD-02:** supply a 200 ms ring (~9,600 stereo frames at 48 kHz), prefill before starting the device, acknowledge only consumed frames, count pending/unacknowledged; on default-device errors rebuild/reopen on `StreamInvalidated`/`DeviceNotAvailable`; seek using the codec-specific raw target and discard algorithm above. For Opus exact seek use 400 ms pre-roll (80 ms minimum tested and insufficient for exact match here).
- **DSP-04:** drive `timestretch` 0.17.0 with `PreparedSession::activate()`, `advance(64)`, `NeedSource` → `source_request`/`supply` (≤2048 frames), `read_output`/`acknowledge`, `next_applied`; set `SourceAccess::Seekable` when the host supports offset-aware source access; schedule changes at `commit_horizon()` and expose ring+pending+applied+audible/single-period latency. Use `PreserveDuration` for ordinary keylock (0.75× passes 0.017 ms / −1.691 c), and handle extreme combined speed+pitch with `PreservePitch` plus position resync or restrict those combos; never claim both 20 ms/3 c universally. **Human listening of music 0.5×/2×/±12 st, live change and low-threshold clicks is a completion condition.**
- **Fixture takeover (FND-04):** `fixtures.sh <dir>` needs ffmpeg, ffprobe, python3/python on PATH and writes only inside `<dir>`; generation took ~3 s. Keep exact pins: `symphonia = "=0.6.1"` (`aac aiff alac flac isomp4 mkv mp3 ogg pcm vorbis wav`), `opus-pure = "=0.2.7"`, `timestretch = "=0.17.0"`, `cpal = "=0.18.2"`; no `opus-decoder`, no `signalsmith-stretch` unless a future review accepts its C++/libclang cost and formant repair. For `opus-pure` float decode, output can slightly exceed ±1; keep the limiter after mix or use `SoftClip` if clamping earlier is required.
- **Not checked / limits:** no human listening; no real WASAPI default-device switch/unplug; no browser AudioWorklet or Android device run; round-1 WASM/Android probes were not rerun in round 2; Opus multichannel/HE-AAC outside scope; 80 ms Opus pre-roll leaves residual 0.0967 here; extreme tempo+pitch tradeoff above; low-threshold click residue at 0.5×; normal-priority load in the soak is preplay only.
