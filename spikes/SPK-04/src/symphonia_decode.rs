use crate::fixtures::{ItunSmpb, parse_itunsmpb};
use crate::util::{Result, fail, max_abs_diff, snr_db};
use opus_decoder::OpusDecoder as ExternalOpusDecoder;
use opus_pure::OpusDecoder as PureOpusDecoder;
use std::fs::File;
use std::path::Path;
use symphonia::core::audio::{AsGenericAudioBufferRef, AudioBuffer, AudioMut, AudioSpec, GenericAudioBufferRef};
use symphonia::core::codecs::CodecInfo;
use symphonia::core::codecs::audio::{
    AudioCodecParameters, AudioDecoder, AudioDecoderOptions, FinalizeResult, well_known::CODEC_ID_OPUS,
};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, Track, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, RawValue};
use symphonia::core::packet::PacketRef;

const OPUS_MAX_FRAMES: usize = 5760; // 120 ms at 48 kHz

const OPUS_CODEC_INFO: CodecInfo = CodecInfo {
    short_name: "opus",
    long_name: "Opus",
    profiles: &[],
};

#[derive(Clone, Debug, Default)]
pub struct TrackSnapshot {
    pub format: String,
    pub codec: String,
    pub sample_rate: Option<u32>,
    pub channels: Option<usize>,
    pub num_frames: Option<u64>,
    pub delay: Option<u32>,
    pub padding: Option<u32>,
    pub first_pts: Option<i64>,
    pub first_dur: Option<u64>,
    pub first_trim_start: Option<u64>,
    pub first_trim_end: Option<u64>,
}

#[derive(Clone, Debug, Default)]
pub struct DecodeOutput {
    pub samples: Vec<f32>,
    pub channels: usize,
    pub packets: usize,
    pub decode_errors: usize,
    pub track: TrackSnapshot,
    pub tags: Vec<(String, String)>,
    pub itunsmpb: Option<ItunSmpb>,
}

pub fn probe_reader(path: &Path, ext: &str) -> Result<Box<dyn FormatReader>> {
    let file = File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    hint.with_extension(ext);
    let format =
        symphonia::default::get_probe().probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())?;
    Ok(format)
}

fn audio_track(format: &dyn FormatReader) -> Result<Track> {
    // A fresh reader per call: `Box<dyn FormatReader>` is only borrowed here.
    format.default_track(TrackType::Audio).cloned().ok_or_else(|| {
        Box::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "no default audio track",
        )) as Box<dyn std::error::Error + Send + Sync>
    })
}

fn collect_tags(format: &mut dyn FormatReader) -> Vec<(String, String)> {
    let mut tags = Vec::new();
    let mut metadata = format.metadata();
    loop {
        if let Some(revision) = metadata.current() {
            for tag in &revision.media.tags {
                tags.push((tag.raw.key.clone(), tag.raw.value.to_string()));
            }
        }
        if metadata.pop().is_none() {
            break;
        }
    }
    tags
}

pub fn find_itunsmpb(tags: &[(String, String)]) -> Option<String> {
    tags.iter()
        .find(|(key, _)| key == "iTunSMPB" || key.ends_with(":iTunSMPB") || key.ends_with(":itunsmpb"))
        .map(|(_, value)| value.clone())
}

/// Read and parse the raw `iTunSMPB` free-form tag from a format reader.
/// `let mut metadata = format.metadata()` keeps the temporary borrow alive
/// while revisions are traversed.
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

fn make_track(format: &dyn FormatReader, track: &Track) -> Result<TrackSnapshot> {
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or_else(|| {
        Box::new(std::io::Error::other("audio codec parameters missing")) as Box<dyn std::error::Error + Send + Sync>
    })?;
    Ok(TrackSnapshot {
        format: format.format_info().short_name.to_string(),
        codec: format!("{}", params.codec),
        sample_rate: params.sample_rate,
        channels: params.channels.as_ref().map(|c| c.count()),
        num_frames: track.num_frames,
        delay: track.delay,
        padding: track.padding,
        ..Default::default()
    })
}

fn audio_params(track: &Track) -> Result<AudioCodecParameters> {
    track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .cloned()
        .ok_or_else(|| {
            Box::new(std::io::Error::other("audio codec parameters missing"))
                as Box<dyn std::error::Error + Send + Sync>
        })
}

