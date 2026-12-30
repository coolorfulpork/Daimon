// SPDX-License-Identifier: Apache-2.0
//! Multi-instance local Named Pipe IPC server with per-user SDDL, first-instance
//! anti-squatting protection, active-client UI ownership, and per-app mode memory.
//!
//! Uses blocking synchronous I/O per client thread so idle usage is 0% CPU.
//! Enforces `PIPE_REJECT_REMOTE_CLIENTS` to restrict connections strictly to
//! the local machine.

use crate::app_memory::AppMemory;
use crate::candidate_ui::CandidateUiHandle;
use crate::config::log_diag;
use crate::game_shield::HandshakeRegistry;
use crate::security::user_pipe_sddl;
use daimon_engine::{Engine, GameProfileRegistry};
use daimon_ipc::guids::IPC_PROTOCOL_VERSION;
use daimon_ipc::protocol::{
    CaretRect, DaemonAck, InputMode, IpcRequest, IpcResponse, KeyAction, MAX_FRAME_LEN,
};
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Foundation::{
    CloseHandle, LocalFree, ERROR_BROKEN_PIPE, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL,
    INVALID_HANDLE_VALUE,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};

const PIPE_BUFFER_SIZE: u32 = MAX_FRAME_LEN as u32;
const HABIT_SAVE_INTERVAL: Duration = Duration::from_secs(30);

