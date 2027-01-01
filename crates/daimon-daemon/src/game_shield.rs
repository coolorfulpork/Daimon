// SPDX-License-Identifier: Apache-2.0
//! Event-driven game shield monitor, TSF handshake registry, and safe system-IME
//! fallback controller.
//!
//! Strictly adheres to anti-cheat compliance:
//! - Uses only out-of-context `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` + `GetMessageW`
//!   (0% idle CPU, zero polling, zero injection into target processes).
//! - Uses `PROCESS_QUERY_LIMITED_INFORMATION` + `SHQueryUserNotificationState` + standard
//!   `ITfInputProcessorProfileMgr::ActivateProfile` (with `WM_INPUTLANGCHANGEREQUEST` fallback).
//! - Never hooks DirectX/Vulkan/OpenGL, never reads target process memory, and never logs
//!   keystrokes, preedit buffers, or window titles.

use crate::app_memory::query_process_exe_name;
use crate::candidate_ui::CandidateUiHandle;
use crate::config::log_diag;
use daimon_engine::GameProfileRegistry;
use daimon_ipc::guids::{CLSID_DAIMON_TEXT_SERVICE, GUID_DAIMON_PROFILE_ZH_CN, LANGID_ZH_CN};
use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, HMODULE, HWND, LPARAM, LRESULT, RECT, RPC_E_CHANGED_MODE, S_FALSE,
    S_OK, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::HKL;
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::TextServices::{
    CLSID_TF_InputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD, ITfInputProcessorProfileMgr,
    TF_INPUTPROCESSORPROFILE, TF_IPPMF_ENABLEPROFILE, TF_IPPMF_FORSESSION, TF_IPP_FLAG_ENABLED,
    TF_PROFILETYPE_INPUTPROCESSOR, TF_PROFILETYPE_KEYBOARDLAYOUT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow,
    GetMessageW, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, KillTimer,
    PostMessageW, PostQuitMessage, RegisterClassExW, SetTimer, SetWindowLongPtrW,
    TranslateMessage, CREATESTRUCTW, EVENT_SYSTEM_FOREGROUND, GWLP_USERDATA, HWND_MESSAGE, MSG,
    WINDOW_EX_STYLE, WINDOW_STYLE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_APP,
    WM_DESTROY, WM_INPUTLANGCHANGEREQUEST, WM_NCCREATE, WM_TIMER, WNDCLASSEXW,
};

/// Single-shot probe window before falling back to the system IME when a known
/// game foreground window has not performed a TSF handshake.
pub const HANDSHAKE_TIMEOUT_MS: u32 = 300;

/// Default TTL window for considering a recorded TSF handshake active.
pub const DEFAULT_HANDSHAKE_WINDOW: Duration = Duration::from_secs(30);

const SHIELD_CLASS_NAME: PCWSTR = w!("DaimonImeGameShieldWindow");
const WM_APP_FOREGROUND_CHANGED: u32 = WM_APP + 10;
const WM_APP_SHIELD_QUIT: u32 = WM_APP + 11;
const TIMER_ID_HANDSHAKE: usize = 1;
const INPUTLANGCHANGE_FORWARD: usize = 0x0002;

thread_local! {
    static MONITOR_HWND: Cell<isize> = const { Cell::new(0) };
}

fn classify_exe(game_profiles: &GameProfileRegistry, exe_name: Option<&str>) -> (bool, bool) {
    match exe_name.and_then(|e| game_profiles.find_by_exe(e)) {
        Some(profile) => (true, profile.strict_anticheat_fallback),
        None => (false, false),
    }
}

/// Recorded TSF IPC handshake and UILess state for a client process ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandshakeEntry {
    pub last_seen: Instant,
    pub uiless_requested: bool,
    pub host_renders_ui: bool,
}

/// Thread-safe registry tracking active TSF client handshakes and UILess flags by PID.
#[derive(Debug, Default)]
pub struct HandshakeRegistry {
    entries: Mutex<HashMap<u32, HandshakeEntry>>,
}

const HANDSHAKE_PRUNE_AGE: Duration = Duration::from_secs(120);
const HANDSHAKE_MAX_ENTRIES: usize = 256;

