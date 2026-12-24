//! Opus decoding through opus-pure, wrapped as a Symphonia audio decoder.

use au_contracts::error::{CoreError, ErrorCode};
use opus_pure::OpusDecoder as PureOpusDecoder;
use symphonia::core::audio::{
    AsGenericAudioBufferRef, AudioBuffer, AudioMut, AudioSpec, Channels, GenericAudioBufferRef, Position,
};
use symphonia::core::codecs::CodecInfo;
use symphonia::core::codecs::audio::{
    AudioCodecParameters, AudioDecoder, AudioDecoderOptions, FinalizeResult, well_known::CODEC_ID_OPUS,
};
use symphonia::core::errors::Error as SymError;
use symphonia::core::packet::PacketRef;

const OPUS_MAX_FRAMES: usize = 5760;

const OPUS_CODEC_INFO: CodecInfo = CodecInfo {
    short_name: "opus",
    long_name: "Opus",
    profiles: &[],
};

#[derive(Clone, Copy, Debug)]
pub(super) struct OpusHeadInfo {
    pub channels: usize,
    pub pre_skip: u32,
    pub gain_q8: i16,
}

pub(super) fn parse_opus_head(params: &AudioCodecParameters) -> Result<OpusHeadInfo, CoreError> {
    let extra = params
        .extra_data
        .as_deref()
        .ok_or_else(|| CoreError::new(ErrorCode::Corrupt, "Opus header is missing"))?;
    if extra.len() < 19 || &extra[..8] != b"OpusHead" {
        return Err(CoreError::new(ErrorCode::Corrupt, "invalid Opus header"));
    }
    if extra[18] != 0 {
        return Err(CoreError::new(
            ErrorCode::Unsupported,
            "Opus surround layouts are not supported",
        ));
    }
    let channels = usize::from(extra[9]);
    if !(1..=2).contains(&channels) {
        return Err(CoreError::new(
            ErrorCode::Unsupported,
            "Opus supports one or two channels",
        ));
    }
    let pre_skip = u32::from(u16::from_le_bytes([extra[10], extra[11]]));
    let gain_q8 = i16::from_le_bytes([extra[16], extra[17]]);
    Ok(OpusHeadInfo {
        channels,
        pre_skip,
        gain_q8,
    })
}

pub(super) fn make_opus_decoder(
    params: &AudioCodecParameters,
    opts: &AudioDecoderOptions,
) -> Result<Box<dyn AudioDecoder>, CoreError> {
    if params.codec != CODEC_ID_OPUS {
        return Err(CoreError::new(
            ErrorCode::Internal,
            "Opus decoder was given another codec",
        ));
    }
    let head = parse_opus_head(params)?;
    let channels = head.channels;
    let mut decoder = PureOpusDecoder::new(48_000, channels)
        .map_err(|_| CoreError::new(ErrorCode::Unsupported, "cannot create an Opus decoder"))?;
    decoder.gain_q8 = i32::from(head.gain_q8);
    let channels_spec = params
        .channels
        .clone()
        .filter(|layout| layout.count() == channels)
        .unwrap_or(if channels == 1 {
            Channels::Positioned(Position::FRONT_LEFT)
        } else {
            Channels::Positioned(Position::FRONT_LEFT | Position::FRONT_RIGHT)
        });
    let mut output_params = params.clone();
    output_params
        .with_sample_rate(48_000)
        .with_channels(channels_spec.clone());
    let out = AudioBuffer::<f32>::new(AudioSpec::new(48_000, channels_spec), OPUS_MAX_FRAMES);
    Ok(Box::new(OpusAudioDecoder {
        params: output_params,
        channels,
        out,
        scratch: vec![0.0f32; OPUS_MAX_FRAMES * channels],
        decoder,
        pre_skip: head.pre_skip as usize,
        pre_skip_remaining: 0,
        first_packet_after_reset: opts.gapless,
        gapless: opts.gapless,
    }))
}

struct OpusAudioDecoder {
    params: AudioCodecParameters,
    channels: usize,
    out: AudioBuffer<f32>,
    scratch: Vec<f32>,
    decoder: PureOpusDecoder,
    pre_skip: usize,
    pre_skip_remaining: usize,
    first_packet_after_reset: bool,
    gapless: bool,
}

impl OpusAudioDecoder {
    fn fill_output(&mut self, start_frame: usize, end_frame: usize) {
        let channels = self.channels;
        let frames = end_frame.saturating_sub(start_frame);
        self.out.clear();
        let rendered = self.out.render_uninit(Some(frames));
        for (channel, plane) in self.out.iter_planes_mut().enumerate() {
            for (index, sample) in plane.iter_mut().enumerate().take(rendered) {
                *sample = self.scratch[(start_frame + index) * channels + channel];
            }
        }
    }
}

impl AudioDecoder for OpusAudioDecoder {
    fn reset(&mut self) {
        let _ = self.decoder.reset_state();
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

    fn decode_ref(&mut self, packet: &PacketRef<'_>) -> Result<GenericAudioBufferRef<'_>, SymError> {
        if packet.data.is_empty() {
            self.out.clear();
            return Err(SymError::DecodeError("opus: empty packet"));
        }
        let decoded = match self.decoder.decode(packet.data, OPUS_MAX_FRAMES, &mut self.scratch) {
            Ok(frames) if frames <= OPUS_MAX_FRAMES => frames,
            Ok(_) => {
                self.out.clear();
                return Err(SymError::DecodeError("opus: too many frames"));
            }
            Err(_) => {
                self.out.clear();
                return Err(SymError::DecodeError("opus: invalid packet"));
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
            let end_without_padding = decoded.saturating_sub(trim_end);
            let skip = self.pre_skip_remaining.min(end_without_padding);
            self.pre_skip_remaining -= skip;
            (
                skip.saturating_add(trim_start).min(end_without_padding),
                end_without_padding,
            )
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
