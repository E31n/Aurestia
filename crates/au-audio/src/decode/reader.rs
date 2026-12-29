//! Decoding through Symphonia's format readers and audio decoders.

use au_contracts::error::{CoreError, ErrorCode};
use symphonia::core::codecs::audio::{
    AudioCodecId, AudioCodecParameters, AudioDecoder, AudioDecoderOptions,
    well_known::{CODEC_ID_AAC, CODEC_ID_MP3, CODEC_ID_OPUS, CODEC_ID_VORBIS},
};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::units::{Duration, Time, TimeBase, Timestamp};

use super::Decoded;
use super::deliver::{Deliver, copy_interleaved};
use super::downmix::ChannelMix;
use super::errors::sym_error;
use super::opus;

pub(super) fn make_decoder(params: &AudioCodecParameters) -> Result<Box<dyn AudioDecoder>, CoreError> {
    let options = AudioDecoderOptions::default();
    if params.codec == CODEC_ID_OPUS {
        opus::make_opus_decoder(params, &options)
    } else {
        symphonia::default::get_codecs()
            .make_audio_decoder(params, &options)
            .map_err(sym_error)
    }
}

pub(super) fn seek_backoff(codec: AudioCodecId) -> i64 {
    if codec == CODEC_ID_OPUS {
        19_200
    } else if codec == CODEC_ID_AAC {
        1_024
    } else if codec == CODEC_ID_VORBIS {
        4_096
    } else if codec == CODEC_ID_MP3 {
        1_152
    } else {
        0
    }
}

pub(super) struct ReaderConfig {
    pub format: Box<dyn FormatReader>,
    pub track_id: u32,
    pub time_base: Option<TimeBase>,
    pub decoder: Box<dyn AudioDecoder>,
    pub codec_id: AudioCodecId,
    pub rate: u32,
    pub mix: ChannelMix,
    pub opus_head: bool,
    pub head_offset: i64,
    pub backoff_frames: i64,
    pub seekable: bool,
    pub total_frames: Option<u64>,
    pub cap_to_total: bool,
    pub initial_skip: u64,
    pub mp3_padding: u32,
}

struct PendingSeek {
    desired_raw: i64,
    landed_frames: i64,
}

pub(super) struct ReaderStream {
    format: Box<dyn FormatReader>,
    track_id: u32,
    time_base: Option<TimeBase>,
    decoder: Box<dyn AudioDecoder>,
    codec_id: AudioCodecId,
    rate: u32,
    mix: ChannelMix,
    opus_head: bool,
    head_offset: i64,
    backoff_frames: i64,
    seekable: bool,
    total_frames: Option<u64>,
    cap_to_total: bool,
    deliver: Deliver,
    pending_seek: Option<PendingSeek>,
    scratch: Vec<f32>,
    padding_samples: usize,
    tail: Vec<f32>,
    finished: bool,
    consecutive_demux_errors: u32,
}

impl ReaderStream {
    pub(super) fn new(config: ReaderConfig) -> Self {
        let remaining_frames = if config.cap_to_total { config.total_frames } else { None };
        let channels = config.mix.output_channels();
        Self {
            format: config.format,
            track_id: config.track_id,
            time_base: config.time_base,
            decoder: config.decoder,
            codec_id: config.codec_id,
            rate: config.rate,
            mix: config.mix,
            opus_head: config.opus_head,
            head_offset: config.head_offset,
            backoff_frames: config.backoff_frames,
            seekable: config.seekable,
            total_frames: config.total_frames,
            cap_to_total: config.cap_to_total,
            deliver: Deliver::new(channels, config.initial_skip, remaining_frames),
            pending_seek: None,
            scratch: Vec::new(),
            padding_samples: config.mp3_padding as usize * channels,
            tail: Vec::new(),
            finished: false,
            consecutive_demux_errors: 0,
        }
    }

    pub(super) fn input_channels(&self) -> usize {
        self.mix.input_channels()
    }

