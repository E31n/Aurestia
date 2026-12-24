//! Ogg Vorbis, Opus and Speex comment headers.

use std::io::{Seek, SeekFrom};

use super::{read_exact_ok, seek_to};
use crate::read::ReadSeek;

const NEEDLES: [&[u8]; 2] = [b"metadata_block_picture=", b"coverart="];

struct PictureNeedle {
    progress: [usize; 2],
}

impl PictureNeedle {
    fn new() -> Self {
        Self { progress: [0; 2] }
    }

    fn feed(&mut self, bytes: &[u8]) -> bool {
        for &byte in bytes {
            let lower = byte.to_ascii_lowercase();
            for (index, pattern) in NEEDLES.iter().enumerate() {
                let progress = &mut self.progress[index];
                if *progress < pattern.len() && lower == pattern[*progress] {
                    *progress += 1;
                    if *progress == pattern.len() {
                        return true;
                    }
                } else if lower == pattern[0] {
                    *progress = 1;
                } else {
                    *progress = 0;
                }
            }
        }
        false
    }
}

pub(super) fn ogg_has_picture(src: &mut dyn ReadSeek) -> bool {
    if !seek_to(src, 0) {
        return false;
    }
    let mut packet = 0u32;
    let mut needle = PictureNeedle::new();
    for _ in 0..1_000_000 {
        let mut page = [0u8; 27];
        if !read_exact_ok(src, &mut page) || &page[0..4] != b"OggS" {
            return false;
        }
        let segments = usize::from(page[26]);
        let mut table = [0u8; 255];
        if !read_exact_ok(src, &mut table[..segments]) {
            return false;
        }
        for &segment in &table[..segments] {
            let length = usize::from(segment);
            match packet {
                0 => {
                    if length > 0 && src.seek(SeekFrom::Current(i64::from(segment))).is_err() {
                        return false;
                    }
                }
                1 => {
                    if length > 0 {
                        let mut chunk = [0u8; 255];
                        if !read_exact_ok(src, &mut chunk[..length]) {
                            return false;
                        }
                        if needle.feed(&chunk[..length]) {
                            return true;
                        }
                    }
                }
                _ => return false,
            }
            if segment < 255 {
                packet += 1;
                if packet > 1 {
                    return false;
                }
            }
        }
    }
    false
}
