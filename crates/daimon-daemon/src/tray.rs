// SPDX-License-Identifier: Apache-2.0
//! Native Windows System Tray icon for `daimon-daemon`.
//!
//! Provides a lightweight `Shell_NotifyIconW` menu (skin, layout, input scheme,
//! offline mode, dictionary sync, open settings, quit) with zero WebView2 and
//! zero background polling (`GetMessageW` event loop).

use crate::aux_provider::{AuxConfig, AuxProvider};
use crate::candidate_ui::{CandidateAppearance, CandidateUiHandle};
use crate::config::DaemonConfig;
use daimon_engine::{Engine, PinyinScheme};
use std::ffi::c_void;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HDC, HGDIOBJ,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_NONE, OPEN_EXISTING,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateProcessW, CREATE_NO_WINDOW, PROCESS_INFORMATION, STARTUPINFOW,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    GetWindowLongPtrW, PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW,
    SetForegroundWindow, SetWindowLongPtrW, TrackPopupMenu, TranslateMessage, CREATESTRUCTW,
    GWLP_USERDATA, HICON, HMENU, ICONINFO, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING,
    MF_UNCHECKED, MSG, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON, WINDOW_EX_STYLE, WM_APP,
    WM_COMMAND, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NCCREATE, WM_RBUTTONUP,
    WNDCLASSEXW, WS_POPUP,
};

const TRAY_CLASS: PCWSTR = w!("DaimonImeTrayHostV1");
const WM_TRAY_CALLBACK: u32 = WM_APP + 40;
const WM_TRAY_QUIT: u32 = WM_APP + 41;
const TRAY_ICON_ID: u32 = 1;

const ID_OPEN_SETTINGS: usize = 1001;
const ID_TOGGLE_OFFLINE: usize = 1002;
const ID_SYNC_DICT: usize = 1003;
const ID_EXIT: usize = 1004;

const ID_THEME_CRIMSON: usize = 1101;
const ID_THEME_AMETHYST: usize = 1102;
const ID_THEME_IVORY: usize = 1103;

const ID_LAYOUT_HORIZ: usize = 1201;
const ID_LAYOUT_VERT: usize = 1202;

const ID_SCHEME_FULL: usize = 1301;
const ID_SCHEME_XIAOHE: usize = 1302;
const ID_SCHEME_ZIRANMA: usize = 1303;
const ID_SCHEME_MS: usize = 1304;
const ID_SCHEME_WUBI: usize = 1305;
const ID_SCHEME_JP: usize = 1306;
const ID_SCHEME_KR: usize = 1307;

struct TrayState {
    data_dir: PathBuf,
    pipe_name: String,
    engine: Arc<Engine>,
    aux_provider: Arc<AuxProvider>,
    ui_handle: Option<CandidateUiHandle>,
    config_generation: Arc<AtomicU64>,
    stop_flag: Arc<AtomicBool>,
    taskbar_created_msg: u32,
    hicon: HICON,
}