    pub(super) fn next(&mut self, out: &mut Vec<f32>) -> Result<Decoded, CoreError> {
        if self.finished {
            return Ok(Decoded::End);
        }
        if self.deliver.remaining_frames == Some(0) {
            self.finished = true;
            return Ok(Decoded::End);
        }
        loop {
            if !self.decode_chunk()? {
                self.finished = true;
                return Ok(Decoded::End);
            }
            let appended = if self.padding_samples == 0 {
                self.deliver.take(&self.scratch, out)
            } else {
                // Keep only the encoder padding until the next packet proves these samples are music.
                self.deliver.take(&self.scratch, &mut self.tail);
                let ready = self.tail.len().saturating_sub(self.padding_samples);
                out.extend(self.tail.drain(..ready));
                ready / self.deliver.channels()
            };
            if appended > 0 {
                return Ok(Decoded::Frames(appended));
            }
            if self.deliver.remaining_frames == Some(0) {
                self.finished = true;
                return Ok(Decoded::End);
            }
        }
    }

    pub(super) fn seek_frame(&mut self, target: u64) -> Result<(), CoreError> {
        if !self.seekable {
            return Err(CoreError::new(ErrorCode::Unsupported, "live audio cannot seek"));
        }
        if self.total_frames.is_some_and(|total| target >= total) {
            self.finish();
            return Ok(());
        }
        let desired_raw = i64::try_from(target)
            .ok()
            .and_then(|target| target.checked_add(self.head_offset))
            .ok_or_else(|| CoreError::new(ErrorCode::Internal, "audio seek position is out of range"))?;
        let seek_raw = desired_raw.saturating_sub(self.backoff_frames).max(0) as u64;
        let time = seek_time_for_frames(seek_raw, self.rate)?;
        let seeked = self
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(self.track_id),
                },
            )
            .map_err(sym_error)?;
        let landed = timestamp_to_frames(seeked.actual_ts.get(), self.time_base, self.rate)?;
        self.decoder.reset();
        self.pending_seek = Some(PendingSeek {
            desired_raw,
            landed_frames: landed,
        });
        self.deliver.skip_frames = 0;
        self.deliver.remaining_frames = if self.cap_to_total {
            self.total_frames.map(|total| total.saturating_sub(target))
        } else {
            None
        };
        self.finished = false;
        Ok(())
    }

    pub(super) fn finish(&mut self) {
        self.finished = true;
        self.pending_seek = None;
        self.deliver.finish();
    }

    fn decode_chunk(&mut self) -> Result<bool, CoreError> {
        loop {
            let mut packet = match self.format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => return Ok(false),
                Err(SymError::ResetRequired) => {
                    self.rebuild_decoder()?;
                    continue;
                }
                Err(SymError::DecodeError(_)) => {
                    self.consecutive_demux_errors = self.consecutive_demux_errors.saturating_add(1);
                    if self.consecutive_demux_errors > 1024 {
                        return Err(CoreError::new(
                            ErrorCode::Corrupt,
                            "audio stream has too many damaged packets",
                        ));
                    }
                    continue;
                }
                Err(SymError::IoError(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(false);
                }
                Err(other) => return Err(sym_error(other)),
            };
            self.consecutive_demux_errors = 0;
            if packet.track_id != self.track_id {
                continue;
            }
            if let Some(pending) = self.pending_seek.take() {
                // Vorbis discards the whole first packet after a reset; every other decoder
                // starts its output at the packet's first untrimmed sample.
                let advance = if self.codec_id == CODEC_ID_VORBIS {
                    duration_to_frames(packet.block_dur(), self.time_base, self.rate)?
                } else {
                    duration_to_frames(packet.trim_start, self.time_base, self.rate)?
                };
                let mut effective = pending.landed_frames.saturating_add(advance);
                if self.opus_head && pending.landed_frames <= 0 {
                    effective = effective.saturating_add(self.head_offset);
                }
                if pending.desired_raw < effective {
                    return Err(CoreError::new(ErrorCode::Internal, "seek landed after its target"));
                }
                self.deliver.skip_frames = (pending.desired_raw - effective) as u64;
            }
            if self.codec_id == CODEC_ID_MP3 {
                // The demuxer derives this trim from the unverified frame count in the header.
                packet.trim_end = Duration::ZERO;
            }
            match self.decoder.decode(&packet) {
                Ok(buffer) => {
                    self.mix.validate(buffer.spec().channels())?;
                    let frames = copy_interleaved(&buffer, self.mix.input_channels(), &mut self.scratch)?;
                    if frames > 0 {
                        self.mix.apply(&mut self.scratch);
                        return Ok(true);
                    }
                }
                Err(SymError::DecodeError(_)) | Err(SymError::IoError(_)) => {}
                Err(SymError::ResetRequired) => self.decoder.reset(),
                Err(other) => return Err(sym_error(other)),
            }
        }
    }

    fn rebuild_decoder(&mut self) -> Result<(), CoreError> {
        let track = self
            .format
            .default_track(TrackType::Audio)
            .cloned()
            .ok_or_else(|| CoreError::new(ErrorCode::Corrupt, "the next audio stream has no track"))?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|parameters| parameters.audio())
            .cloned()
            .ok_or_else(|| CoreError::new(ErrorCode::Corrupt, "the next audio stream has no parameters"))?;
        if params.codec != self.codec_id {
            return Err(CoreError::new(
                ErrorCode::Unsupported,
                "a chained audio stream changes codec",
            ));
        }
        let decoder = make_decoder(&params)?;
        let decoded = decoder.codec_params();
        let layout = decoded
            .channels
            .as_ref()
            .or(params.channels.as_ref())
            .ok_or_else(|| CoreError::new(ErrorCode::Unsupported, "chained stream has no channel layout"))?;
        self.mix.validate(layout)?;
        let rate = decoded.sample_rate.or(params.sample_rate).unwrap_or(0);
        if rate != 0 && rate != self.rate {
            return Err(CoreError::new(
                ErrorCode::Unsupported,
                "a chained audio stream changes sample rate",
            ));
        }
        let head_offset = if self.opus_head {
            i64::from(opus::parse_opus_head(&params)?.pre_skip)
        } else {
            self.head_offset
        };
        self.decoder = decoder;
        self.track_id = track.id;
        self.time_base = track.time_base;
        self.head_offset = head_offset;
        Ok(())
    }
}

