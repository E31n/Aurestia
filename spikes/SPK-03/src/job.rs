//! The child gets its case only after assignment and verification of both limits.
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    process::Child,
    ptr,
};
use windows_sys::Win32::{
    Foundation::HANDLE,
    System::{
        Diagnostics::Debug::{SEM_NOGPFAULTERRORBOX, SetErrorMode},
        JobObjects::*,
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
    },
};

const CEILING: usize = 512 << 20;
const FLAGS: u32 = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_PROCESS_MEMORY | JOB_OBJECT_LIMIT_JOB_MEMORY;

pub struct Job(OwnedHandle);

fn check(success: i32) -> io::Result<()> {
    if success == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

impl Job {
    pub fn attach(child: &Child, smaller: bool) -> io::Result<Self> {
        // SAFETY: the unnamed job has no inheritable handles. OwnedHandle closes it on every exit.
        let raw = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: this is the sole owner of the successful CreateJobObjectW result.
        let job = Self(unsafe { OwnedHandle::from_raw_handle(raw) });
        let limit = if smaller { 32 << 20 } else { CEILING };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
            ProcessMemoryLimit: limit,
            JobMemoryLimit: CEILING,
            ..Default::default()
        };
        info.BasicLimitInformation.LimitFlags = FLAGS;
        let mut assigned = 0;
        // SAFETY: job and child handles stay live. Both buffers have the types required by Win32.
        unsafe {
            check(SetInformationJobObject(
                raw,
                JobObjectExtendedLimitInformation,
                ptr::from_ref(&info).cast(),
                size_of_val(&info) as u32,
            ))?;
            check(AssignProcessToJobObject(raw, child.as_raw_handle()))?;
            check(IsProcessInJob(child.as_raw_handle(), raw, &mut assigned))?;
        }
        let actual = Self::stats(raw)?;
        if assigned != 1
            || actual.ProcessMemoryLimit != limit
            || actual.JobMemoryLimit != CEILING
            || actual.BasicLimitInformation.LimitFlags & FLAGS != FLAGS
        {
            return Err(io::Error::other("child is missing the memory guard"));
        }
        Ok(job)
    }

    fn stats(job: HANDLE) -> io::Result<JOBOBJECT_EXTENDED_LIMIT_INFORMATION> {
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // SAFETY: the output structure and its byte count agree with the requested class.
        unsafe {
            check(QueryInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                ptr::from_mut(&mut info).cast(),
                size_of_val(&info) as u32,
                ptr::null_mut(),
            ))?;
        }
        Ok(info)
    }

    pub fn peak(&self) -> io::Result<usize> {
        Ok(Self::stats(self.0.as_raw_handle())?.PeakProcessMemoryUsed)
    }

    pub fn require_guard() -> io::Result<()> {
        // A null handle queries the current process's immediate job.
        let info = Self::stats(ptr::null_mut())?;
        if info.BasicLimitInformation.LimitFlags & FLAGS != FLAGS
            || info.JobMemoryLimit != CEILING
            || info.ProcessMemoryLimit > CEILING
        {
            return Err(io::Error::other("refusing to run outside the supervisor"));
        }
        Ok(())
    }

    pub fn baseline(child: &Child) -> io::Result<usize> {
        Self::private_bytes(child.as_raw_handle())
    }

    #[cfg(any(feature = "epoch", feature = "fuel", feature = "both"))]
    pub fn current() -> io::Result<usize> {
        // SAFETY: the pseudo handle is valid for the lifetime of this process.
        Self::private_bytes(unsafe { windows_sys::Win32::System::Threading::GetCurrentProcess() })
    }

    fn private_bytes(process: HANDLE) -> io::Result<usize> {
        let mut mem = PROCESS_MEMORY_COUNTERS_EX::default();
        // SAFETY: GetProcessMemoryInfo accepts the extended struct when given its full size.
        unsafe {
            check(GetProcessMemoryInfo(
                process,
                ptr::from_mut(&mut mem).cast(),
                size_of_val(&mem) as u32,
            ))?;
        }
        Ok(mem.PrivateUsage)
    }

    pub fn suppress_dialogs() {
        // SAFETY: applies to the disposable child process only. Aborts must never open a modal dialog.
        unsafe { SetErrorMode(SEM_NOGPFAULTERRORBOX) };
    }
}
