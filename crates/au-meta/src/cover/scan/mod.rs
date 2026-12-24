//! Finds out whether a file carries a cover without loading the picture.

mod iff;
mod mp4;
mod ogg;

use std::io::{Read, Seek, SeekFrom};

use lofty::file::FileType;

use crate::read::ReadSeek;

pub(crate) fn has_embedded_cover(src: &mut dyn ReadSeek, file_type: FileType) -> bool {
    match file_type {
        FileType::Mpeg | FileType::Aac => id3v2_in_junk(src),
        FileType::Flac => flac_has_picture(src),
        FileType::Opus | FileType::Vorbis | FileType::Speex => ogg::ogg_has_picture(src),
        FileType::Mp4 => mp4::mp4_has_cover(src),
        FileType::Wav => iff::wav_has_cover(src),
        FileType::Aiff => iff::aiff_has_cover(src),
        _ => false,
    }
}

fn seek_to(src: &mut dyn ReadSeek, position: u64) -> bool {
    src.seek(SeekFrom::Start(position)).is_ok()
}

fn read_exact_ok(src: &mut dyn ReadSeek, buf: &mut [u8]) -> bool {
    src.read_exact(buf).is_ok()
}

fn read_up_to(src: &mut dyn ReadSeek, buf: &mut [u8]) -> usize {
    let mut filled = 0;
    while filled < buf.len() {
        match src.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    filled
}

fn file_len(src: &mut dyn ReadSeek) -> Option<u64> {
    let position = src.stream_position().ok()?;
    let length = src.seek(SeekFrom::End(0)).ok()?;
    src.seek(SeekFrom::Start(position)).ok()?;
    Some(length)
}

fn syncsafe_u32(bytes: &[u8]) -> Option<u32> {
    if bytes.len() != 4 {
        return None;
    }
    let mut value = 0u32;
    for &byte in bytes {
        if byte & 0x80 != 0 {
            return None;
        }
        value = (value << 7) | u32::from(byte);
    }
    Some(value)
}

fn id3v2_total_len(src: &mut dyn ReadSeek, offset: u64) -> Option<u64> {
    if !seek_to(src, offset) {
        return None;
    }
    let mut header = [0u8; 10];
    if !read_exact_ok(src, &mut header) || &header[0..3] != b"ID3" {
        return None;
    }
    let size = syncsafe_u32(&header[6..10])?;
    let mut total = 10u64.checked_add(u64::from(size))?;
    if header[3] == 4 && header[5] & 0x10 != 0 {
        total = total.checked_add(10)?;
    }
    Some(total)
}

fn id3v2_has_picture(src: &mut dyn ReadSeek, offset: u64) -> bool {
    if !seek_to(src, offset) {
        return false;
    }
    let mut header = [0u8; 10];
    if !read_exact_ok(src, &mut header) || &header[0..3] != b"ID3" {
        return false;
    }
    let version = header[3];
    if !(2..=4).contains(&version) {
        return false;
    }
    let flags = header[5];
    let Some(size) = syncsafe_u32(&header[6..10]) else {
        return false;
    };
    let Some(tag_end) = offset.checked_add(10).and_then(|start| start.checked_add(u64::from(size))) else {
        return false;
    };
    let mut pos = offset.saturating_add(10);
    if flags & 0x40 != 0 && version == 4 {
        let mut extra = [0u8; 4];
        if !seek_to(src, pos) || !read_exact_ok(src, &mut extra) {
            return false;
        }
        let Some(extra_size) = syncsafe_u32(&extra) else {
            return false;
        };
        if extra_size < 4 {
            return false;
        }
        let Some(next) = pos.checked_add(u64::from(extra_size)) else {
            return false;
        };
        pos = next;
    } else if flags & 0x40 != 0 && version == 3 {
        let mut extra = [0u8; 4];
        if !seek_to(src, pos) || !read_exact_ok(src, &mut extra) {
            return false;
        }
        let extra_size = u32::from_be_bytes(extra);
        let Some(next) = pos
            .checked_add(4)
            .and_then(|start| start.checked_add(u64::from(extra_size)))
        else {
            return false;
        };
        pos = next;
    }
    let frame_header = if version == 2 { 6u64 } else { 10u64 };
    for _ in 0..8192 {
        let Some(header_end) = pos.checked_add(frame_header) else {
            return false;
        };
        if header_end > tag_end {
            return false;
        }
        if !seek_to(src, pos) {
            return false;
        }
        if version == 2 {
            let mut frame = [0u8; 6];
            if !read_exact_ok(src, &mut frame) {
                return false;
            }
            if frame[0] == 0 || !frame[0..3].iter().all(|byte| byte.is_ascii_alphanumeric()) {
                return false;
            }
            let frame_size = (u32::from(frame[3]) << 16) | (u32::from(frame[4]) << 8) | u32::from(frame[5]);
            if &frame[0..3] == b"PIC" {
                return true;
            }
            let Some(next) = pos
                .checked_add(6)
                .and_then(|start| start.checked_add(u64::from(frame_size)))
            else {
                return false;
            };
            if next <= pos || next > tag_end {
                return false;
            }
            pos = next;
        } else {
            let mut frame = [0u8; 10];
            if !read_exact_ok(src, &mut frame) {
                return false;
            }
            if frame[0] == 0 || !frame[0..4].iter().all(|byte| byte.is_ascii_alphanumeric()) {
                return false;
            }
            let raw_size = [frame[4], frame[5], frame[6], frame[7]];
            let frame_size = if version == 4 {
                if raw_size.iter().all(|byte| *byte & 0x80 == 0) {
                    (u32::from(raw_size[0]) << 21)
                        | (u32::from(raw_size[1]) << 14)
                        | (u32::from(raw_size[2]) << 7)
                        | u32::from(raw_size[3])
                } else {
                    u32::from_be_bytes(raw_size)
                }
            } else {
                u32::from_be_bytes(raw_size)
            };
            if &frame[0..4] == b"APIC" {
                return true;
            }
            let Some(next) = pos
                .checked_add(10)
                .and_then(|start| start.checked_add(u64::from(frame_size)))
            else {
                return false;
            };
            if next <= pos || next > tag_end {
                return false;
            }
            pos = next;
        }
    }
    false
}

fn id3v2_in_junk(src: &mut dyn ReadSeek) -> bool {
    if !seek_to(src, 0) {
        return false;
    }
    let mut buffer = [0u8; 1024];
    let filled = read_up_to(src, &mut buffer);
    let mut index = 0;
    while index + 10 <= filled {
        if &buffer[index..index + 3] == b"ID3"
            && (2..=4).contains(&buffer[index + 3])
            && buffer[index + 6..index + 10]
                .iter()
                .all(|byte| *byte & 0x80 == 0)
            && id3v2_has_picture(src, index as u64)
        {
            return true;
        }
        index += 1;
    }
    false
}

fn flac_has_picture(src: &mut dyn ReadSeek) -> bool {
    let start = match id3v2_total_len(src, 0) {
        Some(total) => {
            if id3v2_has_picture(src, 0) {
                return true;
            }
            total
        }
        None => 0,
    };
    if !seek_to(src, start) {
        return false;
    }
    let mut signature = [0u8; 4];
    if !read_exact_ok(src, &mut signature) || &signature != b"fLaC" {
        return false;
    }
    for _ in 0..100_000 {
        let mut header = [0u8; 4];
        if !read_exact_ok(src, &mut header) {
            return false;
        }
        let last = header[0] & 0x80 != 0;
        let block_type = header[0] & 0x7F;
        let length = (u64::from(header[1]) << 16) | (u64::from(header[2]) << 8) | u64::from(header[3]);
        if block_type == 6 && length > 0 {
            return true;
        }
        let Ok(position) = src.stream_position() else {
            return false;
        };
        let Some(next) = position.checked_add(length) else {
            return false;
        };
        if !seek_to(src, next) {
            return false;
        }
        if last {
            return false;
        }
    }
    false
}
