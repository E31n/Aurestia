use std::io::{self, ErrorKind};

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
#[cfg(unix)]
use tokio::net::UnixStream as Stream;
#[cfg(windows)]
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient as Stream};

async fn connect() -> io::Result<Stream> {
    for i in 0..10 {
        #[cfg(windows)]
        if let Ok(pipe) = ClientOptions::new().open(format!(r"\\.\pipe\discord-ipc-{i}")) {
            return Ok(pipe);
        }
        #[cfg(unix)]
        {
            let base = std::env::var_os("XDG_RUNTIME_DIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir);
            for dir in ["", "app/com.discordapp.Discord", "snap.discord"] {
                if let Ok(pipe) = Stream::connect(base.join(dir).join(format!("discord-ipc-{i}"))).await {
                    return Ok(pipe);
                }
            }
        }
    }
    Err(ErrorKind::NotConnected.into())
}

fn frame(op: u32, data: Value) -> Vec<u8> {
    let body = data.to_string();
    let mut bytes = Vec::with_capacity(body.len() + 8);
    bytes.extend(op.to_le_bytes());
    bytes.extend((body.len() as u32).to_le_bytes());
    bytes.extend(body.as_bytes());
    bytes
}

fn handshake(id: &str) -> Vec<u8> {
    frame(0, json!({"v": 1, "client_id": id}))
}

fn command(activity: &Value, nonce: u64) -> Vec<u8> {
    let activity = super::sanitize_activity(activity);
    frame(
        1,
        json!({
            "cmd": "SET_ACTIVITY",
            "args": {"pid": std::process::id(), "activity": activity},
            "nonce": nonce.to_string(),
        }),
    )
}

pub(super) struct Session {
    stream: Stream,
    nonce: u64,
}

// Only a matching acknowledgement establishes that Discord accepted the update.
// Never log the response body: it can contain account or listening information.
async fn reply(
    stream: &mut (impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin),
    nonce: Option<u64>,
) -> io::Result<()> {
    let expected = nonce.map(|n| n.to_string());
    loop {
        let op = stream.read_u32_le().await?;
        let len = stream.read_u32_le().await?;
        if len > 64 * 1024 {
            return Err(ErrorKind::InvalidData.into());
        }
        let mut bytes = vec![0; len as usize];
        stream.read_exact(&mut bytes).await?;
        match op {
            1 => {}
            3 => {
                stream.write_u32_le(4).await?;
                stream.write_u32_le(len).await?;
                stream.write_all(&bytes).await?;
                continue;
            }
            4 => continue,
            _ => return Err(ErrorKind::NotConnected.into()),
        }
        let event = serde_json::from_slice::<Value>(&bytes)?;
        if event["evt"] == "ERROR" {
            tracing::warn!(code = ?event["data"]["code"].as_i64(), "Discord rejected IPC request");
            return Err(ErrorKind::InvalidData.into());
        }
        if let Some(ref expected) = expected {
            if event["cmd"] == "SET_ACTIVITY" && event["nonce"].as_str() == Some(expected.as_str()) {
                return Ok(());
            }
        } else if event["evt"] == "READY" {
            return Ok(());
        }
    }
}

impl super::Connection for Session {
    async fn open(id: &str) -> io::Result<Self> {
        let mut stream = connect().await?;
        stream.write_all(&handshake(id)).await?;
        reply(&mut stream, None).await?;
        Ok(Self { stream, nonce: 0 })
    }

    async fn publish(&mut self, activity: &Value) -> io::Result<()> {
        self.nonce += 1;
        self.stream.write_all(&command(activity, self.nonce)).await?;
        reply(&mut self.stream, Some(self.nonce)).await
    }
    async fn disconnected(&mut self) {
        let mut buf = [0; 1024];
        while let Ok(1..) = self.stream.read(&mut buf).await {}
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Never wait for a peer on exit. Closing the IPC stream also removes this process's activity.
        let _ = self.stream.try_write(&command(&Value::Null, self.nonce + 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn acknowledgement_checks_nonce_and_rejection() {
        let (mut client, mut peer) = tokio::io::duplex(2048);
        for event in [
            json!({"cmd":"SET_ACTIVITY", "nonce":"1"}),
            json!({"cmd":"SET_ACTIVITY", "nonce":"2", "evt":"ERROR", "data":{"code":4000}}),
            json!({"cmd":"SET_ACTIVITY", "nonce":"3", "evt":null}),
        ] {
            peer.write_all(&frame(1, event)).await.expect("send response");
        }
        drop(peer);
        assert_eq!(
            reply(&mut client, Some(2)).await.expect_err("rejected").kind(),
            ErrorKind::InvalidData
        );
        reply(&mut client, Some(3)).await.expect("accepted");
    }

    #[tokio::test]
    #[ignore = "requires a running Discord desktop client"]
    async fn local_discord_accepts_clear_for_test_process() {
        use super::super::Connection;
        let mut session = Session::open(super::super::DEFAULT_APPLICATION_ID)
            .await
            .expect("READY");
        session
            .publish(&Value::Null)
            .await
            .expect("SET_ACTIVITY acknowledgement");
    }

    fn decode(bytes: &[u8]) -> Value {
        let len = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
        serde_json::from_slice(&bytes[8..8 + len]).expect("valid frame json")
    }

    #[test]
    fn handshake_preserves_the_full_client_id_as_text() {
        let bytes = handshake(super::super::DEFAULT_APPLICATION_ID);
        assert_eq!(&bytes[..4], &0_u32.to_le_bytes());
        assert_eq!(decode(&bytes), json!({"v": 1, "client_id": "1586247275464630294"}));
    }

    #[test]
    fn command_sanitizes_large_image_urls() {
        let bad = json!({
            "details": "Song",
            "state": "Artist",
            "assets": {
                "large_image": "http://192.168.1.5:4533/rest/getCoverArt",
                "large_text": "Private Album"
            }
        });
        let parsed = decode(&command(&bad, 1));
        assert_eq!(
            parsed["args"]["activity"],
            json!({"details": "Song", "state": "Artist"})
        );

        let good = json!({
            "details": "Song",
            "state": "Artist",
            "assets": {
                "large_image": "https://coverartarchive.org/release-group/mbid-1/front-1200",
                "large_text": "Public Album"
            }
        });
        let parsed = decode(&command(&good, 2));
        assert_eq!(parsed["args"]["activity"], good);

        let asset_key = json!({
            "details": "Song",
            "state": "Artist",
            "assets": {
                "large_image": "aurestia_logo",
                "large_text": "Public Album"
            }
        });
        let parsed = decode(&command(&asset_key, 3));
        assert_eq!(parsed["args"]["activity"], asset_key);
    }
}
