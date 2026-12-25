//! Starting a plugin, and ending it together with everything it started itself.

use std::fs::{self, File};
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// What a plugin gets to know: in its environment, so that a plugin can be a script of any language.
pub struct Launch<'a> {
    pub folder: &'a Path,
    pub run: &'a [String],
    pub port: u16,
    pub token: &'a str,
    /// Where it may keep files.
    pub data: &'a Path,
    /// A JSON object with a text for every setting.
    pub settings: &'a str,
    /// Gets everything it prints. Begins anew with every start.
    pub log: &'a Path,
}

/// A running plugin. Dropping it ends it.
pub struct Process {
    child: Child,
    family: family::Family,
}

impl Process {
    pub fn start(launch: &Launch<'_>) -> io::Result<Self> {
        let (program, arguments) = launch
            .run
            .split_first()
            .ok_or_else(|| io::Error::other("nothing to run"))?;
        fs::create_dir_all(launch.data)?;
        if let Some(folder) = launch.log.parent() {
            fs::create_dir_all(folder)?;
        }
        let log = File::create(launch.log)?;
        let mut command = Command::new(program_path(launch.folder, program));
        command
            .args(arguments)
            .current_dir(launch.folder)
            .env("AURESTIA_PLUGIN_PORT", launch.port.to_string())
            .env("AURESTIA_PLUGIN_TOKEN", launch.token)
            .env("AURESTIA_PLUGIN_DATA", launch.data)
            .env("AURESTIA_PLUGIN_SETTINGS", launch.settings)
            .env("PYTHONUTF8", "1")
            .env("PYTHONUNBUFFERED", "1")
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log);
        family::prepare(&mut command);
        let mut child = command.spawn()?;
        match family::Family::of(&child) {
            Ok(family) => Ok(Self { child, family }),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(error)
            }
        }
    }

    pub fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.family.end();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `./program` lies in the folder of the plugin, everything else is looked for by the system.
fn program_path(folder: &Path, program: &str) -> PathBuf {
    match program.strip_prefix("./") {
        Some(own) => folder.join(own),
        None => PathBuf::from(program),
    }
}

/// A port nobody uses. `wanted` when it is still free.
pub fn free_port(wanted: Option<u16>) -> io::Result<u16> {
    if let Some(port) = wanted.filter(|port| *port >= 1024)
        && TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok()
    {
        return Ok(port);
    }
    Ok(TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port())
}

/// Whether somebody answers there.
pub fn listens(port: u16) -> bool {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    TcpStream::connect_timeout(&address, Duration::from_millis(100)).is_ok()
}

/// The last line of a log that says something.
pub fn last_words(log: &Path) -> Option<String> {
    let mut file = File::open(log).ok()?;
    let long = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(long.saturating_sub(4096))).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let line = text.lines().rev().map(str::trim).find(|line| !line.is_empty())?;
    Some(line.chars().filter(|c| !c.is_control()).take(300).collect())
}

/// A job: Windows ends all processes in it when its last handle closes, also when this app crashes.
#[cfg(windows)]
mod family {
    use std::io;
    use std::os::windows::io::AsRawHandle as _;
    use std::os::windows::process::CommandExt as _;
    use std::process::{Child, Command};

    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
        TerminateJobObject,
    };
    use windows::core::PCWSTR;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    pub fn prepare(command: &mut Command) {
        command.creation_flags(CREATE_NO_WINDOW);
    }

    pub struct Family(HANDLE);

    // SAFETY: the handle of a job may be used and closed from any thread, and only this value owns it.
    unsafe impl Send for Family {}

    impl Family {
        pub fn of(child: &Child) -> io::Result<Self> {
            // SAFETY: no name and no attributes; the new handle belongs to `job`, which closes it.
            let job = Self(unsafe { CreateJobObjectW(None, PCWSTR::null()) }.map_err(io::Error::other)?);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: the pointer and the size belong to `limits`, which lives through the call.
            unsafe {
                SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    (&raw const limits).cast(),
                    size_of_val(&limits) as u32,
                )
            }
            .map_err(io::Error::other)?;
            // SAFETY: `child` is borrowed, so its handle is open.
            unsafe { AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle())) }.map_err(io::Error::other)?;
            Ok(job)
        }

        pub fn end(&self) {
            // SAFETY: the handle is open until this value is dropped.
            let _ = unsafe { TerminateJobObject(self.0, 1) };
        }
    }

    impl Drop for Family {
        fn drop(&mut self) {
            // SAFETY: the handle is ours and closed once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

/// A process group, which can be ended as one.
#[cfg(not(windows))]
mod family {
    use std::io;
    use std::os::unix::process::CommandExt as _;
    use std::process::{Child, Command, Stdio};

    pub fn prepare(command: &mut Command) {
        command.process_group(0);
    }

    pub struct Family(u32);

    impl Family {
        pub fn of(child: &Child) -> io::Result<Self> {
            Ok(Self(child.id()))
        }

        pub fn end(&self) {
            let _ = Command::new("kill")
                .args(["-KILL", "--", &format!("-{}", self.0)])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}
