//! Desktop platform adapters: folders, secrets, files, logs and the single-instance lock.
#![cfg(test)]
#![cfg(not(any(target_family = "wasm", target_os = "android")))]

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use au_contracts::engine::SystemWarning;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::{Files, Network, Platform, Secret};
use au_contracts::rt::Runtime;
use au_platform::instance::{AlreadyRunning, single_instance};
use au_platform::paths::{DesktopPlatform, DiskFiles, LogWriter, MAX_LOG_BYTES, MAX_LOG_FILES, PORTABLE_MARKER, Paths};
use au_platform::runtime::TokioRuntime;
use au_platform::secrets::Keychain;
use au_testkit::FakeRuntime;
use tempfile::tempdir;

const INSTANCE_NAME: &str = "AU_PLT02_INSTANCE_NAME";
const INSTANCE_HOLD: &str = "AU_PLT02_INSTANCE_HOLD";
const ATOMIC_ROOT: &str = "AU_PLT02_ATOMIC_ROOT";
const ATOMIC_TARGET: &str = "AU_PLT02_ATOMIC_TARGET";

struct NoKeychain;

impl Keychain for NoKeychain {
    fn available(&self) -> bool {
        false
    }

    fn get(&self, _: &str) -> Result<Option<String>, CoreError> {
        Err(CoreError::new(ErrorCode::Unsupported, "there is no keychain"))
    }

    fn set(&self, _: &str, _: &str) -> Result<(), CoreError> {
        Err(CoreError::new(ErrorCode::Unsupported, "there is no keychain"))
    }

    fn delete(&self, _: &str) -> Result<(), CoreError> {
        Err(CoreError::new(ErrorCode::Unsupported, "there is no keychain"))
    }
}

#[derive(Default)]
struct MemoryKeychain {
    items: Mutex<BTreeMap<String, String>>,
}

impl Keychain for MemoryKeychain {
    fn available(&self) -> bool {
        true
    }

    fn get(&self, key: &str) -> Result<Option<String>, CoreError> {
        Ok(self.items.lock().expect("keychain lock").get(key).cloned())
    }

    fn set(&self, key: &str, value: &str) -> Result<(), CoreError> {
        self.items
            .lock()
            .expect("keychain lock")
            .insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), CoreError> {
        self.items.lock().expect("keychain lock").remove(key);
        Ok(())
    }
}

#[test]
fn portable_mode() {
    let dir = tempdir().expect("temp dir");
    let exe = dir.path().join("aurestia-desktop.exe");
    std::fs::write(&exe, b"program").expect("fake program");
    std::fs::write(dir.path().join(PORTABLE_MARKER), b"").expect("marker");

    let paths = Paths::for_program(&exe).expect("paths");
    assert_eq!(paths, Paths::portable(dir.path()));
    for folder in [&paths.config, &paths.data, &paths.cache, &paths.logs] {
        assert!(folder.starts_with(dir.path()), "{folder:?} stays beside the program");
    }
    let all = [&paths.config, &paths.data, &paths.cache, &paths.logs];
    for (index, left) in all.iter().enumerate() {
        for right in &all[index + 1..] {
            assert_ne!(left, right, "every folder is its own");
        }
    }
}