impl HandshakeRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    fn prune_locked(map: &mut HashMap<u32, HandshakeEntry>, now: Instant) {
        if map.len() >= HANDSHAKE_MAX_ENTRIES {
            map.retain(|_, e| now.saturating_duration_since(e.last_seen) <= HANDSHAKE_PRUNE_AGE);
            if map.len() >= HANDSHAKE_MAX_ENTRIES {
                if let Some(oldest_pid) = map
                    .iter()
                    .min_by_key(|(_, e)| e.last_seen)
                    .map(|(pid, _)| *pid)
                {
                    map.remove(&oldest_pid);
                }
            }
        }
    }

    pub fn record_handshake(&self, pid: u32, uiless_requested: bool) {
        self.record_handshake_at(pid, uiless_requested, Instant::now());
    }

    pub fn record_handshake_at(&self, pid: u32, uiless_requested: bool, now: Instant) {
        if pid == 0 {
            return;
        }
        if let Ok(mut guard) = self.entries.lock() {
            Self::prune_locked(&mut guard, now);
            let entry = guard.entry(pid).or_insert(HandshakeEntry {
                last_seen: now,
                uiless_requested,
                host_renders_ui: false,
            });
            entry.last_seen = now;
            entry.uiless_requested = uiless_requested;
        }
    }

    pub fn record_activity(&self, pid: u32) {
        self.record_activity_at(pid, Instant::now());
    }

    pub fn record_activity_at(&self, pid: u32, now: Instant) {
        if pid == 0 {
            return;
        }
        if let Ok(mut guard) = self.entries.lock() {
            Self::prune_locked(&mut guard, now);
            let entry = guard.entry(pid).or_insert(HandshakeEntry {
                last_seen: now,
                uiless_requested: false,
                host_renders_ui: false,
            });
            entry.last_seen = now;
        }
    }

    pub fn record_uiless_visibility(&self, pid: u32, host_renders_ui: bool) {
        self.record_uiless_visibility_at(pid, host_renders_ui, Instant::now());
    }

    pub fn record_uiless_visibility_at(&self, pid: u32, host_renders_ui: bool, now: Instant) {
        if pid == 0 {
            return;
        }
        if let Ok(mut guard) = self.entries.lock() {
            Self::prune_locked(&mut guard, now);
            let entry = guard.entry(pid).or_insert(HandshakeEntry {
                last_seen: now,
                uiless_requested: host_renders_ui,
                host_renders_ui,
            });
            entry.last_seen = now;
            entry.host_renders_ui = host_renders_ui;
        }
    }

    pub fn has_recent_handshake(&self, pid: u32, window: Duration) -> bool {
        self.has_recent_handshake_at(pid, window, Instant::now())
    }

    pub fn has_recent_handshake_at(&self, pid: u32, window: Duration, now: Instant) -> bool {
        if pid == 0 {
            return false;
        }
        let Ok(guard) = self.entries.lock() else {
            return false;
        };
        guard
            .get(&pid)
            .is_some_and(|e| now.saturating_duration_since(e.last_seen) <= window)
    }

    pub fn snapshot(&self, pid: u32) -> Option<HandshakeEntry> {
        if pid == 0 {
            return None;
        }
        self.entries.lock().ok().and_then(|g| g.get(&pid).copied())
    }
}

/// Reason why the Game Shield degraded to the system default IME.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FallbackReason {
    StrictAntiCheatProfile,
    ExclusiveFullscreenWithoutUiLess,
    NoTsfHandshakeTimeout,
}

impl FallbackReason {
    fn diag_code(self) -> i32 {
        match self {
            Self::StrictAntiCheatProfile => 1,
            Self::ExclusiveFullscreenWithoutUiLess => 2,
            Self::NoTsfHandshakeTimeout => 3,
        }
    }
}

/// Action decided by [`GameShieldEvaluator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShieldDecision {
    KeepDaimon,
    MonitorHandshake { pid: u32, deadline_ms: u32 },
    FallbackToSystemIme { pid: u32, reason: FallbackReason },
    RestoreDaimon,
}

/// Pure input snapshot fed into [`GameShieldEvaluator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShieldInput {
    pub pid: u32,
    pub is_known_game: bool,
    pub strict_anticheat: bool,
    pub is_exclusive_fullscreen: bool,
    pub has_tsf_handshake: bool,
    pub host_renders_ui: bool,
}

/// Deterministic, pure state machine evaluating foreground transitions and handshake timeouts.
#[derive(Debug, Default)]
pub struct GameShieldEvaluator {
    fallback_active: bool,
    pending_probe_pid: Option<u32>,
}

impl GameShieldEvaluator {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub fn is_fallback_active(&self) -> bool {
        self.fallback_active
    }

    /// Evaluates a newly focused foreground window.
    pub fn evaluate_foreground(&mut self, input: &ShieldInput) -> ShieldDecision {
        // 1. Strict anti-cheat games always degrade immediately.
        if input.is_known_game && input.strict_anticheat {
            self.pending_probe_pid = None;
            self.fallback_active = true;
            return ShieldDecision::FallbackToSystemIme {
                pid: input.pid,
                reason: FallbackReason::StrictAntiCheatProfile,
            };
        }

        // 2. Exclusive fullscreen without host-rendered UILess degrades immediately.
        if input.is_exclusive_fullscreen && !input.host_renders_ui {
            self.pending_probe_pid = None;
            self.fallback_active = true;
            return ShieldDecision::FallbackToSystemIme {
                pid: input.pid,
                reason: FallbackReason::ExclusiveFullscreenWithoutUiLess,
            };
        }

        // 3. Regular desktop application: restore Daimon if previously degraded.
        if !input.is_known_game && !input.is_exclusive_fullscreen {
            self.pending_probe_pid = None;
            if self.fallback_active {
                self.fallback_active = false;
                return ShieldDecision::RestoreDaimon;
            }
            return ShieldDecision::KeepDaimon;
        }

        // 4. Game with valid TSF handshake or exclusive fullscreen with host UILess support.
        if input.has_tsf_handshake || (input.is_exclusive_fullscreen && input.host_renders_ui) {
            self.pending_probe_pid = None;
            return ShieldDecision::KeepDaimon;
        }

        // 5. Known game without a recent TSF handshake yet: start single-shot 300ms probe.
        self.pending_probe_pid = Some(input.pid);
        ShieldDecision::MonitorHandshake {
            pid: input.pid,
            deadline_ms: HANDSHAKE_TIMEOUT_MS,
        }
    }

