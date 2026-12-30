// SPDX-License-Identifier: Apache-2.0
//! Fail-open Named Pipe IPC client for querying live runtime statistics from
//! `daimon-daemon`.
//!
//! Connects to the session-scoped pipe (`ProcessIdToSessionId` +
//! `session_pipe_name`, overridable via `--pipe-name`) using
//! `SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION` so the server can identify
//! the client without impersonation privileges.

use daimon_ipc::guids::{session_pipe_name, IPC_PIPE_NAME};
use daimon_ipc::protocol::{decode_frame, DaemonStats, IpcRequest, IpcResponse, MAX_FRAME_LEN};
use windows::core::HSTRING;
use windows::Win32::Foundation::{
    CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_NONE, OPEN_EXISTING,
    SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::GetCurrentProcessId;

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

/// Returns the Windows session ID of the current process.
pub fn current_session_id() -> Option<u32> {
    let pid = unsafe { GetCurrentProcessId() };
    let mut session_id = 0u32;
    if unsafe { ProcessIdToSessionId(pid, &mut session_id) }.is_ok() {
        Some(session_id)
    } else {
        None
    }
}

/// Resolves the session-scoped default daemon Named Pipe path, falling back to
/// `IPC_PIPE_NAME` only when `ProcessIdToSessionId` fails.
pub fn default_pipe_name() -> String {
    match current_session_id() {
        Some(sid) => session_pipe_name(sid),
        None => IPC_PIPE_NAME.to_owned(),
    }
}

/// Resolves the effective Named Pipe path, preferring a non-empty CLI override.
pub fn resolve_pipe_name(override_name: Option<&str>) -> String {
    match override_name {
        Some(name) if !name.trim().is_empty() => name.trim().to_owned(),
        _ => default_pipe_name(),
    }
}

/// Connects to `daimon-daemon` on `pipe_name` (fail-open), sends
/// `IpcRequest::GetStats`, and returns `Some(DaemonStats)` on success or `None`
/// if the daemon is offline or returns an unexpected response.
pub fn fetch_daemon_stats(pipe_name: &str) -> Option<DaemonStats> {
    let handle = open_pipe(pipe_name)?;
    let frame = IpcRequest::GetStats.encode_framed().ok()?;

    if !write_all(handle.0, &frame) {
        return None;
    }

    let payload = read_frame(handle.0)?;
    match IpcResponse::decode(&payload).ok()? {
        IpcResponse::Stats(stats) => Some(stats),
        _ => None,
    }
}

/// Sends `IpcRequest::ReloadConfig` to `daimon-daemon` so saved settings
/// (theme, scheme, fuzzy, typo, mixed English, AI provider) hot-reload instantly.
pub fn send_reload_config(pipe_name: &str) -> bool {
    let Some(handle) = open_pipe(pipe_name) else {
        return false;
    };
    let Ok(frame) = IpcRequest::ReloadConfig.encode_framed() else {
        return false;
    };
    if !write_all(handle.0, &frame) {
        return false;
    }
    let Some(payload) = read_frame(handle.0) else {
        return false;
    };
    matches!(IpcResponse::decode(&payload), Ok(IpcResponse::Ok))
}

/// Delegates an OpenAI-compatible connectivity test to `daimon-daemon` over
/// the session-scoped Named Pipe so `daimon-settings.exe` stays free of network DLLs.
pub fn send_test_ai_connection(
    pipe_name: &str,
    endpoint: &str,
    model: &str,
    api_key_dpapi_hex: &str,
) -> Result<(bool, u32, String), String> {
    let Some(handle) = open_pipe(pipe_name) else {
        return Err("守护进程未运行，请先启动 Daimon IME 守护进程".to_owned());
    };
    let req = IpcRequest::TestAiConnection {
        endpoint: endpoint.to_owned(),
        model: model.to_owned(),
        api_key_dpapi_hex: api_key_dpapi_hex.to_owned(),
    };
    let frame = req
        .encode_framed()
        .map_err(|_| "IPC 请求编码失败".to_owned())?;
    if !write_all(handle.0, &frame) {
        return Err("发送测试请求失败".to_owned());
    }
    let payload = read_frame(handle.0).ok_or_else(|| "等待守护进程响应超时".to_owned())?;
    match IpcResponse::decode(&payload).map_err(|_| "解析测试结果失败".to_owned())? {
        IpcResponse::AiTestResult {
            ok,
            latency_ms,
            message,
        } => Ok((ok, latency_ms, message)),
        _ => Err("守护进程返回了意外的响应类型".to_owned()),
    }
}

fn open_pipe(pipe_name: &str) -> Option<OwnedHandle> {
    let pipe_w = HSTRING::from(pipe_name);
    let raw_handle = unsafe {
        CreateFileW(
            &pipe_w,
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
            None,
        )
    };

    match raw_handle {
        Ok(h) if h != INVALID_HANDLE_VALUE && !h.is_invalid() => Some(OwnedHandle(h)),
        _ => None,
    }
}

fn write_all(handle: HANDLE, data: &[u8]) -> bool {
    let mut offset = 0usize;
    while offset < data.len() {
        let mut written = 0u32;
        let res = unsafe { WriteFile(handle, Some(&data[offset..]), Some(&mut written), None) };
        if res.is_err() || written == 0 {
            return false;
        }
        offset = offset.saturating_add(written as usize);
    }
    true
}

fn read_exact(handle: HANDLE, buf: &mut [u8]) -> bool {
    let mut offset = 0usize;
    while offset < buf.len() {
        let mut read = 0u32;
        let res = unsafe { ReadFile(handle, Some(&mut buf[offset..]), Some(&mut read), None) };
        if res.is_err() || read == 0 {
            return false;
        }
        offset = offset.saturating_add(read as usize);
    }
    true
}

fn read_frame(handle: HANDLE) -> Option<Vec<u8>> {
    let mut len_buf = [0u8; 4];
    if !read_exact(handle, &mut len_buf) {
        return None;
    }

    let payload_len = u32::from_le_bytes(len_buf) as usize;
    if payload_len > MAX_FRAME_LEN {
        return None;
    }

    let mut frame_buf = vec![0u8; 4 + payload_len];
    frame_buf[..4].copy_from_slice(&len_buf);
    if payload_len > 0 && !read_exact(handle, &mut frame_buf[4..]) {
        return None;
    }

    let (payload, _) = decode_frame(&frame_buf).ok()?;
    Some(payload.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::thread;
    use std::time::{SystemTime, UNIX_EPOCH};
    use windows::Win32::Foundation::ERROR_PIPE_CONNECTED;
    use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };

    #[test]
    fn default_pipe_name_is_session_scoped() {
        let sid = current_session_id().expect("ProcessIdToSessionId should succeed");
        assert_eq!(default_pipe_name(), session_pipe_name(sid));
        assert_eq!(
            resolve_pipe_name(Some(r"\\.\pipe\CustomTestPipe")),
            r"\\.\pipe\CustomTestPipe"
        );
        assert_eq!(resolve_pipe_name(Some("   ")), default_pipe_name());
        assert_eq!(resolve_pipe_name(None), default_pipe_name());
    }

    #[test]
    fn fetch_daemon_stats_fails_open_when_pipe_missing() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let missing = format!(r"\\.\pipe\DaimonMissingPipe_{}_{}", std::process::id(), nonce);
        assert_eq!(fetch_daemon_stats(&missing), None);
    }

    #[test]
    fn fetch_daemon_stats_roundtrips_over_named_pipe() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let pipe_name = format!(r"\\.\pipe\DaimonSettingsStatsTest_{}_{}", std::process::id(), nonce);
        let expected = DaemonStats {
            uptime_secs: 1200,
            working_set_kb: 18_432,
            avg_key_latency_us: 315,
            dict_entries: 45_000,
            learned_words: 142,
            game_profiles: 16,
            offline_only: true,
            game_shield_enabled: true,
            custom_snapshot_loaded: false,
        };

        let (ready_tx, ready_rx) = mpsc::sync_channel::<()>(1);
        let server_pipe_name = pipe_name.clone();
        let server_stats = expected.clone();

        let server = thread::spawn(move || {
            let pipe_w = HSTRING::from(server_pipe_name.as_str());
            let pipe = unsafe {
                CreateNamedPipeW(
                    &pipe_w,
                    PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    PIPE_UNLIMITED_INSTANCES,
                    MAX_FRAME_LEN as u32,
                    MAX_FRAME_LEN as u32,
                    0,
                    None,
                )
            };
            assert_ne!(pipe, INVALID_HANDLE_VALUE);
            let _guard = OwnedHandle(pipe);
            let _ = ready_tx.send(());

            let connected = match unsafe { ConnectNamedPipe(pipe, None) } {
                Ok(()) => true,
                Err(e) => e.code() == ERROR_PIPE_CONNECTED.to_hresult(),
            };
            assert!(connected);

            let req_payload = read_frame(pipe).expect("server read request");
            let req = IpcRequest::decode(&req_payload).expect("decode GetStats");
            assert_eq!(req, IpcRequest::GetStats);

            let resp_frame = IpcResponse::Stats(server_stats)
                .encode_framed()
                .expect("encode stats");
            assert!(write_all(pipe, &resp_frame));

            unsafe {
                let _ = windows::Win32::Storage::FileSystem::FlushFileBuffers(pipe);
                let _ = DisconnectNamedPipe(pipe);
            }
        });

        ready_rx.recv().expect("server pipe ready");
        let received = fetch_daemon_stats(&pipe_name);
        server.join().expect("server thread joined");

        assert_eq!(received, Some(expected));
    }
}
