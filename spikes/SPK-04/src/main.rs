mod fixtures;
mod opus_cmp;
mod soak;
mod stretch;
mod symphonia_decode;
mod util;

use crate::fixtures::{find_bash, parse_itunsmpb, run_fixtures, trim_itunsmpb};
use crate::opus_cmp::{
    compare_opus_60s, decode_opus_ogg_kind, fuzz_opus_decoders, load_packets_for_fuzz, opus_stream_stats,
};
use crate::soak::{probe_output, run_soak_under_load};
use crate::stretch::{
    TsStream, bench_stretcher, render_timestretch, stretch_constraint_metrics, timestretch_change, timestretch_delay,
    timestretch_ring_change,
};
use crate::symphonia_decode::{
    OPUS_RFC_PREROLL_FRAMES, OpusKind, decode_file, decode_file_opus, find_itunsmpb, probe_summary, seek_check,
    seek_check_with_preroll,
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
        return Ok(false);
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
    println!("== Symphonia 0.6 accurate seek compared with uninterrupted decode ==");
    let cases = [
        ("full.flac", "flac", None),
        ("full.mp3", "mp3", None),
        ("aac_tagged.m4a", "m4a", None),
        ("full.opus", "opus", Some(OpusKind::Pure)),
    ];
    let targets: [(f64, usize); 4] = [(0.0, 0), (0.5, 24_000), (1.234, 59_232), (1.9, 91_200)];
    for (name, ext, kind) in cases {
        let path = fp(dir, name);
        for (secs, target) in targets {
            let check = seek_check(&path, ext, kind, target, 4096)?;
            println!(
                "seek {name} @{secs:.3}s: target={target} seek_target={} required_ts={} actual_ts={} actual_frames={} first_pts={} first_dur={} first_trim={}/{} skip={} compared={} max_abs_diff={:.9} snr={:.2} dB",
                check.seek_target_frames,
                check.required_ts,
                check.actual_ts,
                check.actual_frames,
                check.first_pts,
                check.first_dur,
                check.first_trim_start,
                check.first_trim_end,
                check.skip_frames,
                check.compared_frames,
                check.max_abs_diff,
                check.snr_db
            );
            let limit = match ext {
                "flac" => 1e-5,
                "mp3" | "m4a" => 1e-4,
                "opus" => 2e-5,
                _ => 1e-4,
            };
            if check.max_abs_diff > limit {
                return fail(format!(
                    "seek {name} @{secs:.3}s mismatch max_abs_diff={:.9} > {limit:.1e}",
                    check.max_abs_diff
                ));
            }
            if ext == "opus" && (secs - 0.5).abs() < 1e-9 {
                let rfc = seek_check_with_preroll(&path, ext, kind, target, 4096, OPUS_RFC_PREROLL_FRAMES)?;
                println!(
                    "seek-opus-rfc80 {name} @0.500s: seek_target={} actual_ts={} skip={} max_abs_diff={:.9} snr={:.2} dB",
                    rfc.seek_target_frames, rfc.actual_ts, rfc.skip_frames, rfc.max_abs_diff, rfc.snr_db
                );
            }
        }
    }
    Ok(())
}

