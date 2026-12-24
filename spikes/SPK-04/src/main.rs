mod fixtures;
mod opus_cmp;
mod soak;
mod stretch;
mod symphonia_decode;
mod util;

use crate::fixtures::{find_bash, parse_itunsmpb, run_fixtures};
use crate::opus_cmp::{compare_opus_60s, decode_opus_ogg_kind, fuzz_opus_decoders, load_packets_for_fuzz};
use crate::soak::{probe_output, run_soak_under_load};
use crate::stretch::{bench_stretcher, render_timestretch, timestretch_change, timestretch_delay};
use crate::symphonia_decode::{
    OpusKind, SeekCheck, decode_file, decode_file_opus, find_itunsmpb, probe_summary, seek_check,
};
use crate::util::{
    Result, cents_from, detect_events, estimate_frequency, fail, max_abs_diff, rms, seam_metrics, snr_db,
};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[global_allocator]
static ALLOCATOR: util::CountingAlloc = util::CountingAlloc;

const RATE: u32 = 48_000;

const NORMAL_LOAD_SECONDS: u64 = 120;
const SOAK_SECONDS: u64 = 600;

struct WorkDir {
    path: PathBuf,
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn handle_burn_arg() -> Result<bool> {
    let mut args = std::env::args().skip(1);
    let Some(first) = args.next() else {
        return Ok(false);
    };
    if first != "--burn" {
        return fail(format!("unknown argument {first:?}"));
    }
    let value = args.next().ok_or_else(|| {
        Box::new(std::io::Error::other("--burn needs seconds")) as Box<dyn std::error::Error + Send + Sync>
    })?;
    if args.next().is_some() {
        return fail("--burn takes one argument");
    }
    soak::burn_seconds(value.parse()?)?;
    Ok(true)
}

fn make_workdir() -> Result<WorkDir> {
    let base = if let Ok(env_base) = std::env::var("AU_TMP_DIR") {
        if env_base.is_empty() {
            return fail("AU_TMP_DIR is empty");
        }
        PathBuf::from(env_base)
    } else if Path::new("D:/Files/Projects/au-tmp").is_dir() {
        PathBuf::from("D:/Files/Projects/au-tmp")
    } else {
        let out = std::process::Command::new("git")
            .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
            .output()?;
        if !out.status.success() {
            return fail("cannot find the shared au-tmp directory; set AU_TMP_DIR");
        }
        let common = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
        let main = common.parent().ok_or_else(|| {
            Box::new(std::io::Error::other("git-common-dir has no parent")) as Box<dyn std::error::Error + Send + Sync>
        })?;
        let candidate = main.parent().map(|p| p.join("au-tmp"));
        match candidate {
            Some(path) if path.is_dir() => path,
            _ => return fail("cannot find the shared au-tmp directory; set AU_TMP_DIR"),
        }
    };
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = base.join(format!("SPK-04-{:x}-{:x}", std::process::id(), nanos));
    std::fs::create_dir_all(&path)?;
    Ok(WorkDir { path })
}

fn fp(dir: &Path, name: &str) -> PathBuf {
    dir.join(name)
}

fn print_probes(dir: &Path) -> Result<()> {
    println!("== Symphonia 0.6 probe / trim fields ==");
    let cases = [
        ("sine_full.wav", "wav"),
        ("half1.flac", "flac"),
        ("half1.mp3", "mp3"),
        ("half1.opus", "opus"),
        ("aac_tagged.m4a", "m4a"),
    ];
    for (name, ext) in cases {
        let path = fp(dir, name);
        let (snapshot, tags) = probe_summary(&path, ext)?;
        let i_tun = find_itunsmpb(&tags);
        println!(
            "probe {name}: format={} codec={} sr={:?} ch={:?} num_frames={:?} delay={:?} padding={:?} first(pts={:?},dur={:?},trim_start={:?},trim_end={:?}) itunsmpb={}",
            snapshot.format,
            snapshot.codec,
            snapshot.sample_rate,
            snapshot.channels,
            snapshot.num_frames,
            snapshot.delay,
            snapshot.padding,
            snapshot.first_pts,
            snapshot.first_dur,
            snapshot.first_trim_start,
            snapshot.first_trim_end,
            if i_tun.is_some() { "yes" } else { "no" }
        );
    }
    Ok(())
}

fn print_seeks(dir: &Path) -> Result<()> {
    println!("== Symphonia 0.6 accurate seek == ");
    let cases = [
        ("sine_full.wav", "wav"),
        ("half1.flac", "flac"),
        ("half1.mp3", "mp3"),
        ("aac_tagged.m4a", "m4a"),
    ];
    for (name, ext) in cases {
        let path = fp(dir, name);
        match seek_check(&path, ext, 0.5) {
            Ok(SeekCheck {
                seeked,
                first_pts,
                first_dur,
                first_trim_start,
                first_trim_end,
                decoded_frames,
                reference_offset_frames,
            }) => {
                println!(
                    "seek {name} @0.500s: required_ts={} actual_ts={} first_pts={} first_dur={} trim_start={} trim_end={} decoded_frames={} ref_offset={}",
                    target_frames(0.5),
                    seeked.actual_ts.get(),
                    first_pts,
                    first_dur,
                    first_trim_start,
                    first_trim_end,
                    decoded_frames,
                    reference_offset_frames
                );
            }
            Err(err) => println!("seek {name} @0.500s: error={err}"),
        }
    }
    Ok(())
}

fn target_frames(secs: f64) -> u64 {
    (secs * RATE as f64).round() as u64
}

fn join_and_report(
    label: &str,
    first: &[f32],
    second: &[f32],
    channels: usize,
    expected_frames: usize,
) -> Result<(usize, f64, f64, f64)> {
    if channels != 1 || !first.len().is_multiple_of(channels) || !second.len().is_multiple_of(channels) {
        return fail(format!("{label}: join fixture must be mono and frame aligned"));
    }
    let mut joined = Vec::with_capacity(first.len() + second.len());
    joined.extend_from_slice(first);
    joined.extend_from_slice(second);
    let join = first.len();
    let offset = join as i64 - expected_frames as i64;
    let seam = seam_metrics(&joined, join, RATE);
    println!(
        "join {label}: frames={} join_frame={} offset_samples={} offset_ms={:.3} seam_jump={:.6} local_max_step={:.6} seam_ratio={:.3}",
        joined.len(),
        join,
        offset,
        offset as f64 / (RATE as f64 / 1000.0),
        seam.jump,
        seam.local_max,
        seam.ratio
    );
    if offset.abs() > 48 {
        return fail(format!("{label}: join is more than 1 ms from the expected position"));
    }
    if seam.ratio > 3.0 || seam.jump > 0.15 {
        return fail(format!("{label}: click at the join (ratio {:.3})", seam.ratio));
    }
    Ok((join, offset as f64, seam.jump, seam.ratio))
}

fn run_join_tests(dir: &Path) -> Result<()> {
    println!("== gapless joins: FLAC exact count, MP3 LAME tag, Opus pre-skip ==");
    let reference = decode_file(&fp(dir, "sine_full.wav"), "wav")?;
    if reference.channels != 1 {
        return fail("sine_full.wav is not mono");
    }
    let expected_frames = reference.samples.len();
    let f1 = decode_file(&fp(dir, "half1.flac"), "flac")?;
    let f2 = decode_file(&fp(dir, "half2.flac"), "flac")?;
    let mut flac_joined = Vec::with_capacity(f1.samples.len() + f2.samples.len());
    flac_joined.extend_from_slice(&f1.samples);
    flac_joined.extend_from_slice(&f2.samples);
    let max_err = max_abs_diff(&reference.samples, &flac_joined);
    println!(
        "join FLAC: frames={} expected_frames={} max_error={:.9}",
        flac_joined.len(),
        expected_frames,
        max_err
    );
    if flac_joined.len() != expected_frames {
        return fail("FLAC join does not have the original sample count");
    }
    if max_err >= 1e-4 {
        return fail(format!("FLAC join max error {max_err} is not below 1e-4"));
    }

    let m1 = decode_file(&fp(dir, "half1.mp3"), "mp3")?;
    let m2 = decode_file(&fp(dir, "half2.mp3"), "mp3")?;
    let (_, _, _, _) = join_and_report(
        "MP3 (LAME tag)",
        &m1.samples,
        &m2.samples,
        m1.channels,
        expected_frames / 2,
    )?;

    for kind in [OpusKind::Pure, OpusKind::Decoder] {
        let o1 = decode_opus_ogg_kind(&fp(dir, "half1.opus"), kind)?;
        let o2 = decode_opus_ogg_kind(&fp(dir, "half2.opus"), kind)?;
        let (_, _, _, _) = join_and_report(
            &format!("Opus ({}, pre-skip)", kind.name()),
            &o1,
            &o2,
            1,
            expected_frames / 2,
        )?;
        let sym = decode_file_opus(&fp(dir, "half1.opus"), kind)?;
        let raw_frames = o1.len();
        let sym_frames = sym.samples.len() / sym.channels.max(1);
        let diff = max_abs_diff(&o1, &sym.samples);
        println!(
            "opus wrapper {} via Symphonia Ogg: frames={} raw_frames={} max_diff={:.9} packets={} decode_errors={} track_delay={:?}",
            kind.name(),
            sym_frames,
            raw_frames,
            diff,
            sym.packets,
            sym.decode_errors,
            sym.track.delay
        );
        if sym_frames != 48_000 || raw_frames != 48_000 {
            return fail(format!("Opus half {} did not trim to 48000 frames", kind.name()));
        }
    }
    Ok(())
}

fn run_aac_trim_tests(dir: &Path) -> Result<()> {
    println!("== AAC / MP4 iTunSMPB trim ==");
    let reference = decode_file(&fp(dir, "sine_full.wav"), "wav")?;
    let untagged = decode_file(&fp(dir, "aac_untagged.m4a"), "m4a")?;
    let tagged = decode_file(&fp(dir, "aac_tagged.m4a"), "m4a")?;
    let channels = tagged.channels;
    if channels == 0 || untagged.channels != channels {
        return fail("AAC channel count mismatch");
    }
    let untagged_frames = untagged.samples.len() / channels;
    let tagged_frames = tagged.samples.len() / channels;
    let tag_text = find_itunsmpb(&tagged.tags).ok_or_else(|| {
        Box::new(std::io::Error::other("iTunSMPB missing from tagged AAC metadata"))
            as Box<dyn std::error::Error + Send + Sync>
    })?;
    let tag = parse_itunsmpb(&tag_text)?;
    println!(
        "aac untagged: frames={} expected_original={} extra_frames={} extra_ms={:.3} priming_rms={:.6} trailing_rms={:.6}",
        untagged_frames,
        tag.original,
        untagged_frames as i64 - tag.original as i64,
        (untagged_frames as f64 - tag.original as f64) / (RATE as f64 / 1000.0),
        {
            let n = (tag.priming as usize * channels).min(untagged.samples.len());
            rms(&untagged.samples[..n])
        },
        {
            let tail = (tag.padding as usize * channels).min(untagged.samples.len());
            let start = untagged.samples.len() - tail;
            rms(&untagged.samples[start..])
        }
    );
    println!(
        "aac iTunSMPB: priming={} padding={} original={} tagged_frames={}",
        tag.priming, tag.padding, tag.original, tagged_frames
    );
    let start = tag.priming as usize * channels;
    let end = start + tag.original as usize * channels;
    if end > tagged.samples.len() {
        return fail("iTunSMPB asks for more samples than Symphonia decoded");
    }
    let trimmed = &tagged.samples[start..end];
    let trimmed_frames = trimmed.len() / channels;
    let snr = snr_db(&reference.samples, trimmed);
    println!(
        "aac hand-trim: frames={} expected={} snr_vs_original={:.2} dB",
        trimmed_frames,
        reference.samples.len() / reference.channels,
        snr
    );
    if trimmed_frames != reference.samples.len() / reference.channels {
        return fail("iTunSMPB trim did not recover the original sample count");
    }
    Ok(())
}

fn describe_decode<T>(result: Result<T>, frames: impl Fn(&T) -> usize) -> String {
    match result {
        Ok(value) => format!("ok({} frames)", frames(&value)),
        Err(err) => {
            let text = err.to_string();
            let short: String = text.chars().take(70).collect();
            format!("err({short})")
        }
    }
}

fn run_with_timeout<F>(name: &str, f: F) -> String
where
    F: FnOnce() -> String + Send + 'static,
{
    let (tx, rx) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
        let message = match outcome {
            Ok(msg) => msg,
            Err(payload) => {
                let detail = if let Some(s) = payload.downcast_ref::<&str>() {
                    (*s).to_string()
                } else if let Some(s) = payload.downcast_ref::<String>() {
                    s.clone()
                } else {
                    "non-string panic".to_string()
                };
                format!("PANIC({detail})")
            }
        };
        let _ = tx.send(message);
    });
    match rx.recv_timeout(Duration::from_secs(5)) {
        Ok(message) => {
            let _ = handle.join();
            let _ = name;
            message
        }
        Err(_) => format!("TIMEOUT({name})"),
    }
}

