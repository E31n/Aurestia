//! Seekable snapshots for tag readers and decoders in dedicated workers.
//!
//! A JS File cannot cross Rust threads. Keep the snapshot in this worker's JS realm and give
//! synchronous readers only an integer key. Neither the file nor a whole song enters Wasm memory.

use std::io::{self, Read, Seek, SeekFrom};

use au_contracts::error::CoreError;
use js_sys::Uint8Array;
use wasm_bindgen::prelude::*;
use web_sys::File;

use super::browser_error;

#[wasm_bindgen(inline_js = r#"
const opened = new Map();
let next = 0;
export function retain(file) {
    const reader = new FileReaderSync();
    const key = ++next;
    opened.set(key, {reader, file});
    return key;
}
export function release(key) { opened.delete(key); }
export function chunk(key, start, length) {
    const {reader, file} = opened.get(key);
    return new Uint8Array(reader.readAsArrayBuffer(file.slice(start, start + length)));
}
"#)]
extern "C" {
    #[wasm_bindgen(catch)]
    fn retain(file: &File) -> Result<u32, JsValue>;
    fn release(key: u32);
    #[wasm_bindgen(catch)]
    fn chunk(key: u32, start: f64, length: u32) -> Result<Uint8Array, JsValue>;
}

pub struct WorkerFile {
    key: u32,
    size: u64,
    at: u64,
}

impl WorkerFile {
    pub fn new(file: &File) -> Result<Self, CoreError> {
        Ok(Self {
            key: retain(file).map_err(browser_error)?,
            size: file.size() as u64,
            at: 0,
        })
    }

    pub fn size(&self) -> u64 {
        self.size
    }
}

impl Drop for WorkerFile {
    fn drop(&mut self) {
        release(self.key);
    }
}

impl Read for WorkerFile {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = self.size.saturating_sub(self.at).min(out.len() as u64).min(256 * 1024);
        if n == 0 {
            return Ok(0);
        }
        let part = chunk(self.key, self.at as f64, n as u32).map_err(|error| io::Error::other(browser_error(error)))?;
        let n = part.length() as usize;
        part.copy_to(&mut out[..n]);
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for WorkerFile {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(delta) => self.at.checked_add_signed(delta),
            SeekFrom::End(delta) => self.size.checked_add_signed(delta),
        }
        .ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}
