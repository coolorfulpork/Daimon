// SPDX-License-Identifier: Apache-2.0
//! Windows session isolation, per-user Named Pipe SDDL generation, and caller
//! integrity verification for `daimon-daemon`.
//!
//! Deliberately avoids `crypt32.dll` imports; DPAPI decryption is isolated in
//! the one-shot `daimon-sync.exe --aux-stdin` helper.

use daimon_ipc::guids::{build_user_pipe_sddl, session_pipe_name, IPC_PIPE_NAME, IPC_PIPE_SDDL};
use std::ffi::c_void;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TokenIntegrityLevel,
    TokenIsAppContainer, TokenUser, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TOKEN_USER,
};
use windows::Win32::System::Pipes::GetNamedPipeClientProcessId;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

const SECURITY_MANDATORY_MEDIUM_RID: u32 = 0x0000_2000;

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

struct LocalAllocGuard {
    ptr: *mut c_void,
}

impl Drop for LocalAllocGuard {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                let _ = LocalFree(HLOCAL(self.ptr));
            }
        }
    }
}

/// Returns the Windows session ID of the current daemon process.
pub fn current_session_id() -> Option<u32> {
    let pid = unsafe { GetCurrentProcessId() };
    let mut session_id = 0u32;
    if unsafe { ProcessIdToSessionId(pid, &mut session_id) }.is_ok() {
        Some(session_id)
    } else {
        None
    }
}

/// Returns the session-scoped default Named Pipe path, falling back to
/// `IPC_PIPE_NAME` only if `ProcessIdToSessionId` fails.
pub fn default_pipe_name() -> String {
    match current_session_id() {
        Some(sid) => session_pipe_name(sid),
        None => IPC_PIPE_NAME.to_owned(),
    }
}

/// Resolves the string SID (e.g. `S-1-5-21-...`) of the current process token user.
pub fn current_user_sid() -> Result<String, String> {
    let mut raw_token = HANDLE::default();
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw_token)
            .map_err(|e| format!("OpenProcessToken failed: {e}"))?;
    }
    let token = OwnedHandle(raw_token);

    let mut needed = 0u32;
    let _ = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &mut needed) };
    if needed == 0 {
        let err = windows::core::Error::from_win32();
        return Err(format!("GetTokenInformation(size) failed: {err}"));
    }

    let word_count = (needed as usize).div_ceil(std::mem::size_of::<u64>());
    let mut storage = vec![0u64; word_count];
    let byte_len = (storage.len() * std::mem::size_of::<u64>()) as u32;

    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(storage.as_mut_ptr() as *mut c_void),
            byte_len,
            &mut needed,
        )
        .map_err(|e| format!("GetTokenInformation(TokenUser) failed: {e}"))?;
    }

    let token_user = unsafe { &*(storage.as_ptr() as *const TOKEN_USER) };
    let mut sid_pwstr = PWSTR::null();
    unsafe {
        ConvertSidToStringSidW(token_user.User.Sid, &mut sid_pwstr)
            .map_err(|e| format!("ConvertSidToStringSidW failed: {e}"))?;
    }
    let _guard = LocalAllocGuard {
        ptr: sid_pwstr.0 as *mut c_void,
    };

    unsafe { sid_pwstr.to_string() }
        .map_err(|e| format!("ConvertSidToStringSidW produced invalid UTF-16: {e}"))
}

/// Builds a tightened Named Pipe SDDL restricted to the current user SID and
/// AppContainer (`AC`), falling back to `IPC_PIPE_SDDL` (never `WD`/Everyone).
pub fn user_pipe_sddl() -> String {
    match current_user_sid() {
        Ok(sid) => build_user_pipe_sddl(&sid),
        Err(_) => IPC_PIPE_SDDL.to_owned(),
    }
}