#[tokio::test]
async fn no_keychain_falls_back() {
    let dir = tempdir().expect("temp dir");
    let paths = Paths::portable(dir.path());
    let platform =
        DesktopPlatform::with_keychain(paths.clone(), Arc::new(NoKeychain), FakeRuntime::new()).expect("platform");
    let warnings = platform.warnings();
    assert!(
        warnings.borrow().contains(&SystemWarning::SecretsInFile),
        "the platform warns that secrets are in a file"
    );
    let network = platform.network();
    let battery = platform.battery();
    assert_eq!(*network.borrow(), Network::Unmetered);
    assert_eq!(*battery.borrow(), None);

    let secrets = platform.secrets();
    let key = "source:7";
    let value = Secret::new("top-secret-token-123");
    assert!(!format!("{value:?}").contains("top-secret-token-123"));
    assert_eq!(secrets.get(key).await.expect("get"), None);

    secrets.set(key, &value).await.expect("set");
    let stored = secrets.get(key).await.expect("get").expect("stored secret");
    assert_eq!(stored.expose(), "top-secret-token-123");

    let file = paths.config.join("secrets.json");
    assert!(file.is_file(), "fallback file exists");
    assert_private_file(&file);
    let content = std::fs::read_to_string(&file).expect("fallback file is readable");
    assert!(content.contains("top-secret-token-123"));
    for folder in [&paths.data, &paths.cache, &paths.logs] {
        assert!(
            !folder_contains(folder, "top-secret-token-123"),
            "{folder:?} holds no secret"
        );
    }

    secrets.delete(key).await.expect("delete");
    assert_eq!(secrets.get(key).await.expect("get"), None);
    assert!(
        !std::fs::read_to_string(&file)
            .expect("fallback file is readable")
            .contains("top-secret-token-123")
    );

    let keychain = Arc::new(MemoryKeychain::default());
    let keyed_dir = tempdir().expect("temp dir");
    let keyed_paths = Paths::portable(keyed_dir.path());
    let keyed =
        DesktopPlatform::with_keychain(keyed_paths.clone(), keychain.clone(), FakeRuntime::new()).expect("platform");
    let keyed_warnings = keyed.warnings();
    assert!(keyed_warnings.borrow().is_empty(), "a keychain means no warning");
    let keyed_secrets = keyed.secrets();
    keyed_secrets
        .set("login:lastfm", &Secret::new("hunter2"))
        .await
        .expect("set in keychain");
    assert_eq!(
        keyed_secrets
            .get("login:lastfm")
            .await
            .expect("get from keychain")
            .expect("value")
            .expose(),
        "hunter2"
    );
    assert_eq!(
        keychain
            .items
            .lock()
            .expect("lock")
            .get("login:lastfm")
            .map(|value| value.as_str()),
        Some("hunter2")
    );
    assert!(
        !keyed_paths.config.join("secrets.json").exists(),
        "no fallback file when a keychain exists"
    );
    keyed_secrets.delete("login:lastfm").await.expect("delete");
    assert_eq!(keyed_secrets.get("login:lastfm").await.expect("get"), None);
}

#[tokio::test]
async fn chosen_file_is_read() {
    let dir = tempdir().expect("temp dir");
    let paths = Paths::portable(dir.path().join("portable").as_path());
    let platform = DesktopPlatform::with_keychain(paths, Arc::new(NoKeychain), FakeRuntime::new()).expect("platform");

    let picked = dir.path().join("picked.txt");
    std::fs::write(&picked, b"hello world").expect("write picked file");
    let picked_text = picked.to_string_lossy().into_owned();
    assert_eq!(
        platform.read_chosen(&picked_text, 11).await.expect("read at limit"),
        b"hello world".to_vec()
    );
    assert_eq!(
        platform.read_chosen(&picked_text, 100).await.expect("read below limit"),
        b"hello world".to_vec()
    );

    let too_large = platform
        .read_chosen(&picked_text, 10)
        .await
        .expect_err("too large is an error");
    assert_eq!(too_large.code, ErrorCode::InvalidInput);

    let missing_path = dir.path().join("missing.txt").to_string_lossy().into_owned();
    let missing = platform
        .read_chosen(&missing_path, 100)
        .await
        .expect_err("missing is an error");
    assert_eq!(missing.code, ErrorCode::NotFound);

    let folder_path = dir.path().to_string_lossy().into_owned();
    let folder = platform
        .read_chosen(&folder_path, 100)
        .await
        .expect_err("a folder is an error");
    assert_eq!(folder.code, ErrorCode::InvalidInput);
}