/// Runs the blocking Named Pipe accept loop until `stop_flag` is set.
#[allow(clippy::too_many_arguments)]
pub fn run_pipe_server(
    pipe_name: &str,
    engine: Arc<Engine>,
    app_memory: Arc<Mutex<AppMemory>>,
    game_profiles: Arc<GameProfileRegistry>,
    handshake_registry: Arc<HandshakeRegistry>,
    game_shield_enabled: bool,
    ui: Option<CandidateUiHandle>,
    stop_flag: Arc<AtomicBool>,
) -> Result<(), String> {
    let pipe_name_w = HSTRING::from(pipe_name);

    // Build tightened per-user + AppContainer SDDL once per listener.
    let sddl_str = user_pipe_sddl();
    let mut sd = PSECURITY_DESCRIPTOR::default();
    let sddl_w = HSTRING::from(sddl_str.as_str());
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

    let active_client_id = Arc::new(AtomicU64::new(0));
    let habits_dirty = Arc::new(AtomicBool::new(false));
    let last_habit_save = Arc::new(Mutex::new(Instant::now()));
    let next_client_id = AtomicU64::new(1);
    let mut first_instance = true;

    while !stop_flag.load(Ordering::SeqCst) {
        // Guard the initial listener instance against pipe squatting.
        let open_mode = if first_instance {
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            PIPE_ACCESS_DUPLEX
        };

        let pipe = unsafe {
            CreateNamedPipeW(
                &pipe_name_w,
                open_mode,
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
        first_instance = false;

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

        let client_id = next_client_id.fetch_add(1, Ordering::Relaxed);
        let pipe_raw = pipe.0 as isize;
        let engine_clone = Arc::clone(&engine);
        let app_mem_clone = Arc::clone(&app_memory);
        let profiles_clone = Arc::clone(&game_profiles);
        let handshakes_clone = Arc::clone(&handshake_registry);
        let active_clone = Arc::clone(&active_client_id);
        let dirty_clone = Arc::clone(&habits_dirty);
        let last_save_clone = Arc::clone(&last_habit_save);
        let ui_clone = ui.clone();
        let stop_clone = Arc::clone(&stop_flag);
        let _ = thread::Builder::new()
            .name("daimon-pipe-client".to_owned())
            .spawn(move || {
                handle_client(
                    client_id,
                    pipe_raw,
                    engine_clone,
                    app_mem_clone,
                    profiles_clone,
                    handshakes_clone,
                    game_shield_enabled,
                    active_clone,
                    dirty_clone,
                    last_save_clone,
                    ui_clone,
                    stop_clone,
                );
            });
    }

    Ok(())
}

fn release_if_active(active_client_id: &AtomicU64, client_id: u64) -> bool {
    active_client_id
        .compare_exchange(client_id, 0, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
}

fn is_active_client(active_client_id: &AtomicU64, client_id: u64) -> bool {
    active_client_id.load(Ordering::Acquire) == client_id
}

fn should_record_app_mode(
    prev_mode: InputMode,
    new_mode: InputMode,
    is_game_shield_client: bool,
) -> bool {
    new_mode != prev_mode
        && !is_game_shield_client
        && prev_mode != InputMode::GamePassThrough
        && new_mode != InputMode::GamePassThrough
}

fn response_has_commit(resp: &IpcResponse) -> bool {
    match resp {
        IpcResponse::StateUpdate { commit_text, .. } => commit_text.is_some(),
        IpcResponse::Action(KeyAction::Consumed { commit_text }) => commit_text.is_some(),
        _ => false,
    }
}

fn maybe_flush_habits(
    engine: &Engine,
    habits_dirty: &AtomicBool,
    last_habit_save: &Mutex<Instant>,
    force: bool,
) {
    if !habits_dirty.load(Ordering::Acquire) {
        return;
    }
    let Ok(mut last_save) = last_habit_save.lock() else {
        return;
    };
    if !force && last_save.elapsed() < HABIT_SAVE_INTERVAL {
        return;
    }
    if !habits_dirty.swap(false, Ordering::AcqRel) {
        return;
    }
    match engine.save_habits() {
        Ok(()) => {
            *last_save = Instant::now();
            log_diag(
                if force {
                    "habits.save_disconnect"
                } else {
                    "habits.save_periodic"
                },
                None,
                Some(0),
            );
        }
        Err(_) => {
            habits_dirty.store(true, Ordering::Release);
            log_diag("habits.save_failed", None, Some(-1));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_client(
    client_id: u64,
    pipe_raw: isize,
    engine: Arc<Engine>,
    app_memory: Arc<Mutex<AppMemory>>,
    game_profiles: Arc<GameProfileRegistry>,
    handshake_registry: Arc<HandshakeRegistry>,
    game_shield_enabled: bool,
    active_client_id: Arc<AtomicU64>,
    habits_dirty: Arc<AtomicBool>,
    last_habit_save: Arc<Mutex<Instant>>,
    ui: Option<CandidateUiHandle>,
    stop_flag: Arc<AtomicBool>,
) {
    let pipe = HANDLE(pipe_raw as *mut c_void);
    let mut session = engine.new_session(InputMode::Chinese);
    let mut client_pid: u32 = 0;
    let mut client_exe: Option<String> = None;
    let mut uiless_requested = false;
    let mut host_renders_ui = false;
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
                client_pid = hello.pid;
                uiless_requested = hello.uiless_requested;
                handshake_registry.record_handshake(client_pid, uiless_requested);
                let accepted = hello.protocol_version == IPC_PROTOCOL_VERSION;
                let (exe, initial_mode) = match app_memory.lock() {
                    Ok(mem) => mem.mode_for_pid(hello.pid),
                    Err(_) => (None, InputMode::Chinese),
                };
                if let Some(ref exe_name) = exe {
                    session.set_app_name(exe_name.clone());
                }
                let matched_profile = if game_shield_enabled {
                    exe.as_deref().and_then(|name| game_profiles.find_by_exe(name))
                } else {
                    None
                };
                client_exe = exe;
                if let Some(profile) = matched_profile {
                    session.set_game_profile(Some(profile));
                } else {
                    session.set_game_profile(None);
                    session.set_mode(initial_mode);
                }
                // Become active only if no foreground client is currently active.
                let _ = active_client_id.compare_exchange(
                    0,
                    client_id,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                );
                log_diag("ipc.hello", None, Some(i32::from(accepted)));
                IpcResponse::Ack(DaemonAck {
                    protocol_version: IPC_PROTOCOL_VERSION,
                    accepted,
                    initial_mode: session.mode(),
                })
            }
            IpcRequest::Key(ev) => {
                active_client_id.store(client_id, Ordering::Release);
                if client_pid != 0 {
                    handshake_registry.record_activity(client_pid);
                }
                let prev_mode = session.mode();
                let resp = session.handle_key(ev);
                let new_mode = session.mode();

                if should_record_app_mode(prev_mode, new_mode, session.is_game_shield_active()) {
                    if let Some(ref exe) = client_exe {
                        if let Ok(mut mem) = app_memory.lock() {
                            let _ = mem.record_mode(exe, new_mode);
                        }
                    }
                }

                if !is_password && response_has_commit(&resp) {
                    habits_dirty.store(true, Ordering::Release);
                    maybe_flush_habits(&engine, &habits_dirty, &last_habit_save, false);
                }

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
                            uiless_requested || host_renders_ui,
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
                if client_pid != 0 {
                    handshake_registry.record_activity(client_pid);
                }
                session.set_focus(hf, ip);
                if hf {
                    active_client_id.store(client_id, Ordering::Release);
                    if ip {
                        if let Some(ref handle) = ui {
                            handle.hide();
                        }
                    }
                } else if release_if_active(&active_client_id, client_id) {
                    if let Some(ref handle) = ui {
                        handle.hide();
                    }
                }
                IpcResponse::Ok
            }
            IpcRequest::UpdateCaret(rect) => {
                caret = rect;
                if is_active_client(&active_client_id, client_id) {
                    if let Some(ref handle) = ui {
                        handle.update(
                            session.composition(),
                            caret,
                            session.mode(),
                            has_focus && !is_password,
                            uiless_requested || host_renders_ui,
                        );
                    }
                }
                IpcResponse::Ok
            }
            IpcRequest::Reset => {
                session.reset();
                if is_active_client(&active_client_id, client_id) {
                    if let Some(ref handle) = ui {
                        handle.hide();
                    }
                }
                IpcResponse::Ok
            }
            IpcRequest::UiLessVisibility {
                host_renders_ui: host_ui,
            } => {
                host_renders_ui = host_ui;
                if client_pid != 0 {
                    handshake_registry.record_uiless_visibility(client_pid, host_ui);
                }
                if is_active_client(&active_client_id, client_id) {
                    if let Some(ref handle) = ui {
                        if uiless_requested || host_renders_ui {
                            handle.hide();
                        } else {
                            handle.update(
                                session.composition(),
                                caret,
                                session.mode(),
                                has_focus && !is_password,
                                false,
                            );
                        }
                    }
                }
                log_diag("ipc.uiless_visibility", None, Some(i32::from(host_ui)));
                IpcResponse::Ok
            }
            IpcRequest::ReloadSnapshot { path } => {
                // M4 will wire atomic dictionary snapshot hot-swap; log sanitized length only.
                let path_len = path.len().min(i32::MAX as usize) as i32;
                log_diag("ipc.reload_snapshot_deferred", None, Some(path_len));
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

    // Flush dirty user habits when a client disconnects.
    maybe_flush_habits(&engine, &habits_dirty, &last_habit_save, true);

    // Never hide the foreground candidate window when an inactive background client disconnects.
    if release_if_active(&active_client_id, client_id) {
        if let Some(ref handle) = ui {
            handle.hide();
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn game_shield_and_passthrough_do_not_overwrite_app_memory() {
        assert!(should_record_app_mode(
            InputMode::Chinese,
            InputMode::English,
            false
        ));
        assert!(!should_record_app_mode(
            InputMode::Chinese,
            InputMode::English,
            true
        ));
        assert!(!should_record_app_mode(
            InputMode::GamePassThrough,
            InputMode::Chinese,
            false
        ));
        assert!(!should_record_app_mode(
            InputMode::Chinese,
            InputMode::GamePassThrough,
            false
        ));
    }

    #[test]
    fn inactive_client_release_preserves_active_owner() {
        let active = AtomicU64::new(1);
        assert!(is_active_client(&active, 1));
        assert!(!is_active_client(&active, 2));

        // Inactive client #2 disconnecting must NOT release client #1.
        assert!(!release_if_active(&active, 2));
        assert_eq!(active.load(Ordering::Acquire), 1);

        // Active client #1 disconnecting releases ownership cleanly.
        assert!(release_if_active(&active, 1));
        assert_eq!(active.load(Ordering::Acquire), 0);
    }

    #[test]
    fn first_pipe_instance_blocks_duplicate_squatter() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let pipe_name = format!(r"\\.\pipe\DaimonFirstInstTest_{}_{}", std::process::id(), nonce);
        let pipe_w = HSTRING::from(pipe_name.as_str());

        let first = unsafe {
            CreateNamedPipeW(
                &pipe_w,
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                PIPE_BUFFER_SIZE,
                PIPE_BUFFER_SIZE,
                0,
                None,
            )
        };
        assert_ne!(first, INVALID_HANDLE_VALUE);

        // Second creator attempting FILE_FLAG_FIRST_PIPE_INSTANCE must be rejected.
        let squatter = unsafe {
            CreateNamedPipeW(
                &pipe_w,
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                PIPE_BUFFER_SIZE,
                PIPE_BUFFER_SIZE,
                0,
                None,
            )
        };
        assert_eq!(squatter, INVALID_HANDLE_VALUE);

        unsafe {
            let _ = CloseHandle(first);
        }
    }
}
