use std::fs;
use std::thread::sleep;
use std::time::{Duration, Instant};

use super::*;

#[expect(clippy::expect_used, reason = "a test plugin needs both files and directories")]
fn plugin(folder: &Path, name: &str, text: &str) {
    fs::create_dir_all(folder.join(name)).expect("a folder");
    fs::write(folder.join(name).join(FILE), text).expect("a file");
}

#[test]
fn plugins_are_found_and_broken_ones_say_why() {
    let dir = tempfile::tempdir().expect("a folder");
    let root = dir.path();
    plugin(
        root,
        "a",
        r#"{"id":"radio","name":" ","run":["./radio"],"settings":[{"key":"q","label":"Q","kind":"choice","options":["x"]}]}"#,
    );
    plugin(root, "b", r#"{"id":"radio","name":"Twice","run":["x"]}"#);
    plugin(root, "c", r#"{"id":"../up","name":"Outside","run":["x"]}"#);
    plugin(root, "d", r#"{"id":"idle","name":"Nothing to run","run":[]}"#);
    plugin(root, "e", "not json");
    fs::create_dir_all(root.join("no plugin")).expect("a folder");
    fs::write(root.join("plugins.json"), "{}").expect("a file");

    let found = scan(root);
    assert_eq!(found.len(), 5);
    let radio = found[0].manifest.as_ref().expect("complete");
    assert_eq!(radio.name, "radio", "an empty name falls back to the id");
    assert!(radio.settings[0].takes("x") && !radio.settings[0].takes("y"));
    assert!(found[1..].iter().all(|plugin| plugin.manifest.is_err()), "{found:?}");
    assert_eq!(found[4].id(), "e");
    assert!(scan(&root.join("missing")).is_empty());
}

#[test]
fn choices_are_kept() {
    let dir = tempfile::tempdir().expect("a folder");
    let mut book = Book::load(dir.path());
    assert_eq!(book, Book::default());
    book.0.entry("radio".into()).or_default().on = true;
    book.save(dir.path()).expect("saved");
    assert_eq!(Book::load(dir.path()), book);
    fs::write(dir.path().join("plugins.json"), "{ broken").expect("a file");
    assert_eq!(
        Book::load(dir.path()),
        Book::default(),
        "a broken file turns everything off"
    );
}

#[test]
fn a_program_is_started_and_ended() {
    let dir = tempfile::tempdir().expect("a folder");
    let run: Vec<String> = if cfg!(windows) {
        vec![
            "cmd".into(),
            "/C".into(),
            "echo port %AURESTIA_PLUGIN_PORT%& ping -n 60 127.0.0.1 >nul".into(),
        ]
    } else {
        vec![
            "sh".into(),
            "-c".into(),
            "echo port $AURESTIA_PLUGIN_PORT; sleep 60".into(),
        ]
    };
    let log = dir.path().join("logs").join("radio.log");
    let mut process = Process::start(&Launch {
        folder: dir.path(),
        run: &run,
        port: 4711,
        token: "t",
        data: &dir.path().join("data"),
        settings: "{}",
        log: &log,
    })
    .expect("started");
    let begun = Instant::now();
    while last_words(&log).is_none() && begun.elapsed() < Duration::from_secs(10) {
        sleep(Duration::from_millis(20));
    }
    assert_eq!(last_words(&log).as_deref(), Some("port 4711"));
    assert!(process.running());
    let begun = Instant::now();
    drop(process);
    assert!(
        begun.elapsed() < Duration::from_secs(10),
        "it does not wait for the program"
    );

    let missing = ["no-such-program-anywhere".to_owned()];
    let failed = Process::start(&Launch {
        folder: dir.path(),
        run: &missing,
        port: 4711,
        token: "t",
        data: &dir.path().join("data"),
        settings: "{}",
        log: &log,
    });
    assert_eq!(
        failed.err().map(|error| error.kind()),
        Some(std::io::ErrorKind::NotFound)
    );
}

#[test]
fn a_port_stays_when_it_is_free() {
    let port = free_port(None).expect("a port");
    assert_eq!(free_port(Some(port)).expect("a port"), port);
    let taken = std::net::TcpListener::bind(("127.0.0.1", port)).expect("ours");
    assert_ne!(free_port(Some(port)).expect("a port"), port);
    drop(taken);
}

#[test]
fn a_reserved_plugin_address_stays_bound_until_handoff() -> std::io::Result<()> {
    let listener = reserve_port(None)?;
    let address = listener.local_addr()?;
    assert!(address.ip().is_loopback());
    let other = reserve_port(Some(address.port()))?;
    assert_ne!(other.local_addr()?, address);
    drop(listener);
    assert_eq!(reserve_port(Some(address.port()))?.local_addr()?, address);
    Ok(())
}