fn build_decoder(
    params: &AudioCodecParameters,
    opus_kind: Option<OpusKind>,
    opts: &AudioDecoderOptions,
) -> Result<Box<dyn AudioDecoder>> {
    if params.codec == CODEC_ID_OPUS {
        let kind = opus_kind.ok_or_else(|| {
            Box::new(std::io::Error::other("Opus file needs an Opus decoder selection"))
                as Box<dyn std::error::Error + Send + Sync>
        })?;
        make_opus_decoder(params, kind, opts)
    } else {
        Ok(symphonia::default::get_codecs().make_audio_decoder(params, opts)?)
    }
}

fn decode_stream(path: &Path, ext: &str, opus_kind: Option<OpusKind>) -> Result<DecodeOutput> {
    let mut format = probe_reader(path, ext)?;
    let itunsmpb = read_itunsmpb(format.as_mut())?;
    let tags = collect_tags(format.as_mut());
    let mut track = audio_track(format.as_ref())?;
    let params = audio_params(&track)?;
    let channels = params.channels.as_ref().map(|c| c.count()).unwrap_or(0);
    if channels == 0 {
        return fail("audio track has zero channels");
    }
    let snapshot = make_track(format.as_ref(), &track)?;
    let opts = AudioDecoderOptions::default();
    let mut decoder = build_decoder(&params, opus_kind, &opts)?;
    let mut samples: Vec<f32> = Vec::new();
    let mut packets = 0usize;
    let mut decode_errors = 0usize;

    loop {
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
                // A chained physical Ogg stream (or similar) starts with new
                // tracks and codec parameters. Rebuild the decoder; never carry
                // the previous stream's Opus pre-skip or predictor state over.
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
    }
    Ok(DecodeOutput {
        samples,
        channels,
        packets,
        decode_errors,
        track: snapshot,
        tags,
        itunsmpb,
    })
}

pub fn decode_file(path: &Path, ext: &str) -> Result<DecodeOutput> {
    decode_stream(path, ext, None)
}

pub fn decode_file_opus(path: &Path, kind: OpusKind) -> Result<DecodeOutput> {
    decode_stream(path, "opus", Some(kind))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpusKind {
    Pure,
    Decoder,
}

impl OpusKind {
    pub fn name(self) -> &'static str {
        match self {
            OpusKind::Pure => "opus-pure",
            OpusKind::Decoder => "opus-decoder",
        }
    }
}

pub fn make_opus_decoder(
    params: &AudioCodecParameters,
    kind: OpusKind,
    opts: &AudioDecoderOptions,
) -> Result<Box<dyn AudioDecoder>> {
    if params.codec != CODEC_ID_OPUS {
        return fail("make_opus_decoder called with a non-Opus track");
    }
    let extra = params.extra_data.as_deref().ok_or_else(|| {
        Box::new(std::io::Error::other("OpusHead extra_data missing")) as Box<dyn std::error::Error + Send + Sync>
    })?;
    if extra.len() < 19 || &extra[..8] != b"OpusHead" {
        return fail("invalid OpusHead in codec extra_data");
    }
    if extra[18] != 0 {
        return fail("only Opus mapping family 0 (mono/stereo) is supported");
    }
    let channels = extra[9] as usize;
    if !(1..=2).contains(&channels) {
        return fail(format!("Opus decoder supports 1 or 2 channels, got {channels}"));
    }
    let pre_skip = u16::from_le_bytes([extra[10], extra[11]]) as usize;
    let gain_q8 = i16::from_le_bytes([extra[16], extra[17]]);
    let channels_spec = params
        .channels
        .clone()
        .filter(|c| c.count() == channels)
        .unwrap_or(if channels == 1 {
            symphonia::core::audio::Channels::Positioned(symphonia::core::audio::Position::FRONT_LEFT)
        } else {
            symphonia::core::audio::Channels::Positioned(
                symphonia::core::audio::Position::FRONT_LEFT | symphonia::core::audio::Position::FRONT_RIGHT,
            )
        });
    let out = AudioBuffer::<f32>::new(AudioSpec::new(48_000, channels_spec), OPUS_MAX_FRAMES);
    let pure = match kind {
        OpusKind::Pure => {
            let mut decoder = PureOpusDecoder::new(48_000, channels)?;
            decoder.gain_q8 = i32::from(gain_q8);
            Some(decoder)
        }
        OpusKind::Decoder => None,
    };
    let decoder = match kind {
        OpusKind::Pure => None,
        OpusKind::Decoder => Some(ExternalOpusDecoder::new(48_000, channels)?),
    };
    Ok(Box::new(OpusAudioDecoder {
        kind,
        params: params.clone(),
        channels,
        out,
        scratch: vec![0.0f32; OPUS_MAX_FRAMES * channels],
        pure,
        decoder,
        pre_skip,
        pre_skip_remaining: 0,
        first_packet_after_reset: opts.gapless,
        gapless: opts.gapless,
    }))
}

