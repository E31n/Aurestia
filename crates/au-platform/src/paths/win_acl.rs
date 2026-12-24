//! Access lists on Windows that let only the current user in.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use au_contracts::error::{CoreError, ErrorCode};
use windows::core::{BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_FILE_OBJECT,
    SetNamedSecurityInfoW,
};
use windows::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetTokenInformation, OBJECT_SECURITY_INFORMATION,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// A security descriptor with one protected ACE for the current user.
pub(crate) struct SecurityDescriptor(PSECURITY_DESCRIPTOR);

impl SecurityDescriptor {
    /// `rights` is an SDDL access mask such as `FA` for files or `GA` for a pipe.
    pub(crate) fn user_only(rights: &str) -> Result<Self, CoreError> {
        let sid = current_user_sid()?;
        let sddl = format!("D:P(A;;{rights};;;{sid})");
        let wide: Vec<u16> = sddl.encode_utf16().chain(std::iter::once(0)).collect();
        let mut descriptor = PSECURITY_DESCRIPTOR(std::ptr::null_mut());
        // SAFETY: `wide` is a live null-terminated UTF-16 string and `descriptor` is a valid out pointer;
        // the returned allocation is owned by the returned value and freed in `Drop`.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR::from_raw(wide.as_ptr()),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
        }
        .map_err(|_| acl_error())?;
        Ok(Self(descriptor))
    }

    pub(crate) fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: u32::try_from(std::mem::size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(0),
            lpSecurityDescriptor: self.0.0,
            bInheritHandle: BOOL(0),
        }
    }

    pub(crate) fn apply_to_file(&self, path: &Path) -> Result<(), CoreError> {
        let wide = wide_path(path);
        let mut present = BOOL(0);
        let mut defaulted = BOOL(0);
        let mut acl: *mut ACL = std::ptr::null_mut();
        // SAFETY: `self.0` is a valid security descriptor owned by `self`; the out pointers are live.
        unsafe { GetSecurityDescriptorDacl(self.0, &mut present, &mut acl, &mut defaulted) }
            .map_err(|_| acl_error())?;
        if !present.as_bool() || acl.is_null() {
            return Err(acl_error());
        }
        let info: OBJECT_SECURITY_INFORMATION = DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;
        // SAFETY: `wide` is null-terminated and `acl` points inside `self.0`; both live through the call.
        let status = unsafe {
            SetNamedSecurityInfoW(
                PCWSTR::from_raw(wide.as_ptr()),
                SE_FILE_OBJECT,
                info,
                None,
                None,
                Some(acl as *const ACL),
                None,
            )
        };
        if status.is_ok() {
            Ok(())
        } else {
            Err(acl_error())
        }
    }
}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: `self.0` was allocated by `ConvertStringSecurityDescriptorToSecurityDescriptorW` with
            // the process heap; `LocalFree` releases that allocation exactly once.
            unsafe {
                LocalFree(Some(HLOCAL(self.0.0)));
            }
        }
    }
}

struct TokenGuard(HANDLE);

impl Drop for TokenGuard {
    fn drop(&mut self) {
        // SAFETY: the handle came from `OpenProcessToken` and is closed exactly once here.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn current_user_sid() -> Result<String, CoreError> {
    let mut token = HANDLE::default();
    // SAFETY: the current process pseudohandle is always valid and `token` is a valid out pointer.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.map_err(|_| acl_error())?;
    let token = TokenGuard(token);

    let mut size = 0u32;
    // SAFETY: asking for the required buffer size with a null buffer is the documented first call.
    let _ = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &mut size) };
    if size == 0 {
        return Err(acl_error());
    }
    let words = (size as usize).div_ceil(std::mem::size_of::<usize>());
    let mut buffer = vec![0usize; words];
    // SAFETY: `buffer` has at least `size` bytes, is aligned for `TOKEN_USER`, and stays alive until `buffer`
    // is dropped; the API writes at most `size` bytes into it.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(buffer.as_mut_ptr().cast::<c_void>()),
            size,
            &mut size,
        )
    }
    .map_err(|_| acl_error())?;
    // SAFETY: `GetTokenInformation` with `TokenUser` filled `buffer` with a `TOKEN_USER` whose `Sid` points
    // inside `buffer`; `buffer` outlives this reference.
    let user = unsafe { &*(buffer.as_ptr().cast::<TOKEN_USER>()) };

    let mut sid_text = PWSTR::null();
    // SAFETY: `user.User.Sid` is a valid SID inside `buffer`; `sid_text` is a valid out pointer.
    unsafe { ConvertSidToStringSidW(user.User.Sid, &mut sid_text) }.map_err(|_| acl_error())?;
    // SAFETY: `ConvertSidToStringSidW` succeeded, so `sid_text` points to a null-terminated UTF-16 string.
    let result = unsafe { String::from_utf16_lossy(sid_text.as_wide()) };
    // SAFETY: `sid_text` is a `LocalAlloc` allocation returned by `ConvertSidToStringSidW`, freed once here.
    unsafe {
        LocalFree(Some(HLOCAL(sid_text.as_ptr().cast::<c_void>())));
    }
    Ok(result)
}

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

fn acl_error() -> CoreError {
    CoreError::new(ErrorCode::Internal, "cannot set the access list of a private file")
}