    /// Evaluates the outcome when the 300ms handshake probe timer expires.
    pub fn evaluate_handshake_timeout(&mut self, input: &ShieldInput) -> ShieldDecision {
        if self.pending_probe_pid != Some(input.pid) {
            return self.evaluate_foreground(input);
        }
        self.pending_probe_pid = None;

        if input.is_known_game && input.strict_anticheat {
            self.fallback_active = true;
            return ShieldDecision::FallbackToSystemIme {
                pid: input.pid,
                reason: FallbackReason::StrictAntiCheatProfile,
            };
        }

        if input.is_exclusive_fullscreen && !input.host_renders_ui {
            self.fallback_active = true;
            return ShieldDecision::FallbackToSystemIme {
                pid: input.pid,
                reason: FallbackReason::ExclusiveFullscreenWithoutUiLess,
            };
        }

        if !input.is_known_game && !input.is_exclusive_fullscreen {
            if self.fallback_active {
                self.fallback_active = false;
                return ShieldDecision::RestoreDaimon;
            }
            return ShieldDecision::KeepDaimon;
        }

        if input.has_tsf_handshake || input.host_renders_ui {
            return ShieldDecision::KeepDaimon;
        }

        self.fallback_active = true;
        ShieldDecision::FallbackToSystemIme {
            pid: input.pid,
            reason: FallbackReason::NoTsfHandshakeTimeout,
        }
    }
}

/// Sanitized foreground diagnostic snapshot returned for `--game-check`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForegroundDiagnostic {
    pub pid: u32,
    pub exe_name: Option<String>,
    pub is_known_game: bool,
    pub strict_anticheat: bool,
    pub is_exclusive_fullscreen: bool,
    pub has_tsf_handshake: bool,
    pub uiless_requested: bool,
    pub host_renders_ui: bool,
    pub decision: ShieldDecision,
}

/// Inspects the current foreground window and computes the Game Shield decision
/// without mutating active keyboard profiles.
pub fn diagnose_foreground(
    handshakes: &HandshakeRegistry,
    game_profiles: &GameProfileRegistry,
) -> ForegroundDiagnostic {
    let fg_hwnd = unsafe { GetForegroundWindow() };
    let pid = window_pid(fg_hwnd);
    let exe_name = query_process_exe_name(pid);
    let (is_known_game, strict_anticheat) = classify_exe(game_profiles, exe_name.as_deref());
    let is_exclusive_fullscreen = detect_exclusive_fullscreen(fg_hwnd);
    let snap = handshakes.snapshot(pid);
    let has_tsf_handshake = handshakes.has_recent_handshake(pid, DEFAULT_HANDSHAKE_WINDOW);
    let uiless_requested = snap.is_some_and(|e| e.uiless_requested);
    let host_renders_ui = snap.is_some_and(|e| e.host_renders_ui);

    let input = ShieldInput {
        pid,
        is_known_game,
        strict_anticheat,
        is_exclusive_fullscreen,
        has_tsf_handshake,
        host_renders_ui,
    };
    let mut evaluator = GameShieldEvaluator::new();
    let decision = evaluator.evaluate_foreground(&input);

    ForegroundDiagnostic {
        pid,
        exe_name,
        is_known_game,
        strict_anticheat,
        is_exclusive_fullscreen,
        has_tsf_handshake,
        uiless_requested,
        host_renders_ui,
        decision,
    }
}

/// Event-driven Win32 foreground monitor running on an independent STA message-loop thread.
pub struct GameShieldMonitor {
    hwnd_raw: isize,
    thread: Option<JoinHandle<()>>,
}