fn timestamp_to_frames(ts: i64, time_base: Option<TimeBase>, rate: u32) -> Result<i64, CoreError> {
    let time_base = time_base.ok_or_else(|| CoreError::new(ErrorCode::Unsupported, "audio track has no timebase"))?;
    let time = time_base
        .calc_time(Timestamp::new(ts))
        .ok_or_else(|| CoreError::new(ErrorCode::Internal, "audio timestamp cannot be converted to time"))?;
    let frames = (time.as_secs_f64() * f64::from(rate)).round();
    if !frames.is_finite() {
        return Err(CoreError::new(ErrorCode::Internal, "audio timestamp is not finite"));
    }
    Ok(frames as i64)
}

fn duration_to_frames(duration: Duration, time_base: Option<TimeBase>, rate: u32) -> Result<i64, CoreError> {
    let time_base = time_base.ok_or_else(|| CoreError::new(ErrorCode::Unsupported, "audio track has no timebase"))?;
    let time = time_base
        .calc_duration(duration)
        .ok_or_else(|| CoreError::new(ErrorCode::Internal, "audio duration cannot be converted to time"))?;
    let frames = (time.as_secs_f64() * f64::from(rate)).round();
    if !frames.is_finite() {
        return Err(CoreError::new(ErrorCode::Internal, "audio duration is not finite"));
    }
    Ok(frames as i64)
}

fn seek_time_for_frames(frame: u64, rate: u32) -> Result<Time, CoreError> {
    if rate == 0 {
        return Err(CoreError::new(ErrorCode::Internal, "audio sample rate is zero"));
    }
    let total_nanos = (u128::from(frame) * 1_000_000_000u128 + u128::from(rate) / 2) / u128::from(rate);
    Time::try_from_nanos_u128(total_nanos)
        .ok_or_else(|| CoreError::new(ErrorCode::Internal, "seek time is out of range"))
}