struct OpusAudioDecoder {
    kind: OpusKind,
    params: AudioCodecParameters,
    channels: usize,
    out: AudioBuffer<f32>,
    scratch: Vec<f32>,
    pure: Option<PureOpusDecoder>,
    decoder: Option<ExternalOpusDecoder>,
    pre_skip: usize,
    pre_skip_remaining: usize,
    first_packet_after_reset: bool,
    gapless: bool,
}

fn map_opus_decoder_error(err: opus_decoder::OpusError) -> SymError {
    match err {
        opus_decoder::OpusError::InvalidPacket => SymError::DecodeError("opus: invalid packet"),
        opus_decoder::OpusError::InternalError => SymError::DecodeError("opus: internal error"),
        opus_decoder::OpusError::BufferTooSmall => SymError::DecodeError("opus: buffer too small"),
        opus_decoder::OpusError::InvalidArgument(_) => SymError::DecodeError("opus: invalid argument"),
    }
}

type SymResult<T> = std::result::Result<T, SymError>;

impl OpusAudioDecoder {
    fn decode_into_scratch(&mut self, packet: &PacketRef<'_>) -> SymResult<usize> {
        if self.kind == OpusKind::Pure {
            let decoder = self
                .pure
                .as_mut()
                .ok_or(SymError::DecodeError("opus: decoder missing"))?;
            decoder
                .decode(packet.data, OPUS_MAX_FRAMES, &mut self.scratch)
                .map_err(|_| SymError::DecodeError("opus: invalid packet"))
        } else {
            let decoder = self
                .decoder
                .as_mut()
                .ok_or(SymError::DecodeError("opus: decoder missing"))?;
            decoder
                .decode_float(packet.data, &mut self.scratch, false)
                .map_err(map_opus_decoder_error)
        }
    }

    fn fill_output(&mut self, start_frame: usize, end_frame: usize) {
        let channels = self.channels;
        let frames = end_frame.saturating_sub(start_frame);
        self.out.clear();
        let rendered = self.out.render_uninit(Some(frames));
        for (channel, plane) in self.out.iter_planes_mut().enumerate() {
            for (i, sample) in plane.iter_mut().enumerate().take(rendered) {
                *sample = self.scratch[(start_frame + i) * channels + channel];
            }
        }
    }
}

impl AudioDecoder for OpusAudioDecoder {
    fn reset(&mut self) {
        match self.kind {
            OpusKind::Pure => {
                if let Some(decoder) = self.pure.as_mut() {
                    let _ = decoder.reset_state();
                }
            }
            OpusKind::Decoder => {
                if let Some(decoder) = self.decoder.as_mut() {
                    decoder.reset();
                }
            }
        }
        // The next decoded packet decides whether this seek/loop started at
        // the stream head: only a packet at or before PTS 0 carries the
        // stream's pre-skip. Midstream seeks must not discard pre-skip again.
        self.pre_skip_remaining = 0;
        self.first_packet_after_reset = self.gapless;
        self.out.clear();
    }

    fn codec_info(&self) -> &CodecInfo {
        &OPUS_CODEC_INFO
    }

    fn codec_params(&self) -> &AudioCodecParameters {
        &self.params
    }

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

    fn finalize(&mut self) -> FinalizeResult {
        FinalizeResult::default()
    }

    fn last_decoded(&self) -> GenericAudioBufferRef<'_> {
        self.out.as_generic_audio_buffer_ref()
    }
}

