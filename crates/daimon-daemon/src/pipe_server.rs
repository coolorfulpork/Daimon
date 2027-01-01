// SPDX-License-Identifier: Apache-2.0
//! Multi-instance local Named Pipe IPC server with per-user SDDL, first-instance
//! anti-squatting protection, active-client UI ownership, and per-app mode memory.
//!
//! Uses blocking synchronous I/O per client thread so idle usage is 0% CPU.
//! Enforces `PIPE_REJECT_REMOTE_CLIENTS` to restrict connections strictly to
//! the local machine.

use crate::app_memory::AppMemory;
use crate::aux_provider::{AuxConfig, AuxKind, AuxProvider};
use crate::candidate_ui::CandidateUiHandle;
use crate::config::{log_diag, DaemonConfig};
use crate::game_shield::HandshakeRegistry;
use crate::security::{user_pipe_sddl, verify_pipe_client_integrity};
use daimon_engine::{Engine, FuzzyConfig, GameProfileRegistry};
use daimon_ipc::guids::IPC_PROTOCOL_VERSION;
use daimon_ipc::protocol::{
    modifiers, CaretRect, DaemonAck, DaemonStats, InputMode, IpcRequest, IpcResponse, KeyAction,
    KeyEvent, IPC_PROTOCOL_VERSION_V1, IPC_PROTOCOL_VERSION_V3, MAX_FRAME_LEN,
};
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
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
use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::GetCurrentProcess;

const PIPE_BUFFER_SIZE: u32 = MAX_FRAME_LEN as u32;
const MAX_CONCURRENT_CLIENTS: usize = 64;
const HABIT_SAVE_INTERVAL: Duration = Duration::from_secs(8);
const VK_TAB: u16 = 0x09;
const VK_ESCAPE: u16 = 0x1B;

struct OwnedPipeHandle(HANDLE);

unsafe impl Send for OwnedPipeHandle {}

impl OwnedPipeHandle {
    fn as_raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedPipeHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            unsafe {
                let _ = DisconnectNamedPipe(self.0);
                let _ = CloseHandle(self.0);
            }
        }
    }
}

struct ActiveClientGuard(Arc<AtomicUsize>);

impl Drop for ActiveClientGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Live runtime telemetry shared across IPC worker threads for `IpcRequest::GetStats`.
pub struct DaemonMetrics {
    started_at: Instant,
    total_key_events: AtomicU64,
    total_key_latency_us: AtomicU64,
    custom_snapshot_loaded: AtomicBool,
    offline_only: AtomicBool,
    game_shield_enabled: Arc<AtomicBool>,
}

impl DaemonMetrics {
    pub fn new(
        offline_only: bool,
        game_shield_enabled: bool,
        custom_snapshot_loaded: bool,
    ) -> Self {
        Self {
            started_at: Instant::now(),
            total_key_events: AtomicU64::new(0),
            total_key_latency_us: AtomicU64::new(0),
            custom_snapshot_loaded: AtomicBool::new(custom_snapshot_loaded),
            offline_only: AtomicBool::new(offline_only),
            game_shield_enabled: Arc::new(AtomicBool::new(game_shield_enabled)),
        }
    }