fn join_and_report(
    label: &str,
    first: &[f32],
    second: &[f32],
    channels: usize,
    expected_first_frames: usize,
    expected_second_frames: usize,
) -> Result<(usize, f64, f64, f64)> {
    if channels != 1 || !first.len().is_multiple_of(channels) || !second.len().is_multiple_of(channels) {
        return fail(format!("{label}: join fixture must be mono and frame aligned"));
    }
    let first_frames = first.len() / channels;
    let second_frames = second.len() / channels;
    if first_frames != expected_first_frames || second_frames != expected_second_frames {
        return fail(format!(
            "{label}: decoded halves {first_frames}+{second_frames} != expected {expected_first_frames}+{expected_second_frames}"
        ));
    }
    let mut joined = Vec::with_capacity(first.len() + second.len());
    joined.extend_from_slice(first);
    joined.extend_from_slice(second);
    let expected_total = expected_first_frames + expected_second_frames;
    if joined.len() / channels != expected_total {
        return fail(format!(
            "{label}: joined length {} != {expected_total}",
            joined.len() / channels
        ));
    }
    if joined.iter().any(|s| !s.is_finite()) {
        return fail(format!("{label}: joined output contains non-finite samples"));
    }
    let join = first.len();
    let offset = join as i64 - expected_first_frames as i64;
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

fn check_decoded_half(label: &str, got: &[f32], expected: &[f32], channels: usize) -> Result<f64> {
    if channels != 1 || got.len() != expected.len() {
        return fail(format!(
            "{label}: length {} != expected {} frames",
            got.len() / channels.max(1),
            expected.len()
        ));
    }
    if got.iter().any(|s| !s.is_finite()) {
        return fail(format!("{label}: decoded output contains non-finite samples"));
    }
    let snr = snr_db(expected, got);
    println!(
        "half-align {label}: frames={} max_abs_diff={:.6} snr={:.2} dB",
        got.len(),
        max_abs_diff(expected, got),
        snr
    );
    if snr < 30.0 {
        return fail(format!("{label}: decoded half SNR {snr:.2} dB is below 30 dB"));
    }
    Ok(snr)
}

fn run_join_tests(dir: &Path) -> Result<()> {
    println!("== gapless joins: FLAC exact count, MP3 LAME tag, Opus pre-skip, chained Ogg ==");
    let reference = decode_file(&fp(dir, "sine_full.wav"), "wav")?;
    if reference.channels != 1 || reference.samples.len() != 96_000 {
        return fail("sine_full.wav must be mono 96,000 frames");
    }
    let expected_frames = reference.samples.len();
    let half_frames = expected_frames / 2;
    let first_ref = &reference.samples[..half_frames];
    let second_ref = &reference.samples[half_frames..];
    let half_distance = max_abs_diff(first_ref, second_ref);
    println!("fixture halves: distinct max_abs_diff={half_distance:.6}");
    if half_distance < 0.1 {
        return fail("the two source halves are not distinct enough");
    }

    let f1 = decode_file(&fp(dir, "half1.flac"), "flac")?;
    let f2 = decode_file(&fp(dir, "half2.flac"), "flac")?;
    if max_abs_diff(first_ref, &f1.samples) >= 1e-4 || max_abs_diff(second_ref, &f2.samples) >= 1e-4 {
        return fail("FLAC halves do not match the source halves");
    }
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
    check_decoded_half("MP3 half1", &m1.samples, first_ref, m1.channels)?;
    check_decoded_half("MP3 half2", &m2.samples, second_ref, m2.channels)?;
    let _ = join_and_report(
        "MP3 (LAME tag)",
        &m1.samples,
        &m2.samples,
        m1.channels,
        half_frames,
        half_frames,
    )?;

    for kind in [OpusKind::Pure, OpusKind::Decoder] {
        let o1 = decode_opus_ogg_kind(&fp(dir, "half1.opus"), kind)?;
        let o2 = decode_opus_ogg_kind(&fp(dir, "half2.opus"), kind)?;
        if kind == OpusKind::Pure {
            check_decoded_half("Opus half1", &o1, first_ref, 1)?;
            check_decoded_half("Opus half2", &o2, second_ref, 1)?;
        }
        let _ = join_and_report(
            &format!("Opus ({}, pre-skip)", kind.name()),
            &o1,
            &o2,
            1,
            half_frames,
            half_frames,
        )?;
        let sym = decode_file_opus(&fp(dir, "half1.opus"), kind)?;
        let sym_frames = sym.samples.len() / sym.channels.max(1);
        let diff = max_abs_diff(&o1, &sym.samples);
        println!(
            "opus wrapper {} via Symphonia Ogg: frames={} raw_frames={} max_diff={:.9} packets={} decode_errors={} track_delay={:?}",
            kind.name(),
            sym_frames,
            o1.len(),
            diff,
            sym.packets,
            sym.decode_errors,
            sym.track.delay
        );
        if sym_frames != 48_000 || o1.len() != 48_000 {
            return fail(format!("Opus half {} did not trim to 48000 frames", kind.name()));
        }
        if diff > 1e-4 {
            return fail(format!("Opus wrapper {} differs from raw Trim", kind.name()));
        }
    }

    let chained = decode_file_opus(&fp(dir, "chained.opus"), OpusKind::Pure)?;
    let chained_frames = chained.samples.len() / chained.channels.max(1);
    let raw_strict = decode_opus_ogg_kind(&fp(dir, "chained.opus"), OpusKind::Pure);
    println!(
        "chained opus: wrapper frames={} packets={} decode_errors={} raw_strict_frames={:?}",
        chained_frames,
        chained.packets,
        chained.decode_errors,
        raw_strict.as_ref().map(|s| s.len()).map_err(|e| e.to_string())
    );
    if chained_frames != expected_frames {
        return fail("chained Opus did not return both streams (expected 96,000 frames)");
    }
    let mut expected_opus_halves = Vec::new();
    expected_opus_halves.extend_from_slice(&decode_opus_ogg_kind(&fp(dir, "half1.opus"), OpusKind::Pure)?);
    expected_opus_halves.extend_from_slice(&decode_opus_ogg_kind(&fp(dir, "half2.opus"), OpusKind::Pure)?);
    let chained_diff = max_abs_diff(&expected_opus_halves, &chained.samples);
    println!("chained opus vs independent halves: max_abs_diff={chained_diff:.9}");
    if chained_diff > 1e-4 {
        return fail("chained Opus output differs from independent gapless halves");
    }
    let _ = raw_strict;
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
    if tagged.itunsmpb.is_none() || untagged.itunsmpb.is_some() {
        return fail("iTunSMPB presence does not match tagged/untagged fixtures");
    }
    let tag_text = find_itunsmpb(&tagged.tags).ok_or_else(|| {
        Box::new(std::io::Error::other("iTunSMPB missing from tagged AAC metadata"))
            as Box<dyn std::error::Error + Send + Sync>
    })?;
    let tag = parse_itunsmpb(&tag_text)?;
    if Some(tag) != tagged.itunsmpb {
        return fail("checked iTunSMPB parser and metadata reader disagree");
    }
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
        "aac iTunSMPB: reserved={} priming={} padding={} original={} tagged_frames={}",
        tag.reserved, tag.priming, tag.padding, tag.original, tagged_frames
    );
    let trimmed = trim_itunsmpb(&tagged.samples, channels, &tag)?;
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
    if trimmed.iter().any(|s| !s.is_finite()) {
        return fail("AAC trimmed output contains non-finite samples");
    }
    if snr < 60.0 {
        return fail(format!("AAC trimmed SNR {snr:.2} dB is below 60 dB"));
    }
    let extra = untagged_frames as i64 - tag.original as i64;
    let expected_extra = i64::from(tag.priming) + i64::from(tag.padding);
    if extra != expected_extra {
        return fail(format!(
            "untagged AAC has {extra} extra frames, expected priming+padding {expected_extra}"
        ));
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
    println!("== Opus 60 s VBR (target 160 kbps): opus-pure vs opus-decoder vs ffmpeg ==");
    let opus = fp(dir, "opus_60s.opus");
    let stats = opus_stream_stats(&opus)?;
    println!(
        "opus container: packets={} silk={} hybrid={} celt={} audio_payload_bytes={} file_bytes={} duration_s={:.6} payload_kbps={:.2} file_kbps={:.2}",
        stats.packets,
        stats.silk_packets,
        stats.hybrid_packets,
        stats.celt_packets,
        stats.audio_payload_bytes,
        stats.file_bytes,
        stats.duration_seconds,
        stats.payload_kbps,
        stats.file_kbps
    );
    if stats.celt_packets == 0 || stats.silk_packets != 0 || stats.hybrid_packets != 0 {
        return fail("opus_60s fixture is expected to be CELT-only (see SPK-04 corrections)");
    }
    if stats.payload_kbps < 200.0 {
        return fail(format!(
            "opus_60s fixture payload rate {:.2} kbps is unexpectedly low for the VBR fixture",
            stats.payload_kbps
        ));
    }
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

fn run_opus_speech_tests(dir: &Path) -> Result<()> {
    println!("== Opus speech: SILK and hybrid modes vs ffmpeg ==");
    let cases = [("speech_silk.opus", "silk"), ("speech_hybrid.opus", "hybrid")];
    for (name, mode) in cases {
        let opus = fp(dir, name);
        let stats = opus_stream_stats(&opus)?;
        println!(
            "opus speech {name}: packets={} silk={} hybrid={} celt={} duration_s={:.6} payload_kbps={:.2} file_kbps={:.2}",
            stats.packets,
            stats.silk_packets,
            stats.hybrid_packets,
            stats.celt_packets,
            stats.duration_seconds,
            stats.payload_kbps,
            stats.file_kbps
        );
        if mode == "silk" && (stats.silk_packets == 0 || stats.hybrid_packets != 0 || stats.celt_packets != 0) {
            return fail("speech_silk.opus is not SILK-only");
        }
        if mode == "hybrid" && (stats.hybrid_packets == 0 || stats.celt_packets != 0 || stats.silk_packets != 0) {
            return fail("speech_hybrid.opus is not hybrid-only");
        }
        let reference_path = fp(dir, &format!("{name}_libopus.f32"));
        let reference = fixtures::ffmpeg_decode_to_f32_decoder(&opus, 1, RATE, &reference_path, Some("libopus"))?;
        let decoded = decode_file_opus(&opus, OpusKind::Pure)?;
        let decoded_frames = decoded.samples.len() / decoded.channels.max(1);
        let reference_frames = reference.len();
        if decoded_frames != reference_frames {
            return fail(format!(
                "speech {name}: decoded {decoded_frames} frames != ffmpeg/libopus {reference_frames}"
            ));
        }
        if decoded.samples.iter().any(|s| !s.is_finite()) {
            return fail(format!("speech {name}: non-finite decoded samples"));
        }
        let snr = snr_db(&reference, &decoded.samples);
        let max_diff = max_abs_diff(&reference, &decoded.samples);
        println!(
            "opus speech {name} vs ffmpeg -c:a libopus: frames={} snr={:.2} dB max_abs_diff={:.6}",
            decoded_frames, snr, max_diff
        );
        if snr < 60.0 {
            return fail(format!("speech {name}: SNR vs libopus {snr:.2} dB is below 60 dB"));
        }
        // Also record ffmpeg's native opus decoder for comparison; it has a
        // small SILK/hybrid timing offset that libopus and opus-pure share.
        let native_path = fp(dir, &format!("{name}_native.f32"));
        let native = fixtures::ffmpeg_decode_to_f32(&opus, 1, RATE, &native_path)?;
        let direct = snr_db(
            &native[..native.len().min(decoded.samples.len())],
            &decoded.samples[..native.len().min(decoded.samples.len())],
        );
        let mut best_offset = 0i64;
        let mut best_snr = f64::NEG_INFINITY;
        for off in -4i64..=4 {
            let (a, b) = if off >= 0 {
                (&native[off as usize..], &decoded.samples[..])
            } else {
                (&native[..], &decoded.samples[(-off) as usize..])
            };
            let len = a.len().min(b.len()).min(48_000);
            if len < 1000 {
                continue;
            }
            let value = snr_db(&a[..len], &b[..len]);
            if value > best_snr {
                best_snr = value;
                best_offset = off;
            }
        }
        println!(
            "opus speech {name} vs ffmpeg native: direct_snr={direct:.2} dB best_offset={best_offset} aligned_snr={best_snr:.2} dB"
        );
    }
    Ok(())
}

fn mono_mean(samples: &[f32], channels: usize) -> Vec<f32> {
    samples
        .chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect()
}

fn check_event_place(label: &str, events: &[usize], expected: &[usize], tolerance_frames: i64) -> Result<()> {
    for &want in expected {
        let nearest = events
            .iter()
            .map(|&got| (got as i64 - want as i64).abs())
            .min()
            .unwrap_or(i64::MAX);
        if nearest > tolerance_frames {
            return fail(format!(
                "{label}: no detected event near frame {want} (nearest {nearest} > {tolerance_frames}); events={events:?}"
            ));
        }
    }
    Ok(())
}

fn run_music_tests(dir: &Path) -> Result<()> {
    println!("== made-up music, stereo phase, and 0.5x/2x/±12 semitones ==");
    let music = decode_file(&fp(dir, "music.wav"), "wav")?;
    if music.channels != 2 || music.samples.len() / 2 != 384_000 {
        return fail("music.wav must be stereo 384,000 frames");
    }
    let mono = mono_mean(&music.samples, 2);
    let intro_input = &mono[2_400..72_000];
    let input_freq = estimate_frequency(intro_input, RATE);
    let input_cents = cents_from(input_freq, 220.0);
    let input_stereo_diff = crate::util::stereo_difference_rms(&music.samples, 2);
    println!(
        "music input: frames={} ch={} intro_freq={input_freq:.3} Hz ({input_cents:.2} cents) stereo_diff_rms={input_stereo_diff:.4}",
        music.samples.len() / 2,
        music.channels
    );
    if input_cents.abs() > 3.0 || input_stereo_diff < 0.01 {
        return fail("music fixture does not have the expected voice pitch/stereo content");
    }
    let beat_frames: Vec<usize> = (0..12)
        .map(|k| ((2.0 + 0.5 * k as f64) * f64::from(RATE)).round() as usize)
        .collect();
    let input_diff = crate::util::channel_difference(&music.samples, 2, 1);
    let input_transients = detect_events(&input_diff, 0.10, 96);
    println!(
        "music input transients: count={} events={:?}",
        input_transients.len(),
        input_transients
    );
    check_event_place("music input", &input_transients, &beat_frames, 512)?;

    let stereo_phase = decode_file(&fp(dir, "stereo_phase.wav"), "wav")?;
    if stereo_phase.channels != 2 || stereo_phase.samples.len() / 2 != 96_000 {
        return fail("stereo_phase.wav must be stereo 96,000 frames");
    }
    let phase_input = crate::util::tone_phase_difference(&stereo_phase.samples, 2, RATE, 440.0);
    println!("stereo phase input at 440 Hz: {phase_input:.2} degrees");
    if (phase_input - 90.0).abs() > 2.0 {
        return fail(format!("stereo phase fixture is {phase_input:.2} degrees, expected 90"));
    }

    for speed in [0.5f32, 2.0f32] {
        let (out, summary) = render_timestretch(&music.samples, speed, 0.0, RATE, 2)?;
        let expected_len = (384_000.0 * summary.achieved_stretch).round() as usize;
        let out_frames = out.len() / 2;
        if out_frames != expected_len || !out.iter().all(|v| v.is_finite()) {
            return fail(format!(
                "music {speed}x: frames={out_frames}, expected={expected_len}, finite={}",
                out.iter().all(|v| v.is_finite())
            ));
        }
        if (summary.achieved_stretch - 1.0 / f64::from(speed)).abs() > 0.004 {
            return fail(format!("music {speed}x achieved stretch {}", summary.achieved_stretch));
        }
        let intro_frames = ((1.4f64 * f64::from(RATE) * summary.achieved_stretch).round() as usize).min(out_frames);
        let out_mono = mono_mean(&out[..intro_frames * 2], 2);
        let intro_freq = estimate_frequency(&out_mono[2048.min(out_mono.len() / 4)..], RATE);
        let intro_cents = cents_from(intro_freq, 220.0);
        let out_diff = crate::util::channel_difference(&out, 2, 1);
        let transients = detect_events(&out_diff, 0.10, 96);
        let expected_beats: Vec<usize> = beat_frames
            .iter()
            .map(|&f| (f as f64 * summary.achieved_stretch).round() as usize)
            .collect();
        check_event_place(&format!("music {speed}x"), &transients, &expected_beats, 768)?;
        let stereo_diff = crate::util::stereo_difference_rms(&out, 2);
        println!(
            "music speed={speed}x: frames={out_frames} stretch={:.6} intro_freq={intro_freq:.3} Hz ({intro_cents:.2} cents) transients={} stereo_diff_rms={stereo_diff:.4}",
            summary.achieved_stretch,
            transients.len()
        );
        if intro_cents.abs() > 3.0 || stereo_diff < 0.005 {
            return fail(format!("music {speed}x voice pitch or stereo content changed"));
        }
        let (phase_out, _) = render_timestretch(&stereo_phase.samples, speed, 0.0, RATE, 2)?;
        if !phase_out.iter().all(|v| v.is_finite()) {
            return fail(format!("stereo phase at {speed}x contains non-finite samples"));
        }
        let phase = crate::util::tone_phase_difference(&phase_out, 2, RATE, 440.0);
        println!("stereo phase speed={speed}x: {phase:.2} degrees");
        if (phase - 90.0).abs() > 3.0 {
            return fail(format!("stereo phase at {speed}x is {phase:.2} degrees"));
        }
    }

    for semi in [-12.0f32, 12.0f32] {
        let (out, summary) = render_timestretch(&music.samples, 1.0, semi, RATE, 2)?;
        if out.len() / 2 != 384_000 || !out.iter().all(|v| v.is_finite()) {
            return fail(format!("music {semi} semitones output length/finite check failed"));
        }
        let out_mono = mono_mean(&out[..96_000 * 2], 2);
        let intro_freq = estimate_frequency(&out_mono[2048..], RATE);
        let expected_hz = 220.0 * 2f64.powf(f64::from(semi) / 12.0);
        let cents = cents_from(intro_freq, expected_hz);
        let out_diff = crate::util::channel_difference(&out, 2, 1);
        let transients = detect_events(&out_diff, 0.05, 96);
        check_event_place(&format!("music {semi} st"), &transients, &beat_frames, 768)?;
        let stereo_diff = crate::util::stereo_difference_rms(&out, 2);
        println!(
            "music semitones={semi}: frames={} stretch={:.6} pitch={:.6} intro_freq={intro_freq:.3} Hz expected={expected_hz:.3} Hz cents={cents:.2} stereo_diff_rms={stereo_diff:.4}",
            out.len() / 2,
            summary.achieved_stretch,
            summary.achieved_pitch
        );
        if cents.abs() > 3.0 || stereo_diff < 0.005 {
            return fail(format!("music {semi} semitones pitch or stereo check failed"));
        }
        let (phase_out, _) = render_timestretch(&stereo_phase.samples, 1.0, semi, RATE, 2)?;
        let shifted_hz = 440.0 * 2f64.powf(f64::from(semi) / 12.0);
        let phase = crate::util::tone_phase_difference(&phase_out, 2, RATE, shifted_hz);
        println!("stereo phase semitones={semi}: {phase:.2} degrees");
        if !phase_out.iter().all(|v| v.is_finite()) || (phase - 90.0).abs() > 3.0 {
            return fail(format!("stereo phase at {semi} semitones is {phase:.2} degrees"));
        }
    }
    Ok(())
}

fn run_stretch_tests(dir: &Path) -> Result<()> {
    println!("== stretchers: tone cents, click track, change, delay, ring latency, speed ==");
    let tone = decode_file(&fp(dir, "tone440.wav"), "wav")?;
    let clicks = decode_file(&fp(dir, "clicks.wav"), "wav")?;
    if tone.channels != 1 || clicks.channels != 1 {
        return fail("stretch fixtures must be mono");
    }
    const CLICK_THRESHOLD: f32 = 0.2;
    const CLICK_SILENCE: usize = RATE as usize / 100; // 10 ms
    let input_events = detect_events(&clicks.samples, CLICK_THRESHOLD, CLICK_SILENCE);
    println!(
        "click track input: frames={} events={} positions={:?}",
        clicks.samples.len(),
        input_events.len(),
        input_events
    );
    if input_events.len() != 12 {
        return fail(format!(
            "click fixture detected {} events, expected 12",
            input_events.len()
        ));
    }

    for speed in [0.5f32, 0.75f32, 1.5f32, 2.0f32] {
        let (out, summary) = render_timestretch(&tone.samples, speed, 0.0, RATE, tone.channels)?;
        let expected_stretch = 1.0 / f64::from(speed);
        let expected_frames = (summary.input_frames as f64 * summary.achieved_stretch).round() as usize;
        if out.len() / tone.channels != expected_frames || !out.iter().all(|v| v.is_finite()) {
            return fail(format!("timestretch {speed}x tone length/finite check failed"));
        }
        if (summary.achieved_stretch - expected_stretch).abs() > 0.004 {
            return fail(format!(
                "timestretch {speed}x achieved stretch {:.6} is not near {expected_stretch:.6}",
                summary.achieved_stretch
            ));
        }
        let freq = estimate_frequency(&out, RATE);
        let cents = cents_from(freq, 440.0);
        println!(
            "timestretch tone speed={speed}: frames={} in={} achieved_stretch={:.6} achieved_pitch={:.6} freq={:.3} Hz cents={:.3}",
            summary.output_frames, summary.input_frames, summary.achieved_stretch, summary.achieved_pitch, freq, cents
        );
        if cents.abs() > 3.0 {
            return fail(format!("timestretch {speed}x tone is {cents:.3} cents off"));
        }
        let (click_out, click_summary) = render_timestretch(&clicks.samples, speed, 0.0, RATE, clicks.channels)?;
        let expected_click_frames = (clicks.samples.len() as f64 * click_summary.achieved_stretch).round() as usize;
        if click_out.len() != expected_click_frames || !click_out.iter().all(|v| v.is_finite()) {
            return fail(format!(
                "timestretch {speed}x click output length/finite check failed: {} vs {expected_click_frames}",
                click_out.len()
            ));
        }
        let events = detect_events(&click_out, CLICK_THRESHOLD, CLICK_SILENCE);
        let expected_positions: Vec<usize> = input_events
            .iter()
            .map(|&f| (f as f64 * click_summary.achieved_stretch).round() as usize)
            .collect();
        println!(
            "timestretch clicks speed={speed}: events={} expected={} frames={} positions={:?}",
            events.len(),
            input_events.len(),
            click_out.len(),
            events
        );
        if events.len() != input_events.len() {
            return fail(format!(
                "timestretch {speed}x click count {} != {}",
                events.len(),
                input_events.len()
            ));
        }
        check_event_place(
            &format!("timestretch {speed}x clicks"),
            &events,
            &expected_positions,
            384,
        )?;
        if speed == 0.5 {
            let low = detect_events(&click_out, 0.05, 96);
            println!(
                "timestretch 0.5x low-threshold click bursts: {}/{} (secondary residues; see report)",
                low.len(),
                input_events.len()
            );
        }
    }

    for semi in [-12.0f32, -2.0, 0.0, 2.0, 12.0] {
        let (out, summary) = render_timestretch(&tone.samples, 1.0, semi, RATE, 1)?;
        let expected = 440.0 * 2f64.powf(f64::from(semi) / 12.0);
        let freq = estimate_frequency(&out, RATE);
        let cents = cents_from(freq, expected);
        let expected_frames = (240_000.0 * summary.achieved_stretch).round() as usize;
        let expected_pitch = 2f64.powf(f64::from(semi) / 12.0);
        println!(
            "timestretch semitones={semi}: frames={} expected_frames={} achieved_stretch={:.6} achieved_pitch={:.6} freq={freq:.3} Hz expected={expected:.3} cents={cents:.3}",
            out.len(),
            expected_frames,
            summary.achieved_stretch,
            summary.achieved_pitch
        );
        if !out.iter().all(|v| v.is_finite())
            || out.len() != expected_frames
            || (summary.achieved_pitch - expected_pitch).abs() > 0.001
            || cents.abs() > 3.0
        {
            return fail(format!("timestretch semitone {semi} failed length/finite/pitch check"));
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
        if cents.abs() > 3.0 || !out.iter().all(|v| v.is_finite()) {
            return fail(format!("signalsmith {speed}x tone is {cents:.3} cents off"));
        }
        let click_out = stretch::render_signalsmith(&clicks.samples, speed, 0.0, RATE, clicks.channels)?;
        let events = detect_events(&click_out, CLICK_THRESHOLD, CLICK_SILENCE);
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
    if delay.measured_delay_frames != 0 {
        return fail(format!(
            "timestretch burst delay is {} frames, expected 0",
            delay.measured_delay_frames
        ));
    }

    let change = timestretch_change(RATE)?;
    println!(
        "timestretch change (440Hz +0 -> speed0.75 pitch+2): call_commit_horizon={} applied_at={:?} applied_delay={:?} audible_delay={:?} single_period_delay={:?} window_max_step={:.6} natural_max_step={:.6} click_ratio={:.3} before_freq={:.2} after_freq={:.2} applied={:?}",
        change.requested_at_frame,
        change.applied_at_frame,
        change.applied_delay_frames,
        change.audible_delay_frames,
        change.single_period_delay_frames,
        change.window_max_step,
        change.natural_max_step,
        change.click_ratio,
        change.max_frequency_before_hz,
        change.max_frequency_after_hz,
        change.applied
    );
    let applied = change.applied.ok_or_else(|| {
        Box::new(std::io::Error::other("parameter-change command was never applied"))
            as Box<dyn std::error::Error + Send + Sync>
    })?;
    if change.click_ratio > 2.0
        || change.audible_delay_frames.is_none()
        || change.single_period_delay_frames.is_none()
        || (change.max_frequency_after_hz - 493.88).abs() > 2.0
        || (applied.achieved_pitch - 1.122462).abs() > 0.01
    {
        return fail("timestretch parameter change did not settle without clicks");
    }

    for (speed, semi, label) in [(0.75f32, 0.0f32, "0.75x keylock"), (1.9f32, -12.0f32, "1.9x -12st")] {
        for constraint in [
            timestretch::RatioConstraint::PreserveDuration,
            timestretch::RatioConstraint::PreservePitch,
        ] {
            let metrics = stretch_constraint_metrics(RATE, speed, semi, constraint, 60)?;
            println!(
                "constraint {label} {constraint:?}: position_s={:.6} position_error_ms={:.3} pitch_cents={:.3} achieved_stretch={:.6} achieved_pitch={:.6} output_frames={}",
                metrics.position_seconds,
                metrics.position_error_ms,
                metrics.pitch_cents,
                metrics.achieved_stretch,
                metrics.achieved_pitch,
                metrics.output_frames
            );
            if !metrics.position_error_ms.is_finite() || !metrics.pitch_cents.is_finite() {
                return fail("constraint metrics are non-finite");
            }
            if label == "0.75x keylock"
                && constraint == timestretch::RatioConstraint::PreserveDuration
                && (metrics.position_error_ms.abs() > 20.0 || metrics.pitch_cents.abs() > 3.0)
            {
                return fail("PreserveDuration does not meet the 0.75x position/pitch pair");
            }
        }
    }

    for (in_block, out_block) in [(2048usize, 1024usize), (240, 480)] {
        let ring = timestretch_ring_change(RATE, in_block, out_block)?;
        let ring_ms = ring.ring_capacity_frames as f64 / f64::from(RATE) * 1000.0;
        println!(
            "stretch ring change in={} out={}: ring={} frames ({ring_ms:.1} ms) filled={} pending_at_call={} unack_at_call={} call_consumed={} commit_horizon={} applied_at={:?} applied_delay={:?} audible_at={:?} audible_from_call={:?} frames ({:?} ms) single_period_from_applied={:?} single_period_from_call={:?} frames ({:?} ms) command={} applied={:?}",
            ring.in_block,
            ring.out_block,
            ring.ring_capacity_frames,
            ring.ring_frames_at_call,
            ring.pending_frames_at_call,
            ring.unacknowledged_frames_at_call,
            ring.call_consumed_frame,
            ring.commit_horizon_at_call,
            ring.applied_at_frame,
            ring.applied_delay_frames,
            ring.audible_at_frame,
            ring.audible_from_call_frames,
            ring.audible_from_call_ms,
            ring.single_period_from_applied_frames,
            ring.single_period_from_call_frames,
            ring.single_period_from_call_ms,
            ring.command_id,
            ring.applied
        );
        if ring.ring_capacity_frames != RATE as usize / 5
            || ring.ring_frames_at_call + out_block < ring.ring_capacity_frames
            || ring.ring_frames_at_call > ring.ring_capacity_frames
            || ring.audible_from_call_ms.is_none()
            || ring.single_period_from_call_ms.is_none()
            || ring.applied.is_none()
            || ring.audible_from_call_ms.unwrap_or(f64::INFINITY) > 400.0
            || ring.single_period_from_call_ms.unwrap_or(f64::INFINITY) > 400.0
        {
            return fail("ring latency check failed or lookahead exceeded the 200 ms ring budget");
        }
    }

    // The first parameter command must not allocate on the host adapter.
    let alloc_source: Vec<f32> = (0..48_000)
        .map(|i| (std::f32::consts::TAU * 440.0 * i as f32 / RATE as f32).sin() * 0.5)
        .collect();
    let mut alloc_stream = TsStream::new_with_source_frames(RATE, 1, 0.75, 0.0, Some(48_000))?;
    let mut alloc_out = [0.0f32; 1024];
    // Warm up the adapter and drain/ack startup output before timing the first command.
    for _ in 0..4 {
        let moved = alloc_stream.process(&alloc_source, &mut alloc_out)?;
        if let Some(stamp) = moved.stamp {
            alloc_stream.acknowledge(stamp)?;
        }
    }
    crate::util::start_alloc_count();
    let command = alloc_stream.schedule(alloc_stream.session.commit_horizon(), 0.5, 2.0)?;
    let mut saw_command = false;
    for _ in 0..100 {
        let moved = alloc_stream.process(&alloc_source, &mut alloc_out)?;
        if let Some(stamp) = moved.stamp {
            alloc_stream.acknowledge(stamp)?;
        }
        if alloc_stream.applied.iter().any(|a| a.command_id == command) {
            saw_command = true;
            break;
        }
    }
    let (allocations, allocated_bytes) = crate::util::stop_alloc_count();
    println!(
        "first stretch command allocation check: allocations={allocations} bytes={allocated_bytes} applied={saw_command}"
    );
    if !saw_command || allocations != 0 || allocated_bytes != 0 {
        return fail("first parameter command allocated or was not applied");
    }

    // SourceAccess::Seekable and request offsets: seek and loop must use the
    // requested absolute source frames, not a private sequential cursor.
    let frames = RATE as usize * 2;
    let mut source = vec![0.0f32; frames];
    for (i, sample) in source.iter_mut().enumerate() {
        *sample = if i < frames / 2 { 0.5 } else { -0.5 };
    }
    let mut seek_stream = TsStream::new_with_source_frames(RATE, 1, 1.0, 0.0, Some(frames as u64))?;
    seek_stream.seek((frames / 2) as u64)?;
    let mut seek_out = [0.0f32; 1024];
    let mut seek_samples = Vec::new();
    for _ in 0..16 {
        let moved = seek_stream.process(&source, &mut seek_out)?;
        if let Some(stamp) = moved.stamp {
            seek_stream.acknowledge(stamp)?;
        }
        seek_samples.extend_from_slice(&seek_out[..moved.made]);
        if seek_samples.len() >= 4096 {
            break;
        }
    }
    let seek_mean = seek_samples.iter().map(|&x| f64::from(x)).sum::<f64>() / seek_samples.len().max(1) as f64;
    println!("adapter seek(24000) mean={seek_mean:.4} samples={}", seek_samples.len());
    if !seek_mean.is_finite() || seek_mean > -0.2 {
        return fail("adapter seek did not read the requested source offset");
    }
    let mut loop_stream = TsStream::new_with_source_frames(RATE, 1, 1.0, 0.0, Some(frames as u64))?;
    loop_stream.set_loop(Some((0, (frames / 2) as u64)))?;
    let mut loop_out = [0.0f32; 1024];
    let mut loop_samples = Vec::new();
    let loop_target = frames / 2 + 20_000;
    while loop_samples.len() < loop_target {
        let moved = loop_stream.process(&source, &mut loop_out)?;
        if let Some(stamp) = moved.stamp {
            loop_stream.acknowledge(stamp)?;
        }
        loop_samples.extend_from_slice(&loop_out[..moved.made]);
        if moved.used == 0 && moved.made == 0 {
            break;
        }
    }
    let loop_mean = loop_samples.iter().map(|&x| f64::from(x)).sum::<f64>() / loop_samples.len().max(1) as f64;
    println!(
        "adapter loop(0..24000) mean={loop_mean:.4} samples={}",
        loop_samples.len()
    );
    if loop_samples.len() < loop_target || loop_mean < 0.2 {
        return fail("adapter loop did not loop within the requested source region");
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
    let expected_frames = (stats.elapsed_seconds * f64::from(stats.sample_rate)).round() as u64;
    println!(
        "soak: device={:?} config={} buffer_frames={} ring_samples={} ring_frames={} ring_ms={:.1} load_normal_before_playback={} load_below_normal_during={} elapsed_s={:.2} callbacks={} expected_frames~{expected_frames} frames_requested={} frames_filled={} underrun_events={} underrun_frames={} cpal_errors={:?} producer_blocks={} producer_samples={} producer_error={:?}",
        stats.device,
        stats.config,
        stats.buffer_size_frames,
        stats.ring_capacity_samples,
        stats.ring_capacity_frames,
        stats.ring_capacity_frames as f64 / f64::from(stats.sample_rate) * 1000.0,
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
    if stats.callbacks == 0 || stats.frames_requested == 0 || stats.frames_filled == 0 {
        return fail("soak had no device callbacks/frames");
    }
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

fn parse_args() -> Result<(bool, bool)> {
    let mut skip_soak = false;
    let mut skip_opus60 = false;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--skip-soak" => skip_soak = true,
            "--skip-opus60" => skip_opus60 = true,
            other => return fail(format!("unknown argument {other:?}")),
        }
    }
    Ok((skip_soak, skip_opus60))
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
    let (skip_soak, skip_opus60) = parse_args()?;
    let workdir = make_workdir()?;
    let dir = workdir.path.clone();
    println!("spike SPK-04: temporary fixtures are removed when the run ends");
    let bash = find_bash()?;
    run_fixtures(&bash, &dir)?;
    print_probes(&dir)?;
    print_seeks(&dir)?;
    run_join_tests(&dir)?;
    run_aac_trim_tests(&dir)?;
    if skip_opus60 {
        println!("opus 60s comparison: skipped (--skip-opus60; development only)");
    } else {
        run_opus_60s(&dir)?;
    }
    run_opus_speech_tests(&dir)?;
    run_broken_input_tests(&dir)?;
    run_music_tests(&dir)?;
    run_stretch_tests(&dir)?;
    if skip_soak {
        println!("soak: skipped (--skip-soak; development only)");
    } else {
        run_soak_section(&dir)?;
    }
    println!("SPK-04: all checks passed");
    drop(workdir);
    Ok(())
}