impl GameShieldMonitor {
    pub fn start(
        handshakes: Arc<HandshakeRegistry>,
        game_profiles: Arc<GameProfileRegistry>,
        ui: Option<CandidateUiHandle>,
        tray_handle: Option<crate::tray::TrayHandle>,
        enabled: Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<Self, String> {
        let (tx, rx) = mpsc::sync_channel::<Result<isize, String>>(1);
        let thread = thread::Builder::new()
            .name("daimon-game-shield".to_owned())
            .spawn(move || {
                run_monitor_thread(handshakes, game_profiles, ui, tray_handle, enabled, tx)
            })
            .map_err(|e| format!("failed to spawn game shield thread: {e}"))?;

        let hwnd_raw = rx
            .recv()
            .map_err(|_| "game shield thread exited before initialization".to_owned())??;

        Ok(Self {
            hwnd_raw,
            thread: Some(thread),
        })
    }

    pub fn shutdown(&mut self) {
        if self.hwnd_raw != 0 {
            let hwnd = HWND(self.hwnd_raw as *mut c_void);
            unsafe {
                let _ = PostMessageW(hwnd, WM_APP_SHIELD_QUIT, WPARAM(0), LPARAM(0));
            }
            self.hwnd_raw = 0;
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for GameShieldMonitor {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct ComStaGuard {
    should_uninit: bool,
}

impl ComStaGuard {
    fn init() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let should_uninit = hr == S_OK || hr == S_FALSE;
        if !should_uninit && hr != RPC_E_CHANGED_MODE {
            log_diag("shield.com_init_failed", None, Some(hr.0));
        }
        Self { should_uninit }
    }
}

impl Drop for ComStaGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

struct MonitorState {
    handshakes: Arc<HandshakeRegistry>,
    game_profiles: Arc<GameProfileRegistry>,
    ui: Option<CandidateUiHandle>,
    tray_handle: Option<crate::tray::TrayHandle>,
    enabled: Arc<std::sync::atomic::AtomicBool>,
    evaluator: GameShieldEvaluator,
    pending_fg_hwnd: HWND,
    pending_pid: u32,
}

impl MonitorState {
    fn inspect_window(&self, hwnd: HWND) -> ShieldInput {
        let pid = window_pid(hwnd);
        let exe_name = query_process_exe_name(pid);
        let (is_known_game, strict_anticheat) =
            classify_exe(&self.game_profiles, exe_name.as_deref());
        let is_exclusive_fullscreen = detect_exclusive_fullscreen(hwnd);
        let snap = self.handshakes.snapshot(pid);
        let has_tsf_handshake = self
            .handshakes
            .has_recent_handshake(pid, DEFAULT_HANDSHAKE_WINDOW);
        let host_renders_ui = snap.is_some_and(|e| e.host_renders_ui);

        ShieldInput {
            pid,
            is_known_game,
            strict_anticheat,
            is_exclusive_fullscreen,
            has_tsf_handshake,
            host_renders_ui,
        }
    }

    fn apply_decision(&mut self, monitor_hwnd: HWND, fg_hwnd: HWND, decision: ShieldDecision) {
        match decision {
            ShieldDecision::KeepDaimon => {}
            ShieldDecision::MonitorHandshake { pid, deadline_ms } => {
                self.pending_pid = pid;
                self.pending_fg_hwnd = fg_hwnd;
                unsafe {
                    let _ = SetTimer(monitor_hwnd, TIMER_ID_HANDSHAKE, deadline_ms, None);
                }
                log_diag("shield.monitor_handshake", None, Some(deadline_ms as i32));
            }
            ShieldDecision::FallbackToSystemIme { reason, .. } => {
                self.pending_pid = 0;
                self.pending_fg_hwnd = HWND::default();
                if let Some(ref ui) = self.ui {
                    ui.hide();
                }
                if let Some(ref tray) = self.tray_handle {
                    tray.set_game_suppressed(true);
                }
                let switched = switch_to_system_ime(fg_hwnd);
                log_diag(
                    "shield.fallback",
                    None,
                    Some(if switched {
                        reason.diag_code()
                    } else {
                        -reason.diag_code()
                    }),
                );
            }
            ShieldDecision::RestoreDaimon => {
                self.pending_pid = 0;
                self.pending_fg_hwnd = HWND::default();
                if let Some(ref tray) = self.tray_handle {
                    tray.set_game_suppressed(false);
                }
                let restored = restore_daimon_profile();
                log_diag("shield.restore", None, Some(i32::from(restored)));
            }
        }
    }
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    if event != EVENT_SYSTEM_FOREGROUND {
        return;
    }
    let monitor_raw = MONITOR_HWND.with(Cell::get);
    if monitor_raw != 0 {
        let monitor_hwnd = HWND(monitor_raw as *mut c_void);
        let _ = PostMessageW(
            monitor_hwnd,
            WM_APP_FOREGROUND_CHANGED,
            WPARAM(hwnd.0 as usize),
            LPARAM(0),
        );
    }
}

unsafe extern "system" fn shield_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = lparam.0 as *const CREATESTRUCTW;
            if !cs.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*cs).lpCreateParams as isize);
            }
            LRESULT(1)
        }
        WM_APP_FOREGROUND_CHANGED => {
            let _ = KillTimer(hwnd, TIMER_ID_HANDSHAKE);
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut MonitorState;
            if !ptr.is_null() {
                let state = &mut *ptr;
                if !state.enabled.load(std::sync::atomic::Ordering::Acquire) {
                    return LRESULT(0);
                }
                let hinted = HWND(wparam.0 as *mut c_void);
                let fg_hwnd = if hinted.0.is_null() {
                    GetForegroundWindow()
                } else {
                    hinted
                };
                if !fg_hwnd.0.is_null() {
                    let input = state.inspect_window(fg_hwnd);
                    let decision = state.evaluator.evaluate_foreground(&input);
                    state.apply_decision(hwnd, fg_hwnd, decision);
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_ID_HANDSHAKE {
                let _ = KillTimer(hwnd, TIMER_ID_HANDSHAKE);
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut MonitorState;
                if !ptr.is_null() {
                    let state = &mut *ptr;
                    if !state.enabled.load(std::sync::atomic::Ordering::Acquire) {
                    return LRESULT(0);
                }
                let fg_hwnd = GetForegroundWindow();
                    let target_hwnd = if fg_hwnd.0.is_null() {
                        state.pending_fg_hwnd
                    } else {
                        fg_hwnd
                    };
                    if !target_hwnd.0.is_null() {
                        let input = state.inspect_window(target_hwnd);
                        let decision = state.evaluator.evaluate_handshake_timeout(&input);
                        state.apply_decision(hwnd, target_hwnd, decision);
                    }
                }
            }
            LRESULT(0)
        }
        WM_APP_SHIELD_QUIT => {
            let _ = KillTimer(hwnd, TIMER_ID_HANDSHAKE);
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn run_monitor_thread(
    handshakes: Arc<HandshakeRegistry>,
    game_profiles: Arc<GameProfileRegistry>,
    ui: Option<CandidateUiHandle>,
    tray_handle: Option<crate::tray::TrayHandle>,
    enabled: Arc<std::sync::atomic::AtomicBool>,
    ready_tx: mpsc::SyncSender<Result<isize, String>>,
) {
    let _com = ComStaGuard::init();

    let hinstance = match unsafe { GetModuleHandleW(None) } {
        Ok(h) => h,
        Err(e) => {
            let _ = ready_tx.send(Err(format!("GetModuleHandleW failed: {e}")));
            return;
        }
    };

    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(shield_wnd_proc),
        hInstance: hinstance.into(),
        lpszClassName: SHIELD_CLASS_NAME,
        ..Default::default()
    };

    unsafe {
        if RegisterClassExW(&wc) == 0 {
            let err = windows::core::Error::from_win32();
            if err.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                let _ = ready_tx.send(Err(format!("RegisterClassExW failed: {err}")));
                return;
            }
        }
    }

    let state = Box::new(MonitorState {
        handshakes,
        game_profiles,
        ui,
        tray_handle,
        enabled,
        evaluator: GameShieldEvaluator::new(),
        pending_fg_hwnd: HWND::default(),
        pending_pid: 0,
    });
    let state_ptr = Box::into_raw(state);

    let hwnd = match unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            SHIELD_CLASS_NAME,
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            None,
            hinstance,
            Some(state_ptr as *const c_void),
        )
    } {
        Ok(h) => h,
        Err(e) => {
            unsafe {
                drop(Box::from_raw(state_ptr));
            }
            let _ = ready_tx.send(Err(format!("CreateWindowExW(HWND_MESSAGE) failed: {e}")));
            return;
        }
    };

    MONITOR_HWND.with(|slot| slot.set(hwnd.0 as isize));

    let hook = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            HMODULE::default(),
            Some(win_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };

    if hook.is_invalid() {
        MONITOR_HWND.with(|slot| slot.set(0));
        unsafe {
            let _ = DestroyWindow(hwnd);
            drop(Box::from_raw(state_ptr));
        }
        let _ = ready_tx.send(Err("SetWinEventHook(EVENT_SYSTEM_FOREGROUND) failed".to_owned()));
        return;
    }

    let _ = ready_tx.send(Ok(hwnd.0 as isize));

    // Evaluate the initial foreground window once without polling.
    unsafe {
        let fg = GetForegroundWindow();
        if !fg.0.is_null() {
            let _ = PostMessageW(
                hwnd,
                WM_APP_FOREGROUND_CHANGED,
                WPARAM(fg.0 as usize),
                LPARAM(0),
            );
        }
    }

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, HWND::default(), 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    unsafe {
        let _ = UnhookWinEvent(hook);
    }
    MONITOR_HWND.with(|slot| slot.set(0));
    unsafe {
        drop(Box::from_raw(state_ptr));
    }
}

