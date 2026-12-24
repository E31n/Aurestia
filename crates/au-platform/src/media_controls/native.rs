//! The real system player through souvlaki: SMTC on Windows, MPRIS on Linux, Now Playing on macOS.

use std::ffi::c_void;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use au_contracts::error::{CoreError, ErrorCode};
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig, SeekDirection,
};

use super::system::{PlaybackState, Song, System, SystemEvent, SystemHandler};

const DISPLAY_NAME: &str = "Aurestia";
/// souvlaki puts `org.mpris.MediaPlayer2.` in front of this, making `org.mpris.MediaPlayer2.aurestia`.
const DBUS_NAME: &str = "aurestia";

/// Keeps souvlaki's handle on a thread of its own: its methods take `&mut self`, and it is not `Send` everywhere.
pub(crate) struct SouvlakiSystem {
    commands: Mutex<Sender<Command>>,
}

enum Command {
    Attach(SystemHandler, Sender<Result<(), CoreError>>),
    Song(Option<Song>),
    Playback(PlaybackState),
    Volume(f64),
    Shuffle(Option<bool>),
}

impl SouvlakiSystem {
    /// Starts the system player. `hwnd` is the window handle on Windows; other systems ignore it.
    pub(crate) fn start(hwnd: Option<usize>) -> Result<Self, CoreError> {
        let (commands, receiver) = mpsc::channel::<Command>();
        let (ready, started) = mpsc::channel::<Result<(), CoreError>>();
        let _thread = thread::Builder::new()
            .name("aurestia-media-controls".into())
            .spawn(move || run(hwnd, receiver, ready))
            .map_err(|_| CoreError::new(ErrorCode::Internal, "cannot start the media controls thread"))?;
        match started.recv() {
            Ok(Ok(())) => Ok(Self {
                commands: Mutex::new(commands),
            }),
            Ok(Err(error)) => Err(error),
            Err(_) => Err(CoreError::new(
                ErrorCode::Internal,
                "the media controls thread stopped before it started",
            )),
        }
    }

    fn send(&self, command: Command) -> Result<(), CoreError> {
        let commands = self.commands.lock().unwrap_or_else(PoisonError::into_inner);
        commands
            .send(command)
            .map_err(|_| CoreError::new(ErrorCode::Internal, "the media controls thread is gone"))
    }
}

impl System for SouvlakiSystem {
    fn set_song(&self, song: Option<&Song>) -> Result<(), CoreError> {
        self.send(Command::Song(song.cloned()))
    }

    fn set_playback(&self, state: PlaybackState) -> Result<(), CoreError> {
        self.send(Command::Playback(state))
    }

    fn set_volume(&self, volume: f64) -> Result<(), CoreError> {
        self.send(Command::Volume(volume))
    }

    fn set_shuffle(&self, on: Option<bool>) -> Result<(), CoreError> {
        self.send(Command::Shuffle(on))
    }

    fn attach(&self, handler: SystemHandler) -> Result<(), CoreError> {
        let (reply, answer) = mpsc::channel();
        self.send(Command::Attach(handler, reply))?;
        match answer.recv() {
            Ok(result) => result,
            Err(_) => Err(CoreError::new(
                ErrorCode::Internal,
                "the media controls thread stopped before it attached",
            )),
        }
    }
}

fn run(hwnd: Option<usize>, commands: Receiver<Command>, ready: Sender<Result<(), CoreError>>) {
    let config = PlatformConfig {
        display_name: DISPLAY_NAME,
        dbus_name: DBUS_NAME,
        hwnd: hwnd.map(|value| value as *mut c_void),
    };
    let mut controls = match MediaControls::new(config) {
        Ok(controls) => controls,
        Err(error) => {
            let _ = ready.send(Err(CoreError::new(
                ErrorCode::DeviceUnavailable,
                format!("the system player did not start: {error}"),
            )));
            return;
        }
    };
    if ready.send(Ok(())).is_err() {
        return;
    }

    while let Ok(command) = commands.recv() {
        match command {
            Command::Attach(handler, reply) => {
                let attached = controls.attach(move |event| {
                    if let Some(event) = translate(event) {
                        handler(event);
                    }
                });
                let result = attached.map_err(|error| {
                    CoreError::new(
                        ErrorCode::DeviceUnavailable,
                        format!("the system player did not attach: {error}"),
                    )
                });
                let failed = result.is_err();
                let _ = reply.send(result);
                if failed {
                    break;
                }
            }
            Command::Song(song) => set_song(&mut controls, song),
            Command::Playback(state) => set_playback(&mut controls, state),
            Command::Volume(volume) => set_volume(&mut controls, volume),
            Command::Shuffle(on) => set_shuffle(&mut controls, on),
        }
    }
}

