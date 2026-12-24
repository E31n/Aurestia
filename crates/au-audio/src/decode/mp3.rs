//! MP3 with an exact frame table, so seeking never scans the file again.

use std::io::{BufReader, Read, Seek, SeekFrom};

use au_contracts::error::{CoreError, ErrorCode};
use symphonia::core::codecs::audio::{
    AudioCodecParameters, AudioDecoder, AudioDecoderOptions, well_known::CODEC_ID_MP3,
};
use symphonia::core::errors::Error as SymError;
use symphonia::core::packet::PacketBuilder;
use symphonia::core::units::{Duration, Timestamp};

use super::Decoded;
use super::deliver::{Deliver, copy_interleaved};
use super::errors::{corrupt, io_corrupt, sym_error};
use super::mp3_scan::{Mp3Frame, id3v2_end, scan_frames};
use super::source::SourceHandle;

pub(super) struct Mp3Stream {
    reader: BufReader<SourceHandle>,
    frames: Vec<Mp3Frame>,
    total_frames: u64,
    end_pts: Option<Timestamp>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    cursor: usize,
    scratch: Vec<f32>,
    packet_data: Vec<u8>,
    deliver: Deliver,
    finished: bool,
}

impl Mp3Stream {
    pub(super) fn open(
        source: SourceHandle,
        params: AudioCodecParameters,
        track_id: u32,
        num_frames: Option<u64>,
        delay: Option<u32>,
    ) -> Result<(Self, u64), CoreError> {
        let rate = params
            .sample_rate
            .ok_or_else(|| corrupt("MPEG audio has no sample rate"))?;
        let channels = params.channels.as_ref().map(|layout| layout.count()).unwrap_or(0);
        if rate == 0 || channels == 0 {
            return Err(corrupt("MPEG audio has no channel layout"));
        }
        if params.codec != CODEC_ID_MP3 {
            return Err(CoreError::new(
                ErrorCode::Internal,
                "MP3 reader was given another codec",
            ));
        }
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default())
            .map_err(sym_error)?;
        let len = source.byte_len_cached();
        let mut reader = BufReader::with_capacity(64 * 1024, source);
        let start = id3v2_end(&mut reader, len)?;
        let end_pts_i64 = match num_frames {
            Some(frames) => Some(i64::try_from(frames).map_err(|_| corrupt("MPEG frame count is too large"))?),
            None => None,
        };
        let delay = i64::from(delay.unwrap_or(0));
        let frames = scan_frames(&mut reader, len, rate, channels, start, delay, end_pts_i64)?;
        if frames.is_empty() {
            return Err(corrupt("no MPEG audio frames were found"));
        }
        let total_frames: u64 = frames.iter().map(|frame| u64::from(frame.clean_dur)).sum();
        let stream = Self {
            reader,
            frames,
            total_frames,
            end_pts: end_pts_i64.map(Timestamp::new),
            decoder,
            track_id,
            cursor: 0,
            scratch: Vec::new(),
            packet_data: Vec::new(),
            deliver: Deliver::new(channels, 0, Some(total_frames)),
            finished: false,
        };
        Ok((stream, total_frames))
    }

    pub(super) fn seek_frame(&mut self, target: u64) -> Result<(), CoreError> {
        if target >= self.total_frames {
            self.finish();
            return Ok(());
        }
        let index = self
            .frames
            .partition_point(|frame| frame.clean_start + u64::from(frame.clean_dur) <= target);
        if self.frames.get(index).is_none() {
            self.finish();
            return Ok(());
        }
        let mut start = index;
        let mut bytes = 0usize;
        while start > 0 && (index - start < 16 || bytes < 1024) {
            start -= 1;
            bytes = bytes.saturating_add(self.frames[start].len as usize);
        }
        self.cursor = start;
        self.decoder.reset();
        self.finished = false;
        self.deliver.skip_frames = target.saturating_sub(self.frames[start].clean_start);
        self.deliver.remaining_frames = Some(self.total_frames.saturating_sub(target));
        Ok(())
    }

    pub(super) fn finish(&mut self) {
        self.cursor = self.frames.len();
        self.finished = true;
        self.deliver.finish();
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
            let appended = self.deliver.take(&self.scratch, out);
            if appended > 0 {
                return Ok(Decoded::Frames(appended));
            }
            if self.deliver.remaining_frames == Some(0) {
                self.finished = true;
                return Ok(Decoded::End);
            }
        }
    }

    fn decode_chunk(&mut self) -> Result<bool, CoreError> {
        loop {
            let Some(frame) = self.frames.get(self.cursor).copied() else {
                return Ok(false);
            };
            self.cursor += 1;
            self.reader.seek(SeekFrom::Start(frame.offset)).map_err(io_corrupt)?;
            self.packet_data.resize(frame.len as usize, 0);
            if self.reader.read_exact(&mut self.packet_data).is_err() {
                continue;
            }
            let data = std::mem::take(&mut self.packet_data);
            let packet = PacketBuilder::new()
                .track_id(self.track_id)
                .pts(Timestamp::new(frame.pts))
                .trimmed_dur(Duration::new(u64::from(frame.spf)), self.end_pts)
                .data(data)
                .build();
            match self.decoder.decode(&packet) {
                Ok(buffer) => {
                    let frames = copy_interleaved(&buffer, self.deliver.channels(), &mut self.scratch)?;
                    if frames > 0 {
                        return Ok(true);
                    }
                }
                Err(SymError::DecodeError(_)) | Err(SymError::IoError(_)) => {}
                Err(SymError::ResetRequired) => self.decoder.reset(),
                Err(other) => return Err(sym_error(other)),
            }
        }
    }
}
