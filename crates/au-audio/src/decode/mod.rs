//! Decoding with exact starts and ends.

use std::io::{Read, Seek};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::model::{AudioFormat, Codec};
use symphonia::core::codecs::audio::{
    AudioCodecParameters, AudioDecoder,
    well_known::{CODEC_ID_AAC, CODEC_ID_ALAC, CODEC_ID_FLAC, CODEC_ID_MP3, CODEC_ID_OPUS, CODEC_ID_VORBIS},
};
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Duration, TimeBase};

mod deliver;
mod downmix;
mod errors;
mod he_aac;
mod mp3;
mod mp3_scan;
mod opus;
mod reader;
mod source;
mod tag;

use downmix::ChannelMix;
pub use errors::is_not_yet;
pub(crate) use errors::not_yet;
use errors::sym_error;
use mp3::Mp3Stream;
use reader::{ReaderConfig, ReaderStream};
use source::SourceHandle;

/// The bytes of one song, from a file or a stream.
///
/// A stream never waits in `read`: for bytes that have not arrived it answers `ErrorKind::WouldBlock`, and [`is_not_yet`]
/// recognises what the decoder makes of it. Another error can carry a `CoreError` (`io::Error::other(error)`), which comes out
/// as it is.
#[expect(
    clippy::len_without_is_empty,
    reason = "a live stream has no length, so nobody could say whether it is empty"
)]
pub trait ByteSource: Read + Seek + Send {
    fn len(&self) -> Option<u64>;
    fn is_live(&self) -> bool;
}

/// The outcome of asking a [`Decoder`] for more samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decoded {
    /// This many frames were appended to the output.
    Frames(usize),
    End,
}

enum Backend {
    Reader(ReaderStream),
    Mp3(Mp3Stream),
}

/// Turns any supported file into clean interleaved stereo or mono samples.
pub struct Decoder {
    format: AudioFormat,
    frames: Option<u64>,
    container_ms: Option<u32>,
    rate: u32,
    backend: Backend,
}

impl Decoder {
    pub fn open(src: Box<dyn ByteSource>, hint: AudioFormat) -> Result<Self, CoreError> {
        let source = SourceHandle::new(src);
        let len = source.byte_len_cached();
        let live = source.is_live();
        let probe_hint = probe_hint(&hint);
        let media: MediaSourceStream<'static> =
            MediaSourceStream::new(Box::new(source.at_start()), MediaSourceStreamOptions::default());
        let mut format: Box<dyn FormatReader> = symphonia::default::get_probe()
            .probe(&probe_hint, media, FormatOptions::default(), MetadataOptions::default())
            .map_err(sym_error)?;
        let raw_tag = tag::read_itunsmpb(&mut *format)?;
        let track = format
            .default_track(TrackType::Audio)
            .cloned()
            .ok_or_else(|| CoreError::new(ErrorCode::Unsupported, "file has no audio track"))?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|parameters| parameters.audio())
            .cloned()
            .ok_or_else(|| CoreError::new(ErrorCode::Unsupported, "audio track has no parameters"))?;
        if he_aac::is_he_aac(&params) {
            return Err(CoreError::new(
                ErrorCode::Unsupported,
                "HE-AAC is not supported; request a transcoded stream",
            ));
        }
        let container = format.format_info().short_name;
        let codec = map_codec(params.codec, container);
        let aac_tag = if params.codec == CODEC_ID_AAC { raw_tag } else { None };
        let track_id = track.id;
        let time_base = track.time_base;
        let num_frames = track.num_frames;
        let delay = track.delay;

        if params.codec == CODEC_ID_MP3 && !live {
            let rate = params
                .sample_rate
                .ok_or_else(|| CoreError::new(ErrorCode::Corrupt, "MPEG audio has no sample rate"))?;
            let channels = params.channels.as_ref().map(|layout| layout.count()).unwrap_or(0);
            if rate == 0 || channels == 0 {
                return Err(CoreError::new(ErrorCode::Corrupt, "MPEG audio has no channel layout"));
            }
            let (stream, total) = Mp3Stream::open(source.at_start(), params, track_id, delay, track.padding)?;
            let actual = AudioFormat {
                codec,
                sample_rate_hz: Some(rate),
                bit_depth: None,
                channels: u8::try_from(channels).ok(),
                bitrate_kbps: bitrate_kbps(len, Some(total), rate),
            };
            return Ok(Decoder {
                format: actual,
                frames: Some(total),
                container_ms: None,
                rate,
                backend: Backend::Mp3(stream),
            });
        }

