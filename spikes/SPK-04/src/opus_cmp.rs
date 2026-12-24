use crate::symphonia_decode::OpusKind;
use crate::util::{Result, fail, max_abs_diff, median_duration, snr_db, start_alloc_count, stop_alloc_count};
use opus_pure::{MAX_PACKET_SAMPLES, OggOpusReader, OggPacket, OpusHead, Trim};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::time::{Duration, Instant};

pub fn decode_opus_ogg_kind(path: &Path, kind: OpusKind) -> Result<Vec<f32>> {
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
}

#[derive(Debug)]
pub struct OpusStreamStats {
    pub packets: usize,
    pub silk_packets: usize,
    pub hybrid_packets: usize,
    pub celt_packets: usize,
    pub audio_payload_bytes: usize,
    pub file_bytes: u64,
    pub duration_seconds: f64,
    pub payload_kbps: f64,
    pub file_kbps: f64,
}

pub fn opus_stream_stats(path: &Path) -> Result<OpusStreamStats> {
    let (head, packets, _read_time) = load_packets(path)?;
    let mut silk_packets = 0usize;
    let mut hybrid_packets = 0usize;
    let mut celt_packets = 0usize;
    let mut audio_payload_bytes = 0usize;
    let mut final_granule = 0i64;
    for packet in &packets {
        if packet.data.is_empty() {
            continue;
        }
        let config = packet.data[0] >> 3;
        if config <= 11 {
            silk_packets += 1;
        } else if config <= 15 {
            hybrid_packets += 1;
        } else {
            celt_packets += 1;
        }
        audio_payload_bytes += packet.data.len();
        if packet.page_granule >= 0 {
            final_granule = final_granule.max(packet.page_granule);
        }
    }
    let content_frames = final_granule.saturating_sub(i64::from(head.pre_skip)).max(0);
    let duration_seconds = content_frames as f64 / 48_000.0;
    if duration_seconds <= 0.0 {
        return fail("Opus stream has no positive duration");
    }
    let file_bytes = std::fs::metadata(path)?.len();
    Ok(OpusStreamStats {
        packets: packets.len(),
        silk_packets,
        hybrid_packets,
        celt_packets,
        audio_payload_bytes,
        file_bytes,
        duration_seconds,
        payload_kbps: audio_payload_bytes as f64 * 8.0 / duration_seconds / 1000.0,
        file_kbps: file_bytes as f64 * 8.0 / duration_seconds / 1000.0,
    })
}

pub struct OpusSpeedResult {
    pub name: &'static str,
    pub median_ms: f64,
    pub times_realtime: f64,
    pub snr_db: f64,
    pub max_abs_diff: f64,
    pub allocations: usize,
    pub allocated_bytes: usize,
    pub decoded_frames: usize,
    pub reference_frames: usize,
    pub channels: usize,
}

fn load_packets(path: &Path) -> Result<(OpusHead, Vec<OggPacket>, Duration)> {
    let started = Instant::now();
    let file = BufReader::new(File::open(path)?);
    let mut reader = OggOpusReader::new_strict(file)?;
    let head = reader.head().clone();
    let mut packets = Vec::new();
    while let Some(packet) = reader.read_packet()? {
        packets.push(packet);
    }
    Ok((head, packets, started.elapsed()))
}

fn run_pure(
    head: &OpusHead,
    packets: &[OggPacket],
    decoder: &mut opus_pure::OpusDecoder,
    scratch: &mut [f32],
    out: &mut Vec<f32>,
) -> Result<()> {
    let channels = head.channel_count as usize;
    let mut trim = Trim::new(head, 48_000, channels)?;
    out.clear();
    decoder.reset_state()?;
    for packet in packets {
        let n = decoder.decode(&packet.data, MAX_PACKET_SAMPLES, scratch)?;
        out.extend_from_slice(trim.keep(packet, &scratch[..n * channels]));
    }
    Ok(())
}

fn run_decoder(
    head: &OpusHead,
    packets: &[OggPacket],
    decoder: &mut opus_decoder::OpusDecoder,
    scratch: &mut [f32],
    out: &mut Vec<f32>,
) -> Result<()> {
    let channels = head.channel_count as usize;
    let mut trim = Trim::new(head, 48_000, channels)?;
    out.clear();
    decoder.reset();
    for packet in packets {
        let n = decoder.decode_float(&packet.data, scratch, false)?;
        out.extend_from_slice(trim.keep(packet, &scratch[..n * channels]));
    }
    Ok(())
}

