//! Where the user wants the app to keep its files. A small record in the usual settings folder names the place. Files are
//! moved while the app starts, before anything has opened them, and a move that was cut off goes on at the next start.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::time::{Duration, Instant};

use au_contracts::error::{CoreError, ErrorCode};
use serde::{Deserialize, Serialize};

use super::Paths;

const RECORD: &str = "location.json";
/// The folder that is made inside the one the user picks.
const NAME: &str = "Aurestia";
const DATABASE: &str = "data/aurestia.db";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Place {
    /// Where the system expects the files of an app.
    #[default]
    Usual,
    Folder(PathBuf),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Record {
    at: Place,
    /// Where the files go at the next start.
    next: Option<Place>,
    /// The next place has files of Aurestia already, which are used as they are.
    adopt: bool,
    /// Where the files were. What is still there has been copied and can go.
    left: Option<Place>,
}

/// Why a folder cannot be taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The files are there already.
    Same,
    /// One of the two places lies inside the other.
    Inside,
    /// Files of another Aurestia are there.
    Taken,
    NotWritable,
}

/// A folder that can be taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub place: Place,
    pub folder: PathBuf,
    /// It has the files of an earlier Aurestia, which will be used.
    pub adopt: bool,
}

/// The place of the files and the way to change it.
#[derive(Clone, Debug)]
pub struct Location {
    usual: Paths,
}

impl Location {
    pub fn system() -> Result<Self, CoreError> {
        Ok(Self {
            usual: Paths::platform_defaults()?,
        })
    }

    /// For tests: with other folders than the real ones.
    pub fn with_usual(usual: Paths) -> Self {
        Self { usual }
    }

    fn file(&self) -> PathBuf {
        self.usual.config.join(RECORD)
    }