        let decoder: Box<dyn AudioDecoder> = reader::make_decoder(&params)?;
        let decoded_params = decoder.codec_params().clone();
        let rate = decoded_params
            .sample_rate
            .or(params.sample_rate)
            .filter(|&rate| rate > 0)
            .ok_or_else(|| CoreError::new(ErrorCode::Unsupported, "audio track has no sample rate"))?;
        let layout = decoded_params
            .channels
            .as_ref()
            .or(params.channels.as_ref())
            .ok_or_else(|| CoreError::new(ErrorCode::Unsupported, "audio track has no channel layout"))?;
        let mix = ChannelMix::new(layout)?;
        if layout.count() > 2 {
            // In particular, Symphonia maps auxiliary MP4 LPCM channels to
            // consecutive speaker bits without an actual speaker assignment.
            if codec == Codec::Other {
                return Err(CoreError::new(
                    ErrorCode::Unsupported,
                    "unverified multichannel audio layout",
                ));
            }
            if codec == Codec::Wav {
                downmix::validate_wave(source.at_start(), layout)?;
            }
            tracing::debug!(?codec, %layout, "mixing decoded audio to stereo");
        }
        let channels = mix.output_channels();
        let is_opus = params.codec == CODEC_ID_OPUS;
        let (head_offset, initial_skip): (i64, u64) = if is_opus {
            let head = opus::parse_opus_head(&params)?;
            (i64::from(head.pre_skip), 0)
        } else if let Some(tag) = &aac_tag {
            (i64::from(tag.priming), u64::from(tag.priming))
        } else {
            (0, 0)
        };
        // Only progressive MP3 reaches the generic reader. A stale Xing count is not an end marker.
        let total_frames = if params.codec == CODEC_ID_MP3 {
            None
        } else if let Some(tag) = &aac_tag {
            Some(tag.original)
        } else if is_opus {
            num_frames.map(|frames| frames.saturating_sub(u64::from(delay.unwrap_or(0))))
        } else {
            num_frames
        };
        let cap_to_total = !is_opus;
        // WebM may only have a segment clock. MP4 track ticks need not be
        // samples either. A multi-track container can outlast this audio.
        // For partially buffered MP3 this would just reuse the unverified
        // Xing frame count. The completed file gets an exact index instead.
        let container_ms = if params.codec == CODEC_ID_MP3 {
            None
        } else if let Some(ms) = ticks_ms(track.duration, time_base) {
            Some(ms)
        } else if format.tracks().len() == 1 {
            let media = format.media_info();
            ticks_ms(media.duration, media.time_base)
        } else {
            None
        };
        let config = ReaderConfig {
            format,
            track_id,
            time_base,
            decoder,
            codec_id: params.codec,
            rate,
            mix,
            opus_head: is_opus,
            head_offset,
            backoff_frames: reader::seek_backoff(params.codec),
            seekable: !live,
            total_frames,
            cap_to_total,
            initial_skip,
            mp3_padding: if params.codec == CODEC_ID_MP3 {
                track.padding.unwrap_or(0)
            } else {
                0
            },
        };
        let stream = ReaderStream::new(config);
        let actual = AudioFormat {
            codec,
            sample_rate_hz: Some(rate),
            bit_depth: bit_depth(codec, &decoded_params),
            channels: u8::try_from(channels).ok(),
            bitrate_kbps: bitrate_kbps(len, total_frames, rate),
        };
        Ok(Decoder {
            format: actual,
            frames: total_frames,
            container_ms,
            rate,
            backend: Backend::Reader(stream),
        })
    }

    /// Format of the samples returned by [`Self::next`], after any stereo downmix.
    pub fn format(&self) -> AudioFormat {
        self.format
    }

    /// Original decoded channel count for track information, before the stereo downmix.
    pub fn source_format(&self) -> AudioFormat {
        let mut format = self.format;
        if let Backend::Reader(stream) = &self.backend {
            format.channels = u8::try_from(stream.input_channels()).ok();
        }
        format
    }

    pub fn frames(&self) -> Option<u64> {
        self.frames
    }

    /// Presentation length. A container timestamp is not an exact PCM
    /// boundary and must never cap decoding, trimming or gapless seeks.
    pub fn duration_ms(&self) -> Option<u32> {
        self.frames
            .and_then(|n| u32::try_from(u128::from(n) * 1_000 / u128::from(self.rate)).ok())
            .filter(|ms| *ms > 0)
            .or(self.container_ms)
    }

    pub fn next(&mut self, out: &mut Vec<f32>) -> Result<Decoded, CoreError> {
        match &mut self.backend {
            Backend::Reader(stream) => stream.next(out),
            Backend::Mp3(stream) => stream.next(out),
        }
    }

    pub fn seek(&mut self, ms: u32) -> Result<u32, CoreError> {
        let target = u64::from(ms).saturating_mul(u64::from(self.rate)) / 1000;
        self.seek_frame(target)?;
        let clamped = self.frames.map_or(target, |total| target.min(total));
        Ok(frame_to_ms(clamped, self.rate))
    }
}