#[test]
fn second_start_forwards_arguments() {
    if let Ok(name) = std::env::var(INSTANCE_NAME) {
        if std::env::var(INSTANCE_HOLD).is_ok() {
            let guard = loop {
                match single_instance(&name, |_| {}) {
                    Ok(guard) => break guard,
                    Err(AlreadyRunning) => std::thread::sleep(Duration::from_millis(5)),
                }
            };
            std::thread::sleep(Duration::from_secs(60));
            drop(guard);
            return;
        }
        let result = single_instance(&name, |_| {});
        assert!(matches!(result, Err(AlreadyRunning)), "second start reports it");
        return;
    }

    let name = format!("aurestia-test-{}-instance", std::process::id());
    let (sender, receiver) = std::sync::mpsc::channel::<Vec<String>>();
    let guard = single_instance(&name, move |args| {
        let _ = sender.send(args);
    })
    .expect("first copy owns the lock");
    let exe = std::env::current_exe().expect("test binary path");
    let child_args = ["--exact", "second_start_forwards_arguments", "--nocapture"];
    let status = std::process::Command::new(&exe)
        .args(child_args)
        .env(INSTANCE_NAME, name.as_str())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .expect("second copy runs");
    assert!(status.success(), "second copy exits cleanly");

    let forwarded = receiver
        .recv_timeout(Duration::from_secs(5))
        .expect("arguments were forwarded");
    let expected: Vec<String> = child_args.iter().map(|arg| (*arg).to_owned()).collect();
    assert_eq!(forwarded, expected);
    drop(guard);

    let mut holder = std::process::Command::new(&exe)
        .args(child_args)
        .env(INSTANCE_NAME, name.as_str())
        .env(INSTANCE_HOLD, "1")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("holder starts");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match single_instance(&name, |_| {}) {
            Err(AlreadyRunning) => break,
            Ok(probe) => {
                drop(probe);
                assert!(Instant::now() < deadline, "the holder never claimed the lock");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
    holder.kill().expect("holder is killed");
    let _ = holder.wait();
    let after_crash = single_instance(&name, |_| {}).expect("a crashed copy does not block the next start");
    drop(after_crash);
}

#[tokio::test]
async fn files_are_whole_or_absent() {
    if let Some(root) = std::env::var_os(ATOMIC_ROOT) {
        let paths = Paths::portable(Path::new(&root));
        let files = DiskFiles::from_paths(&paths);
        let target = std::env::var(ATOMIC_TARGET).expect("target path");
        let bytes = vec![b'n'; 64 * 1024 * 1024];
        let _ = files.write(&target, bytes).await;
        return;
    }

    let dir = tempdir().expect("temp dir");
    let paths = Paths::portable(dir.path());
    let files = DiskFiles::from_paths(&paths);
    let data = paths.data.to_string_lossy().into_owned();
    let at = |rel: &str| format!("{data}/{rel}");

    files.write(&at("covers/a.jpg"), vec![1, 2, 3]).await.expect("write");
    assert_eq!(files.read(&at("covers/a.jpg")).await.expect("read"), vec![1, 2, 3]);
    assert_eq!(files.append(&at("covers/a.jpg"), vec![4, 5]).await.expect("append"), 5);
    assert_eq!(
        files.read_at(&at("covers/a.jpg"), 3, 100).await.expect("read_at"),
        vec![4, 5]
    );
    assert_eq!(
        files
            .read_at(&at("covers/a.jpg"), 9, 100)
            .await
            .expect("read_at past end"),
        Vec::<u8>::new()
    );
    let listed: Vec<(String, bool, u64)> = files
        .list(&data)
        .await
        .expect("list")
        .into_iter()
        .map(|info| (info.name, info.folder, info.bytes))
        .collect();
    assert_eq!(listed, vec![("covers".to_owned(), true, 0)]);
    files
        .rename(&at("covers/a.jpg"), &at("covers/b.jpg"))
        .await
        .expect("rename");
    assert_eq!(files.list(&at("covers")).await.expect("list").len(), 1);
    files.remove(&at("covers")).await.expect("remove");
    let gone = files
        .read(&at("covers/b.jpg"))
        .await
        .expect_err("removed folder is gone");
    assert_eq!(gone.code, ErrorCode::NotFound);

    let outside_text = dir.path().join("outside.txt").to_string_lossy().into_owned();
    let refused = [
        format!("{data}/../escape.txt"),
        format!("{data}/a/../../escape.txt"),
        outside_text,
        "/etc/passwd".to_owned(),
        at("CON"),
        at("sub/nul.txt"),
        at("C:evil.txt"),
    ];
    for bad in refused {
        let err = files.write(&bad, vec![9]).await.expect_err("path is refused");
        assert!(
            err.code == ErrorCode::NotFound || err.code == ErrorCode::InvalidInput,
            "{bad} gave {:?}",
            err.code
        );
    }
    assert!(!dir.path().join("escape.txt").exists());

    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&outside).expect("outside folder");
    let link = paths.data.join("link");
    if make_dir_link(&outside, &link) {
        let through = at("link/escape.txt");
        let err = files
            .write(&through, b"escape".to_vec())
            .await
            .expect_err("link is refused");
        assert_eq!(err.code, ErrorCode::NotFound);
        assert!(!outside.join("escape.txt").exists());
        std::fs::write(outside.join("secret.txt"), b"outside").expect("outside file");
        let err = files
            .read(&at("link/secret.txt"))
            .await
            .expect_err("read through link is refused");
        assert_eq!(err.code, ErrorCode::NotFound);
    }

    let atomic = at("atomic.bin");
    let atomic_fs = paths.data.join("atomic.bin");
    files.write(&atomic, b"old".to_vec()).await.expect("old write");
    let exe = std::env::current_exe().expect("test binary path");
    let child_args = ["--exact", "files_are_whole_or_absent", "--nocapture"];
    let mut killed = false;
    for _ in 0..3 {
        let mut child = std::process::Command::new(&exe)
            .args(child_args)
            .env(ATOMIC_ROOT, dir.path())
            .env(ATOMIC_TARGET, atomic.as_str())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("writer child starts");
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut saw_temp = false;
        while Instant::now() < deadline {
            if dir_has_temp(&paths.data) {
                saw_temp = true;
                break;
            }
            match child.try_wait() {
                Ok(Some(_)) => break,
                _ => std::thread::sleep(Duration::from_millis(1)),
            }
        }
        if saw_temp {
            let _ = child.kill();
            let _ = child.wait();
            if std::fs::read(&atomic_fs).is_ok_and(|bytes| bytes.as_slice() == &b"old"[..]) {
                killed = true;
                break;
            }
            files.write(&atomic, b"old".to_vec()).await.expect("restore old file");
        } else {
            let _ = child.wait();
            files.write(&atomic, b"old".to_vec()).await.expect("restore old file");
        }
    }
    assert!(killed, "a writer was stopped in the middle of a write");
    assert_eq!(std::fs::read(&atomic_fs).expect("old file reads"), b"old".to_vec());
    assert_eq!(files.read(&atomic).await.expect("read old"), b"old".to_vec());
    let listed = files.list(&data).await.expect("list after crash");
    assert!(
        !listed.iter().any(|info| info.name.starts_with(".aurestia-tmp-")),
        "temporary files stay hidden"
    );
    files.write(&atomic, b"new contents".to_vec()).await.expect("new write");
    assert_eq!(files.read(&atomic).await.expect("read new"), b"new contents".to_vec());
}

#[test]
fn log_files_rotate() {
    let dir = tempdir().expect("temp dir");

    let logs = dir.path().join("redact");
    let home = dir.path().join("home");
    let home_text = home.to_string_lossy().into_owned();
    let mut writer = LogWriter::with_home(&logs, Some(home)).expect("log writer");
    writeln!(writer, "token=abc123secret password: hunter2").expect("write line");
    writeln!(writer, "Authorization: Bearer bearer-secret-42").expect("write line");
    writeln!(writer, "{{\"password\":\"json-secret-7\"}}").expect("write line");
    writeln!(writer, "opened {home_text}/Music/song.flac").expect("write line");
    writeln!(writer, "https://example.test/x?access_token=query-secret-9&format=json").expect("write line");
    writer.flush().expect("flush logs");
    drop(writer);
    let redacted = read_all_logs(&logs);
    for secret in [
        "abc123secret",
        "hunter2",
        "bearer-secret-42",
        "json-secret-7",
        "query-secret-9",
    ] {
        assert!(!redacted.contains(secret), "secret {secret} reached the log");
    }
    assert!(!redacted.contains(&home_text), "the home folder path reached the log");
    assert!(redacted.contains("***"), "redaction leaves a marker");
    assert!(redacted.contains('~'), "the home folder becomes ~");

    let rotating = dir.path().join("rotate");
    let mut writer = LogWriter::with_home(&rotating, None).expect("log writer");
    let chunk = "0".repeat(1024 * 1024);
    writeln!(writer, "OLDEST{chunk}").expect("write chunk");
    for _ in 0..24 {
        writeln!(writer, "line{chunk}").expect("write chunk");
    }
    let tail = "0".repeat(2 * 1024 * 1024);
    writeln!(writer, "NEWEST{tail}").expect("write newest");
    writer.flush().expect("flush logs");
    drop(writer);

    let mut files: Vec<PathBuf> = std::fs::read_dir(&rotating)
        .expect("read log folder")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .collect();
    files.sort();
    assert_eq!(files.len(), MAX_LOG_FILES, "kept log files: {files:?}");
    let mut total = 0u64;
    for file in &files {
        let bytes = std::fs::read(file).expect("read log file");
        assert!(
            bytes.len() as u64 <= MAX_LOG_BYTES,
            "{} is larger than five megabytes",
            file.display()
        );
        total += bytes.len() as u64;
    }
    assert!(total > 4 * MAX_LOG_BYTES, "the five files are full");
    let combined = read_all_logs(&rotating);
    assert!(!combined.contains("OLDEST"), "the oldest line rotated out");
    assert!(combined.contains("NEWEST"), "the newest line stays");
}

#[test]
fn tokio_runtime_runs_and_cancels() {
    let rt = TokioRuntime::new().expect("runtime");
    assert!(rt.unix_ms() > 1_600_000_000_000);
    let first = rt.mono_ms();
    std::thread::sleep(Duration::from_millis(5));
    assert!(rt.mono_ms() >= first);

    let (sender, receiver) = std::sync::mpsc::channel();
    let inside = rt.clone();
    let handle = rt.spawn(
        "probe",
        Box::pin(async move {
            inside.sleep_ms(10).await;
            let _ = sender.send(());
        }),
    );
    receiver.recv_timeout(Duration::from_secs(5)).expect("task ran");
    drop(handle);

    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = cancelled.clone();
    let inside = rt.clone();
    let handle = rt.spawn(
        "cancel",
        Box::pin(async move {
            inside.sleep_ms(20).await;
            flag.store(true, Ordering::SeqCst);
        }),
    );
    drop(handle);
    std::thread::sleep(Duration::from_millis(100));
    assert!(!cancelled.load(Ordering::SeqCst), "dropping the handle stops the task");
}

fn folder_contains(folder: &Path, needle: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if folder_contains(&path, needle) {
                return true;
            }
        } else if let Ok(bytes) = std::fs::read(&path)
            && String::from_utf8_lossy(&bytes).contains(needle)
        {
            return true;
        }
    }
    false
}

