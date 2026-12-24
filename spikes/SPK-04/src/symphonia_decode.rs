use crate::util::{Result, fail};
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
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, SeekedTo, Track, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::packet::PacketRef;
use symphonia::core::units::Time;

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

fn decode_loop(
    format: &mut dyn FormatReader,
    decoder: &mut dyn AudioDecoder,
    track_id: u32,
) -> Result<(Vec<f32>, usize, usize)> {
    let mut samples: Vec<f32> = Vec::new();
    let mut packets = 0usize;
    let mut decode_errors = 0usize;
    loop {
        match format.next_packet() {
            Ok(Some(packet)) => {
                if packet.track_id != track_id {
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
                decoder.reset();
            }
            Err(other) => return Err(other.into()),
        }
    }
    Ok((samples, packets, decode_errors))
}

pub fn decode_file(path: &Path, ext: &str) -> Result<DecodeOutput> {
    let mut format = probe_reader(path, ext)?;
    let tags = collect_tags(format.as_mut());
    let track = audio_track(format.as_ref())?;
    let snapshot = make_track(format.as_ref(), &track)?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .cloned()
        .ok_or_else(|| {
            Box::new(std::io::Error::other("audio codec parameters missing"))
                as Box<dyn std::error::Error + Send + Sync>
        })?;
    let channels = params.channels.as_ref().map(|c| c.count()).unwrap_or(0);
    if channels == 0 {
        return fail("audio track has zero channels");
    }
    let opts = AudioDecoderOptions::default();
    let mut decoder = symphonia::default::get_codecs().make_audio_decoder(&params, &opts)?;
    let (samples, packets, decode_errors) = decode_loop(format.as_mut(), decoder.as_mut(), track.id)?;
    Ok(DecodeOutput {
        samples,
        channels,
        packets,
        decode_errors,
        track: snapshot,
        tags,
    })
}

pub fn decode_file_opus(path: &Path, kind: OpusKind) -> Result<DecodeOutput> {
    let mut format = probe_reader(path, "opus")?;
    let tags = collect_tags(format.as_mut());
    let track = audio_track(format.as_ref())?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .cloned()
        .ok_or_else(|| {
            Box::new(std::io::Error::other("audio codec parameters missing"))
                as Box<dyn std::error::Error + Send + Sync>
        })?;
    let mut snapshot = make_track(format.as_ref(), &track)?;
    // Read and report the first packet's trim fields once before the decode loop.
    let (first_pts, first_dur, first_trim_start, first_trim_end) = {
        match format.next_packet() {
            Ok(Some(packet)) => (
                Some(packet.pts.get()),
                Some(packet.dur.get()),
                Some(packet.trim_start.get()),
                Some(packet.trim_end.get()),
            ),
            Ok(None) => (None, None, None, None),
            Err(e) => return Err(e.into()),
        }
    };
    snapshot.first_pts = first_pts;
    snapshot.first_dur = first_dur;
    snapshot.first_trim_start = first_trim_start;
    snapshot.first_trim_end = first_trim_end;
    let channels = params.channels.as_ref().map(|c| c.count()).unwrap_or(0);
    if channels == 0 {
        return fail("audio track has zero channels");
    }
    // Re-open so the first packet is decoded again; this keeps the snippet that
    // the report tells AUD-01 to copy free of any peek bookkeeping.
    let mut format = probe_reader(path, "opus")?;
    let _ = collect_tags(format.as_mut());
    let track = audio_track(format.as_ref())?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .cloned()
        .ok_or_else(|| {
            Box::new(std::io::Error::other("audio codec parameters missing"))
                as Box<dyn std::error::Error + Send + Sync>
        })?;
    let opts = AudioDecoderOptions::default();
    let mut decoder = make_opus_decoder(&params, kind, &opts)?;
    let (samples, packets, decode_errors) = decode_loop(format.as_mut(), decoder.as_mut(), track.id)?;
    Ok(DecodeOutput {
        samples,
        channels,
        packets,
        decode_errors,
        track: snapshot,
        tags,
    })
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
        pre_skip_remaining: if opts.gapless { pre_skip } else { 0 },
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
    pre_skip_remaining: usize,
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
        // After a reset the stream is positioned by a seek or loop; pre-skip is
        // only for the first packets of the stream.
        self.pre_skip_remaining = 0;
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

pub struct SeekCheck {
    pub seeked: SeekedTo,
    pub first_pts: i64,
    pub first_dur: u64,
    pub first_trim_start: u64,
    pub first_trim_end: u64,
    pub decoded_frames: usize,
    pub reference_offset_frames: usize,
}

/// Seek to `target_secs` with `SeekMode::Accurate`, reset the decoder, and
/// report the returned timestamp and the first packet's timing fields.
pub fn seek_check(path: &Path, ext: &str, target_secs: f64) -> Result<SeekCheck> {
    let mut format = probe_reader(path, ext)?;
    let _ = collect_tags(format.as_mut());
    let track = audio_track(format.as_ref())?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .cloned()
        .ok_or_else(|| {
            Box::new(std::io::Error::other("audio codec parameters missing"))
                as Box<dyn std::error::Error + Send + Sync>
        })?;
    let channels = params.channels.as_ref().map(|c| c.count()).unwrap_or(0);
    if channels == 0 {
        return fail("audio track has zero channels");
    }
    let opts = AudioDecoderOptions::default();
    let mut decoder = symphonia::default::get_codecs().make_audio_decoder(&params, &opts)?;
    let time = Time::try_from_secs_f64(target_secs).ok_or_else(|| {
        Box::new(std::io::Error::other("invalid seek time")) as Box<dyn std::error::Error + Send + Sync>
    })?;
    let seeked = format.seek(
        SeekMode::Accurate,
        SeekTo::Time {
            time,
            track_id: Some(track.id),
        },
    )?;
    decoder.reset();
    let mut first = None;
    let mut decoded_frames = 0usize;
    while decoded_frames < 4096 {
        match format.next_packet() {
            Ok(Some(packet)) => {
                if packet.track_id != track.id {
                    continue;
                }
                if first.is_none() {
                    first = Some((
                        packet.pts.get(),
                        packet.dur.get(),
                        packet.trim_start.get(),
                        packet.trim_end.get(),
                    ));
                }
                match decoder.decode(&packet) {
                    Ok(buffer) => {
                        let frames = buffer.frames();
                        decoded_frames += frames;
                    }
                    Err(SymError::DecodeError(_)) | Err(SymError::IoError(_)) => continue,
                    Err(SymError::ResetRequired) => {
                        decoder.reset();
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            Ok(None) => break,
            Err(SymError::ResetRequired) => {
                decoder.reset();
            }
            Err(e) => return Err(e.into()),
        }
    }
    let (first_pts, first_dur, first_trim_start, first_trim_end) = first.unwrap_or((0, 0, 0, 0));
    // The first decoded frame after an Accurate seek should be the packet at
    // `actual_ts`; report that offset and how many frames were decoded.
    let reference_offset_frames = usize::try_from(seeked.actual_ts.get().max(0)).unwrap_or(0);
    Ok(SeekCheck {
        seeked,
        first_pts,
        first_dur,
        first_trim_start,
        first_trim_end,
        decoded_frames,
        reference_offset_frames,
    })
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
