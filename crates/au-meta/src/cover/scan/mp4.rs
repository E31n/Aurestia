//! MP4 `moov/udta/meta/ilst/covr` lookup.

use super::{file_len, read_exact_ok, seek_to};
use crate::read::ReadSeek;

fn next_mp4_box(src: &mut dyn ReadSeek, pos: u64, end: u64) -> Option<(u64, [u8; 4], u64, u64)> {
    if pos.checked_add(8)? > end {
        return None;
    }
    if !seek_to(src, pos) {
        return None;
    }
    let mut head = [0u8; 8];
    if !read_exact_ok(src, &mut head) {
        return None;
    }
    let size32 = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
    let ident = [head[4], head[5], head[6], head[7]];
    let (header_len, size) = if size32 == 1 {
        if pos.checked_add(16)? > end {
            return None;
        }
        let mut extended = [0u8; 8];
        if !read_exact_ok(src, &mut extended) {
            return None;
        }
        (16u64, u64::from_be_bytes(extended))
    } else if size32 == 0 {
        (8u64, end.checked_sub(pos)?)
    } else {
        (8u64, u64::from(size32))
    };
    if size < header_len {
        return None;
    }
    let box_end = pos.checked_add(size)?;
    if box_end > end {
        return None;
    }
    let content_start = pos.checked_add(header_len)?;
    if content_start > box_end {
        return None;
    }
    Some((box_end, ident, content_start, box_end))
}

fn ilst_has_covr(src: &mut dyn ReadSeek, start: u64, end: u64) -> bool {
    let mut pos = start;
    for _ in 0..100_000 {
        if pos.checked_add(8).is_none_or(|next| next > end) {
            return false;
        }
        let Some((next, ident, _, _)) = next_mp4_box(src, pos, end) else {
            return false;
        };
        if &ident == b"covr" {
            return true;
        }
        if next <= pos {
            return false;
        }
        pos = next;
    }
    false
}

fn meta_has_cover(src: &mut dyn ReadSeek, start: u64, end: u64) -> bool {
    let mut child_start = start;
    if start.checked_add(4).is_some_and(|next| next <= end) && seek_to(src, start) {
        let mut version = [0u8; 4];
        if read_exact_ok(src, &mut version) && u32::from_be_bytes(version) == 0 {
            child_start = start.saturating_add(4);
        }
    }
    let mut pos = child_start;
    for _ in 0..100_000 {
        if pos.checked_add(8).is_none_or(|next| next > end) {
            return false;
        }
        let Some((next, ident, content_start, content_end)) = next_mp4_box(src, pos, end) else {
            return false;
        };
        if &ident == b"ilst" && ilst_has_covr(src, content_start, content_end) {
            return true;
        }
        if next <= pos {
            return false;
        }
        pos = next;
    }
    false
}

fn udta_has_cover(src: &mut dyn ReadSeek, start: u64, end: u64) -> bool {
    let mut pos = start;
    for _ in 0..100_000 {
        if pos.checked_add(8).is_none_or(|next| next > end) {
            return false;
        }
        let Some((next, ident, content_start, content_end)) = next_mp4_box(src, pos, end) else {
            return false;
        };
        if &ident == b"meta" && meta_has_cover(src, content_start, content_end) {
            return true;
        }
        if next <= pos {
            return false;
        }
        pos = next;
    }
    false
}

fn moov_has_cover(src: &mut dyn ReadSeek, start: u64, end: u64) -> bool {
    let mut pos = start;
    for _ in 0..100_000 {
        if pos.checked_add(8).is_none_or(|next| next > end) {
            return false;
        }
        let Some((next, ident, content_start, content_end)) = next_mp4_box(src, pos, end) else {
            return false;
        };
        if &ident == b"meta" && meta_has_cover(src, content_start, content_end) {
            return true;
        }
        if &ident == b"udta" && udta_has_cover(src, content_start, content_end) {
            return true;
        }
        if next <= pos {
            return false;
        }
        pos = next;
    }
    false
}

pub(super) fn mp4_has_cover(src: &mut dyn ReadSeek) -> bool {
    let Some(length) = file_len(src) else {
        return false;
    };
    let mut pos = 0u64;
    for _ in 0..100_000 {
        if pos.checked_add(8).is_none_or(|next| next > length) {
            return false;
        }
        let Some((next, ident, content_start, content_end)) = next_mp4_box(src, pos, length) else {
            return false;
        };
        if &ident == b"moov" && moov_has_cover(src, content_start, content_end) {
            return true;
        }
        if next <= pos {
            return false;
        }
        pos = next;
    }
    false
}
