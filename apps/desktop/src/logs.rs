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
    let Ok(file) = LogWriter::new(directory) else {
        return;
    };
    let (send, receive) = mpsc::channel::<Vec<u8>>(512);
    let lines = Lines(send);
    let _ = tracing_subscriber::fmt()
        .with_max_level(level)
        .with_ansi(false)
        .with_writer(move || lines.clone())
        .try_init();
    rt.spawn("desktop logs", Box::pin(save(receive, file))).detach();
}

async fn save(mut lines: mpsc::Receiver<Vec<u8>>, mut file: impl Write) {
    while let Some(bytes) = lines.recv().await {
        // A full disk or a file that is briefly locked costs this line, not the rest of the session.
        let _ = file.write_all(&bytes);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    /// Fails once, then keeps what it gets.
    struct Flaky {
        failed: bool,
        kept: Arc<Mutex<Vec<u8>>>,
    }

    impl Write for Flaky {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if !self.failed {
                self.failed = true;
                return Err(io::ErrorKind::StorageFull.into());
            }
            self.kept.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_failed_write_does_not_end_the_log() {
        let (send, receive) = mpsc::channel(4);
        for line in ["lost\n", "second\n", "third\n"] {
            send.try_send(line.as_bytes().to_vec()).unwrap();
        }
        drop(send);
        let kept = Arc::new(Mutex::new(Vec::new()));
        let file = Flaky {
            failed: false,
            kept: kept.clone(),
        };
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(save(receive, file));
        assert_eq!(*kept.lock().unwrap(), b"second\nthird\n");
    }

    #[test]
    fn events_with_paths_are_left_out() {
        let (send, mut receive) = mpsc::channel(4);
        let mut lines = Lines(send);
        for line in [
            "opened /srv/music/song.flac\n",
            "opened D:\\Music\\song.flac\n",
            "ready\n",
        ] {
            lines.write_all(line.as_bytes()).unwrap();
        }
        assert_eq!(receive.try_recv().unwrap(), b"ready\n");
        assert!(receive.try_recv().is_err());
    }
}