pub struct OpusComparison {
    pub pure: OpusSpeedResult,
    pub decoder: OpusSpeedResult,
    pub container_read_ms: f64,
    pub packet_count: usize,
}

pub fn compare_opus_60s(
    opus_path: &Path,
    ffmpeg_reference: &[f32],
    reference_channels: usize,
) -> Result<OpusComparison> {
    let (head, packets, container_read) = load_packets(opus_path)?;
    let channels = head.channel_count as usize;
    if channels != reference_channels {
        return fail(format!(
            "Opus has {channels} channels, ffmpeg reference has {reference_channels}"
        ));
    }
    if head.mapping_family != 0 {
        return fail("comparison only handles Opus mapping family 0");
    }
    let capacity = 61 * 48_000 * channels;
    let mut scratch = vec![0.0f32; MAX_PACKET_SAMPLES * channels];
    let mut out = Vec::with_capacity(capacity);

    // opus-pure: warm up (lazy scratch/plan growth), count allocations on the
    // next pass, then time three passes.
    let mut pure_decoder = head.decoder(48_000)?;
    run_pure(&head, &packets, &mut pure_decoder, &mut scratch, &mut out)?;
    start_alloc_count();
    run_pure(&head, &packets, &mut pure_decoder, &mut scratch, &mut out)?;
    let (pure_allocs, pure_bytes) = stop_alloc_count();
    let mut pure_times = Vec::new();
    for _ in 0..3 {
        let start = Instant::now();
        run_pure(&head, &packets, &mut pure_decoder, &mut scratch, &mut out)?;
        pure_times.push(start.elapsed());
    }
    let pure_output = out.clone();
    let pure_median = median_duration(pure_times);

    // opus-decoder: decode_float resizes its scratch on first use, so warm up
    // before counting and timing.
    let mut ext_decoder = opus_decoder::OpusDecoder::new(48_000, channels)?;
    run_decoder(&head, &packets, &mut ext_decoder, &mut scratch, &mut out)?;
    start_alloc_count();
    run_decoder(&head, &packets, &mut ext_decoder, &mut scratch, &mut out)?;
    let (ext_allocs, ext_bytes) = stop_alloc_count();
    let mut ext_times = Vec::new();
    for _ in 0..3 {
        let start = Instant::now();
        run_decoder(&head, &packets, &mut ext_decoder, &mut scratch, &mut out)?;
        ext_times.push(start.elapsed());
    }
    let ext_output = out.clone();
    let ext_median = median_duration(ext_times);

    let reference_frames = ffmpeg_reference.len() / channels;
    let pure_frames = pure_output.len() / channels;
    let ext_frames = ext_output.len() / channels;
    let pure_len = pure_output.len().min(ffmpeg_reference.len());
    let ext_len = ext_output.len().min(ffmpeg_reference.len());
    let pure_snr = snr_db(&ffmpeg_reference[..pure_len], &pure_output[..pure_len]);
    let ext_snr = snr_db(&ffmpeg_reference[..ext_len], &ext_output[..ext_len]);
    let pure_max = max_abs_diff(&ffmpeg_reference[..pure_len], &pure_output[..pure_len]);
    let ext_max = max_abs_diff(&ffmpeg_reference[..ext_len], &ext_output[..ext_len]);

    let make =
        |name: &'static str, median: Duration, snr: f64, max_diff: f64, allocs: usize, bytes: usize, frames: usize| {
            let secs = median.as_secs_f64();
            OpusSpeedResult {
                name,
                median_ms: secs * 1000.0,
                times_realtime: 60.0 / secs,
                snr_db: snr,
                max_abs_diff: max_diff,
                allocations: allocs,
                allocated_bytes: bytes,
                decoded_frames: frames,
                reference_frames,
                channels,
            }
        };

    Ok(OpusComparison {
        pure: make(
            "opus-pure",
            pure_median,
            pure_snr,
            pure_max,
            pure_allocs,
            pure_bytes,
            pure_frames,
        ),
        decoder: make(
            "opus-decoder",
            ext_median,
            ext_snr,
            ext_max,
            ext_allocs,
            ext_bytes,
            ext_frames,
        ),
        container_read_ms: container_read.as_secs_f64() * 1000.0,
        packet_count: packets.len(),
    })
}