    pub fn game_shield_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.game_shield_enabled)
    }

    pub fn update_flags(&self, offline_only: bool, game_shield_enabled: bool) {
        self.offline_only.store(offline_only, Ordering::Release);
        self.game_shield_enabled
            .store(game_shield_enabled, Ordering::Release);
    }

    pub fn is_game_shield_enabled(&self) -> bool {
        self.game_shield_enabled.load(Ordering::Acquire)
    }

    pub fn record_key_latency_us(&self, latency_us: u64) {
        self.total_key_events.fetch_add(1, Ordering::Relaxed);
        self.total_key_latency_us
            .fetch_add(latency_us, Ordering::Relaxed);
    }

    pub fn set_custom_snapshot_loaded(&self, loaded: bool) {
        self.custom_snapshot_loaded.store(loaded, Ordering::Release);
    }

    pub fn snapshot(&self, engine: &Engine, game_profiles: &GameProfileRegistry) -> DaemonStats {
        let count = self.total_key_events.load(Ordering::Relaxed);
        let total_us = self.total_key_latency_us.load(Ordering::Relaxed);
        let avg_key_latency_us = if count == 0 {
            0
        } else {
            (total_us / count).min(u32::MAX as u64) as u32
        };

        let dict_entries = engine
            .dict()
            .view()
            .entry_count()
            .min(u32::MAX as usize) as u32;
        let learned_words = engine
            .habits()
            .lock()
            .map(|h| h.learned_word_count())
            .unwrap_or(0)
            .min(u32::MAX as usize) as u32;

        DaemonStats {
            uptime_secs: self.started_at.elapsed().as_secs(),
            working_set_kb: query_working_set_kb(),
            avg_key_latency_us,
            dict_entries,
            learned_words,
            game_profiles: game_profiles.len().min(u16::MAX as usize) as u16,
            offline_only: self.offline_only.load(Ordering::Acquire),
            game_shield_enabled: self.game_shield_enabled.load(Ordering::Acquire),
            custom_snapshot_loaded: self.custom_snapshot_loaded.load(Ordering::Acquire),
        }
    }
}

fn query_working_set_kb() -> u64 {
    let mut pmc = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut pmc,
            size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        )
        .as_bool()
    };
    if ok {
        (pmc.WorkingSetSize as u64) / 1024
    } else {
        0
    }
}

