//! Loopback Subsonic library for Playwright. No real music or credentials.
#[cfg(not(target_family = "wasm"))]
#[tokio::main(flavor = "current_thread")]
async fn main() -> std::io::Result<()> {
    use au_testkit::{FixtureServer, Route, audio_files};
    use serde_json::{Value, json};
    use std::io::Write;

    fn response(method: &str, mut fields: Value) -> Route {
        fields["status"] = json!("ok");
        fields["version"] = json!("1.16.1");
        let body = json!({"subsonic-response": fields}).to_string();
        Route::new(&format!("/rest/{method}.view"), body).kind("application/json")
    }

    let sound = audio_files::wav(&audio_files::sine(220.0, 30.0, 48000), 48000, 1);
    let song = json!({
        "id":"one","parent":"album","title":"Glass Lantern","artist":"Sunday",
        "album":"Harbour","isDir":false,"size":sound.len(),"duration":30,"suffix":"wav",
        "contentType":"audio/wav","bitDepth":16,"samplingRate":48000,"channelCount":1,
        "path":"Harbour/Glass Lantern.wav","created":"2025-01-01T00:00:00Z"
    });
    let mut album = json!({"id":"album","name":"Harbour","artist":"Sunday","songCount":1,
        "duration":30,"created":"2025-01-01T00:00:00Z"});
    let list = response("getAlbumList2", json!({"albumList2":{"album":[album]}}));
    album["song"] = json!([song]);
    let routes = vec![
        response("ping", json!({"type":"navidrome","serverVersion":"test"})),
        response("getOpenSubsonicExtensions", json!({"openSubsonicExtensions":[]})),
        response("getScanStatus", json!({"scanStatus":{"scanning":false,"count":1}})),
        list,
        response("getAlbum", json!({"album":album})),
        response("getSong", json!({"song":song})),
        response("getPlaylists", json!({"playlists":{"playlist":[]}})),
        Route::new("/rest/stream.view", sound.clone()).kind("audio/wav"),
        Route::new("/rest/download.view", sound).kind("audio/wav"),
    ]
    .into_iter()
    .map(|route| {
        route
            .header("Access-Control-Allow-Origin", "*")
            .header("Access-Control-Allow-Methods", "GET, HEAD, POST, OPTIONS")
            .header("Access-Control-Allow-Headers", "*")
            .header("Access-Control-Expose-Headers", "Accept-Ranges, Content-Range")
    })
    .collect();
    let server = FixtureServer::try_start(routes).await?;
    writeln!(std::io::stdout(), "{}", server.url())?;
    std::future::pending().await
}

#[cfg(target_family = "wasm")]
fn main() {}