impl TrayState {
    fn add_icon(&self, hwnd: HWND) {
        let mut nid = make_nid(hwnd, self.hicon);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &mut nid);
        }
    }

    fn delete_icon(&self, hwnd: HWND) {
        let mut nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_ID,
            ..Default::default()
        };
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &mut nid);
        }
    }

    fn apply_and_save(&self, cfg: &DaemonConfig) {
        let _ = cfg.save(&self.data_dir);
        self.engine.update_config(cfg.to_engine_config());
        self.aux_provider
            .update_config(AuxConfig::from_daemon_config(cfg));
        if let Some(ref handle) = self.ui_handle {
            handle.update_appearance(CandidateAppearance::from_config(cfg));
        }
        self.config_generation.fetch_add(1, Ordering::AcqRel);
    }

    fn open_sibling(&self, exe_name: &str, args: &str, no_window: bool) {
        let Ok(cur) = std::env::current_exe() else {
            return;
        };
        let Some(dir) = cur.parent() else {
            return;
        };
        let target = dir.join(exe_name);
        if !target.is_file() {
            return;
        }
        let mut cmd = if args.is_empty() {
            format!("\"{}\"", target.display())
        } else {
            format!("\"{}\" {}", target.display(), args)
        };
        let mut cmd_w: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
        cmd.clear();
        let si = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        let mut pi = PROCESS_INFORMATION::default();
        let flags = if no_window {
            CREATE_NO_WINDOW
        } else {
            windows::Win32::System::Threading::PROCESS_CREATION_FLAGS(0)
        };
        unsafe {
            if CreateProcessW(
                None,
                PWSTR(cmd_w.as_mut_ptr()),
                None,
                None,
                false,
                flags,
                None,
                None,
                &si,
                &mut pi,
            )
            .is_ok()
            {
                let _ = CloseHandle(pi.hThread);
                let _ = CloseHandle(pi.hProcess);
            }
        }
    }

    fn wake_pipe_and_quit(&self, hwnd: HWND) {
        self.stop_flag.store(true, Ordering::SeqCst);
        let pipe_w = windows::core::HSTRING::from(self.pipe_name.as_str());
        unsafe {
            if let Ok(h) = CreateFileW(
                &pipe_w,
                FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            ) {
                let _ = CloseHandle(h);
            }
        }
        self.delete_icon(hwnd);
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }

    fn show_context_menu(&self, hwnd: HWND) {
        let cfg = DaemonConfig::load_or_default(&self.data_dir);
        let chk = |on: bool| if on { MF_STRING | MF_CHECKED } else { MF_STRING | MF_UNCHECKED };

        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let _ = AppendMenuW(menu, MF_STRING, ID_OPEN_SETTINGS, w!("打开 Daimon 设置"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);

            if let Ok(sub_skin) = CreatePopupMenu() {
                let _ = AppendMenuW(sub_skin, chk(matches!(cfg.theme.as_str(), "crimson_obsidian")), ID_THEME_CRIMSON, w!("绯黑 · 血月"));
                let _ = AppendMenuW(sub_skin, chk(matches!(cfg.theme.as_str(), "amethyst_night" | "lunar_frost")), ID_THEME_AMETHYST, w!("紫黑 · 幽月"));
                let _ = AppendMenuW(sub_skin, chk(matches!(cfg.theme.as_str(), "ivory_gold" | "aurelia_gold")), ID_THEME_IVORY, w!("白金 · 圣月"));
                let _ = AppendMenuW(menu, MF_POPUP, sub_skin.0 as usize, w!("皮肤"));
            }

            if let Ok(sub_layout) = CreatePopupMenu() {
                let _ = AppendMenuW(sub_layout, chk(cfg.candidate_layout != "vertical"), ID_LAYOUT_HORIZ, w!("横向候选条"));
                let _ = AppendMenuW(sub_layout, chk(cfg.candidate_layout == "vertical"), ID_LAYOUT_VERT, w!("竖向候选栏"));
                let _ = AppendMenuW(menu, MF_POPUP, sub_layout.0 as usize, w!("候选排布"));
            }

            if let Ok(sub_scheme) = CreatePopupMenu() {
                let _ = AppendMenuW(sub_scheme, chk(cfg.scheme == PinyinScheme::FullPinyin), ID_SCHEME_FULL, w!("全拼"));
                let _ = AppendMenuW(sub_scheme, chk(cfg.scheme == PinyinScheme::Xiaohe), ID_SCHEME_XIAOHE, w!("小鹤双拼"));
                let _ = AppendMenuW(sub_scheme, chk(cfg.scheme == PinyinScheme::Ziranma), ID_SCHEME_ZIRANMA, w!("自然码双拼"));
                let _ = AppendMenuW(sub_scheme, chk(cfg.scheme == PinyinScheme::Microsoft), ID_SCHEME_MS, w!("微软双拼"));
                let _ = AppendMenuW(sub_scheme, MF_SEPARATOR, 0, None);
                let _ = AppendMenuW(sub_scheme, chk(cfg.scheme == PinyinScheme::Wubi86), ID_SCHEME_WUBI, w!("五笔 86"));
                let _ = AppendMenuW(sub_scheme, chk(cfg.scheme == PinyinScheme::JapaneseRomaji), ID_SCHEME_JP, w!("日语罗马音"));
                let _ = AppendMenuW(sub_scheme, chk(cfg.scheme == PinyinScheme::Korean2Set), ID_SCHEME_KR, w!("韩语 (두벌식)"));
                let _ = AppendMenuW(menu, MF_POPUP, sub_scheme.0 as usize, w!("输入方案"));
            }

            let _ = AppendMenuW(menu, chk(cfg.offline_only), ID_TOGGLE_OFFLINE, w!("离线模式"));
            let _ = AppendMenuW(menu, MF_STRING, ID_SYNC_DICT, w!("同步大词库"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(menu, MF_STRING, ID_EXIT, w!("退出 Daimon"));

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd);
            let _ = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                0,
                hwnd,
                None,
            );
            let _ = PostMessageW(hwnd, WM_APP + 99, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);
        }
    }

    fn handle_command(&self, hwnd: HWND, id: usize) {
        if id == ID_OPEN_SETTINGS {
            self.open_sibling("daimon-settings.exe", "", false);
            return;
        }
        if id == ID_SYNC_DICT {
            let args = format!("--force-online --data-dir \"{}\" --pipe-name \"{}\"", self.data_dir.display(), self.pipe_name);
            self.open_sibling("daimon-sync.exe", &args, true);
            return;
        }
        if id == ID_EXIT {
            self.wake_pipe_and_quit(hwnd);
            return;
        }

        let mut cfg = DaemonConfig::load_or_default(&self.data_dir);
        let changed = match id {
            ID_THEME_CRIMSON => { cfg.theme = "crimson_obsidian".to_owned(); true }
            ID_THEME_AMETHYST => { cfg.theme = "amethyst_night".to_owned(); true }
            ID_THEME_IVORY => { cfg.theme = "ivory_gold".to_owned(); true }
            ID_LAYOUT_HORIZ => { cfg.candidate_layout = "horizontal".to_owned(); true }
            ID_LAYOUT_VERT => { cfg.candidate_layout = "vertical".to_owned(); true }
            ID_SCHEME_FULL => { cfg.scheme = PinyinScheme::FullPinyin; true }
            ID_SCHEME_XIAOHE => { cfg.scheme = PinyinScheme::Xiaohe; true }
            ID_SCHEME_ZIRANMA => { cfg.scheme = PinyinScheme::Ziranma; true }
            ID_SCHEME_MS => { cfg.scheme = PinyinScheme::Microsoft; true }
            ID_SCHEME_WUBI => { cfg.scheme = PinyinScheme::Wubi86; true }
            ID_SCHEME_JP => { cfg.scheme = PinyinScheme::JapaneseRomaji; true }
            ID_SCHEME_KR => { cfg.scheme = PinyinScheme::Korean2Set; true }
            ID_TOGGLE_OFFLINE => { cfg.offline_only = !cfg.offline_only; true }
            _ => false,
        };
        if changed {
            self.apply_and_save(&cfg);
        }
    }
}

