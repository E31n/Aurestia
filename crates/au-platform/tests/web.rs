//! A real page for media controls and permissions, and fresh dedicated workers for the engine.
#![cfg(test)]
#![cfg(target_family = "wasm")]

use std::cell::Cell;
use std::rc::Rc;

use au_contracts::engine::{Intent, PlayStatus, PlaybackIntent, PlaybackSlice, SystemWarning};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{ArtistId, TrackId};
use au_contracts::model::{ArtistRef, Track};
use au_contracts::platform::{Battery, Files, Network, Platform, Secret, SecretStore};
use au_contracts::rt::Runtime;
use au_platform::web::{
    PageSide, PickedFiles, WebFiles, WebFolder, WebMediaSession, WebPlatform, WebRuntime, WebSecrets,
};
use au_testkit::FakeEngine;
use js_sys::{Promise, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{File, FileSystemDirectoryHandle, MessageChannel, MessagePort};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
async fn runtime_timers_and_cancel() {
    let rt = WebRuntime;
    let start = rt.mono_ms();
    let ran = Rc::new(Cell::new(false));
    let probe = ran.clone();
    let task = rt.spawn(
        "cancel",
        Box::pin(async move {
            WebRuntime.sleep_ms(10).await;
            probe.set(true);
        }),
    );
    rt.sleep_ms(0).await;
    drop(task);
    let (tx, rx) = tokio::sync::oneshot::channel();
    rt.spawn(
        "detached",
        Box::pin(async move {
            WebRuntime.sleep_ms(25).await;
            let _ = tx.send(());
        }),
    )
    .detach();
    rx.await.expect("detached task ran");
    assert!(rt.mono_ms() >= start + 20);
    assert!(rt.unix_ms() > 1_600_000_000_000);
    assert!(!ran.get());
}

#[wasm_bindgen_test]
async fn one_clock() {
    let worker = start_worker(wasm_bindgen::module()).await.expect("worker ready");
    let mut fastest = u64::MAX;
    let mut offset = u64::MAX;
    for _ in 0..12 {
        let before = WebRuntime.mono_ms();
        let sample = ask(&worker, "clock", JsValue::NULL).await.expect("clock");
        let after = WebRuntime.mono_ms();
        let time = sample.as_f64().expect("milliseconds") as u64;
        let elapsed = after - before;
        if elapsed < fastest {
            fastest = elapsed;
            offset = time.abs_diff(before + elapsed / 2);
        }
    }
    stop(&worker);
    assert!(offset < 5, "clock difference {offset} ms");
}

async fn worker_job(job: &str) {
    let worker = start_worker(wasm_bindgen::module()).await.expect("worker ready");
    let result = ask(&worker, job, JsValue::NULL).await;
    stop(&worker);
    result.expect("worker job");
}

#[wasm_bindgen_test]
async fn files_survive_a_reload() {
    worker_job("commit").await;
    worker_job("interrupt").await;
    lock_released().await.expect("worker released its lock");
    worker_job("reopen").await;
}

const PATH: &str = "data/reload/record";
const FIXTURE: &str = "fixture-0123456789-plaintext";

async fn storage_job(job: &str) -> Result<(), CoreError> {
    let files = WebFiles;
    match job {
        "credential" => assert_eq!(WebSecrets.get("login:demo").await?, Some(Secret::new(FIXTURE))),
        "music" => {
            let source = WebFolder::restore("picked").await?;
            assert!(source.list("").await?.is_empty());
            let copy = WebFolder::restore("fallback").await?;
            let file = copy.file("test.flac").await?;
            let bytes = file.array_buffer().await.expect("read imported recording");
            assert_eq!(Uint8Array::new(&bytes).to_vec(), [1, 2, 3]);
        }
        "commit" => files.write(PATH, b"committed".to_vec()).await?,
        "interrupt" => {
            stall_close();
            files.write(PATH, vec![9; 1024 * 1024]).await?;
            panic!("write committed without closing");
        }
        "reopen" => {
            assert_eq!(files.read(PATH).await?, b"committed");
            assert_eq!(files.list("data/reload").await?.len(), 1);
            fail_write();
            let failed = files.write(PATH, vec![7]).await.expect_err("quota");
            assert_eq!(failed.code, ErrorCode::StorageFull);
            assert_eq!(files.read(PATH).await?, b"committed");
            fail_write();
            let failed = files
                .write("data/reload/new", vec![1])
                .await
                .expect_err("first write fails");
            assert_eq!(failed.code, ErrorCode::StorageFull);
            assert_eq!(files.list("data/reload").await?.len(), 1);
            assert_eq!(
                files.read("data/reload/new").await.expect_err("not published").code,
                ErrorCode::NotFound
            );
            files.write(PATH, Vec::new()).await?;
            assert!(files.read(PATH).await?.is_empty());
            assert_eq!(files.append(PATH, vec![1, 2]).await?, 2);
            files.rename(PATH, "cache/moved/item").await?;
            assert_eq!(files.read_at("cache/moved/item", 1, 4).await?, [2]);
            assert!(files.read_at("cache/moved/item", u64::MAX, 4).await?.is_empty());
            files.remove("cache/moved").await?;
            files.remove("data/reload").await?;
            assert!(files.list("cache/moved").await?.is_empty());
            for path in [
                "data/../escape",
                "data/CON",
                "cache/nul.txt",
                "data/C:bad",
                "/sahpool/file",
            ] {
                let error = files.write(path, Vec::new()).await.expect_err("outside or reserved");
                assert!(matches!(error.code, ErrorCode::InvalidInput | ErrorCode::NotFound));
            }
        }
        _ => panic!("unknown worker job"),
    }
    Ok(())
}

#[wasm_bindgen_test]
async fn page_answers_reach_the_worker() {
    let worker = start_worker(wasm_bindgen::module()).await.expect("worker ready");
    let channel = MessageChannel::new().expect("channel");
    mock_page();
    let page = PageSide::new(channel.port1()).expect("page");
    assert_eq!(persist_calls(), 0);
    let answer = ask(&worker, "page", channel.port2().into());
    page.first_import();
    page.first_import();
    let result = answer.await;
    let calls = persist_calls();
    drop(page);
    restore_page();
    stop(&worker);
    result.expect("worker received page state");
    assert_eq!(calls, 1);
}

#[wasm_bindgen]
pub async fn worker_entry(job: String, port: JsValue) -> Result<JsValue, JsValue> {
    if job == "clock" {
        return Ok(JsValue::from_f64(WebRuntime.mono_ms() as f64));
    }
    if job == "page" {
        let platform = WebPlatform::new(port.dyn_into::<MessagePort>()?);
        let mut battery = platform.battery();
        let mut warnings = platform.warnings();
        let mut network = platform.network();
        battery.changed().await.map_err(|_| "battery closed")?;
        warnings.changed().await.map_err(|_| "warnings closed")?;
        if *network.borrow() != Network::Metered {
            network.changed().await.map_err(|_| "network closed")?;
        }
        assert_eq!(
            *battery.borrow(),
            Some(Battery {
                percent: 37,
                charging: true
            })
        );
        assert_eq!(*network.borrow(), Network::Metered);
        assert_eq!(*warnings.borrow(), [SystemWarning::StorageMayBeCleared]);
        let error = platform.read_chosen("any", 10).await.expect_err("no paths");
        assert_eq!(error.code, ErrorCode::Unsupported);
    } else {
        storage_job(&job).await.map_err(|e| e.to_string())?;
    }
    Ok(JsValue::UNDEFINED)
}

#[wasm_bindgen_test]
async fn secrets_are_encrypted_at_rest() {
    let key = "login:demo";
    let value = Secret::new(FIXTURE);
    WebSecrets.set(key, &value).await.expect("store");
    let first = inspect(false).await.expect("stored key is non-extractable");
    WebSecrets.set(key, &value).await.expect("replace");
    let second = inspect(true).await.expect("inspect and transplant");
    let first = Uint8Array::new(&first).to_vec();
    let second = Uint8Array::new(&second).to_vec();
    assert!(first[..12] != second[..12], "fresh nonce");
    worker_job("credential").await;
    for record in [&first, &second] {
        assert!(
            !record
                .windows(value.expose().len())
                .any(|w| w == value.expose().as_bytes())
        );
    }
    assert_eq!(WebSecrets.get(key).await.expect("reload"), Some(value));
    let error = WebSecrets.get("login:other").await.expect_err("name authenticated");
    assert_eq!(error.code, ErrorCode::Corrupt);
    WebSecrets.delete("login:other").await.expect("clear transplanted row");
    WebSecrets.delete(key).await.expect("delete");
    assert_eq!(WebSecrets.get(key).await.expect("missing"), None);
}

#[wasm_bindgen_test]
async fn folder_access_returns_after_reload() {
    let handle = fixture_folder()
        .await
        .expect("fixture")
        .dyn_into::<FileSystemDirectoryHandle>()
        .expect("folder");
    WebFolder::remember("picked", handle).await.expect("remember");
    permission_probe();
    let folder = WebFolder::restore("picked").await.expect("restore");
    folder.ensure_access().await.expect("already granted");
    folder.request_access().await.expect("still granted");
    assert_eq!(prompts(), 0);
    require_prompt();
    assert_eq!(
        folder.ensure_access().await.expect_err("gesture needed").code,
        ErrorCode::PermissionDenied
    );
    assert_eq!(prompts(), 0);
    folder.request_access().await.expect("prompt granted");
    assert_eq!(prompts(), 1);
    restore_permissions();
    let files = PickedFiles::new(vec![fixture_file()]).expect("selection");
    assert_eq!(files.bytes(), 3);
    files.copy_into("fallback").await.expect("copy");
    worker_job("music").await;
    let copy = WebFolder::restore("fallback").await.expect("reopen copy");
    assert_eq!(copy.list("").await.expect("list")[0].name, "test.flac");
    assert_eq!(copy.file("test.flac").await.expect("file").size(), 3.0);
    assert!(copy.file("../test.flac").await.is_err());
    WebFolder::forget("fallback").await.expect("forget copy");
    WebFolder::forget("picked").await.expect("forget grant");
}

#[wasm_bindgen_test]
async fn media_session_reflects_slice() {
    let engine = FakeEngine::new();
    let track = Track {
        id: TrackId(7),
        title: "Evening".into(),
        artists: vec![ArtistRef {
            id: ArtistId(9),
            name: "Quartet".into(),
        }],
        album: None,
        disc_no: None,
        track_no: None,
        year: None,
        genres: vec![],
        duration_ms: 80_000,
        cover: None,
        versions: vec![],
        state: Default::default(),
        trim: Default::default(),
        bpm: None,
        key: None,
    };
    let mut slice = PlaybackSlice {
        status: PlayStatus::Playing,
        play: 42,
        track: Some(track),
        duration_ms: 80_000,
        position_ms: 10_000,
        ..Default::default()
    };
    engine.set_playback(slice.clone());
    spy_media();
    let session = WebMediaSession::new(engine.clone()).expect("media session");
    assert!(media_matches("playing"));
    press_buttons();
    assert_eq!(
        engine.intents(),
        [
            Intent::Playback(PlaybackIntent::Pause),
            Intent::Playback(PlaybackIntent::Play),
            Intent::Playback(PlaybackIntent::Previous),
            Intent::Playback(PlaybackIntent::Next),
            Intent::Playback(PlaybackIntent::SeekBy { delta_ms: 3000 }),
            Intent::Playback(PlaybackIntent::SeekBy { delta_ms: -3000 }),
            Intent::Playback(PlaybackIntent::SeekTo {
                ms: 12500,
                play: 42,
                sequence: 0
            }),
        ]
    );
    slice.status = PlayStatus::Paused;
    engine.set_playback(slice);
    WebRuntime.sleep_ms(0).await;
    assert!(media_matches("paused"));
    drop(session);
    assert!(restore_media());
}

#[wasm_bindgen(inline_js = r#"
export async function start_worker(module) {
    const bindings = new URL("./wasm-bindgen-test", location.href);
    const code = 'import init, {worker_entry} from ' + JSON.stringify(bindings.href) + ';' +
        'self.onmessage = async ({data}) => {' +
        ' try {' +
        '   if (data.module) { await init({module_or_path:data.module}); postMessage({}); }' +
        '   else postMessage({value: await worker_entry(data.job, data.port)});' +
        ' } catch (_) { postMessage({failure:true}); }' +
        '};';
    const url = URL.createObjectURL(new Blob([code], {type:"text/javascript"}));
    const worker = new Worker(url, {type:"module"});
    try {
        await send(worker, {module}, []);
        return worker;
    } catch (error) {
        worker.terminate();
        throw error;
    } finally { URL.revokeObjectURL(url); }
}
function send(worker, data, transfer) {
    return new Promise((resolve, reject) => {
        const label = data.job ?? "init";
        const timer = setTimeout(() => reject("worker timed out in " + label), 15000);
        worker.onmessage = e => {
            clearTimeout(timer);
            if (e.data.failure) reject("worker failed in " + label);
            else resolve(e.data.value);
        };
        worker.onerror = e => { clearTimeout(timer); e.preventDefault(); reject(e.message); };
        worker.postMessage(data, transfer);
    });
}
export function ask(worker, job, port) { return send(worker, {job,port}, port ? [port] : []); }
export function stop(worker) { worker.terminate(); }
export function stall_close() {
    FileSystemWritableFileStream.prototype.close = async function() {
        if (await navigator.locks.request("aurestia-files", {ifAvailable:true}, lock => !!lock))
            throw Error("missing write lock");
        postMessage({});
        await new Promise(() => {});
    };
}
export function lock_released() { return navigator.locks.request("aurestia-files", () => {}); }
export function fail_write() {
    const proto = FileSystemWritableFileStream.prototype;
    const write = proto.write;
    proto.write = function() {
        proto.write = write;
        throw new DOMException("quota", "QuotaExceededError");
    };
}

let calls;
export function mock_page() {
    calls = 0;
    navigator.storage.persist = async () => { ++calls; return false; };
    navigator.getBattery = async () => Object.assign(new EventTarget(), {level:0.37, charging:true});
    Object.defineProperty(navigator, "connection", {
        value:Object.assign(new EventTarget(), {saveData:true}), configurable:true
    });
}
export function persist_calls() { return calls; }
export function restore_page() {
    delete navigator.storage.persist;
    delete navigator.getBattery;
    delete navigator.connection;
}

export async function inspect(transplant) {
    const db = await new Promise((resolve,reject) => {
        const request = indexedDB.open("aurestia-platform");
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
    });
    try {
        const [key, row] = await new Promise((resolve,reject) => {
            const tx = db.transaction(["keys","secrets"], "readwrite");
            const key = tx.objectStore("keys").get("aes");
            const store = tx.objectStore("secrets");
            const row = store.get("login:demo");
            if (transplant) row.onsuccess = () => store.put(row.result, "login:other");
            tx.oncomplete = () => resolve([key.result,row.result]);
            tx.onabort = () => reject(tx.error);
        });
        if (!(key instanceof CryptoKey) || key.extractable || key.algorithm.name !== "AES-GCM" ||
            !(row instanceof Uint8Array)) throw Error("unexpected stored records");
        let refused = false;
        try { await crypto.subtle.exportKey("raw", key); } catch { refused = true; }
        if (!refused) throw Error("exportable key");
        return row;
    } finally { db.close(); }
}

export async function fixture_folder() {
    return (await navigator.storage.getDirectory()).getDirectoryHandle("fixture", {create:true});
}
export function fixture_file() { return new File([new Uint8Array([1,2,3])], "test.flac"); }
let promptCount, state, query, request;
export function permission_probe() {
    promptCount = 0;
    state = "granted";
    const proto = FileSystemHandle.prototype;
    query = proto.queryPermission;
    request = proto.requestPermission;
    proto.queryPermission = async () => state;
    proto.requestPermission = async () => { ++promptCount; return state = "granted"; };
}
export function require_prompt() { state = "prompt"; }
export function prompts() { return promptCount; }
export function restore_permissions() {
    FileSystemHandle.prototype.queryPermission = query;
    FileSystemHandle.prototype.requestPermission = request;
}

let handlers, position;
export function spy_media() {
    handlers = new Map();
    const session = navigator.mediaSession;
    session.setActionHandler = (name, handler) => {
        MediaSession.prototype.setActionHandler.call(session, name, handler);
        if (handler) handlers.set(name, handler);
        else handlers.delete(name);
    };
    session.setPositionState = state => {
        MediaSession.prototype.setPositionState.call(session, state);
        position = state;
    };
}
export function media_matches(state) {
    const session = navigator.mediaSession;
    return session.metadata?.title === "Evening" && session.metadata.artist === "Quartet" &&
        session.playbackState === state && position?.duration === 80 && position.position === 10;
}
export function press_buttons() {
    for (const action of ["pause","play","previoustrack","nexttrack","seekforward","seekbackward","seekto"])
        handlers.get(action)({action,seekOffset:3,seekTime:12.5});
}
export function restore_media() {
    const session = navigator.mediaSession;
    delete session.setActionHandler;
    delete session.setPositionState;
    return handlers.size === 0 && !session.metadata && session.playbackState === "none" && !position;
}
"#)]
extern "C" {
    fn start_worker(module: JsValue) -> Promise;
    fn ask(worker: &JsValue, job: &str, port: JsValue) -> Promise;
    fn stop(worker: &JsValue);
    fn stall_close();
    fn lock_released() -> Promise;
    fn fail_write();
    fn mock_page();
    fn persist_calls() -> u32;
    fn restore_page();
    fn inspect(transplant: bool) -> Promise;
    fn fixture_folder() -> Promise;
    fn fixture_file() -> File;
    fn permission_probe();
    fn require_prompt();
    fn prompts() -> u32;
    fn restore_permissions();
    fn spy_media();
    fn media_matches(state: &str) -> bool;
    fn press_buttons();
    fn restore_media() -> bool;
}