fn window_pid(hwnd: HWND) -> u32 {
    if hwnd.0.is_null() {
        return 0;
    }
    let mut pid = 0u32;
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    pid
}

fn is_window_fullscreen_on_monitor(win: RECT, monitor: RECT) -> bool {
    let mon_w = monitor.right - monitor.left;
    let mon_h = monitor.bottom - monitor.top;
    if mon_w <= 0 || mon_h <= 0 {
        return false;
    }
    win.left <= monitor.left
        && win.top <= monitor.top
        && win.right >= monitor.right
        && win.bottom >= monitor.bottom
}

fn detect_exclusive_fullscreen(hwnd: HWND) -> bool {
    if hwnd.0.is_null() {
        return false;
    }
    let quns = match unsafe { SHQueryUserNotificationState() } {
        Ok(state) => state,
        Err(_) => return false,
    };
    if quns != QUNS_RUNNING_D3D_FULL_SCREEN {
        return false;
    }

    let mut win_rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut win_rect) }.is_err() {
        return false;
    }

    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if monitor.is_invalid() {
        return false;
    }
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return false;
    }

    is_window_fullscreen_on_monitor(win_rect, info.rcMonitor)
}

/// Switches the active session input profile to a system default keyboard layout
/// or system IME via `ITfInputProcessorProfileMgr::ActivateProfile`, falling back
/// safely to `PostMessageW(fg_hwnd, WM_INPUTLANGCHANGEREQUEST, ...)` if COM fails.
fn switch_to_system_ime(fg_hwnd: HWND) -> bool {
    if try_activate_system_profile_via_tsf() {
        return true;
    }
    if !fg_hwnd.0.is_null() {
        unsafe {
            return PostMessageW(
                fg_hwnd,
                WM_INPUTLANGCHANGEREQUEST,
                WPARAM(INPUTLANGCHANGE_FORWARD),
                LPARAM(0),
            )
            .is_ok();
        }
    }
    false
}