/// Queries the kernel-verified client PID for a connected Named Pipe and determines
/// whether the caller runs at `>= Medium` integrity outside an AppContainer sandbox.
pub fn verify_pipe_client_integrity(pipe: HANDLE) -> (u32, bool) {
    let mut real_pid = 0u32;
    let ok = unsafe { GetNamedPipeClientProcessId(pipe, &mut real_pid) }.is_ok();
    if !ok || real_pid == 0 {
        return (0, false);
    }

    let Ok(proc_handle) =
        (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, real_pid) })
    else {
        return (real_pid, false);
    };
    let proc_guard = OwnedHandle(proc_handle);

    let mut raw_token = HANDLE::default();
    if unsafe { OpenProcessToken(proc_guard.0, TOKEN_QUERY, &mut raw_token) }.is_err() {
        return (real_pid, false);
    }
    let token = OwnedHandle(raw_token);

    // Reject AppContainer callers for privileged management opcodes.
    let mut is_ac: u32 = 0;
    let mut ret_len: u32 = 0;
    let ac_ok = unsafe {
        GetTokenInformation(
            token.0,
            TokenIsAppContainer,
            Some(&mut is_ac as *mut u32 as *mut c_void),
            std::mem::size_of::<u32>() as u32,
            &mut ret_len,
        )
        .is_ok()
    };
    if !ac_ok || is_ac != 0 {
        return (real_pid, false);
    }

    // Require Mandatory Integrity Level >= Medium (0x2000).
    let mut needed = 0u32;
    let _ = unsafe { GetTokenInformation(token.0, TokenIntegrityLevel, None, 0, &mut needed) };
    if needed == 0 {
        return (real_pid, false);
    }
    let word_count = (needed as usize).div_ceil(std::mem::size_of::<u64>());
    let mut storage = vec![0u64; word_count];
    let byte_len = (storage.len() * std::mem::size_of::<u64>()) as u32;
    if unsafe {
        GetTokenInformation(
            token.0,
            TokenIntegrityLevel,
            Some(storage.as_mut_ptr() as *mut c_void),
            byte_len,
            &mut needed,
        )
    }
    .is_err()
    {
        return (real_pid, false);
    }

    let tml = unsafe { &*(storage.as_ptr() as *const TOKEN_MANDATORY_LABEL) };
    let count_ptr = unsafe { GetSidSubAuthorityCount(tml.Label.Sid) };
    if count_ptr.is_null() {
        return (real_pid, false);
    }
    let count = unsafe { *count_ptr };
    if count == 0 {
        return (real_pid, false);
    }
    let rid_ptr = unsafe { GetSidSubAuthority(tml.Label.Sid, (count - 1) as u32) };
    if rid_ptr.is_null() {
        return (real_pid, false);
    }
    let rid = unsafe { *rid_ptr };
    (real_pid, rid >= SECURITY_MANDATORY_MEDIUM_RID)
}

/// Volatile-zeroes a byte slice so the compiler cannot elide clearing secrets.
pub fn zeroize_u8_slice(bytes: &mut [u8]) {
    for b in bytes.iter_mut() {
        unsafe {
            std::ptr::write_volatile(b, 0);
        }
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_id_and_default_pipe_name_are_scoped() {
        let sid = current_session_id().expect("ProcessIdToSessionId should succeed");
        let pipe = default_pipe_name();
        assert_eq!(pipe, session_pipe_name(sid));
        assert!(pipe.starts_with(r"\\.\pipe\DaimonImeIpcV1_S"));
    }

    #[test]
    fn current_user_sid_builds_tightened_sddl() {
        let sid = current_user_sid().expect("current_user_sid should succeed");
        assert!(sid.starts_with("S-1-"), "unexpected SID format: {sid}");
        let sddl = user_pipe_sddl();
        assert!(sddl.contains(&sid));
        assert!(sddl.contains("(A;;GRGW;;;AC)"));
        assert!(!sddl.contains("(A;;GRGW;;;WD)"));
    }

    #[test]
    fn fallback_sddl_does_not_grant_everyone() {
        assert!(!IPC_PIPE_SDDL.contains(";;;WD)"));
        assert!(IPC_PIPE_SDDL.contains(";;;OW)"));
    }
}
