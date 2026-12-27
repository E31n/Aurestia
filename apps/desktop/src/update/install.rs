//! Stage only the player from the verified distribution. Never replace user data or the standalone relay.
use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, Cursor, Read},
    path::PathBuf,
    process::Command,
};
use tempfile::TempDir;

pub(super) fn platform() -> Option<&'static str> {
    match (env::consts::OS, env::consts::ARCH) {
        ("windows", "x86_64") => Some("windows-x86_64-portable.zip"),
        ("linux", "x86_64") => Some("linux-x86_64.tar.gz"),
        ("macos", "aarch64") => Some("macos-arm64.tar.gz"),
        ("macos", "x86_64") => Some("macos-x86_64.tar.gz"),
        _ => None,
    }
}

fn target() -> io::Result<PathBuf> {
    let exe = env::current_exe()?;
    #[cfg(target_os = "macos")]
    {
        if !exe.ends_with("Aurestia.app/Contents/MacOS/aurestia-desktop") {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let bundle = exe.ancestors().nth(3).ok_or(io::ErrorKind::InvalidInput)?;
        if ["config", "cache", "logs", "data", "aurestia-portable"]
            .iter()
            .any(|file| exe.with_file_name(file).exists())
        {
            return Err(io::ErrorKind::Unsupported.into());
        }
        Ok(bundle.to_path_buf())
    }
    #[cfg(not(target_os = "macos"))]
    Ok(exe)
}

pub(super) fn supported() -> bool {
    !cfg!(debug_assertions)
        && target().is_ok_and(|path| {
            let marker = if cfg!(target_os = "macos") {
                path.join("Contents/Resources/aurestia.updates")
            } else {
                path.with_file_name("aurestia.updates")
            };
            marker.is_file() && !path.starts_with("/usr") && !path.starts_with("/nix")
        })
}

pub(super) struct Staged {
    pub version: String,
    folder: TempDir,
    exe: PathBuf,
}

const LIMIT: u64 = 512 * 1024 * 1024;
#[cfg(not(target_os = "macos"))]
fn copy(reader: impl Read, path: &std::path::Path) -> io::Result<()> {
    let mut file = fs::File::create_new(path)?;
    let size = io::copy(&mut reader.take(LIMIT + 1), &mut file)?;
    if size == 0 || size > LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    file.sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

pub(super) fn stage(bytes: Vec<u8>, version: String) -> io::Result<Staged> {
    let dest = target()?;
    let folder = tempfile::Builder::new()
        .prefix(".aurestia-")
        .tempdir_in(dest.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    let exe = folder.path().join(dest.file_name().ok_or(io::ErrorKind::InvalidInput)?);
    #[cfg(windows)]
    {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
        let player = archive.by_name("aurestia/aurestia-desktop.exe")?;
        copy(player, &exe)?;
    }
    #[cfg(unix)]
    {
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(Cursor::new(bytes)).take(LIMIT * 2));
        for entry in archive.entries()? {
            let mut entry = entry?;
            #[cfg(target_os = "macos")]
            if entry.path()?.starts_with("aurestia/Aurestia.app") {
                if !entry.header().entry_type().is_dir() && !entry.header().entry_type().is_file() {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                if !entry.unpack_in(folder.path())? {
                    return Err(io::ErrorKind::InvalidData.into());
                }
            }
            #[cfg(not(target_os = "macos"))]
            if entry.path()?.as_ref() == std::path::Path::new("aurestia/aurestia-desktop") {
                copy(&mut entry, &exe)?;
                break;
            }
        }
        #[cfg(target_os = "macos")]
        {
            let staged = folder.path().join("aurestia/Aurestia.app");
            if !staged.join("Contents/MacOS/aurestia-desktop").is_file()
                || !staged.join("Contents/Info.plist").is_file()
            {
                return Err(io::ErrorKind::InvalidData.into());
            }
            fs::rename(staged, &exe)?;
        }
    }
    if !exe.exists() {
        return Err(io::ErrorKind::NotFound.into());
    }
    Ok(Staged { folder, exe, version })
}

impl Staged {
    pub fn apply(self, restart: bool, args: Vec<OsString>) -> io::Result<()> {
        let executable = env::current_exe()?;
        #[cfg(not(target_os = "macos"))]
        self_replace::self_replace(&self.exe)?;
        #[cfg(target_os = "macos")]
        {
            let dest = target()?;
            let backup = self.folder.path().join("previous.app");
            fs::rename(&dest, &backup)?;
            if let Err(err) = fs::rename(&self.exe, &dest) {
                if fs::rename(&backup, &dest).is_err() {
                    let _ = self.folder.keep();
                }
                return Err(err);
            }
        }
        drop(self.folder);
        if restart {
            Command::new(executable).args(args).spawn()?;
        }
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn staging_only_extracts_the_player_and_drops_cancelled_files() -> io::Result<()> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in [
            "aurestia/aurestia-desktop.exe",
            "aurestia/aurestia-relay.exe",
            "aurestia/config",
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())?;
            zip.write_all(name.as_bytes())?;
        }
        let package = zip.finish()?.into_inner();
        let staged = stage(package, "0.2.0".into())?;
        let path = staged.exe.clone();
        assert_eq!(fs::read_to_string(&path)?, "aurestia/aurestia-desktop.exe");
        assert_eq!(fs::read_dir(staged.folder.path())?.count(), 1);
        drop(staged);
        assert!(!path.exists());
        assert!(stage(vec![0; 32], "0.2.0".into()).is_err());
        Ok(())
    }
}