    fn record(&self) -> Result<Record, CoreError> {
        match fs::read(self.file()) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| self.broken()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Record::default()),
            Err(_) => Err(self.broken()),
        }
    }

    // Never guess: an empty library in the usual folder would look as if everything was lost.
    fn broken(&self) -> CoreError {
        CoreError::new(
            ErrorCode::Corrupt,
            format!("cannot read where the data folder is: {}", self.file().display()),
        )
    }

    fn save(&self, record: &Record) -> io::Result<()> {
        fs::create_dir_all(&self.usual.config)?;
        let new = self.usual.config.join("location.json.new");
        fs::write(&new, serde_json::to_vec_pretty(record).map_err(io::Error::other)?)?;
        fs::rename(new, self.file())
    }

    fn paths_of(&self, place: &Place) -> Paths {
        match place {
            Place::Usual => self.usual.clone(),
            Place::Folder(folder) => Paths::portable(folder),
        }
    }

    /// The folder to show for a place.
    pub fn folder_of(&self, place: &Place) -> PathBuf {
        match place {
            // Linux has a folder of its own for each kind of file, and the one for the data says most.
            Place::Usual => match self.usual.data.parent() {
                Some(parent) if self.usual.data.ends_with("data") => parent.to_owned(),
                _ => self.usual.data.clone(),
            },
            Place::Folder(folder) => folder.clone(),
        }
    }

    pub fn current(&self) -> Result<Place, CoreError> {
        Ok(self.record()?.at)
    }

    pub fn paths(&self) -> Result<Paths, CoreError> {
        Ok(self.paths_of(&self.current()?))
    }

    /// Whether the user has ever decided about it.
    pub fn decided(&self) -> bool {
        self.file().is_file()
    }

    /// Looks at a folder that the user has picked. `fresh` is an app without a library yet, which may take over what an
    /// earlier one has left there.
    pub fn check(&self, picked: &Path, fresh: bool) -> Result<Offer, Refusal> {
        let picked = std::path::absolute(picked).map_err(|_| Refusal::NotWritable)?;
        let named = picked.file_name().is_some_and(|name| name.eq_ignore_ascii_case(NAME));
        let folder = if named || picked.join(DATABASE).is_file() {
            picked
        } else {
            picked.join(NAME)
        };
        let place = if folder == self.folder_of(&Place::Usual) {
            Place::Usual
        } else {
            Place::Folder(folder.clone())
        };
        self.offer(place, folder, fresh)
    }

    /// Looks at the folder where the system expects the files.
    pub fn check_usual(&self) -> Result<Offer, Refusal> {
        self.offer(Place::Usual, self.folder_of(&Place::Usual), false)
    }

    fn offer(&self, place: Place, folder: PathBuf, fresh: bool) -> Result<Offer, Refusal> {
        let now = self.current().map_err(|_| Refusal::NotWritable)?;
        if now == place {
            return Err(Refusal::Same);
        }
        let (from, to) = (self.paths_of(&now), self.paths_of(&place));
        for old in parts(&from) {
            for new in parts(&to) {
                if old.starts_with(new) || new.starts_with(old) {
                    return Err(Refusal::Inside);
                }
            }
        }
        let library = to.data.join("aurestia.db").is_file();
        let occupied = parts(&to).into_iter().any(|dir| !is_empty(dir));
        if occupied && !(library && fresh) {
            return Err(Refusal::Taken);
        }
        let probe = || -> io::Result<()> {
            fs::create_dir_all(&folder)?;
            let file = folder.join(".aurestia-probe");
            fs::write(&file, b"")?;
            fs::remove_file(file)
        };
        probe().map_err(|_| Refusal::NotWritable)?;
        Ok(Offer {
            place,
            folder,
            adopt: library,
        })
    }

    /// The files move at the next start.
    pub fn plan(&self, offer: &Offer) -> Result<(), CoreError> {
        let record = Record {
            next: Some(offer.place.clone()),
            adopt: offer.adopt,
            ..self.record()?
        };
        self.save(&record)
            .map_err(|_| CoreError::new(ErrorCode::Internal, "cannot keep the choice of the data folder"))
    }

    /// Does what was planned and says where the files are now. Nothing may have opened them yet. A move that fails
    /// leaves everything where it was, and its reason comes back as well.
    pub fn settle(&self) -> Result<(Paths, Option<String>), CoreError> {
        let mut record = self.record()?;
        let mut problem = None;
        if let Some(next) = record.next.take() {
            let (from, to) = (self.paths_of(&record.at), self.paths_of(&next));
            let adopt = std::mem::take(&mut record.adopt);
            let before = record.clone();
            let moved = if adopt {
                Ok(())
            } else {
                released(&from.data.join("aurestia.db")).and_then(|()| transfer(&from, &to))
            };
            let result = moved.and_then(|()| {
                let old = std::mem::replace(&mut record.at, next);
                // Nothing was copied from a place that was left for an older library.
                record.left = (!adopt).then_some(old);
                self.save(&record)
            });
            if let Err(error) = result {
                if !adopt {
                    undo(&from, &to);
                }
                record = before;
                problem = Some(error.to_string());
                let _ = self.save(&record);
            }
        }
        if let Some(left) = &record.left
            && *left != record.at
            && clear(&self.paths_of(left), &self.folder_of(left), left).is_ok()
        {
            record.left = None;
            let _ = self.save(&record);
        }
        if let Place::Folder(folder) = &record.at
            && !folder.is_dir()
        {
            return Err(CoreError::new(
                ErrorCode::NotFound,
                format!(
                    "The data folder of Aurestia cannot be found:\n{}\n\nConnect the drive and start Aurestia again. To \
                     start with an empty library instead, delete this file:\n{}",
                    folder.display(),
                    self.file().display()
                ),
            ));
        }
        Ok((self.paths_of(&record.at), problem))
    }

    /// Bytes that a move has to copy.
    pub fn size(&self) -> u64 {
        fn walk(dir: &Path) -> u64 {
            let Ok(entries) = fs::read_dir(dir) else { return 0 };
            entries
                .filter_map(Result::ok)
                .map(|entry| match entry.metadata() {
                    Ok(meta) if meta.is_dir() => walk(&entry.path()),
                    Ok(meta) => meta.len(),
                    Err(_) => 0,
                })
                .sum()
        }
        self.paths()
            .map_or(0, |paths| parts(&paths).into_iter().map(|dir| walk(dir)).sum())
    }
}

