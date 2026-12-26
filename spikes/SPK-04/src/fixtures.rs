use crate::util::{Result, fail, le_bytes_to_f32s};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub fn find_bash() -> Result<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(from_env) = std::env::var("BASH")
        && !from_env.is_empty()
    {
        candidates.push(PathBuf::from(from_env));
    }
    if let Ok(git) = Command::new("git").args(["--exec-path"]).output()
        && git.status.success()
    {
        let exec = String::from_utf8_lossy(&git.stdout).trim().to_string();
        // <git-root>/mingw64/libexec/git-core -> <git-root>
        let mut root = PathBuf::from(exec);
        for _ in 0..3 {
            root.pop();
        }
        candidates.push(root.join("bin").join("bash.exe"));
        candidates.push(root.join("usr").join("bin").join("bash.exe"));
    }
    if cfg!(windows) {
        for folder in ["ProgramW6432", "ProgramFiles", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(folder) {
                let mut root = PathBuf::from(base);
                if folder == "LOCALAPPDATA" {
                    root.push("Programs");
                }
                candidates.push(root.join("Git/bin/bash.exe"));
            }
        }
    } else if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|dir| dir.join("bash")));
    }
    for candidate in candidates {
        if !candidate.is_file() {
            continue;
        }
        let probe = Command::new(&candidate)
            .args(["-lc", "command -v ffmpeg >/dev/null && echo ok"])
            .output();
        if let Ok(out) = probe
            && out.status.success()
            && String::from_utf8_lossy(&out.stdout).contains("ok")
        {
            return Ok(candidate);
        }
    }
    fail("no Bash with ffmpeg on PATH found (set BASH to the Bash executable)")
}

