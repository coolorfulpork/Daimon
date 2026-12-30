// SPDX-License-Identifier: Apache-2.0
//! Multi-instance local Named Pipe IPC server with cross-integrity SDDL.
//!
//! Uses blocking synchronous I/O per client thread so idle usage is 0% CPU.
//! Enforces `PIPE_REJECT_REMOTE_CLIENTS` to restrict connections strictly to
//! the local machine.

use crate::candidate_ui::CandidateUiHandle;
use daimon_engine::InputSession;
use daimon_engine::Lexicon;
use daimon_ipc::guids::{IPC_PIPE_SDDL, IPC_PROTOCOL_VERSION};
use daimon_ipc::protocol::{
    CaretRect, DaemonAck, InputMode, IpcRequest, IpcResponse, MAX_FRAME_LEN,
};
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use windows::core::HSTRING;
use windows::Win32::Foundation::{
    CloseHandle, LocalFree, ERROR_BROKEN_PIPE, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL,
    INVALID_HANDLE_VALUE,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{ReadFile, WriteFile, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};

const PIPE_BUFFER_SIZE: u32 = MAX_FRAME_LEN as u32;

/// Runs the blocking Named Pipe accept loop until `stop_flag` is set.
pub fn run_pipe_server(
    pipe_name: &str,
    lexicon: Arc<Lexicon>,
    ui: Option<CandidateUiHandle>,
    stop_flag: Arc<AtomicBool>,
) -> Result<(), String> {
    let pipe_name_w = HSTRING::from(pipe_name);

    // Build security descriptor once per listener using the frozen SDDL string.
    let mut sd = PSECURITY_DESCRIPTOR::default();
    let sddl_w = HSTRING::from(IPC_PIPE_SDDL);
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &sddl_w,
            SDDL_REVISION_1,
            &mut sd,
            None,
        )
        .map_err(|e| format!("ConvertStringSecurityDescriptorToSecurityDescriptorW failed: {e}"))?;
    }

    let _sd_guard = SecurityDescriptorGuard(sd);

    let sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.0,
        bInheritHandle: false.into(),
    };

    while !stop_flag.load(Ordering::SeqCst) {
        let pipe = unsafe {
            CreateNamedPipeW(
                &pipe_name_w,
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                PIPE_BUFFER_SIZE,
                PIPE_BUFFER_SIZE,
                0,
                Some(&sa),
            )
        };

        if pipe == INVALID_HANDLE_VALUE {
            let err = windows::core::Error::from_win32();
            return Err(format!("CreateNamedPipeW failed: {err}"));
        }

        let connected = match unsafe { ConnectNamedPipe(pipe, None) } {
            Ok(()) => true,
            Err(e) => e.code() == ERROR_PIPE_CONNECTED.to_hresult(),
        };

        if !connected || stop_flag.load(Ordering::SeqCst) {
            unsafe {
                let _ = DisconnectNamedPipe(pipe);
                let _ = CloseHandle(pipe);
            }
            if stop_flag.load(Ordering::SeqCst) {
                break;
            }
            continue;
        }

        let pipe_raw = pipe.0 as isize;
        let lex_clone = Arc::clone(&lexicon);
        let ui_clone = ui.clone();
        let stop_clone = Arc::clone(&stop_flag);
        let _ = thread::Builder::new()
            .name("daimon-pipe-client".to_owned())
            .spawn(move || {
                handle_client(pipe_raw, lex_clone, ui_clone, stop_clone);
            });
    }

    Ok(())
}