/// The logs stay behind: the next start writes new ones.
fn parts(paths: &Paths) -> [&PathBuf; 3] {
    [&paths.data, &paths.cache, &paths.config]
}

/// The record lies in the usual settings folder and stays there.
fn is_record(entry: &fs::DirEntry) -> bool {
    entry.file_name().to_string_lossy().starts_with(RECORD)
}

fn is_empty(dir: &Path) -> bool {
    fs::read_dir(dir).map_or(true, |entries| entries.flatten().all(|entry| is_record(&entry)))
}

/// A folder under this name is not complete yet.
fn unfinished(dir: &Path) -> PathBuf {
    let mut name = dir.file_name().unwrap_or_default().to_owned();
    name.push(".moving");
    dir.with_file_name(name)
}

/// Waits until the app that has asked for the move has let go of its library. It ends right after it has started this one.
fn released(file: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            match fs::OpenOptions::new().read(true).share_mode(0).open(file) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    if Instant::now() > until {
                        return Err(error);
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                _ => return Ok(()),
            }
        }
    }
    // Elsewhere an open file neither stops a move nor suffers from it.
    #[cfg(not(windows))]
    {
        let _ = file;
        Ok(())
    }
}

/// Either renames a folder, which [`undo`] can take back, or copies it and leaves the old one alone.
fn transfer(from: &Paths, to: &Paths) -> io::Result<()> {
    for (old, new) in parts(from).into_iter().zip(parts(to)) {
        let part = unfinished(new);
        if part.exists() {
            fs::remove_dir_all(&part)?;
        }
        if !old.is_dir() {
            continue;
        }
        if *old != from.config && rename(old, new).is_ok() {
            continue;
        }
        copy(old, &part)?;
        // The usual settings folder is there already, since the record lies in it.
        if new.is_dir() {
            for entry in fs::read_dir(&part)? {
                let entry = entry?;
                let place = new.join(entry.file_name());
                if place.is_dir() {
                    fs::remove_dir_all(&place)?;
                }
                fs::rename(entry.path(), place)?;
            }
            fs::remove_dir(&part)?;
        } else if new.exists() {
            return Err(io::ErrorKind::AlreadyExists.into());
        } else {
            fs::rename(&part, new)?;
        }
    }
    Ok(())
}

/// Works on the same drive only, and there it needs neither time nor space.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    if to.is_dir() {
        fs::remove_dir(to)?;
    }
    fs::rename(from, to)
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (old, new) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy(&old, &new)?;
        } else if kind.is_file() && !is_record(&entry) {
            let length = entry.metadata()?.len();
            if fs::copy(&old, &new)? != length {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
        }
    }
    Ok(())
}

/// Takes a failed move back. The new folders were empty before, so what they hold is from it.
fn undo(from: &Paths, to: &Paths) {
    for (old, new) in parts(from).into_iter().zip(parts(to)) {
        let _ = fs::remove_dir_all(unfinished(new));
        if old.is_dir() {
            let _ = empty(new);
        } else if new.is_dir() {
            let _ = fs::rename(new, old);
        }
    }
}

/// Removes everything in a folder except the record.
fn empty(dir: &Path) -> io::Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        if is_record(&entry) {
            continue;
        }
        if entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    // Stays when the record is in it.
    let _ = fs::remove_dir(dir);
    Ok(())
}

fn clear(paths: &Paths, folder: &Path, place: &Place) -> io::Result<()> {
    for dir in parts(paths).into_iter().chain([&paths.logs]) {
        empty(dir)?;
    }
    if matches!(place, Place::Folder(_)) {
        // Only when nothing else is in it.
        let _ = fs::remove_dir(folder);
    }
    Ok(())
}
