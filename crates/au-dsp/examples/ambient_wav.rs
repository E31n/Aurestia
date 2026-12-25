//! Write one twenty-second, stereo PCM audition per sound.
//! Run with `cargo run --example ambient_wav -- <folder>`.

use std::env;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;

use au_contracts::audio::{AmbientLayer, DspSettings};
use au_dsp::ambient::{AmbientMixer, SOUNDS};
use au_dsp::chain::{Block, Node};

const RATE: u32 = 48_000;
const SECONDS: u32 = 20;

fn write_wav(mut out: impl Write, sound: &str) -> io::Result<()> {
    let bytes = RATE * SECONDS * 4;
    out.write_all(b"RIFF")?;
    out.write_all(&(bytes + 36).to_le_bytes())?;
    out.write_all(b"WAVEfmt ")?;
    out.write_all(&16_u32.to_le_bytes())?;
    out.write_all(&1_u16.to_le_bytes())?; // PCM
    out.write_all(&2_u16.to_le_bytes())?;
    out.write_all(&RATE.to_le_bytes())?;
    out.write_all(&(RATE * 4).to_le_bytes())?;
    out.write_all(&4_u16.to_le_bytes())?;
    out.write_all(&16_u16.to_le_bytes())?;
    out.write_all(b"data")?;
    out.write_all(&bytes.to_le_bytes())?;

    let mut mixer = AmbientMixer::new();
    mixer.configure(&DspSettings::default(), RATE, 2);
    mixer.set_layers(&[AmbientLayer {
        sound: sound.into(),
        volume: 1.0,
    }]);
    let mut samples = [0.0; 960];
    for block in 0..SECONDS * 100 {
        if block == SECONDS * 100 - 30 {
            mixer.set_layers(&[]);
        }
        samples.fill(0.0);
        mixer.process(Block {
            samples: &mut samples,
            channels: 2,
            sample_rate: RATE,
        });
        for sample in samples {
            let pcm = (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16;
            out.write_all(&pcm.to_le_bytes())?;
        }
    }
    out.flush()
}

fn main() -> io::Result<()> {
    let folder = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "usage: ambient_wav <folder>"))?;
    fs::create_dir_all(&folder)?;
    for sound in SOUNDS {
        let file = File::create(folder.join(format!("{sound}.wav")))?;
        write_wav(BufWriter::new(file), sound)?;
    }
    Ok(())
}