/// Runs the blocking Named Pipe accept loop until `stop_flag` is set.
#[allow(clippy::too_many_arguments)]
pub fn run_pipe_server(
    pipe_name: &str,
    data_dir: PathBuf,
    engine: Arc<Engine>,
    app_memory: Arc<Mutex<AppMemory>>,
    game_profiles: Arc<GameProfileRegistry>,
    handshake_registry: Arc<HandshakeRegistry>,
    aux_provider: Arc<AuxProvider>,
    metrics: Arc<DaemonMetrics>,
    ui: Option<CandidateUiHandle>,
    tray_handle: Option<crate::tray::TrayHandle>,
    config_generation: Arc<AtomicU64>,
    mode_override_gen: Arc<AtomicU64>,
    mode_override_val: Arc<AtomicU8>,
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
    let active_client_count = Arc::new(AtomicUsize::new(0));
    let habits_dirty = Arc::new(AtomicBool::new(false));
    let habits_flushing = Arc::new(AtomicBool::new(false));
    let last_habit_save = Arc::new(Mutex::new(Instant::now()));
    let next_client_id = AtomicU64::new(1);
    let data_dir_shared = Arc::new(data_dir);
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
            drop(OwnedPipeHandle(pipe));
            if stop_flag.load(Ordering::SeqCst) {
                break;
            }
            continue;
        }

        let pipe_guard = OwnedPipeHandle(pipe);
        if active_client_count.load(Ordering::Acquire) >= MAX_CONCURRENT_CLIENTS {
            log_diag("ipc.client_cap_reached", None, Some(MAX_CONCURRENT_CLIENTS as i32));
            drop(pipe_guard);
            continue;
        }
        active_client_count.fetch_add(1, Ordering::AcqRel);
        let client_guard = ActiveClientGuard(Arc::clone(&active_client_count));

        let client_id = next_client_id.fetch_add(1, Ordering::Relaxed);
        let data_dir_clone = Arc::clone(&data_dir_shared);
        let engine_clone = Arc::clone(&engine);
        let app_mem_clone = Arc::clone(&app_memory);
        let profiles_clone = Arc::clone(&game_profiles);
        let handshakes_clone = Arc::clone(&handshake_registry);
        let aux_clone = Arc::clone(&aux_provider);
        let metrics_clone = Arc::clone(&metrics);
        let active_clone = Arc::clone(&active_client_id);
        let cfg_gen_clone = Arc::clone(&config_generation);
        let mode_gen_clone = Arc::clone(&mode_override_gen);
        let mode_val_clone = Arc::clone(&mode_override_val);
        let dirty_clone = Arc::clone(&habits_dirty);
        let flushing_clone = Arc::clone(&habits_flushing);
        let last_save_clone = Arc::clone(&last_habit_save);
        let ui_clone = ui.clone();
        let tray_clone = tray_handle.clone();
        let stop_clone = Arc::clone(&stop_flag);
        let _ = thread::Builder::new()
            .name("daimon-pipe-client".to_owned())
            .spawn(move || {
                let _client_slot = client_guard;
                handle_client(
                    client_id,
                    pipe_guard,
                    data_dir_clone,
                    engine_clone,
                    app_mem_clone,
                    profiles_clone,
                    handshakes_clone,
                    aux_clone,
                    metrics_clone,
                    active_clone,
                    cfg_gen_clone,
                    mode_gen_clone,
                    mode_val_clone,
                    dirty_clone,
                    flushing_clone,
                    last_save_clone,
                    ui_clone,
                    tray_clone,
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
    engine: &Arc<Engine>,
    habits_dirty: &Arc<AtomicBool>,
    habits_flushing: &Arc<AtomicBool>,
    last_habit_save: &Arc<Mutex<Instant>>,
    force: bool,
) {
    if !habits_dirty.load(Ordering::Acquire) {
        return;
    }
    if force {
        if !habits_dirty.swap(false, Ordering::AcqRel) {
            return;
        }
        match engine.save_habits() {
            Ok(()) => {
                if let Ok(mut last_save) = last_habit_save.lock() {
                    *last_save = Instant::now();
                }
                log_diag("habits.save_disconnect", None, Some(0));
            }
            Err(_) => {
                habits_dirty.store(true, Ordering::Release);
                log_diag("habits.save_failed", None, Some(-1));
            }
        }
        return;
    }

    let elapsed_ok = last_habit_save
        .lock()
        .map(|g| g.elapsed() >= HABIT_SAVE_INTERVAL)
        .unwrap_or(false);
    if !elapsed_ok {
        return;
    }
    if habits_flushing.swap(true, Ordering::AcqRel) {
        return;
    }
    if !habits_dirty.swap(false, Ordering::AcqRel) {
        habits_flushing.store(false, Ordering::Release);
        return;
    }

    // Offload disk persistence off the IPC key-event thread so typing stays stutter-free.
    let engine_bg = Arc::clone(engine);
    let dirty_bg = Arc::clone(habits_dirty);
    let flushing_bg = Arc::clone(habits_flushing);
    let last_save_bg = Arc::clone(last_habit_save);
    let spawn_res = thread::Builder::new()
        .name("daimon-habit-save".to_owned())
        .spawn(move || {
            match engine_bg.save_habits() {
                Ok(()) => {
                    if let Ok(mut last_save) = last_save_bg.lock() {
                        *last_save = Instant::now();
                    }
                    log_diag("habits.save_periodic", None, Some(0));
                }
                Err(_) => {
                    dirty_bg.store(true, Ordering::Release);
                    log_diag("habits.save_failed", None, Some(-1));
                }
            }
            flushing_bg.store(false, Ordering::Release);
        });
    if spawn_res.is_err() {
        habits_dirty.store(true, Ordering::Release);
        habits_flushing.store(false, Ordering::Release);
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_client(
    client_id: u64,
    pipe_guard: OwnedPipeHandle,
    data_dir: Arc<PathBuf>,
    engine: Arc<Engine>,
    app_memory: Arc<Mutex<AppMemory>>,
    game_profiles: Arc<GameProfileRegistry>,
    handshake_registry: Arc<HandshakeRegistry>,
    aux_provider: Arc<AuxProvider>,
    metrics: Arc<DaemonMetrics>,
    active_client_id: Arc<AtomicU64>,
    config_generation: Arc<AtomicU64>,
    mode_override_gen: Arc<AtomicU64>,
    mode_override_val: Arc<AtomicU8>,
    habits_dirty: Arc<AtomicBool>,
    habits_flushing: Arc<AtomicBool>,
    last_habit_save: Arc<Mutex<Instant>>,
    ui: Option<CandidateUiHandle>,
    tray_handle: Option<crate::tray::TrayHandle>,
    stop_flag: Arc<AtomicBool>,
) {
    let pipe = pipe_guard.as_raw();
    let (verified_pid, is_privileged_client) = verify_pipe_client_integrity(pipe);
    let mut session = engine.new_session(InputMode::Chinese);
    let mut synced_config_gen = config_generation.load(Ordering::Acquire);
    let mut synced_mode_gen = mode_override_gen.load(Ordering::Acquire);
    let mut last_reported_mode: Option<InputMode> = None;
    let mut client_protocol_version = IPC_PROTOCOL_VERSION;
    let mut client_pid: u32 = verified_pid;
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
                // Always trust kernel-verified PID over self-reported hello.pid.
                client_pid = if verified_pid != 0 {
                    verified_pid
                } else {
                    hello.pid
                };
                uiless_requested = hello.uiless_requested;
                handshake_registry.record_handshake(client_pid, uiless_requested);
                // Accept current v4 and legacy v1/v3 TSF DLL clients for seamless in-place upgrades.
                let accepted = hello.protocol_version == IPC_PROTOCOL_VERSION
                    || hello.protocol_version == IPC_PROTOCOL_VERSION_V3
                    || hello.protocol_version == IPC_PROTOCOL_VERSION_V1;
                if accepted {
                    client_protocol_version = hello.protocol_version;
                }
                let (exe, initial_mode) = match app_memory.lock() {
                    Ok(mem) => mem.mode_for_pid(client_pid),
                    Err(_) => (None, InputMode::Chinese),
                };
                if let Some(ref exe_name) = exe {
                    session.set_app_name(exe_name.clone());
                }
                let matched_profile = if metrics.is_game_shield_enabled() {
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
                    protocol_version: if accepted {
                        client_protocol_version
                    } else {
                        IPC_PROTOCOL_VERSION
                    },
                    accepted,
                    initial_mode: session.mode(),
                })
            }
            IpcRequest::TestKey(ev) => {
                let cur_mode_gen = mode_override_gen.load(Ordering::Acquire);
                if cur_mode_gen != synced_mode_gen {
                    if !session.is_game_shield_active() {
                        let m = if mode_override_val.load(Ordering::Acquire) != 0 {
                            InputMode::English
                        } else {
                            InputMode::Chinese
                        };
                        session.set_mode(m);
                        last_reported_mode = Some(m);
                    }
                    synced_mode_gen = cur_mode_gen;
                }
                let cur_cfg_gen = config_generation.load(Ordering::Acquire);
                if cur_cfg_gen != synced_config_gen {
                    let ecfg = engine.config();
                    session.set_scheme(ecfg.scheme);
                    session.set_fuzzy_config(FuzzyConfig::from_flags(
                        ecfg.fuzzy_pinyin,
                        ecfg.enable_typo_correction,
                    ));
                    session.set_typo_correction(ecfg.enable_typo_correction);
                    session.set_mixed_english(ecfg.mixed_english);
                    session.set_chinese_punctuation(ecfg.chinese_punctuation);
                    session.set_special_font(ecfg.special_font);
                    session.set_page_size(ecfg.max_candidates);
                    session.set_auto_cn_en_space(ecfg.auto_cn_en_space);
                    synced_config_gen = cur_cfg_gen;
                }
                if has_focus {
                    active_client_id.store(client_id, Ordering::Release);
                }
                let ctrl_or_alt = (ev.modifiers & (modifiers::CTRL | modifiers::ALT)) != 0;
                let is_composing_chinese = !is_password
                    && session.mode() == InputMode::Chinese
                    && session.has_active_preedit();
                let prev_mode = session.mode();
                let consume = (ev.virtual_key == VK_TAB && !ctrl_or_alt && is_composing_chinese)
                    || session.observe_test_key(ev);
                let new_mode = session.mode();
                if prev_mode != new_mode {
                    if should_record_app_mode(prev_mode, new_mode, session.is_game_shield_active())
                    {
                        if let Some(ref exe) = client_exe {
                            if let Ok(mut mem) = app_memory.lock() {
                                let _ = mem.record_mode(exe, new_mode);
                            }
                        }
                    }
                    if let Some(ref handle) = ui {
                        handle.update_with_aux(
                            session.composition(),
                            caret,
                            new_mode,
                            has_focus && !is_password,
                            uiless_requested || host_renders_ui,
                            aux_provider.current_slot_for(client_id),
                        );
                    }
                }
                IpcResponse::Action(if consume {
                    KeyAction::Consumed { commit_text: None }
                } else {
                    KeyAction::PassThrough
                })
            }
            IpcRequest::Key(ev) => {
                let key_started = Instant::now();
                let cur_mode_gen = mode_override_gen.load(Ordering::Acquire);
                if cur_mode_gen != synced_mode_gen {
                    if !session.is_game_shield_active() {
                        let m = if mode_override_val.load(Ordering::Acquire) != 0 {
                            InputMode::English
                        } else {
                            InputMode::Chinese
                        };
                        session.set_mode(m);
                        last_reported_mode = Some(m);
                    }
                    synced_mode_gen = cur_mode_gen;
                }
                let cur_cfg_gen = config_generation.load(Ordering::Acquire);
                if cur_cfg_gen != synced_config_gen {
                    let ecfg = engine.config();
                    session.set_scheme(ecfg.scheme);
                    session.set_fuzzy_config(FuzzyConfig::from_flags(
                        ecfg.fuzzy_pinyin,
                        ecfg.enable_typo_correction,
                    ));
                    session.set_typo_correction(ecfg.enable_typo_correction);
                    session.set_mixed_english(ecfg.mixed_english);
                    session.set_chinese_punctuation(ecfg.chinese_punctuation);
                    session.set_special_font(ecfg.special_font);
                    session.set_page_size(ecfg.max_candidates);
                    session.set_auto_cn_en_space(ecfg.auto_cn_en_space);
                    synced_config_gen = cur_cfg_gen;
                }
                active_client_id.store(client_id, Ordering::Release);
                if client_pid != 0 {
                    handshake_registry.record_activity(client_pid);
                }

                let ctrl_or_alt = (ev.modifiers & (modifiers::CTRL | modifiers::ALT)) != 0;
                let active_comp = session.composition();
                let is_composing_chinese = !is_password
                    && session.mode() == InputMode::Chinese
                    && active_comp.as_ref().is_some_and(|c| !c.preedit.is_empty());

                let resp = if ev.virtual_key == VK_TAB && !ctrl_or_alt && is_composing_chinese {
                    if ev.is_key_up {
                        IpcResponse::StateUpdate {
                            consume: true,
                            commit_text: None,
                            composition: active_comp,
                            mode: session.mode(),
                        }
                    } else {
                        let comp = active_comp.expect("composing state verified non-empty");
                        let source_text = comp
                            .candidates
                            .get(comp.selected as usize)
                            .map(|c| c.text.as_str())
                            .filter(|s| !s.is_empty())
                            .unwrap_or(comp.preedit.as_str())
                            .to_owned();

                        if let Some(aux_text) =
                            aux_provider.take_ready_commit(client_id, &source_text)
                        {
                            // Commit ready auxiliary translation/continuation directly and clear composition.
                            let _ = session.handle_key(KeyEvent {
                                virtual_key: VK_ESCAPE,
                                scan_code: 0,
                                modifiers: 0,
                                is_key_up: false,
                            });
                            if let Some(ref handle) = ui {
                                handle.update_with_aux(
                                    None,
                                    caret,
                                    session.mode(),
                                    has_focus && !is_password,
                                    uiless_requested || host_renders_ui,
                                    None,
                                );
                            }
                            IpcResponse::StateUpdate {
                                consume: true,
                                commit_text: Some(aux_text),
                                composition: None,
                                mode: session.mode(),
                            }
                        } else {
                            let kind = if (ev.modifiers & modifiers::SHIFT) != 0 {
                                AuxKind::Continuation
                            } else {
                                AuxKind::Translation
                            };
                            let slot =
                                aux_provider.trigger(client_id, kind, &source_text, ui.clone());
                            if let Some(ref handle) = ui {
                                handle.update_with_aux(
                                    Some(comp.clone()),
                                    caret,
                                    session.mode(),
                                    has_focus && !is_password,
                                    uiless_requested || host_renders_ui,
                                    Some(slot),
                                );
                            }
                            // Top 1..7 local candidates stay completely unchanged.
                            IpcResponse::StateUpdate {
                                consume: true,
                                commit_text: None,
                                composition: Some(comp),
                                mode: session.mode(),
                            }
                        }
                    }
                } else {
                    if !ev.is_key_up {
                        aux_provider.invalidate_client(client_id);
                    }
                    let prev_mode = session.mode();
                    let resp = session.handle_key(ev);
                    let new_mode = session.mode();
                    if session.composition().is_none() {
                        aux_provider.invalidate_client(client_id);
                    }

                    if should_record_app_mode(prev_mode, new_mode, session.is_game_shield_active())
                    {
                        if let Some(ref exe) = client_exe {
                            if let Ok(mut mem) = app_memory.lock() {
                                let _ = mem.record_mode(exe, new_mode);
                            }
                        }
                    }

                    if !is_password && response_has_commit(&resp) {
                        habits_dirty.store(true, Ordering::Release);
                        maybe_flush_habits(&engine, &habits_dirty, &habits_flushing, &last_habit_save, false);
                    }

                    if let IpcResponse::StateUpdate {
                        ref composition,
                        mode,
                        ..
                    } = resp
                    {
                        if let Some(ref handle) = ui {
                            handle.update_with_aux(
                                composition.clone(),
                                caret,
                                mode,
                                has_focus && !is_password,
                                uiless_requested || host_renders_ui,
                                aux_provider.current_slot_for(client_id),
                            );
                        }
                    }
                    resp
                };

                metrics.record_key_latency_us(key_started.elapsed().as_micros() as u64);
                resp
            }
            IpcRequest::FocusChanged {
                has_focus: hf,
                is_password: ip,
            } => {
                has_focus = hf;
                is_password = ip;
                if !hf || ip {
                    aux_provider.invalidate_client(client_id);
                    maybe_flush_habits(&engine, &habits_dirty, &habits_flushing, &last_habit_save, true);
                }
                if client_pid != 0 {
                    handshake_registry.record_activity(client_pid);
                }
                session.set_focus(hf, ip);
                if hf {
                    active_client_id.store(client_id, Ordering::Release);
                    last_reported_mode = None;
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
                        handle.update_with_aux(
                            session.composition(),
                            caret,
                            session.mode(),
                            has_focus && !is_password,
                            uiless_requested || host_renders_ui,
                            aux_provider.current_slot_for(client_id),
                        );
                    }
                }
                IpcResponse::Ok
            }
            IpcRequest::Reset => {
                aux_provider.invalidate_client(client_id);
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
                            handle.update_with_aux(
                                session.composition(),
                                caret,
                                session.mode(),
                                has_focus && !is_password,
                                false,
                                aux_provider.current_slot_for(client_id),
                            );
                        }
                    }
                }
                log_diag("ipc.uiless_visibility", None, Some(i32::from(host_ui)));
                IpcResponse::Ok
            }
            IpcRequest::ReloadSnapshot { path } => {
                if !is_privileged_client {
                    log_diag("ipc.reload_snapshot_denied", None, Some(-1));
                    IpcResponse::Ok
                } else {
                    let t0 = Instant::now();
                    let valid_path = validate_snapshot_path(&data_dir, &path);
                    match valid_path.and_then(|p| {
                        engine
                            .load_dict_file(&p)
                            .map_err(|e| e.to_string())
                    }) {
                        Ok(()) => {
                            metrics.set_custom_snapshot_loaded(true);
                            unsafe {
                                use windows::Win32::System::Memory::{
                                    SetProcessWorkingSetSizeEx, SETPROCESSWORKINGSETSIZEEX_FLAGS,
                                };
                                let _ = SetProcessWorkingSetSizeEx(
                                    GetCurrentProcess(),
                                    usize::MAX,
                                    usize::MAX,
                                    SETPROCESSWORKINGSETSIZEEX_FLAGS(0),
                                );
                            }
                            log_diag(
                                "ipc.reload_snapshot_ok",
                                Some(t0.elapsed().as_micros()),
                                Some(0),
                            );
                        }
                        Err(_) => {
                            log_diag(
                                "ipc.reload_snapshot_failed",
                                Some(t0.elapsed().as_micros()),
                                Some(-1),
                            );
                        }
                    }
                    IpcResponse::Ok
                }
            }
            IpcRequest::GetStats => IpcResponse::Stats(metrics.snapshot(&engine, &game_profiles)),
            IpcRequest::ReloadConfig => {
                if !is_privileged_client {
                    log_diag("ipc.reload_config_denied", None, Some(-1));
                    IpcResponse::Ok
                } else {
                    let cfg = DaemonConfig::load_or_default(&data_dir);
                    engine.update_config(cfg.to_engine_config());
                    aux_provider.update_config(AuxConfig::from_daemon_config(&cfg));
                    metrics.update_flags(cfg.offline_only, cfg.game_shield);
                    if let Some(ref handle) = ui {
                        handle.update_appearance(
                            crate::candidate_ui::CandidateAppearance::from_config(&cfg),
                        );
                    }
                    if let Some(ref tray) = tray_handle {
                        tray.sync_config();
                    }
                    config_generation.fetch_add(1, Ordering::AcqRel);
                    log_diag("ipc.reload_config_ok", None, Some(0));
                    IpcResponse::Ok
                }
            }
            IpcRequest::TestAiConnection {
                endpoint,
                model,
                api_key_dpapi_hex,
            } => {
                if !is_privileged_client {
                    log_diag("ipc.test_ai_denied", None, Some(-1));
                    IpcResponse::AiTestResult {
                        ok: false,
                        latency_ms: 0,
                        message: "权限不足：仅控制中心允许测试连接".to_owned(),
                    }
                } else {
                    let (ok, latency_ms, message) =
                        aux_provider.test_connection(&endpoint, &model, &api_key_dpapi_hex);
                    log_diag("ipc.test_ai", Some(latency_ms as u128 * 1000), Some(i32::from(ok)));
                    IpcResponse::AiTestResult {
                        ok,
                        latency_ms,
                        message,
                    }
                }
            }
        };

        let cur_mode = session.mode();
        if matches!(cur_mode, InputMode::Chinese | InputMode::English)
            && is_active_client(&active_client_id, client_id)
            && last_reported_mode != Some(cur_mode)
        {
            if let Some(ref tray) = tray_handle {
                tray.set_live_mode(cur_mode);
            }
            last_reported_mode = Some(cur_mode);
        }

        let framed = match response.encode_framed_for_version(client_protocol_version) {
            Ok(f) => f,
            Err(_) => break,
        };
        if write_all(pipe, &framed).is_err() {
            break;
        }
    }

    // Invalidate any pending auxiliary slot owned by this disconnecting client.
    aux_provider.invalidate_client(client_id);

    // Flush dirty user habits when a client disconnects.
    maybe_flush_habits(&engine, &habits_dirty, &habits_flushing, &last_habit_save, true);

    // Never hide the foreground candidate window when an inactive background client disconnects.
    if release_if_active(&active_client_id, client_id) {
        if let Some(ref handle) = ui {
            handle.hide();
        }
    }
    drop(pipe_guard);
}

fn validate_snapshot_path(data_dir: &Path, raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with(r"\\") || trimmed.starts_with("//") {
        return Err("rejected UNC or empty snapshot path".to_owned());
    }
    let candidate = Path::new(trimmed);
    let ext_ok = candidate
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("ddict"));
    if !ext_ok {
        return Err("snapshot must have .ddict extension".to_owned());
    }
    let canon_dir = std::fs::canonicalize(data_dir)
        .map_err(|e| format!("cannot canonicalize data_dir: {e}"))?;
    let canon_path = std::fs::canonicalize(candidate)
        .map_err(|e| format!("cannot canonicalize snapshot path: {e}"))?;
    if !canon_path.starts_with(&canon_dir) {
        return Err("snapshot path outside data_dir".to_owned());
    }
    Ok(canon_path)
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
