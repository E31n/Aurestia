//! Moving the files of the app to a folder of the user's choice.
#![cfg(test)]
#![cfg(not(any(target_family = "wasm", target_os = "android")))]

use std::fs;
use std::path::{Path, PathBuf};

use au_contracts::error::ErrorCode;
use au_platform::paths::Paths;
use au_platform::paths::location::{Location, Place, Refusal};
use tempfile::{TempDir, tempdir};

fn start() -> (TempDir, Location, Paths) {
    let dir = tempdir().expect("folder");
    let usual = Paths::portable(&dir.path().join("usual"));
    for (folder, name) in [
        (&usual.data, "aurestia.db"),
        (&usual.data, "lobbies/one/media/a.webp"),
        (&usual.cache, "art/b.webp"),
        (&usual.config, "secrets.json"),
        (&usual.logs, "today.log"),
    ] {
        let file = folder.join(name);
        fs::create_dir_all(file.parent().expect("parent")).expect("folders");
        fs::write(file, name).expect("file");
    }
    (dir, Location::with_usual(usual.clone()), usual)
}

fn whole(paths: &Paths) -> bool {
    [
        paths.data.join("aurestia.db"),
        paths.data.join("lobbies/one/media/a.webp"),
        paths.cache.join("art/b.webp"),
        paths.config.join("secrets.json"),
    ]
    .iter()
    .all(|file| file.is_file())
}

fn nothing_left(paths: &Paths) -> bool {
    !paths.data.exists() && !paths.cache.exists() && !paths.config.join("secrets.json").exists()
}

fn settled(location: &Location) -> Paths {
    let (paths, problem) = location.settle().expect("a place");
    assert_eq!(problem, None);
    paths
}

#[test]
fn without_a_choice_everything_stays_where_it_is() {
    let (_dir, location, usual) = start();
    assert!(!location.decided());
    assert_eq!(settled(&location), usual);
    assert!(whole(&usual) && !location.decided());
}

#[test]
fn files_move_there_and_back() {
    let (dir, location, usual) = start();
    let picked = dir.path().join("big drive");
    fs::create_dir(&picked).expect("picked");
    fs::write(picked.join("photo.jpg"), "mine").expect("other file");
    let offer = location.check(&picked, false).expect("free");
    assert_eq!(offer.folder, picked.join("Aurestia"));
    assert!(!offer.adopt);
    assert!(whole(&usual), "asking moves nothing");
    location.plan(&offer).expect("planned");
    assert_eq!(location.paths().expect("still"), usual, "until the next start");

    let there = Paths::portable(&offer.folder);
    assert_eq!(settled(&location), there);
    assert!(whole(&there) && nothing_left(&usual));
    assert_eq!(settled(&location), there, "and at every start after that");
    assert_eq!(location.check(&picked, false), Err(Refusal::Same));

    location
        .plan(&location.check_usual().expect("free again"))
        .expect("planned");
    assert_eq!(settled(&location), usual);
    assert!(whole(&usual));
    assert!(!offer.folder.exists(), "its own folder is gone");
    assert!(picked.join("photo.jpg").is_file(), "nothing else is");
}

#[test]
fn a_move_that_was_cut_off_goes_on() {
    let (dir, location, usual) = start();
    let offer = location.check(dir.path(), false).expect("free");
    location.plan(&offer).expect("planned");
    let there = Paths::portable(&offer.folder);
    // The data has arrived already, and half of the cache.
    fs::rename(&usual.data, &there.data).expect("moved");
    fs::create_dir_all(offer.folder.join("cache.moving/art")).expect("half");
    assert_eq!(settled(&location), there);
    assert!(whole(&there) && nothing_left(&usual));
    assert!(!offer.folder.join("cache.moving").exists());
}

#[test]
fn a_move_that_fails_changes_nothing() {
    let (dir, location, usual) = start();
    let offer = location.check(dir.path(), false).expect("free");
    location.plan(&offer).expect("planned");
    // A file stands where the settings have to go.
    fs::write(offer.folder.join("config"), "in the way").expect("file");
    let (paths, problem) = location.settle().expect("a place");
    assert_eq!(paths, usual);
    assert!(problem.is_some() && whole(&usual));
    assert_eq!(settled(&location), usual, "it is not tried again");
}

#[test]
fn an_earlier_library_is_only_taken_by_an_empty_app() {
    let (dir, location, usual) = start();
    let old = Paths::portable(&dir.path().join("old/Aurestia"));
    fs::create_dir_all(&old.data).expect("folder");
    fs::write(old.data.join("aurestia.db"), "earlier").expect("library");
    let folder = dir.path().join("old");
    assert_eq!(location.check(&folder, false), Err(Refusal::Taken));
    let offer = location.check(&folder, true).expect("adopted");
    assert!(offer.adopt);
    location.plan(&offer).expect("planned");
    assert_eq!(settled(&location), old);
    assert_eq!(
        fs::read_to_string(old.data.join("aurestia.db")).expect("library"),
        "earlier"
    );
    assert!(whole(&usual), "what was there is not thrown away");

    let other = dir.path().join("Aurestia");
    fs::create_dir_all(other.join("data")).expect("folder");
    fs::write(other.join("data/notes.txt"), "mine").expect("file of somebody else");
    assert_eq!(location.check(&other, true), Err(Refusal::Taken));
}

#[test]
fn places_inside_each_other_are_refused() {
    let (_dir, location, usual) = start();
    assert_eq!(location.check(&usual.data, false), Err(Refusal::Inside));
    assert_eq!(location.check(&usual.cache.join("art"), false), Err(Refusal::Inside));
}

#[test]
fn a_missing_drive_is_no_empty_library() {
    let (dir, location, _) = start();
    let offer = location.check(dir.path(), false).expect("free");
    location.plan(&offer).expect("planned");
    settled(&location);
    let away: PathBuf = dir.path().join("unplugged");
    fs::rename(&offer.folder, &away).expect("unplugged");
    let error = location.settle().expect_err("nothing to open");
    assert_eq!(error.code, ErrorCode::NotFound);
    assert!(error.message.contains(&*offer.folder.to_string_lossy()));
    assert!(!Path::new(&offer.folder).exists());
    fs::rename(&away, &offer.folder).expect("plugged in");
    assert_eq!(settled(&location), Paths::portable(&offer.folder));
    assert_eq!(location.current().expect("place"), Place::Folder(offer.folder));
}

#[cfg(windows)]
#[test]
fn a_move_waits_for_the_player_that_asked_for_it() {
    let (dir, location, usual) = start();
    let offer = location.check(dir.path(), false).expect("free");
    location.plan(&offer).expect("planned");
    let open = fs::File::open(usual.data.join("aurestia.db")).expect("library");
    let ending = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        drop(open);
    });
    assert_eq!(settled(&location), Paths::portable(&offer.folder));
    assert!(nothing_left(&usual), "all of it, at once");
    ending.join().expect("ended");
}