fn select_fallback_profile(profiles: &[TF_INPUTPROCESSORPROFILE]) -> Option<TF_INPUTPROCESSORPROFILE> {
    let mut zh_cn_tip_fallback: Option<TF_INPUTPROCESSORPROFILE> = None;
    let mut other_tip_fallback: Option<TF_INPUTPROCESSORPROFILE> = None;
    let mut keyboard_fallback: Option<TF_INPUTPROCESSORPROFILE> = None;

    for &prof in profiles {
        if (prof.dwFlags & TF_IPP_FLAG_ENABLED) == 0 {
            continue;
        }
        if prof.clsid == CLSID_DAIMON_TEXT_SERVICE {
            continue;
        }
        if prof.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR {
            if prof.langid == LANGID_ZH_CN {
                if zh_cn_tip_fallback.is_none() {
                    zh_cn_tip_fallback = Some(prof);
                    break;
                }
            } else if other_tip_fallback.is_none() {
                other_tip_fallback = Some(prof);
            }
        } else if prof.dwProfileType == TF_PROFILETYPE_KEYBOARDLAYOUT && keyboard_fallback.is_none()
        {
            keyboard_fallback = Some(prof);
        }
    }

    zh_cn_tip_fallback
        .or(other_tip_fallback)
        .or(keyboard_fallback)
}

fn try_activate_system_profile_via_tsf() -> bool {
    let profile_mgr: ITfInputProcessorProfileMgr = match unsafe {
        CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)
    } {
        Ok(mgr) => mgr,
        Err(_) => return false,
    };

    // Skip session-wide broadcast when a non-Daimon profile is already active.
    let mut active = TF_INPUTPROCESSORPROFILE::default();
    if unsafe { profile_mgr.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut active) }.is_ok()
        && active.clsid != CLSID_DAIMON_TEXT_SERVICE
    {
        return true;
    }

    let enumerator = match unsafe { profile_mgr.EnumProfiles(0) } {
        Ok(e) => e,
        Err(_) => return false,
    };

    let mut profiles = Vec::new();
    loop {
        let mut batch = [TF_INPUTPROCESSORPROFILE::default(); 1];
        let mut fetched = 0u32;
        if unsafe { enumerator.Next(&mut batch, &mut fetched) }.is_err() || fetched == 0 {
            break;
        }
        profiles.push(batch[0]);
    }

    let Some(target) = select_fallback_profile(&profiles) else {
        return false;
    };

    unsafe {
        profile_mgr
            .ActivateProfile(
                target.dwProfileType,
                target.langid,
                &target.clsid,
                &target.guidProfile,
                target.hkl,
                TF_IPPMF_FORSESSION | TF_IPPMF_ENABLEPROFILE,
            )
            .is_ok()
    }
}

