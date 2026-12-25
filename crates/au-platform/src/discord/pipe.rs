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

fn command(activity: &Value, nonce: u64) -> Vec<u8> {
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

impl super::Connection for Session {
    async fn open(id: &str) -> io::Result<Self> {
        let mut stream = connect().await?;
        stream.write_all(&frame(0, json!({"v": 1, "client_id": id}))).await?;
        let op = stream.read_u32_le().await?;
        let len = stream.read_u32_le().await?;
        if op != 1 || len > 64 * 1024 {
            return Err(ErrorKind::InvalidData.into());
        }
        let mut bytes = vec![0; len as usize];
        stream.read_exact(&mut bytes).await?;
        if serde_json::from_slice::<Value>(&bytes)?["evt"] != "READY" {
            return Err(ErrorKind::NotConnected.into());
        }
        Ok(Self { stream, nonce: 0 })
    }

    async fn publish(&mut self, activity: &Value) -> io::Result<()> {
        self.nonce += 1;
        self.stream.write_all(&command(activity, self.nonce)).await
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