fn set_song(controls: &mut MediaControls, song: Option<Song>) {
    let result = match &song {
        Some(song) => {
            let cover = song.cover.as_deref().map(cover_url);
            controls.set_metadata(MediaMetadata {
                title: Some(song.title.as_str()),
                artist: Some(song.artist.as_str()),
                album: song.album.as_deref(),
                cover_url: cover.as_deref(),
                duration: Some(Duration::from_millis(u64::from(song.duration_ms))),
            })
        }
        None => controls.set_metadata(MediaMetadata {
            title: Some(""),
            artist: Some(""),
            album: Some(""),
            cover_url: None,
            duration: Some(Duration::ZERO),
        }),
    };
    if let Err(error) = result {
        tracing::warn!(%error, "the system player did not take the song");
    }
}

fn set_playback(controls: &mut MediaControls, state: PlaybackState) {
    let playback = match state {
        PlaybackState::Stopped => MediaPlayback::Stopped,
        PlaybackState::Playing { position_ms } => MediaPlayback::Playing {
            progress: Some(MediaPosition(Duration::from_millis(u64::from(position_ms)))),
        },
        PlaybackState::Paused { position_ms } => MediaPlayback::Paused {
            progress: Some(MediaPosition(Duration::from_millis(u64::from(position_ms)))),
        },
    };
    if let Err(error) = controls.set_playback(playback) {
        tracing::warn!(%error, "the system player did not take the playback state");
    }
}

#[cfg(target_os = "linux")]
fn set_volume(controls: &mut MediaControls, volume: f64) {
    if let Err(error) = controls.set_volume(volume) {
        tracing::warn!(%error, "the system player did not take the volume");
    }
}

#[cfg(not(target_os = "linux"))]
fn set_volume(_controls: &mut MediaControls, _volume: f64) {}

#[cfg(target_os = "macos")]
fn set_shuffle(controls: &mut MediaControls, on: Option<bool>) {
    if let Err(error) = controls.set_shuffle(on) {
        tracing::warn!(%error, "the system player did not take the shuffle state");
    }
}

#[cfg(not(target_os = "macos"))]
fn set_shuffle(_controls: &mut MediaControls, _on: Option<bool>) {}

fn translate(event: MediaControlEvent) -> Option<SystemEvent> {
    match event {
        MediaControlEvent::Play => Some(SystemEvent::Play),
        MediaControlEvent::Pause => Some(SystemEvent::Pause),
        MediaControlEvent::Toggle => Some(SystemEvent::Toggle),
        MediaControlEvent::Stop => Some(SystemEvent::Stop),
        MediaControlEvent::Next => Some(SystemEvent::Next),
        MediaControlEvent::Previous => Some(SystemEvent::Previous),
        MediaControlEvent::Seek(direction) => Some(SystemEvent::Seek {
            forward: forward(direction),
        }),
        MediaControlEvent::SeekBy(direction, duration) => {
            let ms = i32::try_from(duration.as_millis()).unwrap_or(i32::MAX);
            let delta_ms = if forward(direction) { ms } else { -ms };
            Some(SystemEvent::SeekBy { delta_ms })
        }
        MediaControlEvent::SetPosition(position) => {
            let ms = u32::try_from(position.0.as_millis()).unwrap_or(u32::MAX);
            Some(SystemEvent::SetPosition { ms })
        }
        MediaControlEvent::SetVolume(value) => Some(SystemEvent::SetVolume { value }),
        MediaControlEvent::SetShuffle(on) => Some(SystemEvent::SetShuffle { on }),
        MediaControlEvent::Raise => Some(SystemEvent::Raise),
        MediaControlEvent::Quit => Some(SystemEvent::Quit),
        _ => None,
    }
}

fn forward(direction: SeekDirection) -> bool {
    matches!(direction, SeekDirection::Forward)
}

/// Makes a path or an address fit for souvlaki: web URLs pass through, local paths become `file://` URLs.
#[cfg(target_os = "windows")]
fn cover_url(value: &str) -> String {
    if value.starts_with("http://") || value.starts_with("https://") {
        return value.to_string();
    }
    // Souvlaki's Windows backend removes `file://` and hands the rest to GetFileFromPathAsync.
    let path = value.strip_prefix("file://").unwrap_or(value);
    let path = match path.strip_prefix('/') {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest,
        _ => path,
    };
    format!("file://{}", path.replace('/', "\\"))
}

#[cfg(not(target_os = "windows"))]
fn cover_url(value: &str) -> String {
    if value.starts_with("http://") || value.starts_with("https://") || value.starts_with("file://") {
        value.to_string()
    } else {
        file_url(value)
    }
}

#[cfg(not(target_os = "windows"))]
fn file_url(path: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut url = String::from("file://");
    if !path.starts_with('/') {
        url.push('/');
    }
    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => url.push(char::from(byte)),
            _ => {
                url.push('%');
                url.push(char::from(HEX[usize::from(byte >> 4)]));
                url.push(char::from(HEX[usize::from(byte & 0x0f)]));
            }
        }
    }
    url
}