pub const OPUS_RFC_PREROLL_FRAMES: usize = 3_840;
pub const OPUS_SEEK_PREROLL_FRAMES: usize = 19_200;

pub struct SeekCheck {
    pub seek_target_frames: u64,
    pub required_ts: i64,
    pub actual_ts: i64,
    pub actual_frames: i64,
    pub first_pts: i64,
    pub first_dur: u64,
    pub first_trim_start: u64,
    pub first_trim_end: u64,
    pub skip_frames: usize,
    pub compared_frames: usize,
    pub max_abs_diff: f64,
    pub snr_db: f64,
}

fn opus_pre_skip_from_params(params: &AudioCodecParameters) -> Result<usize> {
    let extra = params.extra_data.as_deref().ok_or_else(|| {
        Box::new(std::io::Error::other("OpusHead extra_data missing")) as Box<dyn std::error::Error + Send + Sync>
    })?;
    if extra.len() < 19 || &extra[..8] != b"OpusHead" || extra[18] != 0 {
        return fail("invalid OpusHead extra_data");
    }
    Ok(u16::from_le_bytes([extra[10], extra[11]]) as usize)
}

fn timestamp_to_frames(timestamp: i64, time_base: Option<symphonia::core::units::TimeBase>, rate: u32) -> Result<i64> {
    let tb = time_base.ok_or_else(|| {
        Box::new(std::io::Error::other("track has no time base")) as Box<dyn std::error::Error + Send + Sync>
    })?;
    let time = tb
        .calc_time(symphonia::core::units::Timestamp::new(timestamp))
        .ok_or_else(|| {
            Box::new(std::io::Error::other("seek timestamp cannot be converted to time"))
                as Box<dyn std::error::Error + Send + Sync>
        })?;
    let frames = (time.as_secs_f64() * f64::from(rate)).round();
    if !frames.is_finite() {
        return fail("seek timestamp converted to non-finite frame count");
    }
    Ok(frames as i64)
}

fn seek_time_for_frames(frame: u64, rate: u32) -> Result<symphonia::core::units::Time> {
    let total_nanos = (u128::from(frame) * 1_000_000_000 + u128::from(rate) / 2) / u128::from(rate);
    symphonia::core::units::Time::try_from_nanos_u128(total_nanos).ok_or_else(|| {
        Box::new(std::io::Error::other("seek frame count overflows Time")) as Box<dyn std::error::Error + Send + Sync>
    })
}

