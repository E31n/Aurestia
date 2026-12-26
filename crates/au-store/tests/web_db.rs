//! The engine's dedicated worker, real SQLite and the origin's private file system.
#![cfg(test)]
#![cfg(target_family = "wasm")]

use au_contracts::error::{CoreError, ErrorCode};
use au_store::db::{Db, DbConfig, DbLocation, MIGRATIONS, Recovered};
use au_store::library::LibraryRepo;
use au_store::search::SearchRepo;
use au_testkit::FakeRuntime;
use js_sys::Promise;
use wasm_bindgen::prelude::*;
use wasm_bindgen_test::{console_log, wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_dedicated_worker);

#[path = "library/cases.rs"]
mod cases;
#[path = "library/cases_join.rs"]
mod cases_join;
#[path = "library/cases_lists.rs"]
mod cases_lists;
#[path = "library/cases_remove.rs"]
mod cases_remove;
#[path = "library/cases_sources.rs"]
mod cases_sources;
#[path = "library/harness.rs"]
mod harness;
#[path = "library/perf.rs"]
mod perf;
#[path = "library/random.rs"]
mod random;
mod search;
#[path = "library/songs.rs"]
mod songs;
#[path = "library/songs_a.rs"]
mod songs_a;
#[path = "library/songs_a_more.rs"]
mod songs_a_more;
#[path = "library/songs_a_orders.rs"]
mod songs_a_orders;
#[path = "library/songs_b.rs"]
mod songs_b;
#[path = "library/songs_b_more.rs"]
mod songs_b_more;

#[wasm_bindgen_test]
async fn all_repository_tests_run_here_too() {
    cases::same_song_from_two_sources_is_one_track().await;
    cases::different_length_stays_apart().await;
    cases::deluxe_and_original_both_complete().await;
    songs::run().await;
    cases_join::join_and_split().await;
    cases_join::own_lyrics_follow_a_joined_song().await;
    cases_sources::disabled_source_hides_and_returns().await;
    cases_sources::next_source_speaks_for_itself().await;
    cases_remove::removing_source_keeps_what_the_user_touched().await;
    cases_lists::known_lists_every_item().await;
    cases_lists::compilation_is_one_album().await;
    cases_lists::folder_listing_matches_disk().await;
    perf::paging_is_stable().await;
    perf::pages_meet_the_budget().await;
    perf::main_lists_read_from_indexes().await;
    perf::every_list_is_quick_at_once().await;
    search::prefix_and_any_order().await;
    search::accents_do_not_matter().await;
    search::typo_is_forgiven().await;
    search::exact_title_wins().await;
    search::lyrics_line_is_found().await;
    search::odd_input_is_safe().await;
    search::meets_budget().await;
    search::warm_and_reindex_keep_the_list_current().await;
}

async fn open(name: &str, clock: std::sync::Arc<FakeRuntime>) -> Result<Db, CoreError> {
    Db::open(
        DbConfig {
            location: DbLocation::Opfs(name.into()),
            readers: 4,
        },
        clock,
    )
    .await
}

#[wasm_bindgen_test]
async fn journal_mode_is_read_back() {
    let db = open("journal.db", FakeRuntime::new()).await.unwrap();
    let mode = harness::column_string(&db, "PRAGMA journal_mode", vec![]).await;
    assert_eq!(mode, ["truncate"]);
    for (pragma, expected) in [
        ("PRAGMA foreign_keys", 1),
        ("PRAGMA synchronous", 1),
        ("PRAGMA busy_timeout", 5000),
        ("PRAGMA temp_store", 2),
        ("PRAGMA user_version", i64::from(MIGRATIONS.last().unwrap().version)),
    ] {
        assert_eq!(harness::scalar(&db, pragma, vec![]).await, expected, "{pragma}");
    }
    db.read(|conn| conn.execute("DELETE FROM settings", []))
        .await
        .expect_err("readers are read-only");
}

#[wasm_bindgen_test]
async fn second_tab_is_told() {
    let db = open("first.db", FakeRuntime::new()).await.unwrap();
    let other = db.clone();
    drop(db);
    assert!(!lock_available().await.unwrap().as_bool().unwrap());
    let error = open("second.db", FakeRuntime::new()).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Conflict);
    drop(other);
    let reopened = open("second.db", FakeRuntime::new()).await.unwrap();
    reopened.integrity().await.unwrap();
}

