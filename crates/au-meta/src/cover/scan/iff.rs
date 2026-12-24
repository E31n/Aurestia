//! RIFF/WAVE and IFF/AIFF chunks that carry an ID3v2 tag.

use super::{file_len, id3v2_has_picture, read_exact_ok, seek_to};
use crate::read::ReadSeek;

pub(super) fn wav_has_cover(src: &mut dyn ReadSeek) -> bool {
    iff_has_id3(src, *b"RIFF", false, false)
}

pub(super) fn aiff_has_cover(src: &mut dyn ReadSeek) -> bool {
    iff_has_id3(src, *b"FORM", true, true)
}

fn iff_has_id3(src: &mut dyn ReadSeek, magic: [u8; 4], big_endian: bool, aiff: bool) -> bool {
    let Some(length) = file_len(src) else {
        return false;
    };
    if !seek_to(src, 0) {
        return false;
    }
    let mut header = [0u8; 12];
    if !read_exact_ok(src, &mut header) || &header[0..4] != magic.as_slice() {
        return false;
    }
    let form = &header[8..12];
    let form_ok = if aiff {
        form.starts_with(b"AIFF") || form.starts_with(b"AIFC")
    } else {
        form.starts_with(b"WAVE")
    };
    if !form_ok {
        return false;
    }
    let mut pos = 12u64;
    for _ in 0..100_000 {
        if pos.checked_add(8).is_none_or(|next| next > length) {
            return false;
        }
        if !seek_to(src, pos) {
            return false;
        }
        let mut chunk = [0u8; 8];
        if !read_exact_ok(src, &mut chunk) {
            return false;
        }
        let size_bytes = [chunk[4], chunk[5], chunk[6], chunk[7]];
        let size = u64::from(if big_endian {
            u32::from_be_bytes(size_bytes)
        } else {
            u32::from_le_bytes(size_bytes)
        });
        let Some(content_start) = pos.checked_add(8) else {
            return false;
        };
        let Some(content_end) = content_start.checked_add(size) else {
            return false;
        };
        if content_end > length {
            return false;
        }
        if (&chunk[0..4] == b"ID3 " || &chunk[0..4] == b"id3 ") && id3v2_has_picture(src, content_start) {
            return true;
        }
        let Some(next) = content_end.checked_add(size & 1) else {
            return false;
        };
        if next <= pos {
            return false;
        }
        pos = next;
    }
    false
}