fn run_broken_input_tests(dir: &Path) -> Result<()> {
    println!("== broken input: no panic, no endless loop ==");
    let original_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let mut failures = Vec::new();
    let cases = [
        ("broken_empty.flac", "flac"),
        ("broken_empty.mp3", "mp3"),
        ("broken_empty.opus", "opus"),
        ("broken_empty.m4a", "m4a"),
        ("broken_bad_header.flac", "flac"),
        ("broken_bad_header.mp3", "mp3"),
        ("broken_bad_header.opus", "opus"),
        ("broken_bad_header.m4a", "m4a"),
        ("broken_truncated_half1.flac", "flac"),
        ("broken_truncated_half1.mp3", "mp3"),
        ("broken_truncated_half1.opus", "opus"),
        ("broken_truncated_aac_tagged.m4a", "m4a"),
        ("broken_mixed.flac", "flac"),
        ("broken_mixed.mp3", "mp3"),
        ("broken_mixed.opus", "opus"),
        ("broken_mixed.m4a", "m4a"),
    ];
    for (name, ext) in cases {
        let path = fp(dir, name);
        let label = name.to_string();
        let result = run_with_timeout(&label, move || {
            if ext == "opus" {
                let pure = describe_decode(decode_opus_ogg_kind(&path, OpusKind::Pure), |v| v.len());
                let decoder = describe_decode(decode_opus_ogg_kind(&path, OpusKind::Decoder), |v| v.len());
                let sym_pure = describe_decode(decode_file_opus(&path, OpusKind::Pure), |v| {
                    v.samples.len() / v.channels.max(1)
                });
                let sym_dec = describe_decode(decode_file_opus(&path, OpusKind::Decoder), |v| {
                    v.samples.len() / v.channels.max(1)
                });
                format!("ogg-pure={pure}; ogg-decoder={decoder}; sym-pure={sym_pure}; sym-decoder={sym_dec}")
            } else {
                describe_decode(decode_file(&path, ext), |v| v.samples.len() / v.channels.max(1))
            }
        });
        println!("broken {name}: {result}");
        if result.contains("PANIC") || result.contains("TIMEOUT") {
            failures.push(format!("{name}: {result}"));
        }
    }
    std::panic::set_hook(original_hook);
    if !failures.is_empty() {
        return fail(format!("broken input failed: {}", failures.join(" | ")));
    }

    let packets = load_packets_for_fuzz(&fp(dir, "opus_60s.opus"))?;
    let fuzz = fuzz_opus_decoders(&packets);
    for (name, res) in [("opus-pure", &fuzz.pure), ("opus-decoder", &fuzz.decoder)] {
        println!(
            "opus fuzz {name}: cases={} ok={} errors={} non_finite={} panics={} unique_panics={:?}",
            res.cases,
            res.ok,
            res.errors,
            res.non_finite,
            res.panics.len(),
            res.panics
        );
    }
    if !fuzz.pure.panics.is_empty() || fuzz.pure.non_finite > 0 {
        return fail("opus-pure panicked or produced non-finite output on malformed packets");
    }
    if !fuzz.decoder.panics.is_empty() || fuzz.decoder.non_finite > 0 {
        println!("note: opus-decoder has malformed-packet defects (see report)");
    }
    Ok(())
}