impl Decoder {
    /// The next frame that comes out is this one of the song.
    pub fn seek_frame(&mut self, frame: u64) -> Result<(), CoreError> {
        match &mut self.backend {
            Backend::Reader(stream) => stream.seek_frame(frame),
            Backend::Mp3(stream) => stream.seek_frame(frame),
        }
    }
}

fn ticks_ms(duration: Option<Duration>, base: Option<TimeBase>) -> Option<u32> {
    let base = base?;
    let ms = u128::from(duration?.get()) * u128::from(base.numer.get()) * 1_000 / u128::from(base.denom.get());
    u32::try_from(ms).ok().filter(|ms| *ms > 0)
}

fn probe_hint(hint: &AudioFormat) -> Hint {
    let mut probe = Hint::new();
    let extension = match hint.codec {
        Codec::Flac => "flac",
        Codec::Alac | Codec::Aac | Codec::HeAac => "m4a",
        Codec::Wav => "wav",
        Codec::Aiff => "aiff",
        Codec::Mp3 => "mp3",
        Codec::Opus => "opus",
        Codec::Vorbis => "ogg",
        _ => "",
    };
    if !extension.is_empty() {
        probe.with_extension(extension);
    }
    probe
}

fn map_codec(codec: symphonia::core::codecs::audio::AudioCodecId, container: &str) -> Codec {
    if codec == CODEC_ID_FLAC {
        Codec::Flac
    } else if codec == CODEC_ID_ALAC {
        Codec::Alac
    } else if codec == CODEC_ID_OPUS {
        Codec::Opus
    } else if codec == CODEC_ID_VORBIS {
        Codec::Vorbis
    } else if codec == CODEC_ID_MP3 {
        Codec::Mp3
    } else if codec == CODEC_ID_AAC {
        Codec::Aac
    } else {
        match container {
            "wave" => Codec::Wav,
            "aiff" => Codec::Aiff,
            "flac" => Codec::Flac,
            "mp3" => Codec::Mp3,
            _ => Codec::Other,
        }
    }
}

fn bit_depth(codec: Codec, params: &AudioCodecParameters) -> Option<u8> {
    let lossless = codec == Codec::Flac || codec == Codec::Alac || codec == Codec::Wav || codec == Codec::Aiff;
    if !lossless {
        return None;
    }
    let bits = params.bits_per_sample.or(params.bits_per_coded_sample)?;
    u8::try_from(bits).ok()
}

fn bitrate_kbps(len: Option<u64>, frames: Option<u64>, rate: u32) -> Option<u32> {
    let len = len?;
    let frames = frames?;
    if frames == 0 || rate == 0 {
        return None;
    }
    let numerator = u128::from(len) * 8 * u128::from(rate);
    let denominator = u128::from(frames) * 1000;
    let kbps = (numerator + denominator / 2) / denominator;
    u32::try_from(kbps).ok()
}

fn frame_to_ms(frame: u64, rate: u32) -> u32 {
    if rate == 0 {
        return 0;
    }
    let ms = (u128::from(frame) * 1000 + u128::from(rate) / 2) / u128::from(rate);
    u32::try_from(ms).unwrap_or(u32::MAX)
}
