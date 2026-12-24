//! Scanning MPEG Layer III frames once, for an exact seek table.

use std::io::{BufReader, Read, Seek, SeekFrom};

use au_contracts::error::CoreError;

use super::errors::io_corrupt;
use super::source::SourceHandle;

#[derive(Clone, Copy)]
struct Mp3Header {
    total_len: u32,
    samples: u16,
    version: u8,
    sample_rate: u32,
    channels: usize,
    has_crc: bool,
    side_info_len: usize,
}

fn parse_header(word: u32) -> Option<Mp3Header> {
    if (word & 0xffe0_0000) != 0xffe0_0000 {
        return None;
    }
    let version_bits = ((word >> 19) & 0x3) as u8;
    if version_bits == 0b01 {
        return None;
    }
    let layer_bits = (word >> 17) & 0x3;
    if layer_bits != 0b01 {
        return None;
    }
    let bitrate_index = ((word >> 12) & 0xf) as usize;
    if bitrate_index == 0 || bitrate_index == 15 {
        return None;
    }
    let sample_rate_index = ((word >> 10) & 0x3) as usize;
    if sample_rate_index == 3 {
        return None;
    }
    const MPEG1_L3: [u32; 16] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0];
    const MPEG2_L3: [u32; 16] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0];
    let is_mpeg1 = version_bits == 0b11;
    let bitrate_kbps = if is_mpeg1 {
        MPEG1_L3[bitrate_index]
    } else {
        MPEG2_L3[bitrate_index]
    };
    let bitrate = bitrate_kbps.checked_mul(1000)?;
    let sample_rate = match (version_bits, sample_rate_index) {
        (0b11, 0) => 44_100,
        (0b11, 1) => 48_000,
        (0b11, 2) => 32_000,
        (0b10, 0) => 22_050,
        (0b10, 1) => 24_000,
        (0b10, 2) => 16_000,
        (0b00, 0) => 11_025,
        (0b00, 1) => 12_000,
        (0b00, 2) => 8_000,
        _ => return None,
    };
    let padding = (word >> 9) & 1;
    let factor = if is_mpeg1 { 144 } else { 72 };
    let total_len = (factor * bitrate / sample_rate) + padding;
    if total_len < 4 {
        return None;
    }
    let channels = if ((word >> 6) & 0x3) == 3 { 1 } else { 2 };
    let has_crc = (word & 0x0001_0000) == 0;
    let side_info_len = match (is_mpeg1, channels) {
        (true, 1) => 17,
        (true, _) => 32,
        (false, 1) => 9,
        (false, _) => 17,
    };
    let samples = if is_mpeg1 { 1152 } else { 576 };
    Some(Mp3Header {
        total_len,
        samples,
        version: version_bits,
        sample_rate,
        channels,
        has_crc,
        side_info_len,
    })
}

fn similar(a: &Mp3Header, b: &Mp3Header) -> bool {
    a.version == b.version && a.sample_rate == b.sample_rate && a.channels == b.channels
}

fn is_metadata_frame(bytes: &[u8], header: &Mp3Header) -> bool {
    let info_offset = 4 + header.side_info_len;
    if bytes.len() >= info_offset + 8 {
        let id = &bytes[info_offset..info_offset + 4];
        let header_size = 4 + if header.has_crc { 2 } else { 0 };
        if (id == b"Xing" || id == b"Info")
            && header_size <= info_offset
            && bytes[header_size..info_offset].iter().all(|&byte| byte == 0)
        {
            return true;
        }
    }
    const VBRI_OFFSET: usize = 4 + 32;
    if bytes.len() >= VBRI_OFFSET + 6 && &bytes[VBRI_OFFSET..VBRI_OFFSET + 4] == b"VBRI" {
        let version = u16::from_be_bytes([bytes[VBRI_OFFSET + 4], bytes[VBRI_OFFSET + 5]]);
        if version == 1 {
            return true;
        }
    }
    false
}

fn frame_trims(pts: i64, block: i64, end_pts: Option<i64>) -> (u64, u64) {
    let block_u64 = block.max(0) as u64;
    let negative = if pts < 0 { (-pts) as u64 } else { 0 };
    let trim_start = negative.min(block_u64);
    let mut trim_end = 0u64;
    if let Some(end) = end_pts {
        if let Some(packet_end) = pts.checked_add(block) {
            if packet_end > end {
                trim_end = (packet_end - end) as u64;
            }
        }
    }
    (trim_start, trim_end)
}

pub(super) fn id3v2_end(reader: &mut BufReader<SourceHandle>, len: Option<u64>) -> Result<u64, CoreError> {
    reader.seek(SeekFrom::Start(0)).map_err(io_corrupt)?;
    let mut header = [0u8; 10];
    if reader.read_exact(&mut header).is_err() {
        return Ok(0);
    }
    if &header[..3] != b"ID3" {
        return Ok(0);
    }
    let size = (u64::from(header[6] & 0x7f) << 21)
        | (u64::from(header[7] & 0x7f) << 14)
        | (u64::from(header[8] & 0x7f) << 7)
        | u64::from(header[9] & 0x7f);
    let footer = if header[5] & 0x10 != 0 { 10 } else { 0 };
    let end = 10u64.saturating_add(size).saturating_add(footer);
    if len.is_some_and(|total| end > total) {
        return Ok(0);
    }
    Ok(end)
}