fn handle_client(
    pipe_raw: isize,
    lexicon: Arc<Lexicon>,
    ui: Option<CandidateUiHandle>,
    stop_flag: Arc<AtomicBool>,
) {
    let pipe = HANDLE(pipe_raw as *mut c_void);
    let mut session = InputSession::new(lexicon, InputMode::Chinese);
    let mut uiless_requested = false;
    let mut has_focus = true;
    let mut is_password = false;
    let mut caret = CaretRect::default();

    while !stop_flag.load(Ordering::SeqCst) {
        let payload = match read_frame(pipe) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => break,
            Err(_) => break,
        };

        let request = match IpcRequest::decode(&payload) {
            Ok(req) => req,
            Err(_) => break,
        };

        let response = match request {
            IpcRequest::Hello(hello) => {
                uiless_requested = hello.uiless_requested;
                let accepted = hello.protocol_version == IPC_PROTOCOL_VERSION;
                IpcResponse::Ack(DaemonAck {
                    protocol_version: IPC_PROTOCOL_VERSION,
                    accepted,
                    initial_mode: session.mode(),
                })
            }
            IpcRequest::Key(ev) => {
                let resp = session.handle_key(ev);
                if let IpcResponse::StateUpdate {
                    ref composition,
                    mode,
                    ..
                } = resp
                {
                    if let Some(ref handle) = ui {
                        handle.update(
                            composition.clone(),
                            caret,
                            mode,
                            has_focus && !is_password,
                            uiless_requested,
                        );
                    }
                }
                resp
            }
            IpcRequest::FocusChanged {
                has_focus: hf,
                is_password: ip,
            } => {
                has_focus = hf;
                is_password = ip;
                session.set_focus(hf, ip);
                if let Some(ref handle) = ui {
                    if !hf || ip {
                        handle.hide();
                    }
                }
                IpcResponse::Ok
            }
            IpcRequest::UpdateCaret(rect) => {
                caret = rect;
                if let Some(ref handle) = ui {
                    handle.update(
                        session.composition(),
                        caret,
                        session.mode(),
                        has_focus && !is_password,
                        uiless_requested,
                    );
                }
                IpcResponse::Ok
            }
            IpcRequest::Reset => {
                session.reset();
                if let Some(ref handle) = ui {
                    handle.hide();
                }
                IpcResponse::Ok
            }
        };

        let framed = match response.encode_framed() {
            Ok(f) => f,
            Err(_) => break,
        };
        if write_all(pipe, &framed).is_err() {
            break;
        }
    }

    if let Some(ref handle) = ui {
        handle.hide();
    }
    unsafe {
        let _ = DisconnectNamedPipe(pipe);
        let _ = CloseHandle(pipe);
    }
}

fn read_frame(handle: HANDLE) -> Result<Option<Vec<u8>>, ()> {
    let mut header = [0u8; 4];
    if !read_exact(handle, &mut header)? {
        return Ok(None);
    }
    let len = u32::from_le_bytes(header) as usize;
    if len > MAX_FRAME_LEN {
        return Err(());
    }
    let mut payload = vec![0u8; len];
    if len > 0 && !read_exact(handle, &mut payload)? {
        return Ok(None);
    }
    Ok(Some(payload))
}

fn read_exact(handle: HANDLE, mut buf: &mut [u8]) -> Result<bool, ()> {
    let total = buf.len();
    let mut got_any = false;
    while !buf.is_empty() {
        let mut read = 0u32;
        let res = unsafe { ReadFile(handle, Some(buf), Some(&mut read), None) };
        match res {
            Ok(()) => {
                if read == 0 {
                    return if !got_any && buf.len() == total {
                        Ok(false)
                    } else {
                        Err(())
                    };
                }
                got_any = true;
                buf = &mut buf[read as usize..];
            }
            Err(e) => {
                let code = e.code();
                if code == ERROR_BROKEN_PIPE.to_hresult() || code == ERROR_NO_DATA.to_hresult() {
                    return Ok(false);
                }
                return Err(());
            }
        }
    }
    Ok(true)
}

fn write_all(handle: HANDLE, mut data: &[u8]) -> Result<(), ()> {
    while !data.is_empty() {
        let mut written = 0u32;
        unsafe { WriteFile(handle, Some(data), Some(&mut written), None) }.map_err(|_| ())?;
        if written == 0 {
            return Err(());
        }
        data = &data[written as usize..];
    }
    Ok(())
}

struct SecurityDescriptorGuard(PSECURITY_DESCRIPTOR);

impl Drop for SecurityDescriptorGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = LocalFree(HLOCAL(self.0 .0));
            }
        }
    }
}