fn make_nid(hwnd: HWND, hicon: HICON) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY_CALLBACK,
        hIcon: hicon,
        ..Default::default()
    };
    let tip = "Daimon IME";
    for (i, ch) in tip.encode_utf16().enumerate() {
        if i + 1 >= nid.szTip.len() {
            break;
        }
        nid.szTip[i] = ch;
    }
    nid
}

fn create_tray_icon() -> HICON {
    let size: i32 = 32;
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits_ptr: *mut c_void = std::ptr::null_mut();
    let hbm_color = match unsafe {
        CreateDIBSection(HDC::default(), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)
    } {
        Ok(bm) if !bits_ptr.is_null() => bm,
        _ => return HICON::default(),
    };
    let pixels = unsafe { std::slice::from_raw_parts_mut(bits_ptr as *mut u32, (size * size) as usize) };
    let cx = 16.0f32;
    let cy = 16.0f32;
    for y in 0..size {
        for x in 0..size {
            let px = x as f32 + 0.5 - cx;
            let py = y as f32 + 0.5 - cy;
            let dist = (px * px + py * py).sqrt();
            // Dark obsidian disc with crisp crimson rim
            let bg = (15.2 - dist).clamp(0.0, 1.0);
            let mut r = 12.0f32;
            let mut g = 8.0f32;
            let mut b = 16.0f32;
            let rim = (1.0 - (dist - 14.0).abs()).clamp(0.0, 1.0);
            r = r * (1.0 - rim) + 240.0 * rim;
            g = g * (1.0 - rim) + 74.0 * rim;
            b = b * (1.0 - rim) + 106.0 * rim;
            // Bright luminous pearlescent crescent moon
            let d_outer = ((px + 0.8).powi(2) + (py + 0.3).powi(2)).sqrt();
            let d_inner = ((px - 3.6).powi(2) + (py + 2.1).powi(2)).sqrt();
            let moon = ((10.2 - d_outer).clamp(0.0, 1.0) * (d_inner - 7.8).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            if moon > 0.0 {
                r = r * (1.0 - moon) + 255.0 * moon;
                g = g * (1.0 - moon) + 236.0 * moon;
                b = b * (1.0 - moon) + 244.0 * moon;
            }
            let a = (bg * 255.0).round().clamp(0.0, 255.0) as u32;
            let pr = (r * bg).round().clamp(0.0, 255.0) as u32;
            let pg = (g * bg).round().clamp(0.0, 255.0) as u32;
            let pb = (b * bg).round().clamp(0.0, 255.0) as u32;
            pixels[(y * size + x) as usize] = (a << 24) | (pr << 16) | (pg << 8) | pb;
        }
    }
    let mask_bytes = vec![0u8; ((size + 15) / 16 * 2 * size) as usize];
    let hbm_mask = unsafe { CreateBitmap(size, size, 1, 1, Some(mask_bytes.as_ptr() as *const c_void)) };
    let ii = ICONINFO {
        fIcon: true.into(),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: hbm_mask,
        hbmColor: hbm_color,
    };
    let hicon = unsafe { CreateIconIndirect(&ii).unwrap_or_default() };
    unsafe {
        let _ = DeleteObject(HGDIOBJ(hbm_color.0));
        if !hbm_mask.0.is_null() {
            let _ = DeleteObject(HGDIOBJ(hbm_mask.0));
        }
    }
    hicon
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = lparam.0 as *const CREATESTRUCTW;
        if !cs.is_null() {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*cs).lpCreateParams as isize);
        }
        return LRESULT(1);
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut TrayState;
    if !ptr.is_null() {
        let st = &*ptr;
        if st.taskbar_created_msg != 0 && msg == st.taskbar_created_msg {
            st.add_icon(hwnd);
            return LRESULT(0);
        }
        match msg {
            WM_TRAY_CALLBACK => {
                let ev = (lparam.0 & 0xFFFF) as u32;
                match ev {
                    WM_RBUTTONUP => st.show_context_menu(hwnd),
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                        st.open_sibling("daimon-settings.exe", "", false);
                    }
                    _ => {}
                }
                return LRESULT(0);
            }
            WM_COMMAND => {
                let id = wparam.0 & 0xFFFF;
                st.handle_command(hwnd, id);
                return LRESULT(0);
            }
            WM_TRAY_QUIT => {
                st.delete_icon(hwnd);
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            WM_DESTROY => {
                st.delete_icon(hwnd);
                PostQuitMessage(0);
                return LRESULT(0);
            }
            _ => {}
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Owns the daemon system tray icon thread and removes the icon cleanly on drop.
pub struct TrayIcon {
    hwnd_raw: isize,
    thread: Option<JoinHandle<()>>,
}

impl TrayIcon {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        data_dir: PathBuf,
        pipe_name: String,
        engine: Arc<Engine>,
        aux_provider: Arc<AuxProvider>,
        ui_handle: Option<CandidateUiHandle>,
        config_generation: Arc<AtomicU64>,
        stop_flag: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Result<isize, String>>(1);
        let thread = thread::Builder::new()
            .name("daimon-tray".to_owned())
            .spawn(move || {
                let hinstance = match unsafe { GetModuleHandleW(None) } {
                    Ok(h) => h,
                    Err(e) => {
                        let _ = tx.send(Err(format!("GetModuleHandleW failed: {e}")));
                        return;
                    }
                };
                let wc = WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(tray_wnd_proc),
                    hInstance: hinstance.into(),
                    lpszClassName: TRAY_CLASS,
                    ..Default::default()
                };
                unsafe {
                    let _ = RegisterClassExW(&wc);
                }
                let taskbar_created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
                let hicon = create_tray_icon();
                let mut state = Box::new(TrayState {
                    data_dir,
                    pipe_name,
                    engine,
                    aux_provider,
                    ui_handle,
                    config_generation,
                    stop_flag,
                    taskbar_created_msg,
                    hicon,
                });
                let hwnd = unsafe {
                    CreateWindowExW(
                        WINDOW_EX_STYLE(0),
                        TRAY_CLASS,
                        w!("Daimon Tray"),
                        WS_POPUP,
                        0,
                        0,
                        0,
                        0,
                        HWND::default(),
                        HMENU::default(),
                        hinstance,
                        Some((&mut *state as *mut TrayState) as *mut c_void),
                    )
                };
                let hwnd = match hwnd {
                    Ok(h) => h,
                    Err(e) => {
                        unsafe {
                            if !state.hicon.0.is_null() {
                                let _ = DestroyIcon(state.hicon);
                            }
                        }
                        let _ = tx.send(Err(format!("CreateWindowExW(tray) failed: {e}")));
                        return;
                    }
                };
                state.add_icon(hwnd);
                let _ = tx.send(Ok(hwnd.0 as isize));

                let mut msg = MSG::default();
                unsafe {
                    while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    if !state.hicon.0.is_null() {
                        let _ = DestroyIcon(state.hicon);
                    }
                }
                drop(state);
            })
            .map_err(|e| format!("failed to spawn tray thread: {e}"))?;

        let hwnd_raw = rx
            .recv()
            .map_err(|_| "tray thread terminated before init".to_owned())??;
        let _ = NIM_MODIFY;
        Ok(Self {
            hwnd_raw,
            thread: Some(thread),
        })
    }

    pub fn shutdown(&mut self) {
        if self.hwnd_raw != 0 {
            let hwnd = HWND(self.hwnd_raw as *mut c_void);
            unsafe {
                let _ = PostMessageW(hwnd, WM_TRAY_QUIT, WPARAM(0), LPARAM(0));
            }
            self.hwnd_raw = 0;
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[allow(dead_code)]
fn _keep_path(_: &Path) {}
