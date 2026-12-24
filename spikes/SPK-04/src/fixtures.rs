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
    for candidate in [
        r"C:\Program Files\Git\bin\bash.exe",
        r"C:\Program Files\Git\usr\bin\bash.exe",
        r"E:\Git\bin\bash.exe",
        r"E:\Git\usr\bin\bash.exe",
    ] {
        candidates.push(PathBuf::from(candidate));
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
    fail("no Git Bash with ffmpeg on PATH found (set BASH to bash.exe)")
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
    let file = std::fs::File::create(out_file)?;
    let status = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i"])
        .arg(path)
        .args([
            "-f",
            "f32le",
            "-ac",
            &channels.to_string(),
            "-ar",
            &rate.to_string(),
            "-",
        ])
        .stdout(Stdio::from(file))
        .stderr(Stdio::inherit())
        .status()?;
    if !status.success() {
        return fail(format!("ffmpeg failed to decode {}", path.display()));
    }
    let bytes = std::fs::read(out_file)?;
    if bytes.len() % 4 != 0 {
        return fail("ffmpeg output is not a whole number of f32 samples");
    }
    Ok(le_bytes_to_f32s(&bytes))
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ItunSmpb {
    pub priming: u32,
    pub padding: u32,
    pub original: u64,
}

/// Parse the value of an iTunes iTunSMPB tag:
/// ` 00000000 <priming> <padding> <original length> ...`, hex fields.
pub fn parse_itunsmpb(text: &str) -> Result<ItunSmpb> {
    let fields: Vec<&str> = text.split_whitespace().collect();
    if fields.len() < 4 {
        return fail(format!("iTunSMPB has fewer than 4 fields: {:?}", text));
    }
    let hex = |s: &str| -> Result<u64> {
        u64::from_str_radix(s, 16).map_err(|e| {
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("bad hex field {s:?}: {e}"),
            )) as Box<dyn std::error::Error + Send + Sync>
        })
    };
    let priming = u32::try_from(hex(fields[1])?)
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "priming out of range"))?;
    let padding = u32::try_from(hex(fields[2])?)
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "padding out of range"))?;
    let original = hex(fields[3])?;
    Ok(ItunSmpb {
        priming,
        padding,
        original,
    })
}
