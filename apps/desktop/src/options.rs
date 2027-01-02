//! Parse startup options locally. Only file requests go to a running player.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use au_contracts::error::{CoreError, ErrorCode};
use au_platform::instance::{InstanceGuard, single_instance_with_args};
use au_platform::paths::location::Location;
use au_platform::paths::{PORTABLE_MARKER, Paths};
use tracing::Level;

pub struct Options {
    portable: bool,
    directory: Option<PathBuf>,
    pub level: Level,
    pub files: Vec<PathBuf>,
}

/// The folders of this run.
pub struct Profile {
    pub paths: Paths,
    /// How to move them. A portable copy and a folder from the command line stay where they are.
    pub location: Option<Location>,
    /// Why a move did not work.
    pub problem: Option<String>,
}

impl Options {
    /// A profile is chosen only by the account's first player. Later launches only open files.
    pub fn start(
        &self,
        name: &str,
        on_open: impl Fn(Vec<PathBuf>) + Send + 'static,
    ) -> Result<Option<(InstanceGuard, Profile)>, CoreError> {
        // Resolve against the launching process's directory, even if a file is missing.
        let files = self
            .files
            .iter()
            .map(|file| std::path::absolute(file).map(PathBuf::into_os_string))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| invalid())?;
        let Some(guard) = single_instance_with_args(name, &files, move |args| {
            on_open(args.into_iter().map(PathBuf::from).collect());
        })?
        else {
            return Ok(None);
        };
        // No other player has the files open now, so they can move.
        Ok(Some((guard, self.profile()?)))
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

    pub fn restart_args(&self) -> Vec<OsString> {
        // Forward the profile only. Replaying file arguments would replace the saved queue.
        if let Some(directory) = &self.directory {
            vec!["--data-dir".into(), directory.as_os_str().to_owned()]
        } else if self.portable {
            vec!["--portable".into()]
        } else {
            Vec::new()
        }
    }

    fn profile(&self) -> Result<Profile, CoreError> {
        let exe = std::env::current_exe();
        if let Some(paths) = self.paths_for(exe.as_deref().ok().and_then(Path::parent))? {
            return Ok(Profile {
                paths,
                location: None,
                problem: None,
            });
        }
        let location = Location::system()?;
        let (paths, problem) = location.settle()?;
        Ok(Profile {
            paths,
            location: Some(location),
            problem,
        })
    }

    /// The folders of a portable copy or from the command line. Nothing for an installed app.
    fn paths_for(&self, exe_dir: Option<&Path>) -> Result<Option<Paths>, CoreError> {
        if let Some(path) = &self.directory {
            let root = std::path::absolute(path).map_err(|_| invalid())?;
            return Ok(Some(Paths::portable(&root)));
        }
        if self.portable {
            return Ok(Some(Paths::portable(exe_dir.ok_or_else(invalid)?)));
        }
        let marked = |dir: &&Path| {
            ["portable.txt", PORTABLE_MARKER]
                .iter()
                .any(|name| dir.join(name).is_file())
        };
        Ok(exe_dir.filter(marked).map(Paths::portable))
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
    fn restart_preserves_profile_not_open_files() -> Result<(), au_contracts::error::CoreError> {
        let options = super::Options::parse(["--data-dir", "work profile", "song.flac"].map(Into::into))?;
        assert_eq!(options.restart_args(), ["--data-dir", "work profile"]);
        assert_eq!(
            super::Options::parse(["--portable".into()])?.restart_args(),
            ["--portable"]
        );
        Ok(())
    }

    #[test]
    fn portable_marker_and_explicit_profile_selection() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let default = Options::parse([]).unwrap();
        assert_eq!(default.paths_for(Some(root)).unwrap(), None);
        let forced = Options::parse(["--portable".into()]).unwrap();
        assert_eq!(forced.paths_for(Some(root)).unwrap(), Some(Paths::portable(root)));

        std::fs::write(root.join("portable.txt"), "").unwrap();
        assert_eq!(default.paths_for(Some(root)).unwrap(), Some(Paths::portable(root)));
        let other = root.join("other");
        let custom = Options::parse(["--data-dir".into(), other.clone().into()]).unwrap();
        assert_eq!(custom.paths_for(Some(root)).unwrap(), Some(Paths::portable(&other)));
    }

    #[test]
    fn installed_and_portable_launches_share_a_player() {
        use std::sync::mpsc;
        use std::time::Duration;

        // Never contact an actual running desktop from this test.
        let name = format!("aurestia-desktop-test-{}", std::process::id());
        let (send, receive) = mpsc::channel();
        let first = Options::parse([])
            .unwrap()
            .start(&name, move |files| send.send(files).unwrap())
            .unwrap()
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("Other profile");
        let launch = |args: Vec<OsString>| {
            let options = Options::parse(args).unwrap();
            let result = options.start(&name, |_| {}).unwrap();
            assert!(result.is_none());
            receive.recv_timeout(Duration::from_secs(2)).unwrap()
        };
        assert!(launch(vec!["--portable".into()]).is_empty());
        let files = launch(vec![
            "--data-dir".into(),
            other.clone().into_os_string(),
            "--log".into(),
            "debug".into(),
            "one song.wav".into(),
            "--".into(),
            "-two.wav".into(),
        ]);
        assert_eq!(
            files,
            ["one song.wav", "-two.wav"].map(|path| std::path::absolute(path).unwrap())
        );
        assert!(!other.exists());
        drop(first);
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
        assert_eq!(options.paths_for(None).expect("profile"), Some(Paths::portable(&root)));
        assert!(Options::parse([OsString::from("--data-dir")]).is_err());
    }
}