struct Scanner<'a> {
    reader: &'a mut BufReader<SourceHandle>,
    len: Option<u64>,
    rate: u32,
    channels: usize,
}

impl Scanner<'_> {
    fn read_word(&mut self) -> std::io::Result<Option<u32>> {
        let mut buffer = [0u8; 4];
        match self.reader.read_exact(&mut buffer) {
            Ok(()) => Ok(Some(u32::from_be_bytes(buffer))),
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn advance_one(&mut self, pos: u64) -> Result<u64, CoreError> {
        self.reader.seek_relative(-3).map_err(io_corrupt)?;
        Ok(pos + 1)
    }
}

fn looks_like_id3v1(word: u32, next_pos: u64, len: Option<u64>) -> bool {
    if &word.to_be_bytes()[..3] != b"TAG" {
        return false;
    }
    match len {
        Some(total) => total.saturating_sub(next_pos) <= 128,
        None => true,
    }
}

#[derive(Clone, Copy)]
pub(super) struct Mp3Frame {
    pub(super) offset: u64,
    pub(super) len: u32,
    pub(super) pts: i64,
    pub(super) spf: u16,
    pub(super) clean_start: u64,
    pub(super) clean_dur: u32,
}

pub(super) fn scan_frames(
    reader: &mut BufReader<SourceHandle>,
    len: Option<u64>,
    rate: u32,
    channels: usize,
    start: u64,
    delay: i64,
    end_pts: Option<i64>,
) -> Result<Vec<Mp3Frame>, CoreError> {
    let mut scanner = Scanner {
        reader,
        len,
        rate,
        channels,
    };
    let mut frames = Vec::new();
    let mut pos = start;
    scanner.reader.seek(SeekFrom::Start(pos)).map_err(io_corrupt)?;
    let mut word = scanner.read_word().map_err(io_corrupt)?;
    let mut raw_pts = -delay;
    let mut clean_cursor = 0u64;

    while let Some(current) = word {
        let Some(header) = parse_header(current) else {
            pos = scanner.advance_one(pos)?;
            word = scanner.read_word().map_err(io_corrupt)?;
            continue;
        };
        if header.sample_rate != rate || header.channels != channels {
            pos = scanner.advance_one(pos)?;
            word = scanner.read_word().map_err(io_corrupt)?;
            continue;
        }
        let total = u64::from(header.total_len);
        if scanner.len.is_some_and(|limit| pos.saturating_add(total) > limit) {
            pos = scanner.advance_one(pos)?;
            word = scanner.read_word().map_err(io_corrupt)?;
            continue;
        }
        let next_pos = pos + total;
        if total > 4 {
            scanner.reader.seek_relative((total - 4) as i64).map_err(io_corrupt)?;
        }
        let next_word = scanner.read_word().map_err(io_corrupt)?;
        let accepted = match next_word {
            None => true,
            Some(next) => match parse_header(next) {
                Some(next_header) => similar(&header, &next_header),
                None => looks_like_id3v1(next, next_pos, scanner.len),
            },
        };
        if !accepted {
            scanner
                .reader
                .seek_relative(-((total as i64) + 3))
                .map_err(io_corrupt)?;
            pos += 1;
            word = scanner.read_word().map_err(io_corrupt)?;
            continue;
        }

        let mut skip_frame = false;
        if frames.is_empty() {
            scanner.reader.seek(SeekFrom::Start(pos)).map_err(io_corrupt)?;
            let mut raw = vec![0u8; header.total_len as usize];
            scanner.reader.read_exact(&mut raw).map_err(io_corrupt)?;
            skip_frame = is_metadata_frame(&raw, &header);
            let back_to = next_pos + if next_word.is_some() { 4 } else { 0 };
            scanner.reader.seek(SeekFrom::Start(back_to)).map_err(io_corrupt)?;
        }
        if !skip_frame {
            let (trim_start, trim_end) = frame_trims(raw_pts, i64::from(header.samples), end_pts);
            let block = u64::from(header.samples);
            let clean_dur = block.saturating_sub(trim_start).saturating_sub(trim_end) as u32;
            frames.push(Mp3Frame {
                offset: pos,
                len: header.total_len,
                pts: raw_pts,
                spf: header.samples,
                clean_start: clean_cursor,
                clean_dur,
            });
            clean_cursor = clean_cursor.saturating_add(u64::from(clean_dur));
            raw_pts = raw_pts.saturating_add(i64::from(header.samples));
        }
        pos = next_pos;
        word = next_word;
    }
    Ok(frames)
}
