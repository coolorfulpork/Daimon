use std::time::{Duration, Instant};

use daimon_ipc::guids::{session_pipe_name, IPC_PIPE_NAME, IPC_PROTOCOL_VERSION};
use daimon_ipc::protocol::{decode_frame, ClientHello, IpcRequest, IpcResponse, MAX_FRAME_LEN};
use windows::Win32::Foundation::{
    BOOL, CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_NONE, OPEN_EXISTING,
    SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, IsWow64Process};
use windows_core::PCWSTR;

const RECONNECT_COOLDOWN: Duration = Duration::from_millis(250);

struct OwnedHandle(HANDLE);

// Safety: Named Pipe handles are kernel objects valid across threads when
// synchronized externally (guarded by Mutex inside PipeClient / ServiceState).
unsafe impl Send for OwnedHandle {}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Thin synchronous Named Pipe client with strict fail-open semantics.
///
/// Any connection failure, busy pipe, or I/O error drops the handle and returns
/// `None` immediately without blocking host application or game input.
pub struct PipeClient {
    handle: Option<OwnedHandle>,
    last_fail: Option<Instant>,
    uiless_requested: bool,
}

impl PipeClient {
    pub fn new(uiless_requested: bool) -> Self {
        Self {
            handle: None,
            last_fail: None,
            uiless_requested,
        }
    }

    pub fn set_uiless_requested(&mut self, requested: bool) {
        self.uiless_requested = requested;
    }

    pub fn is_connected(&self) -> bool {
        self.handle.is_some()
    }

    /// Attempts to connect to the daemon and complete the `Hello` handshake.
    /// Returns `true` when connected and accepted by the daemon.
    pub fn connect(&mut self) -> bool {
        if self.handle.is_some() {
            return true;
        }
        if let Some(last) = self.last_fail {
            if last.elapsed() < RECONNECT_COOLDOWN {
                return false;
            }
        }

        let pipe_name = resolve_pipe_name();
        let wide_name = to_wide_null(&pipe_name);
        let raw_handle = unsafe {
            CreateFileW(
                PCWSTR(wide_name.as_ptr()),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                None,
            )
        };

        let handle = match raw_handle {
            Ok(h) if h != INVALID_HANDLE_VALUE && !h.is_invalid() => OwnedHandle(h),
            _ => {
                self.last_fail = Some(Instant::now());
                return false;
            }
        };

        self.handle = Some(handle);

        let (pid, is_wow64) = current_process_info();
        let hello = IpcRequest::Hello(ClientHello::new(pid, is_wow64, self.uiless_requested));
        match self.transact(&hello) {
            Some(IpcResponse::Ack(ack))
                if ack.accepted && ack.protocol_version == IPC_PROTOCOL_VERSION =>
            {
                self.last_fail = None;
                true
            }
            _ => {
                self.disconnect();
                self.last_fail = Some(Instant::now());
                false
            }
        }
    }

    pub fn disconnect(&mut self) {
        self.handle = None;
    }

    /// Sends a request and reads one framed response.
    /// Fails open by returning `None` if the daemon is unavailable or errors out.
    pub fn request(&mut self, req: &IpcRequest) -> Option<IpcResponse> {
        if !self.connect() {
            return None;
        }
        self.transact(req)
    }

    /// Sends a request only when an active pipe connection already exists.
    pub fn request_if_connected(&mut self, req: &IpcRequest) -> Option<IpcResponse> {
        if self.handle.is_none() {
            return None;
        }
        self.transact(req)
    }

    /// Notifies the daemon whether the host renders the candidate UI in UILess mode.
    pub fn send_uiless_visibility(&mut self, host_renders_ui: bool) -> bool {
        self.request(&IpcRequest::UiLessVisibility { host_renders_ui })
            .is_some()
    }

    fn transact(&mut self, req: &IpcRequest) -> Option<IpcResponse> {
        let frame = req.encode_framed().ok()?;
        let handle = self.handle.as_ref()?.0;

        if !write_all(handle, &frame) {
            self.disconnect();
            self.last_fail = Some(Instant::now());
            return None;
        }

        let mut len_buf = [0u8; 4];
        if !read_exact(handle, &mut len_buf) {
            self.disconnect();
            self.last_fail = Some(Instant::now());
            return None;
        }

        let payload_len = u32::from_le_bytes(len_buf) as usize;
        if payload_len > MAX_FRAME_LEN {
            self.disconnect();
            self.last_fail = Some(Instant::now());
            return None;
        }

        let mut frame_buf = vec![0u8; 4 + payload_len];
        frame_buf[..4].copy_from_slice(&len_buf);
        if payload_len > 0 && !read_exact(handle, &mut frame_buf[4..]) {
            self.disconnect();
            self.last_fail = Some(Instant::now());
            return None;
        }

        let (payload, _) = decode_frame(&frame_buf).ok()?;
        IpcResponse::decode(payload).ok()
    }
}

fn write_all(handle: HANDLE, data: &[u8]) -> bool {
    let mut written = 0usize;
    while written < data.len() {
        let mut chunk_written = 0u32;
        let ok = unsafe { WriteFile(handle, Some(&data[written..]), Some(&mut chunk_written), None) };
        if ok.is_err() || chunk_written == 0 {
            return false;
        }
        written = written.saturating_add(chunk_written as usize);
    }
    true
}

fn read_exact(handle: HANDLE, buf: &mut [u8]) -> bool {
    let mut total = 0usize;
    while total < buf.len() {
        let mut chunk_read = 0u32;
        let ok = unsafe { ReadFile(handle, Some(&mut buf[total..]), Some(&mut chunk_read), None) };
        if ok.is_err() || chunk_read == 0 {
            return false;
        }
        total = total.saturating_add(chunk_read as usize);
    }
    true
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn current_process_info() -> (u32, bool) {
    let pid = unsafe { GetCurrentProcessId() };
    let mut wow64 = BOOL(0);
    let is_wow64 = unsafe { IsWow64Process(GetCurrentProcess(), &mut wow64) }.is_ok() && wow64.as_bool();
    (pid, is_wow64)
}

fn resolve_pipe_name() -> String {
    let pid = unsafe { GetCurrentProcessId() };
    let mut session_id = 0u32;
    if unsafe { ProcessIdToSessionId(pid, &mut session_id) }.is_ok() {
        session_pipe_name(session_id)
    } else {
        IPC_PIPE_NAME.to_owned()
    }
}