fn run_opus_60s(dir: &Path) -> Result<()> {
    println!("== Opus 60 s, 160 kbps: opus-pure vs opus-decoder vs ffmpeg ==");
    let opus = fp(dir, "opus_60s.opus");
    let reference_path = fp(dir, "opus_60s_ffmpeg.f32");
    let reference = fixtures::ffmpeg_decode_to_f32(&opus, 2, RATE, &reference_path)?;
    let comparison = compare_opus_60s(&opus, &reference, 2)?;
    println!(
        "opus container: packets={} ogg_read_ms={:.2} ffmpeg_reference_frames={}",
        comparison.packet_count,
        comparison.container_read_ms,
        reference.len() / 2
    );
    for res in [&comparison.pure, &comparison.decoder] {
        println!(
            "opus {}: median_ms={:.2} times_realtime={:.1}x snr_vs_ffmpeg={:.2} dB max_abs_diff={:.6} decoded_frames={} ref_frames={} channels={} allocs={} bytes={}",
            res.name,
            res.median_ms,
            res.times_realtime,
            res.snr_db,
            res.max_abs_diff,
            res.decoded_frames,
            res.reference_frames,
            res.channels,
            res.allocations,
            res.allocated_bytes
        );
        if res.decoded_frames != res.reference_frames {
            return fail(format!(
                "{} output length {} != ffmpeg {}",
                res.name, res.decoded_frames, res.reference_frames
            ));
        }
        if res.snr_db < 60.0 {
            return fail(format!("{} SNR {:.2} dB is below 60 dB", res.name, res.snr_db));
        }
    }
    Ok(())
}