pub struct FuzzResult {
    pub cases: usize,
    pub panics: Vec<String>,
    pub non_finite: usize,
    pub errors: usize,
    pub ok: usize,
}

impl FuzzResult {
    fn new() -> Self {
        Self {
            cases: 0,
            panics: Vec::new(),
            non_finite: 0,
            errors: 0,
            ok: 0,
        }
    }
}

pub struct OpusFuzz {
    pub pure: FuzzResult,
    pub decoder: FuzzResult,
}

fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "non-string panic payload".to_string()
    }
}

fn decode_variant(kind: OpusKind, data: &[u8]) -> std::result::Result<Vec<f32>, String> {
    let channels = 2usize;
    let mut out = vec![0.0f32; MAX_PACKET_SAMPLES * channels];
    match kind {
        OpusKind::Pure => match opus_pure::OpusDecoder::new(48_000, channels) {
            Ok(mut decoder) => match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                decoder.decode(data, MAX_PACKET_SAMPLES, &mut out)
            })) {
                Ok(Ok(n)) => Ok(out[..n * channels].to_vec()),
                Ok(Err(e)) => Err(e.to_string()),
                Err(payload) => Err(format!("PANIC: {}", panic_message(payload))),
            },
            Err(e) => Err(e.to_string()),
        },
        OpusKind::Decoder => match opus_decoder::OpusDecoder::new(48_000, channels) {
            Ok(mut decoder) => match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                decoder.decode_float(data, &mut out, false)
            })) {
                Ok(Ok(n)) => Ok(out[..n * channels].to_vec()),
                Ok(Err(e)) => Err(e.to_string()),
                Err(payload) => Err(format!("PANIC: {}", panic_message(payload))),
            },
            Err(e) => Err(e.to_string()),
        },
    }
}

fn run_fuzz(kind: OpusKind, packets: &[OggPacket]) -> FuzzResult {
    let mut result = FuzzResult::new();
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 32) as u32
    };
    let mut variants: Vec<Vec<u8>> = Vec::new();
    let step = (packets.len() / 24).max(1);
    for (i, packet) in packets.iter().enumerate() {
        if i % step != 0 && i != 0 && i + 1 != packets.len() {
            continue;
        }
        let d = &packet.data;
        variants.push(d.clone());
        for frac in [0usize, 1, 2, 3, 5, 10, 20] {
            if frac <= d.len() {
                variants.push(d[..frac].to_vec());
            }
        }
        if !d.is_empty() {
            for mask in [0x03u8, 0x3c, 0xc0, 0xff, 0x80] {
                let mut v = d.clone();
                v[0] ^= mask;
                variants.push(v);
            }
            let mut v = d.clone();
            let mid = v.len() / 2;
            v[mid] ^= 0x5a;
            variants.push(v);
        }
    }
    for _ in 0..64 {
        let len = (next() % 64) as usize;
        let mut v = Vec::with_capacity(len);
        for _ in 0..len {
            v.push((next() & 0xff) as u8);
        }
        variants.push(v);
    }
    for variant in variants {
        result.cases += 1;
        match decode_variant(kind, &variant) {
            Ok(samples) => {
                result.ok += 1;
                if samples.iter().any(|s| !s.is_finite()) {
                    result.non_finite += 1;
                }
            }
            Err(message) => {
                if let Some(rest) = message.strip_prefix("PANIC: ") {
                    if !result.panics.iter().any(|p| p == rest) {
                        result.panics.push(rest.to_string());
                    }
                } else {
                    result.errors += 1;
                }
            }
        }
    }
    result
}

pub fn fuzz_opus_decoders(packets: &[OggPacket]) -> OpusFuzz {
    let original_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let pure = run_fuzz(OpusKind::Pure, packets);
    let decoder = run_fuzz(OpusKind::Decoder, packets);
    std::panic::set_hook(original_hook);
    OpusFuzz { pure, decoder }
}

pub fn load_packets_for_fuzz(path: &Path) -> Result<Vec<OggPacket>> {
    let file = BufReader::new(File::open(path)?);
    let mut reader = OggOpusReader::new_strict(file)?;
    let mut packets = Vec::new();
    while let Some(packet) = reader.read_packet()? {
        packets.push(packet);
    }
    Ok(packets)
}