pub fn run_fixtures(bash: &Path, dir: &Path) -> Result<()> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures.sh")
        .to_string_lossy()
        .replace('\\', "/");
    let out_dir = dir.to_string_lossy().replace('\\', "/");
    let output = Command::new(bash)
        .arg("-lc")
        .arg(
            // Pass paths as positional arguments so spaces survive.
            "exec bash \"$0\" \"$1\"",
        )
        .arg(&script)
        .arg(&out_dir)
        .current_dir(dir)
        .output()?;
    if !output.status.success() {
        return fail(format!(
            "fixtures.sh failed: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(())
}

pub fn ffmpeg_decode_to_f32(path: &Path, channels: u16, rate: u32, out_file: &Path) -> Result<Vec<f32>> {
    ffmpeg_decode_to_f32_decoder(path, channels, rate, out_file, None)
}

/// Decode with ffmpeg; `decoder` selects an input decoder such as `libopus`
/// (`-c:a libopus` before `-i`) when testing Opus against the libopus
/// reference rather than ffmpeg's native Opus decoder.
pub fn ffmpeg_decode_to_f32_decoder(
    path: &Path,
    channels: u16,
    rate: u32,
    out_file: &Path,
    decoder: Option<&str>,
) -> Result<Vec<f32>> {
    let file = std::fs::File::create(out_file)?;
    let mut command = Command::new("ffmpeg");
    command.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"]);
    if let Some(decoder) = decoder {
        command.args(["-c:a", decoder]);
    }
    command.arg("-i").arg(path);
    command.args([
        "-f",
        "f32le",
        "-ac",
        &channels.to_string(),
        "-ar",
        &rate.to_string(),
        "-",
    ]);
    let status = command.stdout(Stdio::from(file)).stderr(Stdio::inherit()).status()?;
    if !status.success() {
        return fail(format!("ffmpeg failed to decode {}", path.display()));
    }
    let bytes = std::fs::read(out_file)?;
    if bytes.len() % 4 != 0 {
        return fail("ffmpeg output is not a whole number of f32 samples");
    }
    Ok(le_bytes_to_f32s(&bytes))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItunSmpb {
    pub reserved: u32,
    pub priming: u32,
    pub padding: u32,
    pub original: u64,
}

fn invalid_tag(message: impl Into<String>) -> Box<dyn std::error::Error + Send + Sync> {
    Box::new(std::io::Error::new(std::io::ErrorKind::InvalidData, message.into()))
}

fn parse_hex_u64(field: &str, name: &str) -> Result<u64> {
    if field.is_empty() || !field.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(invalid_tag(format!("{name} is not a hex field: {field:?}")));
    }
    u64::from_str_radix(field, 16).map_err(|e| invalid_tag(format!("bad hex {name} {field:?}: {e}")))
}

/// Parse the value of an iTunes iTunSMPB tag:
/// ` 00000000 <priming> <padding> <original length> ...`, hex fields.
///
/// Extra fields are ignored; fewer than four fields, non-hex fields, and
/// values outside the checked integer ranges are errors, never panics.
pub fn parse_itunsmpb(text: &str) -> Result<ItunSmpb> {
    let mut fields = text.split_whitespace();
    let reserved_field = fields
        .next()
        .ok_or_else(|| invalid_tag(format!("iTunSMPB has fewer than 4 fields: {text:?}")))?;
    let priming_field = fields
        .next()
        .ok_or_else(|| invalid_tag(format!("iTunSMPB has fewer than 4 fields: {text:?}")))?;
    let padding_field = fields
        .next()
        .ok_or_else(|| invalid_tag(format!("iTunSMPB has fewer than 4 fields: {text:?}")))?;
    let original_field = fields
        .next()
        .ok_or_else(|| invalid_tag(format!("iTunSMPB has fewer than 4 fields: {text:?}")))?;

    let reserved = u32::try_from(parse_hex_u64(reserved_field, "reserved")?)
        .map_err(|_| invalid_tag("iTunSMPB reserved field is out of range"))?;
    let priming = u32::try_from(parse_hex_u64(priming_field, "priming")?)
        .map_err(|_| invalid_tag("iTunSMPB priming out of range"))?;
    let padding = u32::try_from(parse_hex_u64(padding_field, "padding")?)
        .map_err(|_| invalid_tag("iTunSMPB padding out of range"))?;
    let original = parse_hex_u64(original_field, "original")?;
    Ok(ItunSmpb {
        reserved,
        priming,
        padding,
        original,
    })
}

/// Trim decoded AAC samples using the checked iTunSMPB priming and original
/// length. Returns an error for zero/unaligned channel counts, overflow, or
/// bounds beyond the decoded buffer.
pub fn trim_itunsmpb<'a>(samples: &'a [f32], channels: usize, tag: &ItunSmpb) -> Result<&'a [f32]> {
    if channels == 0 {
        return fail("iTunSMPB trim requires at least one channel");
    }
    if !samples.len().is_multiple_of(channels) {
        return fail("iTunSMPB trim input is not frame aligned");
    }
    let start = usize::try_from(tag.priming)
        .ok()
        .and_then(|frames| frames.checked_mul(channels))
        .ok_or_else(|| invalid_tag("iTunSMPB priming overflows sample offset"))?;
    let original = usize::try_from(tag.original)
        .ok()
        .and_then(|frames| frames.checked_mul(channels))
        .ok_or_else(|| invalid_tag("iTunSMPB original length overflows sample count"))?;
    let end = start
        .checked_add(original)
        .ok_or_else(|| invalid_tag("iTunSMPB trim range overflows"))?;
    samples.get(start..end).ok_or_else(|| {
        invalid_tag(format!(
            "iTunSMPB trim range {start}..{end} is outside {} decoded samples",
            samples.len()
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_checked_itunsmpb_fields() {
        let raw = " 00000000 00000400 00000100 0000000000017700 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000";
        let tag = parse_itunsmpb(raw).expect("valid iTunSMPB");
        assert_eq!(
            tag,
            ItunSmpb {
                reserved: 0,
                priming: 1024,
                padding: 256,
                original: 96000,
            }
        );
        for bad in ["", " ", "00000000", "00000000 00000400", "00000000 00000400 00000100"] {
            assert!(parse_itunsmpb(bad).is_err(), "short tag {bad:?} must fail");
        }
        for bad in [
            "zzzzzzzz 00000000 00000000 00000001",
            "100000000 00000000 00000000 00000001",
            "00000000 100000000 00000000 00000001",
            "00000000 00000000 100000000 00000001",
            "00000000 00000000 00000000 10000000000000000",
        ] {
            assert!(parse_itunsmpb(bad).is_err(), "overflow field {bad:?} must fail");
        }
    }

    #[test]
    fn trims_checked_itunsmpb_bounds() {
        let samples: Vec<f32> = (0..20).map(|i| i as f32).collect();
        let tag = ItunSmpb {
            reserved: 0,
            priming: 2,
            padding: 1,
            original: 5,
        };
        let trimmed = trim_itunsmpb(&samples, 2, &tag).expect("valid trim");
        assert_eq!(trimmed, &samples[4..14]);

        assert!(trim_itunsmpb(&samples, 0, &tag).is_err());
        assert!(trim_itunsmpb(&samples[..19], 2, &tag).is_err());
        assert!(
            trim_itunsmpb(
                &samples,
                2,
                &ItunSmpb {
                    original: u64::MAX,
                    ..tag
                }
            )
            .is_err()
        );
        assert!(trim_itunsmpb(&samples, 2, &ItunSmpb { priming: 100, ..tag }).is_err());
    }
}