fn run_stretch_tests(dir: &Path) -> Result<()> {
    println!("== stretchers: tone cents, click track, change, delay, speed ==");
    let tone = decode_file(&fp(dir, "tone440.wav"), "wav")?;
    let clicks = decode_file(&fp(dir, "clicks.wav"), "wav")?;
    if tone.channels != 1 || clicks.channels != 1 {
        return fail("stretch fixtures must be mono");
    }
    let input_events = detect_events(&clicks.samples, 0.05, RATE as usize * 2 / 1000);
    println!(
        "click track input: frames={} events={}",
        clicks.samples.len(),
        input_events.len()
    );
    if input_events.len() < 10 {
        return fail("click fixture did not detect the expected events");
    }

    for speed in [0.75f32, 1.5f32] {
        let (out, summary) = render_timestretch(&tone.samples, speed, 0.0, RATE, tone.channels)?;
        let freq = estimate_frequency(&out, RATE);
        let cents = cents_from(freq, 440.0);
        println!(
            "timestretch tone speed={speed}: frames={} in={} achieved_stretch={:.6} achieved_pitch={:.6} freq={:.3} Hz cents={:.3}",
            summary.output_frames, summary.input_frames, summary.achieved_stretch, summary.achieved_pitch, freq, cents
        );
        if cents.abs() > 3.0 {
            return fail(format!("timestretch {speed}x tone is {cents:.3} cents off"));
        }
        let (click_out, _) = render_timestretch(&clicks.samples, speed, 0.0, RATE, clicks.channels)?;
        let events = detect_events(&click_out, 0.05, RATE as usize * 2 / 1000);
        println!(
            "timestretch clicks speed={speed}: events={} expected={} frames={}",
            events.len(),
            input_events.len(),
            click_out.len()
        );
        if events.len() != input_events.len() {
            return fail(format!(
                "timestretch {speed}x click count {} != {}",
                events.len(),
                input_events.len()
            ));
        }
    }

    #[cfg(feature = "signalsmith")]
    for speed in [0.75f32, 1.5f32] {
        let out = stretch::render_signalsmith(&tone.samples, speed, 0.0, RATE, tone.channels)?;
        let freq = estimate_frequency(&out, RATE);
        let cents = cents_from(freq, 440.0);
        println!(
            "signalsmith tone speed={speed}: frames={} freq={:.3} Hz cents={:.3}",
            out.len(),
            freq,
            cents
        );
        if cents.abs() > 3.0 {
            return fail(format!("signalsmith {speed}x tone is {cents:.3} cents off"));
        }
        let click_out = stretch::render_signalsmith(&clicks.samples, speed, 0.0, RATE, clicks.channels)?;
        let events = detect_events(&click_out, 0.05, RATE as usize * 2 / 1000);
        println!(
            "signalsmith clicks speed={speed}: events={} expected={} frames={}",
            events.len(),
            input_events.len(),
            click_out.len()
        );
        if events.len() != input_events.len() {
            return fail(format!(
                "signalsmith {speed}x click count {} != {}",
                events.len(),
                input_events.len()
            ));
        }
    }

    let delay = timestretch_delay(RATE)?;
    println!(
        "timestretch delay: api_input_latency={:?} api_output_latency={:?} startup_source_frames={:?} control_quantum_frames={:?} output_alignment_delay_frames={:?} measured_onset={} burst_start={} measured_delay_frames={}",
        delay.api_input_latency,
        delay.api_output_latency,
        delay.startup_source_frames,
        delay.control_quantum_frames,
        delay.output_alignment_delay_frames,
        delay.measured_onset_frame,
        delay.burst_start_frame,
        delay.measured_delay_frames
    );
    let change = timestretch_change(RATE)?;
    println!(
        "timestretch change (440Hz +0 -> speed0.75 pitch+2): requested_at={} applied_at={:?} applied_delay={:?} audible_delay={:?} window_max_step={:.6} natural_max_step={:.6} click_ratio={:.3} before_freq={:.2} after_freq={:.2}",
        change.requested_at_frame,
        change.applied_at_frame,
        change.applied_delay_frames,
        change.audible_delay_frames,
        change.window_max_step,
        change.natural_max_step,
        change.click_ratio,
        change.max_frequency_before_hz,
        change.max_frequency_after_hz
    );
    if change.click_ratio > 2.0 {
        return fail(format!(
            "timestretch parameter change clicked (ratio {:.3})",
            change.click_ratio
        ));
    }

    #[cfg(feature = "signalsmith")]
    {
        let delay = stretch::signalsmith_delay(RATE)?;
        println!(
            "signalsmith delay: input_latency={:?} output_latency={:?} measured_onset={} burst_start={} measured_delay_frames={}",
            delay.api_input_latency,
            delay.api_output_latency,
            delay.measured_onset_frame,
            delay.burst_start_frame,
            delay.measured_delay_frames
        );
        let change = stretch::signalsmith_change(RATE)?;
        println!(
            "signalsmith change (440Hz +0 -> speed0.75 pitch+2): requested_at={} audible_delay={:?} window_max_step={:.6} natural_max_step={:.6} click_ratio={:.3} before_freq={:.2} after_freq={:.2}",
            change.requested_at_frame,
            change.audible_delay_frames,
            change.window_max_step,
            change.natural_max_step,
            change.click_ratio,
            change.max_frequency_before_hz,
            change.max_frequency_after_hz
        );
        if change.click_ratio > 2.0 {
            return fail(format!(
                "signalsmith parameter change clicked (ratio {:.3})",
                change.click_ratio
            ));
        }
    }
    #[cfg(not(feature = "signalsmith"))]
    println!(
        "signalsmith-stretch: not built (crate build.rs needs libclang + C++ compiler; enable --features signalsmith with LIBCLANG_PATH; see report)"
    );

    let benches = bench_stretcher(&tone.samples, RATE, tone.channels)?;
    for bench in benches {
        println!(
            "stretch speed {}: {:.2} ms for {} frames ({} in, {} out) = {:.1}x realtime",
            bench.name,
            bench.elapsed_ms,
            bench.input_frames,
            bench.input_frames,
            bench.output_frames,
            bench.times_realtime
        );
    }
    Ok(())
}

