//! The first launch and arguments forwarded from later launches use the same parser.

use std::ffi::OsString;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::path::PathBuf;

use au_contracts::error::{CoreError, ErrorCode};
use au_platform::paths::Paths;
use tracing::Level;

pub struct Options {
    portable: bool,
    directory: Option<PathBuf>,
    pub level: Level,
    pub files: Vec<PathBuf>,
}

impl Options {
    /// Two copies may run beside each other when each has a folder of its own.
    pub fn instance(paths: &Paths) -> String {
        // Use the resolved profile, including marker-based portable mode. The
        // path must have the same spelling before and after first-run setup.
        let mut hasher = DefaultHasher::new();
        paths.data.hash(&mut hasher);
        format!("aurestia-{:x}", hasher.finish())
    }

    pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Self, CoreError> {
        let mut options = Self {
            portable: false,
            directory: None,
            level: Level::INFO,
            files: Vec::new(),
        };
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--portable") => options.portable = true,
                Some("--data-dir") => {
                    let path = args.next().filter(|p| !p.is_empty()).ok_or_else(invalid)?;
                    options.directory = Some(path.into());
                }
                Some("--log") => {
                    options.level = args.next().and_then(|s| s.to_str()?.parse().ok()).ok_or_else(invalid)?;
                }
                Some("--") => {
                    options.files.extend(args.map(PathBuf::from));
                    break;
                }
                Some(flag) if flag.starts_with('-') => return Err(invalid()),
                _ => options.files.push(arg.into()),
            }
        }
        Ok(options)
    }

    pub fn paths(&self) -> Result<Paths, CoreError> {
        if let Some(path) = &self.directory {
            let root = std::path::absolute(path).map_err(|_| invalid())?;
            return Ok(Paths::portable(&root));
        }
        if self.portable {
            let exe = std::env::current_exe().map_err(|_| invalid())?;
            return Ok(Paths::portable(exe.parent().ok_or_else(invalid)?));
        }
        Paths::system()
    }
}

fn invalid() -> CoreError {
    CoreError::new(
        ErrorCode::InvalidInput,
        "invalid desktop arguments or profile directory",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_files_are_not_forwarded_into_the_system_profile() {
        let portable = Options::parse(["--portable".into()]).unwrap();
        let exe = std::env::current_exe().unwrap();
        let explicit = Options::parse(["--data-dir".into(), exe.parent().unwrap().as_os_str().to_owned()]).unwrap();
        let instance = |o: Options| Options::instance(&o.paths().unwrap());
        assert_eq!(instance(portable), instance(explicit));

        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("aurestia.exe");
        let launch = || Options::instance(&Paths::for_program(&program).unwrap());
        let installed = launch();
        std::fs::write(dir.path().join(au_platform::paths::PORTABLE_MARKER), []).unwrap();
        let first = launch();
        assert_ne!(installed, first);
        std::fs::create_dir(dir.path().join("data")).unwrap();
        assert_eq!(first, launch());
        assert_eq!(first, Options::instance(&Paths::portable(dir.path())));
    }

    #[test]
    fn forwarded_arguments_keep_only_music_files() {
        let args = [
            "--portable",
            "--data-dir",
            "My profile",
            "--log",
            "debug",
            "one.wav",
            "--",
            "-two.wav",
        ];
        let options = Options::parse(args.map(OsString::from)).expect("valid arguments");
        assert_eq!(options.files, [PathBuf::from("one.wav"), PathBuf::from("-two.wav")]);
        assert_eq!(options.level, Level::DEBUG);
        let root = std::path::absolute("My profile").expect("absolute profile path");
        assert_eq!(options.paths().expect("profile"), Paths::portable(&root));
        assert!(Options::parse([OsString::from("--data-dir")]).is_err());
    }
}