fn read_all_logs(folder: &Path) -> String {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(folder) {
        let mut files: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        files.sort();
        for file in files {
            if let Ok(mut bytes) = std::fs::read(&file) {
                out.append(&mut bytes);
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn dir_has_temp(folder: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return false;
    };
    entries.flatten().any(|entry| {
        entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(".aurestia-tmp-"))
    })
}

#[cfg(unix)]
fn make_dir_link(target: &Path, link: &Path) -> bool {
    std::os::unix::fs::symlink(target, link).is_ok()
}

#[cfg(windows)]
fn make_dir_link(target: &Path, link: &Path) -> bool {
    if std::os::windows::fs::symlink_dir(target, link).is_ok() {
        return true;
    }
    std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(unix)]
fn assert_private_file(path: &Path) {
    use std::os::unix::fs::PermissionsExt;

    let mode = std::fs::metadata(path).expect("metadata").permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "only the user can read the secrets file");
}

#[cfg(windows)]
fn assert_private_file(path: &Path) {
    let sddl = acl_sddl(path);
    let flags = sddl
        .strip_prefix("D:")
        .and_then(|rest| rest.split_once("(A;;"))
        .map(|(flags, _)| flags);
    assert!(
        flags.is_some_and(|flags| flags.contains('P')),
        "a protected DACL with an explicit ACE: {sddl}"
    );
    assert_eq!(sddl.matches("(A;").count(), 1, "exactly one ACE: {sddl}");
    assert!(sddl.contains(";;;S-"), "the ACE names a SID: {sddl}");
    for broad in [
        ";;;WD)",
        ";;;BU)",
        ";;;BA)",
        ";;;SY)",
        ";;;AU)",
        ";;;S-1-1-0)",
        ";;;S-1-5-18)",
        ";;;S-1-5-32-",
        ";;;S-1-5-11)",
    ] {
        assert!(!sddl.contains(broad), "no broad access in {sddl}");
    }
}

#[cfg(windows)]
fn acl_sddl(path: &Path) -> String {
    use std::os::windows::ffi::OsStrExt;

    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW, GetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT,
    };
    use windows::Win32::Security::{DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
    use windows::core::{PCWSTR, PWSTR};

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut descriptor = PSECURITY_DESCRIPTOR(std::ptr::null_mut());
    // SAFETY: `wide` is a live null-terminated UTF-16 path and `descriptor` is a valid out pointer; the API
    // allocates the descriptor with the process heap, released below with `LocalFree`.
    let status = unsafe {
        GetNamedSecurityInfoW(
            PCWSTR::from_raw(wide.as_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            None,
            None,
            &mut descriptor,
        )
    };
    assert!(status.is_ok(), "the file has a security descriptor");
    let mut text = PWSTR::null();
    // SAFETY: `descriptor` is a valid descriptor and `text` is a valid out pointer; the result is freed below.
    unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor,
            SDDL_REVISION_1,
            DACL_SECURITY_INFORMATION,
            &mut text,
            None,
        )
    }
    .expect("security descriptor converts to SDDL");
    // SAFETY: `text` points to a null-terminated UTF-16 string allocated by the previous call.
    let result = unsafe { String::from_utf16_lossy(text.as_wide()) };
    // SAFETY: `text` came from `ConvertSecurityDescriptorToStringSecurityDescriptorW` via `LocalAlloc`.
    unsafe {
        LocalFree(Some(HLOCAL(text.as_ptr().cast::<std::ffi::c_void>())));
    }
    // SAFETY: `descriptor` came from `GetNamedSecurityInfoW` via `LocalAlloc` and has not been freed yet.
    unsafe {
        LocalFree(Some(HLOCAL(descriptor.0)));
    }
    result
}

#[test]
fn runtime_can_end_in_its_own_task() {
    let rt = TokioRuntime::new().expect("runtime");
    let (done, ended) = std::sync::mpsc::channel();
    let last = rt.clone();
    let task = rt.spawn(
        "last owner",
        Box::pin(async move {
            last.sleep_ms(50).await;
            drop(last);
            let _ = done.send(());
        }),
    );
    task.detach();
    drop(rt);
    ended.recv().expect("the task goes on after the runtime has ended");
}