fn run_soak_section(dir: &Path) -> Result<()> {
    println!("== cpal 0.18 output probe / soak ==");
    match probe_output() {
        Ok(probe) => {
            println!(
                "cpal host={} device={:?} id={} output_devices={} default_config={}",
                probe.host, probe.device, probe.device_id, probe.output_device_count, probe.default_config
            );
            for (i, cfg) in probe.supported_configs.iter().enumerate() {
                println!("cpal supported[{i}]: {cfg}");
            }
        }
        Err(err) => println!("cpal probe error: {err}"),
    }
    let stats = run_soak_under_load(dir, NORMAL_LOAD_SECONDS, SOAK_SECONDS)?;
    println!(
        "soak: device={:?} config={} buffer_frames={} ring_samples={} load_normal={} load_below_normal={} elapsed_s={:.2} callbacks={} frames_requested={} frames_filled={} underrun_events={} underrun_frames={} cpal_errors={:?} producer_blocks={} producer_samples={} producer_error={:?}",
        stats.device,
        stats.config,
        stats.buffer_size_frames,
        stats.ring_capacity_samples,
        stats.load_normal_status,
        stats.load_below_normal_status,
        stats.elapsed_seconds,
        stats.callbacks,
        stats.frames_requested,
        stats.frames_filled,
        stats.underrun_events,
        stats.underrun_frames,
        stats.cpal_errors,
        stats.producer_blocks,
        stats.producer_samples,
        stats.producer_error
    );
    if stats.underrun_events != 0 || stats.underrun_frames != 0 {
        return fail("cpal playback had underruns");
    }
    if !stats.cpal_errors.is_empty() {
        return fail("cpal reported stream errors");
    }
    if stats.producer_error.is_some() {
        return fail("soak producer failed");
    }
    if stats.elapsed_seconds + 0.05 < SOAK_SECONDS as f64 {
        return fail("soak ended early");
    }
    Ok(())
}

fn main() {
    if let Err(err) = run() {
        eprintln!("SPK-04 failed: {err}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    if handle_burn_arg()? {
        return Ok(());
    }
    let workdir = make_workdir()?;
    let dir = workdir.path.clone();
    println!("spike SPK-04: temporary fixtures are removed when the run ends");
    let bash = find_bash()?;
    run_fixtures(&bash, &dir)?;
    print_probes(&dir)?;
    print_seeks(&dir)?;
    run_join_tests(&dir)?;
    run_aac_trim_tests(&dir)?;
    run_opus_60s(&dir)?;
    run_broken_input_tests(&dir)?;
    run_stretch_tests(&dir)?;
    run_soak_section(&dir)?;
    println!("SPK-04: all checks passed");
    drop(workdir);
    Ok(())
}