/// Restores the Daimon TSF profile via `ITfInputProcessorProfileMgr::ActivateProfile`,
/// skipping redundant session-wide broadcasts when Daimon is already active.
fn restore_daimon_profile() -> bool {
    let profile_mgr: ITfInputProcessorProfileMgr = match unsafe {
        CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)
    } {
        Ok(mgr) => mgr,
        Err(_) => return false,
    };

    let mut active = TF_INPUTPROCESSORPROFILE::default();
    if unsafe { profile_mgr.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut active) }.is_ok()
        && active.clsid == CLSID_DAIMON_TEXT_SERVICE
        && active.guidProfile == GUID_DAIMON_PROFILE_ZH_CN
    {
        return true;
    }

    unsafe {
        profile_mgr
            .ActivateProfile(
                TF_PROFILETYPE_INPUTPROCESSOR,
                LANGID_ZH_CN,
                &CLSID_DAIMON_TEXT_SERVICE,
                &GUID_DAIMON_PROFILE_ZH_CN,
                HKL::default(),
                TF_IPPMF_FORSESSION | TF_IPPMF_ENABLEPROFILE,
            )
            .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluator_desktop_app_keeps_daimon() {
        let mut eval = GameShieldEvaluator::new();
        let desktop = ShieldInput {
            pid: 100,
            is_known_game: false,
            strict_anticheat: false,
            is_exclusive_fullscreen: false,
            has_tsf_handshake: false,
            host_renders_ui: false,
        };
        assert_eq!(eval.evaluate_foreground(&desktop), ShieldDecision::KeepDaimon);
        assert!(!eval.is_fallback_active());
    }

    #[test]
    fn evaluator_cs2_with_handshake_keeps_daimon() {
        let mut eval = GameShieldEvaluator::new();
        let cs2 = ShieldInput {
            pid: 200,
            is_known_game: true,
            strict_anticheat: false,
            is_exclusive_fullscreen: false,
            has_tsf_handshake: true,
            host_renders_ui: false,
        };
        assert_eq!(eval.evaluate_foreground(&cs2), ShieldDecision::KeepDaimon);
        assert!(!eval.is_fallback_active());
    }

    #[test]
    fn evaluator_cs2_without_handshake_monitors_then_falls_back_on_timeout() {
        let mut eval = GameShieldEvaluator::new();
        let cs2_no_hs = ShieldInput {
            pid: 201,
            is_known_game: true,
            strict_anticheat: false,
            is_exclusive_fullscreen: false,
            has_tsf_handshake: false,
            host_renders_ui: false,
        };
        assert_eq!(
            eval.evaluate_foreground(&cs2_no_hs),
            ShieldDecision::MonitorHandshake {
                pid: 201,
                deadline_ms: HANDSHAKE_TIMEOUT_MS,
            }
        );
        assert!(!eval.is_fallback_active());

        // Timer expires without handshake -> degrade.
        assert_eq!(
            eval.evaluate_handshake_timeout(&cs2_no_hs),
            ShieldDecision::FallbackToSystemIme {
                pid: 201,
                reason: FallbackReason::NoTsfHandshakeTimeout,
            }
        );
        assert!(eval.is_fallback_active());
    }

    #[test]
    fn evaluator_cs2_handshake_arriving_before_timeout_keeps_daimon() {
        let mut eval = GameShieldEvaluator::new();
        let cs2_no_hs = ShieldInput {
            pid: 202,
            is_known_game: true,
            strict_anticheat: false,
            is_exclusive_fullscreen: false,
            has_tsf_handshake: false,
            host_renders_ui: false,
        };
        assert_eq!(
            eval.evaluate_foreground(&cs2_no_hs),
            ShieldDecision::MonitorHandshake {
                pid: 202,
                deadline_ms: HANDSHAKE_TIMEOUT_MS,
            }
        );

        let cs2_with_hs = ShieldInput {
            has_tsf_handshake: true,
            ..cs2_no_hs
        };
        assert_eq!(
            eval.evaluate_handshake_timeout(&cs2_with_hs),
            ShieldDecision::KeepDaimon
        );
        assert!(!eval.is_fallback_active());
    }

    #[test]
    fn evaluator_valorant_strict_anticheat_falls_back_immediately() {
        let mut eval = GameShieldEvaluator::new();
        let valorant = ShieldInput {
            pid: 300,
            is_known_game: true,
            strict_anticheat: true,
            is_exclusive_fullscreen: false,
            has_tsf_handshake: true,
            host_renders_ui: true,
        };
        assert_eq!(
            eval.evaluate_foreground(&valorant),
            ShieldDecision::FallbackToSystemIme {
                pid: 300,
                reason: FallbackReason::StrictAntiCheatProfile,
            }
        );
        assert!(eval.is_fallback_active());
    }

    #[test]
    fn evaluator_exclusive_fullscreen_without_uiless_falls_back_immediately() {
        let mut eval = GameShieldEvaluator::new();
        let fullscreen_no_ui = ShieldInput {
            pid: 400,
            is_known_game: true,
            strict_anticheat: false,
            is_exclusive_fullscreen: true,
            has_tsf_handshake: true,
            host_renders_ui: false,
        };
        assert_eq!(
            eval.evaluate_foreground(&fullscreen_no_ui),
            ShieldDecision::FallbackToSystemIme {
                pid: 400,
                reason: FallbackReason::ExclusiveFullscreenWithoutUiLess,
            }
        );
        assert!(eval.is_fallback_active());
    }

    #[test]
    fn evaluator_exclusive_fullscreen_with_uiless_keeps_daimon() {
        let mut eval = GameShieldEvaluator::new();
        let fullscreen_with_ui = ShieldInput {
            pid: 401,
            is_known_game: true,
            strict_anticheat: false,
            is_exclusive_fullscreen: true,
            has_tsf_handshake: false,
            host_renders_ui: true,
        };
        assert_eq!(
            eval.evaluate_foreground(&fullscreen_with_ui),
            ShieldDecision::KeepDaimon
        );
        assert!(!eval.is_fallback_active());
    }

    #[test]
    fn evaluator_returns_to_desktop_restores_daimon_once() {
        let mut eval = GameShieldEvaluator::new();
        let valorant = ShieldInput {
            pid: 301,
            is_known_game: true,
            strict_anticheat: true,
            is_exclusive_fullscreen: false,
            has_tsf_handshake: false,
            host_renders_ui: false,
        };
        assert_eq!(
            eval.evaluate_foreground(&valorant),
            ShieldDecision::FallbackToSystemIme {
                pid: 301,
                reason: FallbackReason::StrictAntiCheatProfile,
            }
        );

        let desktop = ShieldInput {
            pid: 100,
            is_known_game: false,
            strict_anticheat: false,
            is_exclusive_fullscreen: false,
            has_tsf_handshake: false,
            host_renders_ui: false,
        };
        assert_eq!(
            eval.evaluate_foreground(&desktop),
            ShieldDecision::RestoreDaimon
        );
        assert!(!eval.is_fallback_active());

        // Subsequent desktop switches keep Daimon without redundant restores.
        assert_eq!(
            eval.evaluate_foreground(&desktop),
            ShieldDecision::KeepDaimon
        );
    }

    #[test]
    fn handshake_registry_records_updates_and_respects_ttl() {
        let reg = HandshakeRegistry::new();
        let t0 = Instant::now();
        let t10 = t0 + Duration::from_secs(10);
        let t45 = t0 + Duration::from_secs(45);

        assert!(reg.snapshot(500).is_none());
        assert!(!reg.has_recent_handshake_at(500, Duration::from_secs(30), t0));

        reg.record_handshake_at(500, true, t0);
        let snap = reg.snapshot(500).expect("handshake recorded");
        assert!(snap.uiless_requested);
        assert!(!snap.host_renders_ui);
        assert!(reg.has_recent_handshake_at(500, Duration::from_secs(30), t10));
        assert!(!reg.has_recent_handshake_at(500, Duration::from_secs(30), t45));

        reg.record_uiless_visibility_at(500, true, t10);
        let snap2 = reg.snapshot(500).expect("uiless updated");
        assert!(snap2.uiless_requested);
        assert!(snap2.host_renders_ui);
        assert!(reg.has_recent_handshake_at(500, Duration::from_secs(30), t10 + Duration::from_secs(20)));

        reg.record_activity_at(500, t45);
        assert!(reg.has_recent_handshake_at(500, Duration::from_secs(30), t45 + Duration::from_secs(5)));
    }

    #[test]
    fn registry_classification_matches_games_and_strict_anticheat() {
        let mut reg = GameProfileRegistry::with_builtin_defaults();
        let games_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("installer")
            .join("games.toml");
        let toml = std::fs::read_to_string(&games_path).expect("read installer/games.toml");
        reg.apply_toml_overrides(&toml);
        assert_eq!(classify_exe(&reg, Some(r"C:\Games\cs2.exe")), (true, false));
        assert_eq!(
            classify_exe(&reg, Some("VALORANT-Win64-Shipping.exe")),
            (true, true)
        );
        assert_eq!(classify_exe(&reg, Some("5EClient.exe")), (false, false));
        assert_eq!(
            classify_exe(&reg, Some("完美世界竞技平台.exe")),
            (false, false)
        );
        assert_eq!(classify_exe(&reg, Some("notepad.exe")), (false, false));
        assert_eq!(classify_exe(&reg, None), (false, false));
    }

    #[test]
    fn fallback_selector_prefers_zh_cn_system_ime_over_keyboard_layout() {
        use windows::core::GUID;

        let en_us_guid = GUID::from_u128(0x1111_1111_1111_1111_1111_1111_1111_1111);
        let ms_pinyin_clsid = GUID::from_u128(0x2222_2222_2222_2222_2222_2222_2222_2222);
        let jp_tip_clsid = GUID::from_u128(0x3333_3333_3333_3333_3333_3333_3333_3333);

        let make_prof = |profile_type, langid, clsid, flags| TF_INPUTPROCESSORPROFILE {
            dwProfileType: profile_type,
            langid,
            clsid,
            guidProfile: en_us_guid,
            dwFlags: flags,
            ..Default::default()
        };

        let daimon_tip = make_prof(
            TF_PROFILETYPE_INPUTPROCESSOR,
            LANGID_ZH_CN,
            CLSID_DAIMON_TEXT_SERVICE,
            TF_IPP_FLAG_ENABLED,
        );
        let us_keyboard = make_prof(
            TF_PROFILETYPE_KEYBOARDLAYOUT,
            0x0409,
            GUID::zeroed(),
            TF_IPP_FLAG_ENABLED,
        );
        let jp_tip = make_prof(
            TF_PROFILETYPE_INPUTPROCESSOR,
            0x0411,
            jp_tip_clsid,
            TF_IPP_FLAG_ENABLED,
        );
        let zh_tip_disabled = make_prof(
            TF_PROFILETYPE_INPUTPROCESSOR,
            LANGID_ZH_CN,
            ms_pinyin_clsid,
            0,
        );
        let zh_tip = make_prof(
            TF_PROFILETYPE_INPUTPROCESSOR,
            LANGID_ZH_CN,
            ms_pinyin_clsid,
            TF_IPP_FLAG_ENABLED,
        );

        // Priority 1: enabled zh-CN system TIP beats keyboard layout and Daimon itself.
        let sel1 = select_fallback_profile(&[daimon_tip, us_keyboard, jp_tip, zh_tip])
            .expect("should pick zh-CN system TIP");
        assert_eq!(sel1.clsid, ms_pinyin_clsid);

        // Priority 2: enabled non-zh TIP beats keyboard layout when zh-CN TIP is disabled.
        let sel2 = select_fallback_profile(&[daimon_tip, us_keyboard, zh_tip_disabled, jp_tip])
            .expect("should pick other enabled TIP");
        assert_eq!(sel2.clsid, jp_tip_clsid);

        // Priority 3: keyboard layout is used when no other system TIP is enabled.
        let sel3 = select_fallback_profile(&[daimon_tip, zh_tip_disabled, us_keyboard])
            .expect("should fall back to keyboard layout");
        assert_eq!(sel3.dwProfileType, TF_PROFILETYPE_KEYBOARDLAYOUT);

        // None when only Daimon or disabled profiles exist.
        assert!(select_fallback_profile(&[daimon_tip, zh_tip_disabled]).is_none());
    }

    #[test]
    fn fullscreen_rect_check_matches_monitor_bounds() {
        let mon = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        assert!(is_window_fullscreen_on_monitor(mon, mon));
        let windowed = RECT {
            left: 100,
            top: 100,
            right: 1380,
            bottom: 820,
        };
        assert!(!is_window_fullscreen_on_monitor(windowed, mon));
    }
}