/// Compare a seek with decoding the same file uninterrupted, including codec
/// priming/trimming and decoder history. Opus uses `opus_preroll_frames` of
/// pre-roll before the seek target (at least the RFC 7845 minimum of 3840).
pub fn seek_check_with_preroll(
    path: &Path,
    ext: &str,
    opus_kind: Option<OpusKind>,
    target_frame: usize,
    max_frames: usize,
    opus_preroll_frames: usize,
) -> Result<SeekCheck> {
    let reference = match opus_kind {
        Some(kind) => decode_file_opus(path, kind)?,
        None => decode_file(path, ext)?,
    };
    let channels = reference.channels;
    if channels == 0 {
        return fail("reference decode has zero channels");
    }
    let reference_frames = reference.samples.len() / channels;
    let tag = reference.itunsmpb;
    let (source_frames, reference_offset_base) = if ext == "m4a" {
        match &tag {
            Some(tag) => {
                let priming = usize::try_from(tag.priming).map_err(|_| {
                    Box::new(std::io::Error::other("AAC priming overflows usize"))
                        as Box<dyn std::error::Error + Send + Sync>
                })?;
                let original = usize::try_from(tag.original).map_err(|_| {
                    Box::new(std::io::Error::other("AAC original length overflows usize"))
                        as Box<dyn std::error::Error + Send + Sync>
                })?;
                (original, priming)
            }
            None => (reference_frames, 0),
        }
    } else {
        (reference_frames, 0)
    };
    if target_frame >= source_frames {
        return fail(format!(
            "seek target frame {target_frame} is outside source length {source_frames}"
        ));
    }
    let want_frames = max_frames.min(source_frames - target_frame);
    let raw_target = target_frame.checked_add(reference_offset_base).ok_or_else(|| {
        Box::new(std::io::Error::other("raw seek target overflows")) as Box<dyn std::error::Error + Send + Sync>
    })?;

    let mut format = probe_reader(path, ext)?;
    let track = audio_track(format.as_ref())?;
    let params = audio_params(&track)?;
    let track_channels = params.channels.as_ref().map(|c| c.count()).unwrap_or(0);
    if track_channels != channels {
        return fail("seek track channel count differs from decoded reference");
    }
    let rate = params.sample_rate.ok_or_else(|| {
        Box::new(std::io::Error::other("seek track has no sample rate")) as Box<dyn std::error::Error + Send + Sync>
    })?;
    let pre_skip = if ext == "opus" {
        opus_pre_skip_from_params(&params)?
    } else {
        0
    };
    let opts = AudioDecoderOptions::default();
    let mut decoder = build_decoder(&params, opus_kind, &opts)?;

    let (seek_target_frames, desired_raw_target) = match ext {
        "m4a" => {
            let seek_target = raw_target.saturating_sub(1_024) as u64;
            (seek_target, raw_target)
        }
        "mp3" => {
            let seek_target = target_frame.saturating_sub(1_152) as u64;
            (seek_target, target_frame)
        }
        "opus" => {
            let opus_raw_target = target_frame.checked_add(pre_skip).ok_or_else(|| {
                Box::new(std::io::Error::other("Opus raw target overflows")) as Box<dyn std::error::Error + Send + Sync>
            })?;
            let seek_target = opus_raw_target.saturating_sub(opus_preroll_frames) as u64;
            (seek_target, opus_raw_target)
        }
        "flac" | "wav" => (target_frame as u64, target_frame),
        other => return fail(format!("seek comparison does not support extension {other:?}")),
    };

    let time = seek_time_for_frames(seek_target_frames, rate)?;
    let seeked = format.seek(
        SeekMode::Accurate,
        SeekTo::Time {
            time,
            track_id: Some(track.id),
        },
    )?;
    decoder.reset();

    let actual_frames = timestamp_to_frames(seeked.actual_ts.get(), track.time_base, rate)?;
    let mut got: Vec<f32> = Vec::with_capacity(want_frames * channels);
    let mut scratch: Vec<f32> = Vec::new();
    let mut first_info: Option<(i64, u64, u64, u64)> = None;
    let mut skip_frames: Option<usize> = None;
    let mut initial_skip_frames: Option<usize> = None;

    while got.len() / channels < want_frames {
        match format.next_packet() {
            Ok(Some(packet)) => {
                if packet.track_id != track.id {
                    continue;
                }
                if first_info.is_none() {
                    let info = (
                        packet.pts.get(),
                        packet.dur.get(),
                        packet.trim_start.get(),
                        packet.trim_end.get(),
                    );
                    first_info = Some(info);
                    let mut effective_start = actual_frames
                        .checked_add(i64::try_from(info.2).unwrap_or(i64::MAX))
                        .ok_or_else(|| {
                            Box::new(std::io::Error::other("seek start timestamp overflows"))
                                as Box<dyn std::error::Error + Send + Sync>
                        })?;
                    if ext == "opus" && actual_frames <= 0 {
                        effective_start = effective_start
                            .checked_add(i64::try_from(pre_skip).unwrap_or(i64::MAX))
                            .ok_or_else(|| {
                                Box::new(std::io::Error::other("Opus pre-skip offset overflows"))
                                    as Box<dyn std::error::Error + Send + Sync>
                            })?;
                    }
                    let skip = i64::try_from(desired_raw_target)
                        .ok()
                        .and_then(|raw| raw.checked_sub(effective_start))
                        .ok_or_else(|| {
                            Box::new(std::io::Error::other("seek skip underflows"))
                                as Box<dyn std::error::Error + Send + Sync>
                        })?;
                    if skip < 0 {
                        return fail(format!(
                            "seek landed after target: desired_raw={desired_raw_target} effective_start={effective_start}"
                        ));
                    }
                    let skip = usize::try_from(skip).map_err(|_| {
                        Box::new(std::io::Error::other("seek skip overflows usize"))
                            as Box<dyn std::error::Error + Send + Sync>
                    })?;
                    initial_skip_frames = Some(skip);
                    skip_frames = Some(skip);
                }
                match decoder.decode(&packet) {
                    Ok(buffer) => {
                        let interleaved = buffer.samples_interleaved();
                        scratch.resize(interleaved, 0.0);
                        buffer.copy_to_slice_interleaved(&mut scratch);
                        let mut skip = skip_frames.unwrap_or(0);
                        let skip_frames_here = skip.min(buffer.frames());
                        let start_scalar = skip_frames_here * channels;
                        skip -= skip_frames_here;
                        skip_frames = Some(skip);
                        if start_scalar < interleaved {
                            let need = (want_frames * channels).saturating_sub(got.len());
                            let take = need.min(interleaved - start_scalar);
                            got.extend_from_slice(&scratch[start_scalar..start_scalar + take]);
                        }
                    }
                    Err(SymError::DecodeError(_)) | Err(SymError::IoError(_)) => continue,
                    Err(SymError::ResetRequired) => decoder.reset(),
                    Err(other) => return Err(other.into()),
                }
            }
            Ok(None) => break,
            Err(SymError::ResetRequired) => decoder.reset(),
            Err(other) => return Err(other.into()),
        }
    }
    let (first_pts, first_dur, first_trim_start, first_trim_end) = first_info.ok_or_else(|| {
        Box::new(std::io::Error::other("seek returned no packets")) as Box<dyn std::error::Error + Send + Sync>
    })?;
    if got.len() < want_frames * channels {
        return fail(format!(
            "seek decoded {} frames, expected {want_frames}",
            got.len() / channels
        ));
    }
    if got.iter().any(|sample| !sample.is_finite()) {
        return fail("seek decoded non-finite samples");
    }
    let ref_start = target_frame
        .checked_add(reference_offset_base)
        .and_then(|start| start.checked_mul(channels))
        .ok_or_else(|| {
            Box::new(std::io::Error::other("reference slice start overflows"))
                as Box<dyn std::error::Error + Send + Sync>
        })?;
    let ref_end = ref_start.checked_add(want_frames * channels).ok_or_else(|| {
        Box::new(std::io::Error::other("reference slice end overflows")) as Box<dyn std::error::Error + Send + Sync>
    })?;
    let reference_slice = reference.samples.get(ref_start..ref_end).ok_or_else(|| {
        Box::new(std::io::Error::other(
            "reference decode is shorter than requested seek comparison",
        )) as Box<dyn std::error::Error + Send + Sync>
    })?;
    let max_abs = max_abs_diff(reference_slice, &got[..want_frames * channels]);
    let snr = snr_db(reference_slice, &got[..want_frames * channels]);
    Ok(SeekCheck {
        seek_target_frames,
        required_ts: seeked.required_ts.get(),
        actual_ts: seeked.actual_ts.get(),
        actual_frames,
        first_pts,
        first_dur,
        first_trim_start,
        first_trim_end,
        skip_frames: initial_skip_frames.unwrap_or(0),
        compared_frames: want_frames,
        max_abs_diff: max_abs,
        snr_db: snr,
    })
}

pub fn seek_check(
    path: &Path,
    ext: &str,
    opus_kind: Option<OpusKind>,
    target_frame: usize,
    max_frames: usize,
) -> Result<SeekCheck> {
    seek_check_with_preroll(path, ext, opus_kind, target_frame, max_frames, OPUS_SEEK_PREROLL_FRAMES)
}

/// Probe one file and return its first packet timing + track fields without
/// decoding any audio. Used to document what the new Symphonia API reports.
pub fn probe_summary(path: &Path, ext: &str) -> Result<(TrackSnapshot, Vec<(String, String)>)> {
    let mut format = probe_reader(path, ext)?;
    let tags = collect_tags(format.as_mut());
    let track = audio_track(format.as_ref())?;
    let mut snapshot = make_track(format.as_ref(), &track)?;
    match format.next_packet() {
        Ok(Some(packet)) => {
            snapshot.first_pts = Some(packet.pts.get());
            snapshot.first_dur = Some(packet.dur.get());
            snapshot.first_trim_start = Some(packet.trim_start.get());
            snapshot.first_trim_end = Some(packet.trim_end.get());
        }
        Ok(None) => {}
        Err(e) => return Err(e.into()),
    }
    Ok((snapshot, tags))
}
