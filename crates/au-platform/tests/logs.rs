//! What the log files keep, and what never reaches them. All values are made up.
#![cfg(test)]
#![cfg(not(any(target_family = "wasm", target_os = "android")))]

use std::fs;
use std::io::Write;
use std::path::Path;

use au_platform::paths::{LogWriter, MAX_LOG_BYTES, MAX_LOG_FILES, redact};
use tempfile::tempdir;

#[test]
fn secrets_are_hidden_in_structured_and_plain_text_logs() {
    for (line, expected) in [
        (r#"login token: Some("sample-1") ok"#, r#"login token: Some("***") ok"#),
        ("login token=None", "login token=***"),
        (
            r#"body "{\"token\":\"sample-1\",\"page\":2}""#,
            r#"body "{\"token\":\"***\",\"page\":2}""#,
        ),
        (
            r#"{"password":"sam\"ple\\","page":2}"#,
            r#"{"password":"***","page":2}"#,
        ),
        (
            r#"Authorization: Digest username="sample", response="sample-1""#,
            "Authorization: ***",
        ),
        (
            r#"sent "Authorization: Bearer sample-1" twice"#,
            r#"sent "Authorization: ***" twice"#,
        ),
        ("sessionKey=sample-1&page=2", "sessionKey=***&page=2"),
        ("session_key=sample-1 api-key=sample-2", "session_key=*** api-key=***"),
        ("credentials: sample-1", "credentials: ***"),
        ("received Bearer sample-1 ok", "received Bearer *** ok"),
        (
            "open https://sample:sample-1@example.invalid/",
            "open https://***@example.invalid/",
        ),
        ("password=\"söme\\é", "password=\"***"),
    ] {
        assert_eq!(redact(line, None), expected);
    }
}

#[test]
fn ordinary_lines_stay_as_they_are() {
    for line in [
        "",
        "ready",
        "token",
        "token:",
        "token: ",
        "password=\"\"",
        "the key of this song is A minor",
        "42 songs in 3 playlists, größte: 17",
    ] {
        assert_eq!(redact(line, None), line);
    }
}

#[test]
fn the_home_folder_is_hidden_in_common_spellings() {
    let home = Path::new(r"C:\Users\Sample Person");
    for (line, expected) in [
        (r"open C:\Users\Sample Person\Music", r"open ~\Music"),
        (r#"open "C:\\Users\\Sample Person\\Music""#, r#"open "~\\Music""#),
        ("open C:/Users/Sample Person/Music", "open ~/Music"),
        ("open file:///C:/Users/Sample%20Person/Music", "open file:///~/Music"),
    ] {
        assert_eq!(redact(line, Some(home)), expected);
    }
}

#[test]
fn split_records_are_redacted_once_and_oversized_records_are_skipped() {
    let dir = tempdir().unwrap();
    let mut writer = LogWriter::with_home(dir.path(), None).unwrap();
    writer.write_all(b"session_key=sam").unwrap();
    writer.flush().unwrap();
    writer.write_all(b"ple-1\n").unwrap();
    writer.write_all(&vec![b'x'; MAX_LOG_BYTES as usize + 1]).unwrap();
    writer.write_all(b"end\nnext line\n").unwrap();
    writer.flush().unwrap();
    assert_eq!(
        fs::read_to_string(dir.path().join("aurestia.log")).unwrap(),
        "session_key=***\n[oversized log line omitted]\nnext line\n"
    );
}

#[test]
fn an_interrupted_rotation_costs_no_archive() {
    let dir = tempdir().expect("temp dir");
    let path = |index: usize| match index {
        0 => dir.path().join("aurestia.log"),
        _ => dir.path().join(format!("aurestia.log.{index}")),
    };
    // Number 1 is free: the archives had moved, but the full file could not follow.
    for index in 2..MAX_LOG_FILES {
        fs::write(path(index), format!("archive {index}")).expect("write archive");
    }
    let full = fs::File::create(path(0)).expect("create log");
    full.set_len(MAX_LOG_BYTES).expect("fill log");
    drop(full);

    let mut writer = LogWriter::with_home(dir.path(), None).expect("log writer");
    writeln!(writer, "after the rotation").expect("write line");
    drop(writer);

    assert_eq!(fs::read_to_string(path(0)).expect("read log"), "after the rotation\n");
    assert_eq!(fs::metadata(path(1)).expect("newest archive").len(), MAX_LOG_BYTES);
    for index in 2..MAX_LOG_FILES {
        let kept = fs::read_to_string(path(index)).expect("read archive");
        assert_eq!(kept, format!("archive {index}"));
    }
    assert!(!path(MAX_LOG_FILES).exists());
}