#[wasm_bindgen_test]
async fn quota_exceeded_is_storage_full() {
    let db = open("quota.db", FakeRuntime::new()).await.unwrap();
    fail_next_write();
    let result = db
        .write("quota", |tx| {
            tx.execute("INSERT INTO settings VALUES ('oversize', '1')", [])
        })
        .await;
    assert!(restore_write(), "the VFS must have attempted a write");
    assert_eq!(result.unwrap_err().code, ErrorCode::StorageFull);
    db.integrity().await.unwrap();
    assert_eq!(harness::scalar(&db, "SELECT count(*) FROM settings", vec![]).await, 0);
}

#[wasm_bindgen_test]
async fn data_survives_reload() {
    let db = open("reload.db", FakeRuntime::new()).await.unwrap();
    let write = db.write("committed", |tx| {
        tx.execute("INSERT INTO settings VALUES ('value', '42')", [])
    });
    let read = db.read(|conn| conn.query_row("SELECT count(*) FROM settings", [], |row| row.get::<_, i64>(0)));
    drop(db);
    assert_eq!(read.await.unwrap(), 1);
    assert_eq!(write.await.unwrap(), 1);

    // The child uses this same test module. Killing it must free both the lock and the sync access handles.
    interrupt_writer(wasm_bindgen::module()).await.unwrap();
    let db = open("reload.db", FakeRuntime::new()).await.unwrap();
    assert_eq!(db.recovered(), None, "SQLite should roll back the hot journal itself");
    db.integrity().await.unwrap();
    let values = harness::column_string(&db, "SELECT value_json FROM settings", vec![]).await;
    assert_eq!(values, ["42"]);
}

#[wasm_bindgen]
pub async fn dirty_pages() -> Result<(), JsValue> {
    let db = open("reload.db", FakeRuntime::new()).await.map_err(|e| e.to_string())?;
    db.write::<()>("interrupted", |tx| {
        assert_eq!(tx.execute("UPDATE settings SET value_json = '0'", [])?, 1);
        tx.cache_flush()?;
        // Escape the worker without running Rust destructors, which would roll the transaction back.
        dirty();
        wasm_bindgen::throw_str("interrupted")
    })
    .await
    .map_err(|e| e.to_string().into())
}

#[wasm_bindgen_test]
async fn manual_backup_is_a_separate_database() {
    let db = open("original.db", FakeRuntime::new()).await.unwrap();
    db.write("save", |tx| {
        tx.execute("INSERT INTO settings VALUES ('before', '1')", [])
    })
    .await
    .unwrap();
    db.backup_to("snapshot.db").await.unwrap();
    db.write("change", |tx| tx.execute("DELETE FROM settings", []))
        .await
        .unwrap();
    drop(db);
    let snapshot = open("snapshot.db", FakeRuntime::new()).await.unwrap();
    snapshot.integrity().await.unwrap();
    assert_eq!(
        harness::scalar(&snapshot, "SELECT count(*) FROM settings", vec![]).await,
        1
    );
}

#[wasm_bindgen_test]
async fn restores_daily_snapshot_after_corruption() {
    let clock = FakeRuntime::new();
    let db = open("restore.db", clock.clone()).await.unwrap();
    db.write("save", |tx| tx.execute("INSERT INTO settings VALUES ('kept', '1')", []))
        .await
        .unwrap();
    drop(db);
    clock.advance_ms(86_400_000);
    let db = open("restore.db", clock.clone()).await.unwrap();
    db.write("damage", |tx| {
        tx.execute_batch(
            "PRAGMA writable_schema=ON;
             UPDATE sqlite_schema SET sql='damaged' WHERE name='settings';
             PRAGMA writable_schema=OFF;",
        )
    })
    .await
    .unwrap();
    drop(db);
    let db = open("restore.db", clock).await.unwrap();
    assert_eq!(
        db.recovered(),
        Some(Recovered::Backup {
            from: au_testkit::START + 86_400_000
        })
    );
    assert_eq!(harness::scalar(&db, "SELECT count(*) FROM settings", vec![]).await, 1);
    db.integrity().await.unwrap();
}

