// SPDX-License-Identifier: Apache-2.0
//! Windows session isolation, per-user Named Pipe SDDL generation, and DPAPI
//! encryption helpers for `daimon-daemon`.

use daimon_ipc::guids::{build_user_pipe_sddl, session_pipe_name, IPC_PIPE_NAME, IPC_PIPE_SDDL};
use std::ffi::c_void;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};
use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcessToken,
};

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
    zero_len: usize,
}

impl LocalAllocGuard {
    fn new(ptr: *mut c_void) -> Self {
        Self { ptr, zero_len: 0 }
    }

    #[allow(dead_code)]
    fn with_zeroize(ptr: *mut c_void, len: usize) -> Self {
        Self { ptr, zero_len: len }
    }
}

impl Drop for LocalAllocGuard {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                if self.zero_len > 0 {
                    std::ptr::write_bytes(self.ptr as *mut u8, 0, self.zero_len);
                }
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

    // Use u64 backing storage to guarantee alignment for TOKEN_USER.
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
    let _guard = LocalAllocGuard::new(sid_pwstr.0 as *mut c_void);

    unsafe { sid_pwstr.to_string() }
        .map_err(|e| format!("ConvertSidToStringSidW produced invalid UTF-16: {e}"))
}

/// Builds a tightened Named Pipe SDDL restricted to the current user SID and
/// AppContainer (`AC`), falling back to `IPC_PIPE_SDDL` only if SID lookup fails.
pub fn user_pipe_sddl() -> String {
    match current_user_sid() {
        Ok(sid) => build_user_pipe_sddl(&sid),
        Err(_) => IPC_PIPE_SDDL.to_owned(),
    }
}

/// Encrypts `plaintext` using Windows DPAPI scoped to the current user account.
#[allow(dead_code)]
pub fn dpapi_protect(plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let len = u32::try_from(plaintext.len())
        .map_err(|_| "dpapi_protect input exceeds u32::MAX bytes".to_owned())?;

    // CryptProtectData rejects a null pbData pointer even when cbData is 0.
    let mut empty_sentinel = 0u8;
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: len,
        pbData: if plaintext.is_empty() {
            &mut empty_sentinel as *mut u8
        } else {
            plaintext.as_ptr() as *mut u8
        },
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();

    unsafe {
        CryptProtectData(
            &in_blob,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("CryptProtectData failed: {e}"))?;
    }

    let _guard = LocalAllocGuard::new(out_blob.pbData as *mut c_void);
    if out_blob.pbData.is_null() || out_blob.cbData == 0 {
        return Ok(Vec::new());
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) };
    Ok(slice.to_vec())
}

/// Decrypts a DPAPI blob previously produced by [`dpapi_protect`].
#[allow(dead_code)]
pub fn dpapi_unprotect(ciphertext: &[u8]) -> Result<Vec<u8>, String> {
    let len = u32::try_from(ciphertext.len())
        .map_err(|_| "dpapi_unprotect input exceeds u32::MAX bytes".to_owned())?;

    let mut empty_sentinel = 0u8;
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: len,
        pbData: if ciphertext.is_empty() {
            &mut empty_sentinel as *mut u8
        } else {
            ciphertext.as_ptr() as *mut u8
        },
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();

    unsafe {
        CryptUnprotectData(
            &in_blob,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("CryptUnprotectData failed: {e}"))?;
    }

    let out_len = out_blob.cbData as usize;
    let _guard = LocalAllocGuard::with_zeroize(out_blob.pbData as *mut c_void, out_len);
    if out_blob.pbData.is_null() || out_len == 0 {
        return Ok(Vec::new());
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pbData, out_len) };
    Ok(slice.to_vec())
}

/// Owned secret byte buffer that explicitly zeroes its memory on drop.
pub struct ZeroizingBytes {
    buf: Vec<u8>,
}

impl ZeroizingBytes {
    pub fn new(buf: Vec<u8>) -> Self {
        Self { buf }
    }

    #[allow(dead_code)]
    pub fn as_bytes(&self) -> &[u8] {
        &self.buf
    }

    pub fn as_str(&self) -> Result<&str, std::str::Utf8Error> {
        std::str::from_utf8(&self.buf)
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }
}

impl Drop for ZeroizingBytes {
    fn drop(&mut self) {
        zeroize_u8_slice(&mut self.buf);
    }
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

/// Volatile-zeroes a UTF-16 slice (e.g., transient WinHTTP authorization headers).
pub fn zeroize_u16_slice(words: &mut [u16]) {
    for w in words.iter_mut() {
        unsafe {
            std::ptr::write_volatile(w, 0);
        }
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Encodes raw bytes into lowercase hexadecimal.
#[allow(dead_code)]
pub fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

/// Decodes a hexadecimal string into raw bytes.
pub fn decode_hex(hex: &str) -> Result<Vec<u8>, String> {
    let trimmed = hex.trim();
    if trimmed.len() % 2 != 0 {
        return Err("hex string length must be even".to_owned());
    }
    let bytes = trimmed.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let mut i = 0;
    while i < bytes.len() {
        let hi = hex_nibble(bytes[i])?;
        let lo = hex_nibble(bytes[i + 1])?;
        out.push((hi << 4) | lo);
        i += 2;
    }
    Ok(out)
}

fn hex_nibble(b: u8) -> Result<u8, String> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err("invalid hex character".to_owned()),
    }
}

/// Encrypts `plaintext` with Windows DPAPI and returns a lowercase hex ciphertext string.
#[allow(dead_code)]
pub fn dpapi_protect_hex(plaintext: &[u8]) -> Result<String, String> {
    let ciphertext = dpapi_protect(plaintext)?;
    Ok(encode_hex(&ciphertext))
}

/// Decrypts a DPAPI hex ciphertext into a self-zeroizing byte buffer.
pub fn dpapi_unprotect_hex(hex: &str) -> Result<ZeroizingBytes, String> {
    let trimmed = hex.trim();
    if trimmed.is_empty() {
        return Ok(ZeroizingBytes::new(Vec::new()));
    }
    let ciphertext = decode_hex(trimmed)?;
    let plain = dpapi_unprotect(&ciphertext)?;
    Ok(ZeroizingBytes::new(plain))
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
    fn dpapi_protect_unprotect_roundtrip() {
        let secret = b"daimon-local-sync-token-v1";
        let encrypted = dpapi_protect(secret).expect("dpapi_protect should succeed");
        assert!(!encrypted.is_empty());
        assert_ne!(encrypted.as_slice(), secret);

        let decrypted = dpapi_unprotect(&encrypted).expect("dpapi_unprotect should succeed");
        assert_eq!(decrypted.as_slice(), secret);

        // Empty payload roundtrip.
        let enc_empty = dpapi_protect(&[]).expect("dpapi_protect empty");
        let dec_empty = dpapi_unprotect(&enc_empty).expect("dpapi_unprotect empty");
        assert!(dec_empty.is_empty());

        // Corrupted ciphertext must fail cleanly.
        let mut tampered = encrypted;
        if let Some(last) = tampered.last_mut() {
            *last ^= 0xFF;
        }
        assert!(dpapi_unprotect(&tampered).is_err());

        // Hex DPAPI helper roundtrip & invalid hex rejection.
        let hex = dpapi_protect_hex(secret).expect("dpapi_protect_hex");
        let plain = dpapi_unprotect_hex(&hex).expect("dpapi_unprotect_hex");
        assert_eq!(plain.as_bytes(), secret);
        assert!(dpapi_unprotect_hex("zz").is_err());
        assert!(dpapi_unprotect_hex("abc").is_err());
    }
}
