//! Keep file writes off the window and audio threads.

use std::io::{self, Write};
use std::path::Path;

use au_contracts::rt::Runtime;
use au_platform::paths::LogWriter;
use tokio::sync::mpsc;
use tracing::Level;

#[derive(Clone)]
struct Lines(mpsc::Sender<Vec<u8>>);

impl Write for Lines {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // The formatter writes one complete event. A path outside the home folder would survive
        // the platform writer's home redaction, so discard events containing path separators.
        if !bytes.contains(&b'/') && !bytes.contains(&b'\\') {
            let _ = self.0.try_send(bytes.to_vec());
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub fn init(rt: &dyn Runtime, directory: &Path, level: Level) {
    let Ok(mut file) = LogWriter::new(directory) else {
        return;
    };
    let (send, mut receive) = mpsc::channel::<Vec<u8>>(512);
    let lines = Lines(send);
    let _ = tracing_subscriber::fmt()
        .with_max_level(level)
        .with_ansi(false)
        .with_writer(move || lines.clone())
        .try_init();
    rt.spawn(
        "desktop logs",
        Box::pin(async move {
            while let Some(bytes) = receive.recv().await {
                if file.write_all(&bytes).is_err() {
                    break;
                }
            }
        }),
    )
    .detach();
}