#[wasm_bindgen_test]
async fn import_and_search_fifty_thousand_tracks() {
    let db = open("large.db", FakeRuntime::new()).await.unwrap();
    let source = harness::add_source(&db, "Generated", "local").await;
    let library = LibraryRepo::new(db.clone());
    let tracks = perf::generated(50_000);
    start_probe();
    let start = now();
    let stats = library.upsert(source, tracks).await.unwrap();
    let elapsed = now() - start;
    let worst = stop_probe();
    assert!(worst > 0.0, "no worker message was handled during the import");
    assert_eq!((stats.new_tracks, stats.new_versions), (50_000, 50_000));
    console_log!("50,000 tracks in {elapsed:.1} ms, longest worker message delay {worst:.1} ms");
    drop(library);
    drop(db);

    let db = open("large.db", FakeRuntime::new()).await.unwrap();
    assert_eq!(LibraryRepo::new(db.clone()).counts().await.unwrap().tracks, 50_000);
    let search = SearchRepo::new(db);
    search.warm().await.unwrap();
    let mut times = Vec::new();
    for turn in 0..400 {
        let query = [
            "g",
            "co",
            "glass",
            "hidden",
            "quiet sky",
            "copper",
            "lunar",
            "silver",
            "paper",
            "月",
        ][turn % 10];
        let start = now();
        let hits = search.search(query, 20).await.unwrap();
        times.push(now() - start);
        assert!(!hits.tracks.is_empty(), "no tracks for {query}");
    }
    times.sort_by(f64::total_cmp);
    console_log!("400 warm queries, p95 {:.2} ms, worst {:.2} ms", times[379], times[399]);
    if !cfg!(debug_assertions) {
        assert!(worst <= 100.0, "worker messages waited {worst:.1} ms during import");
    }
}

// Only the test runner's own local JS bindings are needed in the child. Pass the compiled module directly.
#[wasm_bindgen(inline_js = r#"
export function lock_available() {
    return navigator.locks.request("aurestia-db", {ifAvailable: true}, lock => !!lock);
}
export function dirty() {
    self.addEventListener("error", event => event.preventDefault(), {once: true});
    self.postMessage("dirty");
}
export async function interrupt_writer(module) {
    const bindings = new URL("./wasm-bindgen-test", self.location.href);
    const code = 'import init, {dirty_pages} from ' + JSON.stringify(bindings.href) + ';' +
        'self.onmessage = async event => {' +
        '  try {' +
        '    await init({module_or_path: event.data});' +
        '    await dirty_pages();' +
        '    self.postMessage("unexpected commit");' +
        '  } catch (error) { self.postMessage(String(error)); }' +
        '};';
    const url = URL.createObjectURL(new Blob([code], {type: "text/javascript"}));
    const writer = new Worker(url, {type: "module"});
    try {
        await new Promise((resolve, reject) => {
            writer.onmessage = e => e.data === "dirty" ? resolve() : reject(e.data);
            writer.onerror = e => { e.preventDefault(); reject(e.message); };
            writer.postMessage(module);
        });
        if (await lock_available()) throw new Error("writer did not own the Web Lock");
    } finally {
        writer.terminate();
        URL.revokeObjectURL(url);
    }
    await navigator.locks.request("aurestia-db", () => {});
}

let originalWrite, failed;
export function fail_next_write() {
    const proto = FileSystemSyncAccessHandle.prototype;
    originalWrite = proto.write;
    failed = false;
    proto.write = function(...args) {
        // sahpool stores names in a 4096-byte header. Exercise SQLite data I/O, not slot assignment.
        if (args[1]?.at < 4096) return originalWrite.apply(this, args);
        proto.write = originalWrite;
        failed = true;
        throw new DOMException("test quota", "QuotaExceededError");
    };
}
export function restore_write() {
    FileSystemSyncAccessHandle.prototype.write = originalWrite;
    return failed;
}

export function now() { return performance.now(); }
let probe, sent, longest;
export function start_probe() {
    probe = new MessageChannel();
    longest = 0;
    const send = () => {
        sent = now();
        probe.port2.postMessage(null);
    };
    probe.port1.onmessage = () => {
        longest = Math.max(longest, now() - sent);
        send();
    };
    send();
}
export function stop_probe() {
    probe.port1.close();
    probe.port2.close();
    return longest > 0 ? Math.max(longest, now() - sent) : 0;
}
"#)]
extern "C" {
    fn lock_available() -> Promise;
    fn interrupt_writer(module: JsValue) -> Promise;
    fn dirty();
    fn fail_next_write();
    fn restore_write() -> bool;
    fn now() -> f64;
    fn start_probe();
    fn stop_probe() -> f64;
}
