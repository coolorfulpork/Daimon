// SPDX-License-Identifier: Apache-2.0
//! Native Windows System Tray icon and frameless Windows 11 Acrylic frosted
//! glass popover menu for `daimon-daemon`.
//!
//! Uses `DWMSBT_TRANSIENTWINDOW` (with Win10 `SetWindowCompositionAttribute`
//! fallback), `DWMWCP_ROUND`, and a fully transparent Direct2D clear pass so
//! genuine OS-composited backdrop blur shines through the translucent Control
//! Center-matched glass surface. Zero WebView2, zero polling (`GetMessageW`).
//! The popover window is created strictly on right-click and destroyed on
//! dismiss so idle resident memory and CPU remain unchanged.

use crate::aux_provider::{AuxConfig, AuxProvider};
use crate::candidate_ui::{CandidateAppearance, CandidateUiHandle};
use crate::config::DaemonConfig;
use crate::pipe_server::DaemonMetrics;
use daimon_engine::{Engine, PinyinScheme};
use daimon_ipc::protocol::InputMode;
use std::ffi::c_void;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Instant;
use windows::core::{s, w, HSTRING, Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
    D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1Geometry, ID2D1HwndRenderTarget,
    ID2D1LinearGradientBrush, ID2D1RadialGradientBrush, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_OPTIONS,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_GAMMA_2_2,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_MEDIUM,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_METRICS,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMSBT_TRANSIENTWINDOW,
    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DWM_SYSTEMBACKDROP_TYPE, DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, MonitorFromPoint, MONITORINFO,
    MONITOR_DEFAULTTOPRIMARY, PAINTSTRUCT,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_NONE, OPEN_EXISTING,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::{
    CreateProcessW, CREATE_NO_WINDOW, PROCESS_INFORMATION, STARTUPINFOW,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::{
    GetDpiForMonitor, GetDpiForWindow, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, FindWindowW,
    GetCursorPos, GetMessageW, GetWindowLongPtrW, GetWindowRect, KillTimer, LoadCursorW,
    LoadImageW, PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW,
    SetCursor, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    TranslateMessage, CREATESTRUCTW, GWLP_USERDATA, HICON, HMENU, HWND_TOPMOST, IDC_ARROW,
    IDC_HAND, IMAGE_ICON, LR_DEFAULTCOLOR, MSG, SM_CXSMICON, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_SHOWWINDOW, SW_SHOW, SW_SHOWNOACTIVATE, WA_INACTIVE, WINDOW_EX_STYLE, WM_ACTIVATE,
    WM_APP, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_KILLFOCUS,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCREATE, WM_PAINT,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const WM_MOUSEACTIVATE_MSG: u32 = 0x0021;
const MA_NOACTIVATE_VAL: isize = 3;

const TRAY_CLASS: PCWSTR = w!("DaimonImeTrayHostV1");
const MENU_CLASS: PCWSTR = w!("DaimonImeTrayGlassMenuV2");
const FLOAT_CLASS: PCWSTR = w!("DaimonImeFloatBarV1");
const WM_TRAY_CALLBACK: u32 = WM_APP + 40;
const WM_TRAY_QUIT: u32 = WM_APP + 41;
const WM_TRAY_SYNC_STATE: u32 = WM_APP + 42;
const WM_TRAY_GAME_SUPPRESS: u32 = WM_APP + 43;
const WM_TRAY_SET_MODE: u32 = WM_APP + 44;
const TIMER_MENU_ANIM: usize = 7;
const TRAY_ICON_ID: u32 = 1;

const MENU_W_DIP: f32 = 266.0;
const MENU_H_DIP: f32 = 444.0;
const MENU_RADIUS_DIP: f32 = 8.0;
const MENU_ANIM_MS: f32 = 155.0;
const MENU_SLIDE_DIP: f32 = 8.0;

const FLOAT_W_DIP: f32 = 34.0;
const FLOAT_H_DIP: f32 = 34.0;
const FLOAT_RADIUS_DIP: f32 = 8.0;
const FLOAT_POS_FILE: &str = "float_pos.ini";

const ID_OPEN_SETTINGS: usize = 1001;
const ID_TOGGLE_OFFLINE: usize = 1002;
const ID_SYNC_DICT: usize = 1003;
const ID_EXIT: usize = 1004;
const ID_TOGGLE_CN_PUNCT: usize = 1005;
const ID_CYCLE_FONT: usize = 1006;
const ID_TOGGLE_FLOAT_BAR: usize = 1007;
const ID_TOGGLE_MODE: usize = 1008;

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

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

const fn fade(c: D2D1_COLOR_F, alpha_mul: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c.r,
        g: c.g,
        b: c.b,
        a: c.a * alpha_mul,
    }
}

#[repr(C)]
struct AccentPolicy {
    accent_state: u32,
    accent_flags: u32,
    gradient_color: u32,
    animation_id: u32,
}

#[repr(C)]
struct WindowCompositionAttribData {
    attrib: u32,
    pv_data: *mut c_void,
    cb_data: usize,
}

unsafe fn try_apply_win10_acrylic(hwnd: HWND, is_light: bool, tint_abgr: u32) {
    let Ok(user32) = GetModuleHandleW(w!("user32.dll")) else {
        return;
    };
    let Some(proc) = GetProcAddress(user32, s!("SetWindowCompositionAttribute")) else {
        return;
    };
    type FnSetWca = unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> i32;
    let set_wca: FnSetWca = std::mem::transmute(proc);
    let _ = is_light;
    let mut policy = AccentPolicy {
        // ACCENT_ENABLE_ACRYLICBLURBEHIND = 4
        accent_state: 4,
        accent_flags: 2,
        gradient_color: tint_abgr,
        animation_id: 0,
    };
    let mut data = WindowCompositionAttribData {
        attrib: 19, // WCA_ACCENT_POLICY
        pv_data: &mut policy as *mut _ as *mut c_void,
        cb_data: size_of::<AccentPolicy>(),
    };
    let _ = set_wca(hwnd, &mut data);
}

fn apply_acrylic_backdrop(hwnd: HWND, is_light: bool, win10_tint_abgr: u32) {
    let margins = MARGINS {
        cxLeftWidth: -1,
        cxRightWidth: -1,
        cyTopHeight: -1,
        cyBottomHeight: -1,
    };
    let corner: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
    let dark: i32 = if is_light { 0 } else { 1 };
    let backdrop: DWM_SYSTEMBACKDROP_TYPE = DWMSBT_TRANSIENTWINDOW;
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const c_void,
            size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const c_void,
            size_of::<i32>() as u32,
        );
        let ok = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop as *const _ as *const c_void,
            size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
        )
        .is_ok();
        if !ok {
            try_apply_win10_acrylic(hwnd, is_light, win10_tint_abgr);
        }
    }
}

fn read_ui_lang_is_en(data_dir: &Path) -> bool {
    let Ok(raw) = std::fs::read_to_string(data_dir.join("panel_ui.ini")) else {
        return false;
    };
    for line in raw.lines() {
        if let Some((k, v)) = line.split_once('=') {
            if k.trim() == "ui_lang" {
                return v.trim().eq_ignore_ascii_case("en");
            }
        }
    }
    false
}

#[derive(Clone, Copy)]
struct MenuPalette {
    is_light: bool,
    win10_tint_abgr: u32,
    tint_top: D2D1_COLOR_F,
    tint_bot: D2D1_COLOR_F,
    sheen: D2D1_COLOR_F,
    rim_outer: D2D1_COLOR_F,
    rim_inner: D2D1_COLOR_F,
    crown_spec: D2D1_COLOR_F,
    hair: D2D1_COLOR_F,
    ink: D2D1_COLOR_F,
    ink2: D2D1_COLOR_F,
    ink3: D2D1_COLOR_F,
    accent: D2D1_COLOR_F,
    btn_top: D2D1_COLOR_F,
    btn_bot: D2D1_COLOR_F,
    btn_rim: D2D1_COLOR_F,
    btn_text: D2D1_COLOR_F,
    accent_soft: D2D1_COLOR_F,
    track_bg: D2D1_COLOR_F,
    track_border: D2D1_COLOR_F,
    pill_top: D2D1_COLOR_F,
    pill_bot: D2D1_COLOR_F,
    pill_rim: D2D1_COLOR_F,
    hover_pool: D2D1_COLOR_F,
    danger: D2D1_COLOR_F,
    danger_top: D2D1_COLOR_F,
    danger_bot: D2D1_COLOR_F,
    success: D2D1_COLOR_F,
    success_bg: D2D1_COLOR_F,
    mark_hi: D2D1_COLOR_F,
    mark_lo: D2D1_COLOR_F,
}

fn menu_palette(theme: &str, opacity: u8) -> MenuPalette {
    // Keep alpha in a translucent frosted range so Win11 Acrylic blur clearly shows through.
    let norm = ((opacity.clamp(55, 95) as f32) - 55.0) / 40.0;
    let dark_top_a = 0.56 + norm * 0.14;
    let dark_bot_a = 0.64 + norm * 0.14;
    let light_top_a = 0.60 + norm * 0.14;
    let light_bot_a = 0.68 + norm * 0.14;

    match theme.trim() {
        "amethyst_night" | "lunar_frost" => MenuPalette {
            is_light: false,
            win10_tint_abgr: 0xAA_18_12_2E,
            tint_top: rgba(0x18, 0x12, 0x2E, dark_top_a),
            tint_bot: rgba(0x08, 0x06, 0x12, dark_bot_a),
            sheen: rgba(0xEE, 0xE4, 0xFF, 0.065),
            rim_outer: rgba(0xB8, 0x9A, 0xFF, 0.40),
            rim_inner: rgba(0xFF, 0xFF, 0xFF, 0.16),
            crown_spec: rgba(0xF6, 0xF0, 0xFF, 0.62),
            hair: rgba(0xE2, 0xD2, 0xFF, 0.12),
            ink: rgba(0xF7, 0xF3, 0xFF, 1.0),
            ink2: rgba(0xC2, 0xB6, 0xDA, 1.0),
            ink3: rgba(0x90, 0x82, 0xAE, 1.0),
            accent: rgba(0xB0, 0x84, 0xFF, 1.0),
            btn_top: rgba(0xB8, 0x8C, 0xFF, 0.90),
            btn_bot: rgba(0x6C, 0x3E, 0xCE, 0.92),
            btn_rim: rgba(0xEC, 0xE0, 0xFF, 0.52),
            btn_text: rgba(0xFF, 0xFD, 0xFF, 1.0),
            accent_soft: rgba(0x9E, 0x70, 0xFF, 0.24),
            track_bg: rgba(0x06, 0x04, 0x0C, 0.38),
            track_border: rgba(0xD8, 0xC6, 0xFF, 0.14),
            pill_top: rgba(0xE8, 0xDC, 0xFF, 0.24),
            pill_bot: rgba(0x96, 0x6E, 0xE8, 0.18),
            pill_rim: rgba(0xE6, 0xDA, 0xFF, 0.42),
            hover_pool: rgba(0xB8, 0x92, 0xFF, 0.16),
            danger: rgba(0xFF, 0x72, 0x86, 1.0),
            danger_top: rgba(0xB8, 0x1E, 0x34, 0.50),
            danger_bot: rgba(0x6E, 0x0B, 0x1A, 0.56),
            success: rgba(0x3E, 0xDC, 0x8E, 1.0),
            success_bg: rgba(0x28, 0xB8, 0x72, 0.18),
            mark_hi: rgba(0xEE, 0xE4, 0xFF, 1.0),
            mark_lo: rgba(0xA6, 0x76, 0xFF, 1.0),
        },
        "ivory_gold" | "aurelia_gold" => MenuPalette {
            is_light: true,
            win10_tint_abgr: 0xBC_EC_F4_FA,
            tint_top: rgba(0xFF, 0xFD, 0xF8, light_top_a),
            tint_bot: rgba(0xEE, 0xE6, 0xD8, light_bot_a),
            sheen: rgba(0xFF, 0xFF, 0xFF, 0.28),
            rim_outer: rgba(0xB8, 0x8C, 0x42, 0.46),
            rim_inner: rgba(0xFF, 0xFF, 0xFF, 0.80),
            crown_spec: rgba(0xFF, 0xFF, 0xFF, 0.94),
            hair: rgba(0x3A, 0x2A, 0x1C, 0.12),
            ink: rgba(0x1E, 0x17, 0x19, 1.0),
            ink2: rgba(0x4E, 0x42, 0x42, 1.0),
            ink3: rgba(0x74, 0x66, 0x5E, 1.0),
            accent: rgba(0xB0, 0x18, 0x2C, 1.0),
            btn_top: rgba(0xCC, 0x22, 0x38, 0.92),
            btn_bot: rgba(0x7E, 0x0A, 0x1A, 0.94),
            btn_rim: rgba(0xFF, 0xDE, 0xE2, 0.52),
            btn_text: rgba(0xFF, 0xF9, 0xF6, 1.0),
            accent_soft: rgba(0xB0, 0x18, 0x2C, 0.13),
            track_bg: rgba(0x3C, 0x2D, 0x1F, 0.08),
            track_border: rgba(0x6E, 0x52, 0x30, 0.16),
            pill_top: rgba(0xFF, 0xFF, 0xFF, 0.86),
            pill_bot: rgba(0xF0, 0xE6, 0xD6, 0.72),
            pill_rim: rgba(0x8C, 0x66, 0x34, 0.42),
            hover_pool: rgba(0xB4, 0x82, 0x3C, 0.16),
            danger: rgba(0xAC, 0x1A, 0x2C, 1.0),
            danger_top: rgba(0xC8, 0x24, 0x38, 0.24),
            danger_bot: rgba(0x96, 0x14, 0x24, 0.28),
            success: rgba(0x16, 0x82, 0x48, 1.0),
            success_bg: rgba(0x18, 0x8C, 0x4C, 0.13),
            mark_hi: rgba(0xB8, 0x1C, 0x30, 1.0),
            mark_lo: rgba(0x6C, 0x48, 0x1E, 1.0),
        },
        // Deepened CrimsonObsidian ("绯黑·血月"): deeper obsidian + arterial blood-crimson
        _ => MenuPalette {
            is_light: false,
            win10_tint_abgr: 0xB2_0B_07_0A,
            tint_top: rgba(0x13, 0x09, 0x0E, dark_top_a),
            tint_bot: rgba(0x05, 0x03, 0x06, dark_bot_a),
            sheen: rgba(0xFF, 0xDC, 0xE2, 0.055),
            rim_outer: rgba(0xE8, 0x4C, 0x62, 0.38),
            rim_inner: rgba(0xFF, 0xE4, 0xE8, 0.16),
            crown_spec: rgba(0xFF, 0xEC, 0xEE, 0.56),
            hair: rgba(0xFF, 0xC8, 0xD0, 0.11),
            ink: rgba(0xFA, 0xF1, 0xF2, 1.0),
            ink2: rgba(0xC4, 0xB2, 0xB6, 1.0),
            ink3: rgba(0x92, 0x7E, 0x82, 1.0),
            accent: rgba(0xC6, 0x12, 0x26, 1.0),
            btn_top: rgba(0xD4, 0x19, 0x2E, 0.92),
            btn_bot: rgba(0x78, 0x06, 0x14, 0.94),
            btn_rim: rgba(0xFF, 0xCC, 0xD4, 0.44),
            btn_text: rgba(0xFF, 0xF7, 0xF8, 1.0),
            accent_soft: rgba(0xC6, 0x12, 0x26, 0.24),
            track_bg: rgba(0x04, 0x02, 0x04, 0.44),
            track_border: rgba(0xFF, 0xC8, 0xD0, 0.13),
            pill_top: rgba(0xD4, 0x19, 0x2E, 0.34),
            pill_bot: rgba(0x6C, 0x08, 0x16, 0.28),
            pill_rim: rgba(0xE8, 0x3C, 0x52, 0.50),
            hover_pool: rgba(0xD4, 0x19, 0x2E, 0.18),
            danger: rgba(0xFF, 0x5A, 0x6C, 1.0),
            danger_top: rgba(0xC6, 0x12, 0x26, 0.42),
            danger_bot: rgba(0x6E, 0x06, 0x12, 0.50),
            success: rgba(0x32, 0xD4, 0x78, 1.0),
            success_bg: rgba(0x22, 0xB8, 0x64, 0.16),
            mark_hi: rgba(0xFA, 0xE6, 0xE8, 1.0),
            mark_lo: rgba(0xD8, 0x10, 0x26, 1.0),
        },
    }
}

#[derive(Clone, Copy)]
struct RectF {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl RectF {
    fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
    fn rr(self, rad: f32) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: self.x,
                top: self.y,
                right: self.x + self.w,
                bottom: self.y + self.h,
            },
            radiusX: rad,
            radiusY: rad,
        }
    }
    fn inset(self, d: f32) -> Self {
        Self {
            x: self.x + d,
            y: self.y + d,
            w: (self.w - d * 2.0).max(0.0),
            h: (self.h - d * 2.0).max(0.0),
        }
    }
}

struct HitItem {
    id: usize,
    rect: RectF,
}

struct TrayMenuState {
    host_hwnd: HWND,
    cached_cfg: DaemonConfig,
    cached_en: bool,
    demo_mode: bool,
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    fmt_title: IDWriteTextFormat,
    fmt_body: IDWriteTextFormat,
    fmt_body_b: IDWriteTextFormat,
    fmt_sm: IDWriteTextFormat,
    fmt_xs: IDWriteTextFormat,
    rt: Option<ID2D1HwndRenderTarget>,
    dpi: f32,
    win_w_px: i32,
    win_h_px: i32,
    anchor_x: i32,
    base_y: i32,
    born_at: Instant,
    anim_progress: f32,
    anim_done: bool,
    hover_id: Option<usize>,
    mouse_dip: Option<(f32, f32)>,
    last_is_light: Option<bool>,
    hits: Vec<HitItem>,
}

impl TrayMenuState {
    fn ensure_rt(&mut self, hwnd: HWND) -> Option<ID2D1HwndRenderTarget> {
        if let Some(ref rt) = self.rt {
            return Some(rt.clone());
        }
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: self.dpi,
            dpiY: self.dpi,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let hp = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U {
                width: self.win_w_px.max(1) as u32,
                height: self.win_h_px.max(1) as u32,
            },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        let rt = unsafe { self.d2d.CreateHwndRenderTarget(&props, &hp).ok()? };
        unsafe {
            rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        }
        self.rt = Some(rt.clone());
        Some(rt)
    }

    fn make_vgrad(
        rt: &ID2D1HwndRenderTarget,
        y0: f32,
        y1: f32,
        top: D2D1_COLOR_F,
        bot: D2D1_COLOR_F,
    ) -> Option<ID2D1LinearGradientBrush> {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: top },
            D2D1_GRADIENT_STOP { position: 1.0, color: bot },
        ];
        unsafe {
            let col = rt
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                .ok()?;
            rt.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: 0.0, y: y0 },
                    endPoint: D2D_POINT_2F { x: 0.0, y: y1 },
                },
                None,
                &col,
            )
            .ok()
        }
    }

    fn make_radial(
        rt: &ID2D1HwndRenderTarget,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        center: D2D1_COLOR_F,
        edge: D2D1_COLOR_F,
    ) -> Option<ID2D1RadialGradientBrush> {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: center },
            D2D1_GRADIENT_STOP { position: 1.0, color: edge },
        ];
        unsafe {
            let col = rt
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                .ok()?;
            rt.CreateRadialGradientBrush(
                &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: D2D_POINT_2F { x: cx, y: cy },
                    gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                    radiusX: rx,
                    radiusY: ry,
                },
                None,
                &col,
            )
            .ok()
        }
    }

    fn draw_text_l(
        &self,
        rt: &ID2D1HwndRenderTarget,
        fmt: &IDWriteTextFormat,
        text: &str,
        x: f32,
        y: f32,
        w: f32,
        col: D2D1_COLOR_F,
    ) {
        let wide: Vec<u16> = HSTRING::from(text).as_wide().to_vec();
        unsafe {
            if let (Ok(layout), Ok(br)) = (
                self.dwrite.CreateTextLayout(&wide, fmt, w.max(8.0), 28.0),
                rt.CreateSolidColorBrush(&col, None),
            ) {
                rt.DrawTextLayout(
                    D2D_POINT_2F { x, y },
                    &layout,
                    &br,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }
        }
    }

    fn draw_text_c(
        &self,
        rt: &ID2D1HwndRenderTarget,
        fmt: &IDWriteTextFormat,
        text: &str,
        r: RectF,
        col: D2D1_COLOR_F,
    ) {
        let wide: Vec<u16> = HSTRING::from(text).as_wide().to_vec();
        unsafe {
            if let (Ok(layout), Ok(br)) = (
                self.dwrite
                    .CreateTextLayout(&wide, fmt, r.w.max(8.0), r.h.max(8.0)),
                rt.CreateSolidColorBrush(&col, None),
            ) {
                let mut m = DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut m).is_ok() {
                    let x = r.x + (r.w - m.widthIncludingTrailingWhitespace) * 0.5;
                    let y = r.y + (r.h - m.height) * 0.5 - 0.5;
                    rt.DrawTextLayout(
                        D2D_POINT_2F { x, y },
                        &layout,
                        &br,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                }
            }
        }
    }

    fn draw_crescent_mark(
        &self,
        rt: &ID2D1HwndRenderTarget,
        cx: f32,
        cy: f32,
        radius: f32,
        pal: &MenuPalette,
        a: f32,
    ) {
        unsafe {
            // Subtle halo disc behind the emblem
            if let Some(glow) = Self::make_radial(
                rt,
                cx,
                cy,
                radius * 1.9,
                radius * 1.9,
                fade(pal.mark_lo, 0.28 * a),
                fade(pal.mark_lo, 0.0),
            ) {
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cx, y: cy },
                        radiusX: radius * 1.9,
                        radiusY: radius * 1.9,
                    },
                    &glow,
                );
            }
            // Outer ring
            if let Ok(ring_br) = rt.CreateSolidColorBrush(&fade(pal.rim_outer, 0.72 * a), None) {
                rt.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cx, y: cy },
                        radiusX: radius * 1.25,
                        radiusY: radius * 1.25,
                    },
                    &ring_br,
                    0.9,
                    None,
                );
            }
            // Crescent silhouette via combined path geometry
            if let (Ok(outer), Ok(inner), Ok(crescent)) = (
                self.d2d.CreateEllipseGeometry(&D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx - 0.5, y: cy },
                    radiusX: radius,
                    radiusY: radius,
                }),
                self.d2d.CreateEllipseGeometry(&D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: cx + radius * 0.42,
                        y: cy - radius * 0.14,
                    },
                    radiusX: radius * 0.80,
                    radiusY: radius * 0.82,
                }),
                self.d2d.CreatePathGeometry(),
            ) {
                if let Ok(sink) = crescent.Open() {
                    if outer
                        .CombineWithGeometry(
                            &inner,
                            windows::Win32::Graphics::Direct2D::D2D1_COMBINE_MODE_EXCLUDE,
                            None,
                            0.1,
                            &sink,
                        )
                        .is_ok()
                        && sink.Close().is_ok()
                    {
                        if let Some(bg) = Self::make_vgrad(
                            rt,
                            cy - radius,
                            cy + radius,
                            fade(pal.mark_hi, a),
                            fade(pal.mark_lo, a),
                        ) {
                            rt.FillGeometry(&crescent, &bg, None);
                        }
                    }
                }
            }
        }
    }

    fn draw_liquid_pill(
        &self,
        rt: &ID2D1HwndRenderTarget,
        r: RectF,
        rad: f32,
        top: D2D1_COLOR_F,
        bot: D2D1_COLOR_F,
        rim: D2D1_COLOR_F,
        spec_alpha: f32,
        a: f32,
    ) {
        unsafe {
            if let Some(grad) = Self::make_vgrad(rt, r.y, r.y + r.h, fade(top, a), fade(bot, a)) {
                rt.FillRoundedRectangle(&r.rr(rad), &grad);
            }
            // Top crown specular highlight arc (subtle smoked crystal sheen)
            let spec = RectF {
                x: r.x + 2.5,
                y: r.y + 1.0,
                w: (r.w - 5.0).max(0.0),
                h: (r.h * 0.36).max(2.0),
            };
            if let Some(sgrad) = Self::make_vgrad(
                rt,
                spec.y,
                spec.y + spec.h,
                rgba(0xFF, 0xFF, 0xFF, spec_alpha * 0.52 * a),
                rgba(0xFF, 0xFF, 0xFF, 0.0),
            ) {
                rt.FillRoundedRectangle(&spec.rr((rad - 1.5).max(2.0)), &sgrad);
            }
            if let Ok(rb) = rt.CreateSolidColorBrush(&fade(rim, a), None) {
                rt.DrawRoundedRectangle(&r.inset(0.5).rr((rad - 0.5).max(1.5)), &rb, 0.9, None);
            }
        }
    }

    fn draw_switch(
        &self,
        rt: &ID2D1HwndRenderTarget,
        sw: RectF,
        on: bool,
        pal: &MenuPalette,
        a: f32,
    ) {
        unsafe {
            if on {
                if let Some(sg) = Self::make_vgrad(
                    rt,
                    sw.y,
                    sw.y + sw.h,
                    fade(pal.btn_top, a),
                    fade(pal.btn_bot, a),
                ) {
                    rt.FillRoundedRectangle(&sw.rr(sw.h * 0.5), &sg);
                }
                if let Ok(rb) = rt.CreateSolidColorBrush(&fade(pal.btn_rim, 0.85 * a), None) {
                    rt.DrawRoundedRectangle(&sw.inset(0.4).rr(sw.h * 0.5), &rb, 0.8, None);
                }
            } else {
                if let Ok(tb) = rt.CreateSolidColorBrush(&fade(pal.track_bg, a), None) {
                    rt.FillRoundedRectangle(&sw.rr(sw.h * 0.5), &tb);
                }
                if let Ok(rb) = rt.CreateSolidColorBrush(&fade(pal.track_border, a), None) {
                    rt.DrawRoundedRectangle(&sw.inset(0.4).rr(sw.h * 0.5), &rb, 0.85, None);
                }
            }
            let kd = sw.h - 4.5;
            let kx = if on { sw.x + sw.w - kd - 2.25 } else { sw.x + 2.25 };
            let knob = RectF {
                x: kx,
                y: sw.y + 2.25,
                w: kd,
                h: kd,
            };
            let k_top = rgba(0xFF, 0xFF, 0xFF, if pal.is_light { 1.0 } else { 0.96 });
            let k_bot = rgba(0xE8, 0xE2, 0xEA, if pal.is_light { 0.96 } else { 0.88 });
            if let Some(kg) = Self::make_vgrad(rt, knob.y, knob.y + knob.h, fade(k_top, a), fade(k_bot, a)) {
                rt.FillRoundedRectangle(&knob.rr(kd * 0.5), &kg);
            }
        }
    }

    fn paint(&mut self, hwnd: HWND) {
        let cfg = self.cached_cfg.clone();
        let en = self.cached_en;
        let eff_theme = crate::candidate_ui::resolve_effective_theme(&cfg.theme, cfg.follow_system_theme);
        let pal = menu_palette(&eff_theme, cfg.glass_opacity);
        if self.last_is_light != Some(pal.is_light) {
            apply_acrylic_backdrop(hwnd, pal.is_light, pal.win10_tint_abgr);
            self.last_is_light = Some(pal.is_light);
        }
        let a = if self.demo_mode {
            1.0
        } else {
            self.anim_progress.clamp(0.08, 1.0)
        };
        let Some(rt) = self.ensure_rt(hwnd) else {
            return;
        };
        let w = MENU_W_DIP;
        let h = MENU_H_DIP;
        self.hits.clear();

        let fill_rr = |rt: &ID2D1HwndRenderTarget, r: RectF, rad: f32, c: D2D1_COLOR_F| unsafe {
            if let Ok(br) = rt.CreateSolidColorBrush(&fade(c, a), None) {
                rt.FillRoundedRectangle(&r.rr(rad), &br);
            }
        };
        let stroke_rr =
            |rt: &ID2D1HwndRenderTarget, r: RectF, rad: f32, c: D2D1_COLOR_F, th: f32| unsafe {
                if let Ok(br) = rt.CreateSolidColorBrush(&fade(c, a), None) {
                    rt.DrawRoundedRectangle(&r.rr(rad), &br, th, None);
                }
            };
        let draw_hair = |y: f32| unsafe {
            if let Ok(hb) = rt.CreateSolidColorBrush(&fade(pal.hair, a), None) {
                rt.DrawLine(
                    D2D_POINT_2F { x: 14.0, y },
                    D2D_POINT_2F { x: w - 14.0, y },
                    &hb,
                    0.8,
                    None,
                );
            }
        };

        unsafe {
            rt.BeginDraw();
            // Clear to fully transparent so Win11 Acrylic / Win10 blur shows right through.
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            let full = RectF {
                x: 0.0,
                y: 0.0,
                w,
                h,
            };
            let outer = RectF {
                x: 0.5,
                y: 0.5,
                w: w - 1.0,
                h: h - 1.0,
            };
            // Fill full client rect so Windows 11 DWMWCP_ROUND clips clean 8px corners with zero dark corner wedges.
            if let Some(bg) = Self::make_vgrad(&rt, 0.0, h, fade(pal.tint_top, a), fade(pal.tint_bot, a)) {
                rt.FillRectangle(
                    &D2D_RECT_F {
                        left: full.x,
                        top: full.y,
                        right: full.x + full.w,
                        bottom: full.y + full.h,
                    },
                    &bg,
                );
            }

            // Soft cursor-tracking radial light pool over the glass body
            if let Some((mx, my)) = self.mouse_dip {
                if let Some(pool) = Self::make_radial(
                    &rt,
                    mx,
                    my,
                    120.0,
                    120.0,
                    fade(pal.hover_pool, a),
                    rgba(0, 0, 0, 0.0),
                ) {
                    rt.FillRectangle(
                        &D2D_RECT_F {
                            left: full.x,
                            top: full.y,
                            right: full.x + full.w,
                            bottom: full.y + full.h,
                        },
                        &pool,
                    );
                }
            }

            // Soft feathered liquid-glass top crown mist (zero hard diagonal cut edges)
            let sheen_h = 52.0_f32.min(h * 0.22);
            let top_a = if pal.is_light { 0.42 } else { 0.55 };
            if let Some(mist) = Self::make_vgrad(
                &rt,
                0.0,
                sheen_h,
                fade(pal.sheen, a * top_a),
                D2D1_COLOR_F {
                    r: pal.sheen.r,
                    g: pal.sheen.g,
                    b: pal.sheen.b,
                    a: 0.0,
                },
            ) {
                if let Ok(clip) = self.d2d.CreateRoundedRectangleGeometry(&full.rr(MENU_RADIUS_DIP)) {
                    let params = D2D1_LAYER_PARAMETERS {
                        contentBounds: D2D_RECT_F {
                            left: 0.0,
                            top: 0.0,
                            right: w,
                            bottom: sheen_h,
                        },
                        geometricMask: std::mem::ManuallyDrop::new(clip.cast::<ID2D1Geometry>().ok()),
                        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        maskTransform: windows::Foundation::Numerics::Matrix3x2::identity(),
                        opacity: 1.0,
                        opacityBrush: std::mem::ManuallyDrop::new(None),
                        layerOptions: D2D1_LAYER_OPTIONS_NONE,
                    };
                    if let Ok(layer) = rt.CreateLayer(None) {
                        rt.PushLayer(&params, &layer);
                        rt.FillRectangle(
                            &D2D_RECT_F {
                                left: 0.0,
                                top: 0.0,
                                right: w,
                                bottom: sheen_h,
                            },
                            &mist,
                        );
                        rt.PopLayer();
                    }
                    let _ = std::mem::ManuallyDrop::into_inner(params.geometricMask);
                    let _ = std::mem::ManuallyDrop::into_inner(params.opacityBrush);
                }
            }

            // Top crown specular highlight (feathered 3-stop gradient) & dual-bevel rim
            let spec_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: fade(pal.crown_spec, 0.0),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.5,
                    color: fade(pal.crown_spec, a * 0.72),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: fade(pal.crown_spec, 0.0),
                },
            ];
            if let Ok(sc) = rt.CreateGradientStopCollection(&spec_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: 14.0, y: 1.1 },
                    endPoint: D2D_POINT_2F { x: w - 14.0, y: 1.1 },
                };
                if let Ok(hi) = rt.CreateLinearGradientBrush(&props, None, &sc) {
                    rt.DrawLine(
                        D2D_POINT_2F { x: 14.0, y: 1.1 },
                        D2D_POINT_2F { x: w - 14.0, y: 1.1 },
                        &hi,
                        1.0,
                        None,
                    );
                }
            }
            stroke_rr(&rt, outer.inset(1.0), MENU_RADIUS_DIP - 1.0, pal.rim_inner, 0.8);
            stroke_rr(&rt, outer, MENU_RADIUS_DIP, pal.rim_outer, 1.0);

            // Header: crescent emblem + spaced DAIMON + status capsule
            self.draw_crescent_mark(&rt, 24.0, 26.0, 8.0, &pal, a);
            self.draw_text_l(
                &rt,
                &self.fmt_title,
                "D A I M O N",
                40.0,
                16.0,
                148.0,
                fade(pal.ink, a),
            );
            let status_r = RectF {
                x: w - 62.0,
                y: 16.0,
                w: 48.0,
                h: 20.0,
            };
            fill_rr(&rt, status_r, 10.0, pal.success_bg);
            if let Ok(dot) = rt.CreateSolidColorBrush(&fade(pal.success, a), None) {
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: status_r.x + 9.0,
                            y: status_r.y + 10.0,
                        },
                        radiusX: 2.8,
                        radiusY: 2.8,
                    },
                    &dot,
                );
            }
            self.draw_text_l(
                &rt,
                &self.fmt_xs,
                if en { "Live" } else { "在线" },
                status_r.x + 16.0,
                status_r.y + 3.5,
                28.0,
                fade(pal.success, a),
            );

            // Primary convex liquid-glass button: Open Settings
            let r_open = RectF {
                x: 12.0,
                y: 48.0,
                w: w - 24.0,
                h: 34.0,
            };
            let hov_open = self.hover_id == Some(ID_OPEN_SETTINGS);
            self.draw_liquid_pill(
                &rt,
                r_open,
                11.0,
                pal.btn_top,
                pal.btn_bot,
                pal.btn_rim,
                if hov_open { 0.42 } else { 0.28 },
                a,
            );
            self.draw_text_c(
                &rt,
                &self.fmt_body_b,
                if en { "Open Control Center" } else { "打开控制中心" },
                r_open,
                fade(pal.btn_text, a),
            );
            self.hits.push(HitItem {
                id: ID_OPEN_SETTINGS,
                rect: r_open,
            });

            draw_hair(92.0);

            // Skin segmented capsule
            self.draw_text_l(
                &rt,
                &self.fmt_xs,
                if en { "THEME" } else { "外观皮肤" },
                14.0,
                99.0,
                120.0,
                fade(pal.ink3, a),
            );
            let skin_track = RectF {
                x: 12.0,
                y: 117.0,
                w: w - 24.0,
                h: 29.0,
            };
            fill_rr(&rt, skin_track, 10.5, pal.track_bg);
            stroke_rr(&rt, skin_track, 10.5, pal.track_border, 0.8);
            let sw3 = (skin_track.w - 6.0) / 3.0;
            let skins = [
                (
                    ID_THEME_CRIMSON,
                    if en { "Blood" } else { "血月" },
                    eff_theme == "crimson_obsidian",
                ),
                (
                    ID_THEME_AMETHYST,
                    if en { "Dusk" } else { "幽月" },
                    matches!(eff_theme.as_str(), "amethyst_night" | "lunar_frost"),
                ),
                (
                    ID_THEME_IVORY,
                    if en { "Ivory" } else { "圣月" },
                    matches!(eff_theme.as_str(), "ivory_gold" | "aurelia_gold"),
                ),
            ];
            for (i, (id, lbl, sel)) in skins.into_iter().enumerate() {
                let pr = RectF {
                    x: skin_track.x + 3.0 + i as f32 * sw3,
                    y: skin_track.y + 3.0,
                    w: sw3,
                    h: skin_track.h - 6.0,
                };
                let hov = self.hover_id == Some(id);
                if sel {
                    self.draw_liquid_pill(
                        &rt,
                        pr,
                        8.0,
                        pal.pill_top,
                        pal.pill_bot,
                        pal.pill_rim,
                        if pal.is_light { 0.50 } else { 0.24 },
                        a,
                    );
                } else if hov {
                    fill_rr(&rt, pr, 8.0, pal.accent_soft);
                }
                self.draw_text_c(
                    &rt,
                    &self.fmt_sm,
                    lbl,
                    pr,
                    fade(if sel { pal.ink } else { pal.ink2 }, a),
                );
                self.hits.push(HitItem { id, rect: pr });
            }

            // Layout segmented capsule
            self.draw_text_l(
                &rt,
                &self.fmt_xs,
                if en { "LAYOUT" } else { "候选排布" },
                14.0,
                154.0,
                120.0,
                fade(pal.ink3, a),
            );
            let lay_track = RectF {
                x: 12.0,
                y: 172.0,
                w: w - 24.0,
                h: 29.0,
            };
            fill_rr(&rt, lay_track, 10.5, pal.track_bg);
            stroke_rr(&rt, lay_track, 10.5, pal.track_border, 0.8);
            let sw2 = (lay_track.w - 6.0) / 2.0;
            for (i, (id, lbl, sel)) in [
                (
                    ID_LAYOUT_HORIZ,
                    if en { "Horizontal" } else { "横向" },
                    cfg.candidate_layout != "vertical",
                ),
                (
                    ID_LAYOUT_VERT,
                    if en { "Vertical" } else { "竖向" },
                    cfg.candidate_layout == "vertical",
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let pr = RectF {
                    x: lay_track.x + 3.0 + i as f32 * sw2,
                    y: lay_track.y + 3.0,
                    w: sw2,
                    h: lay_track.h - 6.0,
                };
                let hov = self.hover_id == Some(id);
                if sel {
                    self.draw_liquid_pill(
                        &rt,
                        pr,
                        8.0,
                        pal.pill_top,
                        pal.pill_bot,
                        pal.pill_rim,
                        if pal.is_light { 0.50 } else { 0.24 },
                        a,
                    );
                } else if hov {
                    fill_rr(&rt, pr, 8.0, pal.accent_soft);
                }
                self.draw_text_c(
                    &rt,
                    &self.fmt_sm,
                    lbl,
                    pr,
                    fade(if sel { pal.ink } else { pal.ink2 }, a),
                );
                self.hits.push(HitItem { id, rect: pr });
            }

            // Input scheme 2-row pill grid
            self.draw_text_l(
                &rt,
                &self.fmt_xs,
                if en { "INPUT SCHEME" } else { "输入方案" },
                14.0,
                209.0,
                140.0,
                fade(pal.ink3, a),
            );
            let gap = 5.0;
            let pw4 = (w - 24.0 - gap * 3.0) / 4.0;
            let schemes = [
                (
                    ID_SCHEME_FULL,
                    if en { "Full" } else { "全拼" },
                    cfg.scheme == PinyinScheme::FullPinyin,
                ),
                (
                    ID_SCHEME_XIAOHE,
                    if en { "Xiaohe" } else { "小鹤" },
                    cfg.scheme == PinyinScheme::Xiaohe,
                ),
                (
                    ID_SCHEME_ZIRANMA,
                    if en { "Ziran" } else { "自然码" },
                    cfg.scheme == PinyinScheme::Ziranma,
                ),
                (
                    ID_SCHEME_MS,
                    if en { "MS" } else { "微软" },
                    cfg.scheme == PinyinScheme::Microsoft,
                ),
                (
                    ID_SCHEME_WUBI,
                    if en { "Wubi86" } else { "五笔86" },
                    cfg.scheme == PinyinScheme::Wubi86,
                ),
                (
                    ID_SCHEME_JP,
                    if en { "JP" } else { "日语" },
                    cfg.scheme == PinyinScheme::JapaneseRomaji,
                ),
                (
                    ID_SCHEME_KR,
                    if en { "KR" } else { "韩语" },
                    cfg.scheme == PinyinScheme::Korean2Set,
                ),
            ];
            for (i, (id, lbl, sel)) in schemes.into_iter().enumerate() {
                let row = i / 4;
                let col = i % 4;
                let pr = RectF {
                    x: 12.0 + col as f32 * (pw4 + gap),
                    y: 228.0 + row as f32 * 28.0,
                    w: pw4,
                    h: 23.0,
                };
                let hov = self.hover_id == Some(id);
                if sel {
                    self.draw_liquid_pill(
                        &rt,
                        pr,
                        7.5,
                        pal.pill_top,
                        pal.pill_bot,
                        pal.pill_rim,
                        if pal.is_light { 0.45 } else { 0.22 },
                        a,
                    );
                } else {
                    fill_rr(
                        &rt,
                        pr,
                        7.5,
                        if hov { pal.accent_soft } else { pal.track_bg },
                    );
                    stroke_rr(&rt, pr, 7.5, pal.track_border, 0.7);
                }
                self.draw_text_c(
                    &rt,
                    &self.fmt_sm,
                    lbl,
                    pr,
                    fade(if sel { pal.ink } else { pal.ink2 }, a),
                );
                self.hits.push(HitItem { id, rect: pr });
            }

            draw_hair(286.0);

            // Chinese punctuation toggle row
            let r_punct = RectF {
                x: 10.0,
                y: 292.0,
                w: w - 20.0,
                h: 25.0,
            };
            if self.hover_id == Some(ID_TOGGLE_CN_PUNCT) {
                fill_rr(&rt, r_punct, 7.5, pal.accent_soft);
            }
            self.draw_text_l(
                &rt,
                &self.fmt_body,
                if en { "CN Punctuation" } else { "中文标点" },
                r_punct.x + 8.0,
                r_punct.y + 4.5,
                148.0,
                fade(pal.ink, a),
            );
            self.draw_switch(
                &rt,
                RectF {
                    x: r_punct.x + r_punct.w - 41.0,
                    y: r_punct.y + 3.5,
                    w: 34.0,
                    h: 18.0,
                },
                cfg.chinese_punctuation,
                &pal,
                a,
            );
            self.hits.push(HitItem {
                id: ID_TOGGLE_CN_PUNCT,
                rect: r_punct,
            });

            // Special font cycle row
            let r_font = RectF {
                x: 10.0,
                y: 318.0,
                w: w - 20.0,
                h: 25.0,
            };
            let hov_font = self.hover_id == Some(ID_CYCLE_FONT);
            if hov_font {
                fill_rr(&rt, r_font, 7.5, pal.accent_soft);
            }
            self.draw_text_l(
                &rt,
                &self.fmt_body,
                if en { "Special Font" } else { "特殊字体" },
                r_font.x + 8.0,
                r_font.y + 4.5,
                120.0,
                fade(pal.ink, a),
            );
            let font_pill = RectF {
                x: r_font.x + r_font.w - 92.0,
                y: r_font.y + 2.5,
                w: 85.0,
                h: 20.0,
            };
            self.draw_liquid_pill(
                &rt,
                font_pill,
                10.0,
                if hov_font { pal.pill_top } else { pal.track_bg },
                if hov_font { pal.pill_bot } else { pal.track_bg },
                if hov_font { pal.pill_rim } else { pal.track_border },
                if hov_font { 0.22 } else { 0.06 },
                a,
            );
            let font_lbl = format!(
                "{} {}",
                cfg.special_font.sample_glyph(),
                cfg.special_font.display_name_for(en)
            );
            self.draw_text_c(&rt, &self.fmt_xs, &font_lbl, font_pill, fade(pal.ink, a));
            self.hits.push(HitItem {
                id: ID_CYCLE_FONT,
                rect: r_font,
            });

            // Floating status bar toggle row (mutually exclusive with tray icon)
            let r_float = RectF {
                x: 10.0,
                y: 344.0,
                w: w - 20.0,
                h: 25.0,
            };
            if self.hover_id == Some(ID_TOGGLE_FLOAT_BAR) {
                fill_rr(&rt, r_float, 7.5, pal.accent_soft);
            }
            self.draw_text_l(
                &rt,
                &self.fmt_body,
                if en { "Floating Bar" } else { "桌面浮窗" },
                r_float.x + 8.0,
                r_float.y + 4.5,
                148.0,
                fade(pal.ink, a),
            );
            self.draw_switch(
                &rt,
                RectF {
                    x: r_float.x + r_float.w - 41.0,
                    y: r_float.y + 3.5,
                    w: 34.0,
                    h: 18.0,
                },
                cfg.show_floating_bar,
                &pal,
                a,
            );
            self.hits.push(HitItem {
                id: ID_TOGGLE_FLOAT_BAR,
                rect: r_float,
            });

            // Offline mode toggle row
            let r_off = RectF {
                x: 10.0,
                y: 370.0,
                w: w - 20.0,
                h: 25.0,
            };
            if self.hover_id == Some(ID_TOGGLE_OFFLINE) {
                fill_rr(&rt, r_off, 7.5, pal.accent_soft);
            }
            self.draw_text_l(
                &rt,
                &self.fmt_body,
                if en { "Offline Mode" } else { "离线模式" },
                r_off.x + 8.0,
                r_off.y + 4.5,
                148.0,
                fade(pal.ink, a),
            );
            self.draw_switch(
                &rt,
                RectF {
                    x: r_off.x + r_off.w - 41.0,
                    y: r_off.y + 3.5,
                    w: 34.0,
                    h: 18.0,
                },
                cfg.offline_only,
                &pal,
                a,
            );
            self.hits.push(HitItem {
                id: ID_TOGGLE_OFFLINE,
                rect: r_off,
            });

            draw_hair(400.0);

            // Bottom dual liquid-glass buttons: Sync + Exit
            let r_sync = RectF {
                x: 12.0,
                y: 407.0,
                w: (w - 30.0) * 0.56,
                h: 28.0,
            };
            let r_exit = RectF {
                x: r_sync.x + r_sync.w + 6.0,
                y: 407.0,
                w: (w - 30.0) * 0.44,
                h: 28.0,
            };
            let hov_sync = self.hover_id == Some(ID_SYNC_DICT);
            self.draw_liquid_pill(
                &rt,
                r_sync,
                9.5,
                if hov_sync { pal.pill_top } else { pal.track_bg },
                if hov_sync { pal.pill_bot } else { pal.track_bg },
                if hov_sync { pal.pill_rim } else { pal.track_border },
                if hov_sync { 0.24 } else { 0.08 },
                a,
            );
            self.draw_text_c(
                &rt,
                &self.fmt_sm,
                if en { "Sync Dict" } else { "同步词库" },
                r_sync,
                fade(pal.ink, a),
            );
            self.hits.push(HitItem {
                id: ID_SYNC_DICT,
                rect: r_sync,
            });

            let hov_exit = self.hover_id == Some(ID_EXIT);
            self.draw_liquid_pill(
                &rt,
                r_exit,
                9.5,
                if hov_exit { pal.danger_top } else { pal.track_bg },
                if hov_exit { pal.danger_bot } else { pal.track_bg },
                if hov_exit {
                    fade(pal.danger, 0.65)
                } else {
                    pal.track_border
                },
                if hov_exit { 0.22 } else { 0.08 },
                a,
            );
            self.draw_text_c(
                &rt,
                &self.fmt_sm,
                if en { "Exit" } else { "退出" },
                r_exit,
                fade(if hov_exit { pal.danger } else { pal.ink2 }, a),
            );
            self.hits.push(HitItem {
                id: ID_EXIT,
                rect: r_exit,
            });

            let _ = pal.accent;
            if rt.EndDraw(None, None).is_err() {
                self.rt = None;
            }
        }
    }
}

unsafe extern "system" fn menu_wnd_proc(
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
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut TrayMenuState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *ptr;
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_ACTIVATE => {
            if !st.demo_mode && (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_KILLFOCUS => {
            if !st.demo_mode {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 == 0x1B {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_MENU_ANIM {
                let t = (st.born_at.elapsed().as_secs_f32() * 1000.0 / MENU_ANIM_MS).clamp(0.0, 1.0);
                let e = 1.0 - (1.0 - t).powi(3);
                st.anim_progress = e;
                let scale = st.dpi / 96.0;
                let slide = ((1.0 - e) * MENU_SLIDE_DIP * scale).round() as i32;
                let flags = if st.demo_mode {
                    SWP_SHOWWINDOW | SWP_NOACTIVATE
                } else {
                    SWP_SHOWWINDOW
                };
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    st.anchor_x,
                    st.base_y + slide,
                    st.win_w_px,
                    st.win_h_px,
                    flags,
                );
                st.paint(hwnd);
                if t >= 1.0 {
                    st.anim_done = true;
                    let _ = KillTimer(hwnd, TIMER_MENU_ANIM);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let scale = (st.dpi / 96.0).max(0.5);
            let mx = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
            let my = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
            st.mouse_dip = Some((mx, my));
            let hov = st.hits.iter().find(|h| h.rect.contains(mx, my)).map(|h| h.id);
            if let Ok(cur) = LoadCursorW(None, if hov.is_some() { IDC_HAND } else { IDC_ARROW }) {
                SetCursor(cur);
            }
            st.hover_id = hov;
            st.paint(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let scale = (st.dpi / 96.0).max(0.5);
            let mx = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
            let my = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
            if let Some(hit_id) = st.hits.iter().find(|h| h.rect.contains(mx, my)).map(|h| h.id) {
                let keeps_open = matches!(
                    hit_id,
                    ID_THEME_CRIMSON
                        | ID_THEME_AMETHYST
                        | ID_THEME_IVORY
                        | ID_LAYOUT_HORIZ
                        | ID_LAYOUT_VERT
                        | ID_SCHEME_FULL
                        | ID_SCHEME_XIAOHE
                        | ID_SCHEME_ZIRANMA
                        | ID_SCHEME_MS
                        | ID_SCHEME_WUBI
                        | ID_SCHEME_JP
                        | ID_SCHEME_KR
                        | ID_TOGGLE_OFFLINE
                        | ID_TOGGLE_CN_PUNCT
                        | ID_CYCLE_FONT
                );
                if st.demo_mode {
                    if hit_id == ID_EXIT {
                        let _ = DestroyWindow(hwnd);
                    }
                } else {
                    let host = st.host_hwnd;
                    // Update cached snapshot optimistically so keeps_open toggles repaint immediately.
                    apply_menu_toggle_optimistic(&mut st.cached_cfg, hit_id);
                    let _ = PostMessageW(host, WM_COMMAND, WPARAM(hit_id), LPARAM(0));
                    if keeps_open {
                        st.paint(hwnd);
                    } else {
                        let _ = DestroyWindow(hwnd);
                    }
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            st.paint(hwnd);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(hwnd, TIMER_MENU_ANIM);
            let is_demo = st.demo_mode;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(ptr));
            if is_demo {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn spawn_menu_window(
    host_hwnd: HWND,
    data_dir: PathBuf,
    anchor_pt: POINT,
    demo_mode: bool,
) -> Option<HWND> {
    unsafe {
        let hinstance = GetModuleHandleW(None).ok()?;
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(menu_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: MENU_CLASS,
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);

        let d2d = D2D1CreateFactory::<ID2D1Factory>(
            D2D1_FACTORY_TYPE_SINGLE_THREADED,
            Some(&D2D1_FACTORY_OPTIONS::default()),
        )
        .ok()?;
        let dwrite = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED).ok()?;
        let fmt_title = dwrite
            .CreateTextFormat(
                w!("Georgia"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                13.5,
                w!("en-us"),
            )
            .ok()?;
        let fmt_body = dwrite
            .CreateTextFormat(
                w!("Microsoft YaHei UI"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.0,
                w!("zh-cn"),
            )
            .ok()?;
        let fmt_body_b = dwrite
            .CreateTextFormat(
                w!("Microsoft YaHei UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.2,
                w!("zh-cn"),
            )
            .ok()?;
        let fmt_sm = dwrite
            .CreateTextFormat(
                w!("Microsoft YaHei UI"),
                None,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                10.8,
                w!("zh-cn"),
            )
            .ok()?;
        let fmt_xs = dwrite
            .CreateTextFormat(
                w!("Microsoft YaHei UI"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                9.8,
                w!("zh-cn"),
            )
            .ok()?;
        let _ = fmt_body.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        let _ = fmt_body_b.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        let _ = fmt_sm.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        let _ = fmt_xs.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);

        let mon = MonitorFromPoint(anchor_pt, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if GetMonitorInfoW(mon, &mut mi).as_bool() {
            mi.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            }
        };

        let dpi = {
            let mut dx = 0u32;
            let mut dy = 0u32;
            if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() && dx > 0 {
                dx as f32
            } else {
                let d = if !host_hwnd.0.is_null() {
                    GetDpiForWindow(host_hwnd)
                } else {
                    0
                };
                if d == 0 { 96.0 } else { d as f32 }
            }
        };
        let scale = (dpi / 96.0).max(0.75);
        let win_w = (MENU_W_DIP * scale).ceil() as i32;
        let win_h = (MENU_H_DIP * scale).ceil() as i32;
        let (x, base_y) = if demo_mode {
            (
                work.left + (work.right - work.left - win_w) / 2,
                work.top + (work.bottom - work.top - win_h) / 2,
            )
        } else {
            (
                (anchor_pt.x - win_w / 2)
                    .clamp(work.left + 8, (work.right - win_w - 8).max(work.left + 8)),
                (anchor_pt.y - win_h - 8)
                    .clamp(work.top + 8, (work.bottom - win_h - 8).max(work.top + 8)),
            )
        };

        // Ensure only one popup menu exists at a time.
        if !demo_mode {
            if let Ok(prev) = FindWindowW(MENU_CLASS, PCWSTR::null()) {
                if !prev.0.is_null() {
                    let _ = DestroyWindow(prev);
                }
            }
        }
        let cfg = DaemonConfig::load_or_default(&data_dir);
        let cached_en = read_ui_lang_is_en(&data_dir);
        let eff_theme = crate::candidate_ui::resolve_effective_theme(&cfg.theme, cfg.follow_system_theme);
        let pal = menu_palette(&eff_theme, cfg.glass_opacity);
        let st = Box::new(TrayMenuState {
            host_hwnd,
            cached_cfg: cfg,
            cached_en,
            demo_mode,
            d2d,
            dwrite,
            fmt_title,
            fmt_body,
            fmt_body_b,
            fmt_sm,
            fmt_xs,
            rt: None,
            dpi,
            win_w_px: win_w,
            win_h_px: win_h,
            anchor_x: x,
            base_y,
            born_at: Instant::now(),
            anim_progress: if demo_mode { 1.0 } else { 0.14 },
            anim_done: demo_mode,
            hover_id: None,
            mouse_dip: None,
            last_is_light: Some(pal.is_light),
            hits: Vec::new(),
        });
        let raw_st = Box::into_raw(st);
        let init_y = if demo_mode {
            base_y
        } else {
            base_y + (MENU_SLIDE_DIP * scale).round() as i32
        };
        // No WS_EX_LAYERED so DWM Acrylic frosted blur composes cleanly underneath.
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0),
            MENU_CLASS,
            w!("Daimon Menu"),
            WS_POPUP,
            x,
            init_y,
            win_w,
            win_h,
            host_hwnd,
            HMENU::default(),
            hinstance,
            Some(raw_st as *mut c_void),
        ) else {
            drop(Box::from_raw(raw_st));
            return None;
        };

        apply_acrylic_backdrop(hwnd, pal.is_light, pal.win10_tint_abgr);
        if demo_mode {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        (*raw_st).paint(hwnd);
        if !demo_mode {
            let _ = SetTimer(hwnd, TIMER_MENU_ANIM, 16, None);
        }
        Some(hwnd)
    }
}

/// Opens a standalone frosted glass tray menu window for visual inspection.
/// Does not connect to or conflict with a running daemon named pipe.
pub fn run_demo_tray_menu(data_dir: PathBuf) {
    let pt = POINT { x: 960, y: 540 };
    if spawn_menu_window(HWND::default(), data_dir, pt, true).is_none() {
        return;
    }
    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Strictly mutually exclusive visibility rule for tray icon and floating bar.
/// Returns `(tray_visible, float_visible)`.
#[inline]
pub fn resolve_tray_float_visibility(
    show_floating_bar: bool,
    game_suppressed: bool,
) -> (bool, bool) {
    if show_floating_bar {
        (false, !game_suppressed)
    } else {
        (true, false)
    }
}

#[inline]
pub fn clamp_float_pos(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
) -> (i32, i32) {
    let max_x = (work_right - w).max(work_left);
    let max_y = (work_bottom - h).max(work_top);
    (x.clamp(work_left, max_x), y.clamp(work_top, max_y))
}

fn load_float_pos(data_dir: &Path) -> Option<(i32, i32)> {
    let raw = std::fs::read_to_string(data_dir.join(FLOAT_POS_FILE)).ok()?;
    let (xs, ys) = raw.trim().split_once(',')?;
    Some((xs.trim().parse().ok()?, ys.trim().parse().ok()?))
}

fn save_float_pos(data_dir: &Path, x: i32, y: i32) {
    let _ = std::fs::write(data_dir.join(FLOAT_POS_FILE), format!("{x},{y}\n"));
}

struct FloatBarState {
    host_hwnd: HWND,
    data_dir: PathBuf,
    cached_cfg: DaemonConfig,
    live_mode: InputMode,
    demo_mode: bool,
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    fmt_glyph: IDWriteTextFormat,
    rt: Option<ID2D1HwndRenderTarget>,
    dpi: f32,
    win_w_px: i32,
    win_h_px: i32,
    last_is_light: Option<bool>,
    hovered: bool,
    tracking_leave: bool,
    dragging: bool,
    drag_moved: bool,
    drag_start_cursor: POINT,
    drag_start_win: POINT,
}

impl FloatBarState {
    fn ensure_rt(&mut self, hwnd: HWND) -> Option<ID2D1HwndRenderTarget> {
        if let Some(ref rt) = self.rt {
            return Some(rt.clone());
        }
        unsafe {
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: self.dpi,
                dpiY: self.dpi,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let hprops = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U {
                    width: self.win_w_px.max(1) as u32,
                    height: self.win_h_px.max(1) as u32,
                },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };
            let rt = self.d2d.CreateHwndRenderTarget(&props, &hprops).ok()?;
            rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            self.rt = Some(rt.clone());
            Some(rt)
        }
    }

    fn make_vgrad(
        rt: &ID2D1HwndRenderTarget,
        y0: f32,
        y1: f32,
        c0: D2D1_COLOR_F,
        c1: D2D1_COLOR_F,
    ) -> Option<ID2D1LinearGradientBrush> {
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: c0,
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: c1,
            },
        ];
        unsafe {
            let col = rt
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                .ok()?;
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: 0.0, y: y0 },
                endPoint: D2D_POINT_2F { x: 0.0, y: y1 },
            };
            rt.CreateLinearGradientBrush(&props, None, &col).ok()
        }
    }

    fn draw_text_c(&self, rt: &ID2D1HwndRenderTarget, text: &str, r: RectF, color: D2D1_COLOR_F) {
        unsafe {
            let Ok(br) = rt.CreateSolidColorBrush(&color, None) else {
                return;
            };
            let wide: Vec<u16> = text.encode_utf16().collect();
            let Ok(layout) = self.dwrite.CreateTextLayout(&wide, &self.fmt_glyph, r.w, r.h) else {
                return;
            };
            let mut m = DWRITE_TEXT_METRICS::default();
            let _ = layout.GetMetrics(&mut m);
            let tx = r.x + (r.w - m.width).max(0.0) * 0.5;
            let ty = r.y + (r.h - m.height).max(0.0) * 0.5 - 0.5;
            rt.DrawTextLayout(
                D2D_POINT_2F { x: tx, y: ty },
                &layout,
                &br,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
    }

    fn paint(&mut self, hwnd: HWND) {
        let cfg = self.cached_cfg.clone();
        let eff_theme =
            crate::candidate_ui::resolve_effective_theme(&cfg.theme, cfg.follow_system_theme);
        let pal = menu_palette(&eff_theme, cfg.glass_opacity);
        if self.last_is_light != Some(pal.is_light) {
            apply_acrylic_backdrop(hwnd, pal.is_light, pal.win10_tint_abgr);
            self.last_is_light = Some(pal.is_light);
        }
        let Some(rt) = self.ensure_rt(hwnd) else {
            return;
        };
        let w = FLOAT_W_DIP;
        let h = FLOAT_H_DIP;
        let is_zh = self.live_mode != InputMode::English;

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            let full = RectF {
                x: 0.0,
                y: 0.0,
                w,
                h,
            };
            let outer = RectF {
                x: 0.5,
                y: 0.5,
                w: w - 1.0,
                h: h - 1.0,
            };
            if let Some(bg) = Self::make_vgrad(&rt, 0.0, h, pal.tint_top, pal.tint_bot) {
                rt.FillRectangle(
                    &D2D_RECT_F {
                        left: full.x,
                        top: full.y,
                        right: full.w,
                        bottom: full.h,
                    },
                    &bg,
                );
            }

            // Soft accent tint when in Chinese mode so `中` vs `英` reads immediately
            if is_zh {
                if let Some(tint) = Self::make_vgrad(
                    &rt,
                    0.0,
                    h,
                    fade(pal.pill_top, if pal.is_light { 0.45 } else { 0.85 }),
                    fade(pal.pill_bot, if pal.is_light { 0.35 } else { 0.72 }),
                ) {
                    rt.FillRectangle(
                        &D2D_RECT_F {
                            left: full.x,
                            top: full.y,
                            right: full.w,
                            bottom: full.h,
                        },
                        &tint,
                    );
                }
            }

            if self.hovered {
                if let Ok(hbr) = rt.CreateSolidColorBrush(&pal.accent_soft, None) {
                    rt.FillRectangle(
                        &D2D_RECT_F {
                            left: full.x,
                            top: full.y,
                            right: full.w,
                            bottom: full.h,
                        },
                        &hbr,
                    );
                }
            }

            // Soft feathered crown mist
            let mist_h = h * 0.54;
            let top_a = if pal.is_light { 0.46 } else { 0.54 };
            if let Some(mist) = Self::make_vgrad(
                &rt,
                0.0,
                mist_h,
                fade(pal.sheen, top_a),
                D2D1_COLOR_F {
                    r: pal.sheen.r,
                    g: pal.sheen.g,
                    b: pal.sheen.b,
                    a: 0.0,
                },
            ) {
                rt.FillRectangle(
                    &D2D_RECT_F {
                        left: 0.0,
                        top: 0.0,
                        right: w,
                        bottom: mist_h,
                    },
                    &mist,
                );
            }

            // Feathered 3-stop top specular rim
            let spec_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: fade(pal.crown_spec, 0.0),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.5,
                    color: fade(pal.crown_spec, 0.78),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: fade(pal.crown_spec, 0.0),
                },
            ];
            if let Ok(sc) =
                rt.CreateGradientStopCollection(&spec_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            {
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: 6.0, y: 1.0 },
                    endPoint: D2D_POINT_2F { x: w - 6.0, y: 1.0 },
                };
                if let Ok(hi) = rt.CreateLinearGradientBrush(&props, None, &sc) {
                    rt.DrawLine(
                        D2D_POINT_2F { x: 6.0, y: 1.0 },
                        D2D_POINT_2F { x: w - 6.0, y: 1.0 },
                        &hi,
                        1.0,
                        None,
                    );
                }
            }

            if let Ok(br_in) = rt.CreateSolidColorBrush(&pal.rim_inner, None) {
                rt.DrawRoundedRectangle(&outer.inset(1.0).rr(FLOAT_RADIUS_DIP - 1.0), &br_in, 0.75, None);
            }
            let border_col = if is_zh { pal.pill_rim } else { pal.rim_outer };
            if let Ok(br_out) = rt.CreateSolidColorBrush(&border_col, None) {
                rt.DrawRoundedRectangle(&outer.rr(FLOAT_RADIUS_DIP), &br_out, 1.0, None);
            }

            let glyph = if is_zh { "中" } else { "英" };
            let ink = if is_zh || self.hovered {
                pal.ink
            } else {
                pal.ink2
            };
            self.draw_text_c(&rt, glyph, full, ink);

            if rt.EndDraw(None, None).is_err() {
                self.rt = None;
            }
        }
    }
}

unsafe extern "system" fn float_wnd_proc(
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
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut FloatBarState;
    if !ptr.is_null() {
        let st = &mut *ptr;
        match msg {
            WM_ERASEBKGND => return LRESULT(1),
            WM_MOUSEACTIVATE_MSG => return LRESULT(MA_NOACTIVATE_VAL),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let _ = BeginPaint(hwnd, &mut ps);
                st.paint(hwnd);
                let _ = EndPaint(hwnd, &ps);
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                if st.dragging {
                    let mut cur = POINT::default();
                    let _ = GetCursorPos(&mut cur);
                    let dx = cur.x - st.drag_start_cursor.x;
                    let dy = cur.y - st.drag_start_cursor.y;
                    if dx.abs() > 3 || dy.abs() > 3 {
                        st.drag_moved = true;
                    }
                    if st.drag_moved {
                        let nx = st.drag_start_win.x + dx;
                        let ny = st.drag_start_win.y + dy;
                        let mon = MonitorFromPoint(cur, MONITOR_DEFAULTTOPRIMARY);
                        let mut mi = MONITORINFO {
                            cbSize: size_of::<MONITORINFO>() as u32,
                            ..Default::default()
                        };
                        let (cx, cy) = if GetMonitorInfoW(mon, &mut mi).as_bool() {
                            clamp_float_pos(
                                nx,
                                ny,
                                st.win_w_px,
                                st.win_h_px,
                                mi.rcWork.left,
                                mi.rcWork.top,
                                mi.rcWork.right,
                                mi.rcWork.bottom,
                            )
                        } else {
                            (nx, ny)
                        };
                        let _ = SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            cx,
                            cy,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                        );
                    }
                    return LRESULT(0);
                }
                if !st.tracking_leave {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    if TrackMouseEvent(&mut tme).is_ok() {
                        st.tracking_leave = true;
                    }
                }
                if let Ok(cur) = LoadCursorW(None, IDC_HAND) {
                    SetCursor(cur);
                }
                if !st.hovered {
                    st.hovered = true;
                    st.paint(hwnd);
                }
                return LRESULT(0);
            }
            WM_MOUSELEAVE_MSG => {
                st.tracking_leave = false;
                if st.hovered {
                    st.hovered = false;
                    st.paint(hwnd);
                }
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                let mut cur = POINT::default();
                let _ = GetCursorPos(&mut cur);
                let mut wr = RECT::default();
                let _ = GetWindowRect(hwnd, &mut wr);
                st.dragging = true;
                st.drag_moved = false;
                st.drag_start_cursor = cur;
                st.drag_start_win = POINT {
                    x: wr.left,
                    y: wr.top,
                };
                let _ = SetCapture(hwnd);
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                if st.dragging {
                    st.dragging = false;
                    let _ = ReleaseCapture();
                    if st.drag_moved {
                        let mut wr = RECT::default();
                        if GetWindowRect(hwnd, &mut wr).is_ok() {
                            save_float_pos(&st.data_dir, wr.left, wr.top);
                        }
                    } else if !st.demo_mode {
                        let _ = PostMessageW(
                            st.host_hwnd,
                            WM_COMMAND,
                            WPARAM(ID_TOGGLE_MODE),
                            LPARAM(0),
                        );
                    }
                }
                return LRESULT(0);
            }
            WM_RBUTTONUP => {
                if !st.demo_mode {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let _ = spawn_menu_window(st.host_hwnd, st.data_dir.clone(), pt, false);
                }
                return LRESULT(0);
            }
            WM_CLOSE => {
                if st.demo_mode {
                    let _ = DestroyWindow(hwnd);
                } else {
                    let _ = PostMessageW(st.host_hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                return LRESULT(0);
            }
            WM_DESTROY => {
                let demo = st.demo_mode;
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(ptr));
                if demo {
                    PostQuitMessage(0);
                }
                return LRESULT(0);
            }
            _ => {}
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn spawn_float_bar(
    host_hwnd: HWND,
    data_dir: PathBuf,
    initial_mode: InputMode,
    demo_mode: bool,
) -> Option<HWND> {
    unsafe {
        let hinstance = GetModuleHandleW(None).ok()?;
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(float_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: FLOAT_CLASS,
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);

        let d2d: ID2D1Factory = D2D1CreateFactory(
            D2D1_FACTORY_TYPE_SINGLE_THREADED,
            Some(&D2D1_FACTORY_OPTIONS::default()),
        )
        .ok()?;
        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
        let fmt_glyph = dwrite
            .CreateTextFormat(
                w!("Microsoft YaHei UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                15.0,
                w!("zh-cn"),
            )
            .ok()?;
        let _ = fmt_glyph.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);

        let saved_pos = if demo_mode {
            None
        } else {
            load_float_pos(&data_dir)
        };
        let anchor_pt = saved_pos
            .map(|(x, y)| POINT { x, y })
            .unwrap_or(POINT { x: 960, y: 540 });
        let mon = MonitorFromPoint(anchor_pt, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if GetMonitorInfoW(mon, &mut mi).as_bool() {
            mi.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            }
        };

        let dpi = {
            let mut dx = 0u32;
            let mut dy = 0u32;
            if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() && dx > 0 {
                dx as f32
            } else {
                96.0
            }
        };
        let scale = dpi / 96.0;
        let win_w = (FLOAT_W_DIP * scale).round() as i32;
        let win_h = (FLOAT_H_DIP * scale).round() as i32;

        let (raw_x, raw_y) = if demo_mode {
            (
                work.left + (work.right - work.left - win_w) / 2,
                work.top + (work.bottom - work.top - win_h) / 2,
            )
        } else if let Some((sx, sy)) = saved_pos {
            (sx, sy)
        } else {
            (
                work.right - win_w - (24.0 * scale).round() as i32,
                work.bottom - win_h - (24.0 * scale).round() as i32,
            )
        };
        let (x, y) = clamp_float_pos(
            raw_x,
            raw_y,
            win_w,
            win_h,
            work.left,
            work.top,
            work.right,
            work.bottom,
        );

        let cfg = DaemonConfig::load_or_default(&data_dir);
        let eff_theme =
            crate::candidate_ui::resolve_effective_theme(&cfg.theme, cfg.follow_system_theme);
        let pal = menu_palette(&eff_theme, cfg.glass_opacity);
        let st = Box::new(FloatBarState {
            host_hwnd,
            data_dir,
            cached_cfg: cfg,
            live_mode: initial_mode,
            demo_mode,
            d2d,
            dwrite,
            fmt_glyph,
            rt: None,
            dpi,
            win_w_px: win_w,
            win_h_px: win_h,
            last_is_light: Some(pal.is_light),
            hovered: false,
            tracking_leave: false,
            dragging: false,
            drag_moved: false,
            drag_start_cursor: POINT::default(),
            drag_start_win: POINT::default(),
        });
        let raw_st = Box::into_raw(st);
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_NOACTIVATE.0 | WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0),
            FLOAT_CLASS,
            w!("Daimon Floating Bar"),
            WS_POPUP,
            x,
            y,
            win_w,
            win_h,
            HWND::default(),
            HMENU::default(),
            hinstance,
            Some(raw_st as *mut c_void),
        ) else {
            drop(Box::from_raw(raw_st));
            return None;
        };

        apply_acrylic_backdrop(hwnd, pal.is_light, pal.win10_tint_abgr);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        (*raw_st).paint(hwnd);
        Some(hwnd)
    }
}

/// Opens a standalone 34×34 floating mode badge for visual inspection.
pub fn run_demo_float_bar(data_dir: PathBuf) {
    let cfg = DaemonConfig::load_or_default(&data_dir);
    if spawn_float_bar(HWND::default(), data_dir, cfg.default_mode, true).is_none() {
        return;
    }
    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Cloneable thread-safe handle to notify the tray / floating-bar UI thread.
#[derive(Clone)]
pub struct TrayHandle {
    hwnd_raw: isize,
}

impl TrayHandle {
    pub fn sync_config(&self) {
        if self.hwnd_raw != 0 {
            let hwnd = HWND(self.hwnd_raw as *mut c_void);
            unsafe {
                let _ = PostMessageW(hwnd, WM_TRAY_SYNC_STATE, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub fn set_game_suppressed(&self, suppressed: bool) {
        if self.hwnd_raw != 0 {
            let hwnd = HWND(self.hwnd_raw as *mut c_void);
            unsafe {
                let _ = PostMessageW(
                    hwnd,
                    WM_TRAY_GAME_SUPPRESS,
                    WPARAM(usize::from(suppressed)),
                    LPARAM(0),
                );
            }
        }
    }

    pub fn set_live_mode(&self, mode: InputMode) {
        if self.hwnd_raw != 0 {
            let val: usize = if mode == InputMode::English { 1 } else { 0 };
            let hwnd = HWND(self.hwnd_raw as *mut c_void);
            unsafe {
                let _ = PostMessageW(hwnd, WM_TRAY_SET_MODE, WPARAM(val), LPARAM(0));
            }
        }
    }
}

struct TrayState {
    data_dir: PathBuf,
    pipe_name: String,
    engine: Arc<Engine>,
    aux_provider: Arc<AuxProvider>,
    metrics: Arc<DaemonMetrics>,
    ui_handle: Option<CandidateUiHandle>,
    config_generation: Arc<AtomicU64>,
    mode_override_gen: Arc<AtomicU64>,
    mode_override_val: Arc<AtomicU8>,
    stop_flag: Arc<AtomicBool>,
    taskbar_created_msg: u32,
    hicon: HICON,
    tray_added: std::cell::Cell<bool>,
    float_hwnd: std::cell::Cell<isize>,
    game_suppressed: std::cell::Cell<bool>,
    live_mode: std::cell::Cell<InputMode>,
    last_settings_open: std::cell::Cell<Option<Instant>>,
}

impl TrayState {
    fn add_icon(&self, hwnd: HWND) {
        if self.tray_added.get() {
            return;
        }
        let mut nid = make_nid(hwnd, self.hicon);
        unsafe {
            if Shell_NotifyIconW(NIM_ADD, &mut nid).as_bool() {
                self.tray_added.set(true);
            }
        }
    }

    fn delete_icon(&self, hwnd: HWND) {
        if !self.tray_added.get() {
            return;
        }
        let mut nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_ID,
            ..Default::default()
        };
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &mut nid);
        }
        self.tray_added.set(false);
    }

    fn destroy_float_bar(&self) {
        let fh = self.float_hwnd.get();
        if fh != 0 {
            self.float_hwnd.set(0);
            unsafe {
                let _ = DestroyWindow(HWND(fh as *mut c_void));
            }
        }
    }

    fn sync_visibility(&self, hwnd: HWND, cfg: &DaemonConfig) {
        let (want_tray, want_float) =
            resolve_tray_float_visibility(cfg.show_floating_bar, self.game_suppressed.get());
        if want_tray {
            self.destroy_float_bar();
            self.add_icon(hwnd);
        } else {
            self.delete_icon(hwnd);
            if want_float {
                let fh = self.float_hwnd.get();
                if fh == 0 {
                    if let Some(new_fh) = spawn_float_bar(
                        hwnd,
                        self.data_dir.clone(),
                        self.live_mode.get(),
                        false,
                    ) {
                        self.float_hwnd.set(new_fh.0 as isize);
                    }
                } else {
                    let fptr = unsafe {
                        GetWindowLongPtrW(HWND(fh as *mut c_void), GWLP_USERDATA)
                            as *mut FloatBarState
                    };
                    if !fptr.is_null() {
                        unsafe {
                            (*fptr).cached_cfg = cfg.clone();
                            (*fptr).live_mode = self.live_mode.get();
                            (*fptr).paint(HWND(fh as *mut c_void));
                        }
                    }
                }
            } else {
                self.destroy_float_bar();
            }
        }
    }

    fn apply_and_save(&self, cfg: &DaemonConfig) {
        let _ = cfg.save(&self.data_dir);
        self.engine.update_config(cfg.to_engine_config());
        self.aux_provider
            .update_config(AuxConfig::from_daemon_config(cfg));
        self.metrics.update_flags(cfg.offline_only, cfg.game_shield);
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
        let app_w: Vec<u16> = target
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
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
                PCWSTR(app_w.as_ptr()),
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
        let pipe_w = HSTRING::from(self.pipe_name.as_str());
        for attempt in 0..4 {
            let res = unsafe {
                CreateFileW(
                    &pipe_w,
                    FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
                    None,
                )
            };
            match res {
                Ok(h) => {
                    unsafe {
                        let _ = CloseHandle(h);
                    }
                    break;
                }
                Err(_) if attempt < 3 => {
                    thread::sleep(std::time::Duration::from_millis(25));
                }
                Err(_) => break,
            }
        }
        self.destroy_float_bar();
        self.delete_icon(hwnd);
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }

    fn show_context_menu(&self, host_hwnd: HWND) {
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let _ = spawn_menu_window(host_hwnd, self.data_dir.clone(), pt, false);
    }

    fn handle_command(&self, hwnd: HWND, id: usize) {
        if id == ID_OPEN_SETTINGS {
            self.open_sibling("daimon-settings.exe", "", false);
            return;
        }
        if id == ID_SYNC_DICT {
            let args = format!(
                "--force-online --data-dir \"{}\" --pipe-name \"{}\"",
                self.data_dir.display(),
                self.pipe_name
            );
            self.open_sibling("daimon-sync.exe", &args, true);
            return;
        }
        if id == ID_EXIT {
            self.wake_pipe_and_quit(hwnd);
            return;
        }

        let mut cfg = DaemonConfig::load_or_default(&self.data_dir);
        let changed = match id {
            ID_THEME_CRIMSON => {
                cfg.theme = "crimson_obsidian".to_owned();
                cfg.follow_system_theme = false;
                true
            }
            ID_THEME_AMETHYST => {
                cfg.theme = "amethyst_night".to_owned();
                cfg.follow_system_theme = false;
                true
            }
            ID_THEME_IVORY => {
                cfg.theme = "ivory_gold".to_owned();
                cfg.follow_system_theme = false;
                true
            }
            ID_LAYOUT_HORIZ => {
                cfg.candidate_layout = "horizontal".to_owned();
                true
            }
            ID_LAYOUT_VERT => {
                cfg.candidate_layout = "vertical".to_owned();
                true
            }
            ID_SCHEME_FULL => {
                cfg.scheme = PinyinScheme::FullPinyin;
                true
            }
            ID_SCHEME_XIAOHE => {
                cfg.scheme = PinyinScheme::Xiaohe;
                true
            }
            ID_SCHEME_ZIRANMA => {
                cfg.scheme = PinyinScheme::Ziranma;
                true
            }
            ID_SCHEME_MS => {
                cfg.scheme = PinyinScheme::Microsoft;
                true
            }
            ID_SCHEME_WUBI => {
                cfg.scheme = PinyinScheme::Wubi86;
                true
            }
            ID_SCHEME_JP => {
                cfg.scheme = PinyinScheme::JapaneseRomaji;
                true
            }
            ID_SCHEME_KR => {
                cfg.scheme = PinyinScheme::Korean2Set;
                true
            }
            ID_TOGGLE_CN_PUNCT => {
                cfg.chinese_punctuation = !cfg.chinese_punctuation;
                true
            }
            ID_CYCLE_FONT => {
                cfg.special_font = cfg.special_font.next();
                true
            }
            ID_TOGGLE_OFFLINE => {
                cfg.offline_only = !cfg.offline_only;
                true
            }
            ID_TOGGLE_FLOAT_BAR => {
                cfg.show_floating_bar = !cfg.show_floating_bar;
                true
            }
            ID_TOGGLE_MODE => {
                let next_mode = if self.live_mode.get() == InputMode::Chinese {
                    InputMode::English
                } else {
                    InputMode::Chinese
                };
                self.live_mode.set(next_mode);
                self.mode_override_val
                    .store(u8::from(next_mode == InputMode::English), Ordering::Release);
                self.mode_override_gen.fetch_add(1, Ordering::AcqRel);
                let fh = self.float_hwnd.get();
                if fh != 0 {
                    let fptr = unsafe {
                        GetWindowLongPtrW(HWND(fh as *mut c_void), GWLP_USERDATA)
                            as *mut FloatBarState
                    };
                    if !fptr.is_null() {
                        unsafe {
                            (*fptr).live_mode = next_mode;
                            (*fptr).paint(HWND(fh as *mut c_void));
                        }
                    }
                }
                false
            }
            _ => false,
        };
        if changed {
            self.apply_and_save(&cfg);
            self.sync_visibility(hwnd, &cfg);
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

fn apply_menu_toggle_optimistic(cfg: &mut DaemonConfig, id: usize) {
    match id {
        ID_THEME_CRIMSON => {
            cfg.theme = "crimson_obsidian".to_owned();
            cfg.follow_system_theme = false;
        }
        ID_THEME_AMETHYST => {
            cfg.theme = "amethyst_night".to_owned();
            cfg.follow_system_theme = false;
        }
        ID_THEME_IVORY => {
            cfg.theme = "ivory_gold".to_owned();
            cfg.follow_system_theme = false;
        }
        ID_LAYOUT_HORIZ => cfg.candidate_layout = "horizontal".to_owned(),
        ID_LAYOUT_VERT => cfg.candidate_layout = "vertical".to_owned(),
        ID_SCHEME_FULL => cfg.scheme = PinyinScheme::FullPinyin,
        ID_SCHEME_XIAOHE => cfg.scheme = PinyinScheme::Xiaohe,
        ID_SCHEME_ZIRANMA => cfg.scheme = PinyinScheme::Ziranma,
        ID_SCHEME_MS => cfg.scheme = PinyinScheme::Microsoft,
        ID_SCHEME_WUBI => cfg.scheme = PinyinScheme::Wubi86,
        ID_SCHEME_JP => cfg.scheme = PinyinScheme::JapaneseRomaji,
        ID_SCHEME_KR => cfg.scheme = PinyinScheme::Korean2Set,
        ID_TOGGLE_CN_PUNCT => cfg.chinese_punctuation = !cfg.chinese_punctuation,
        ID_CYCLE_FONT => cfg.special_font = cfg.special_font.next(),
        ID_TOGGLE_OFFLINE => cfg.offline_only = !cfg.offline_only,
        ID_TOGGLE_FLOAT_BAR => cfg.show_floating_bar = !cfg.show_floating_bar,
        ID_TOGGLE_MODE => {
            cfg.default_mode = if cfg.default_mode == InputMode::Chinese {
                InputMode::English
            } else {
                InputMode::Chinese
            };
        }
        _ => {}
    }
}

fn load_embedded_tray_icon(hwnd: HWND) -> HICON {
    unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else {
            return HICON::default();
        };
        let dpi = {
            let d = if !hwnd.0.is_null() {
                GetDpiForWindow(hwnd)
            } else {
                0
            };
            if d == 0 { 96 } else { d }
        };
        let cx = GetSystemMetricsForDpi(SM_CXSMICON, dpi).max(16);
        let h = LoadImageW(
            hinst,
            PCWSTR(1 as *const u16),
            IMAGE_ICON,
            cx,
            cx,
            LR_DEFAULTCOLOR,
        );
        match h {
            Ok(handle) if !handle.0.is_null() => HICON(handle.0),
            _ => HICON::default(),
        }
    }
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
            st.tray_added.set(false);
            let cfg = DaemonConfig::load_or_default(&st.data_dir);
            st.sync_visibility(hwnd, &cfg);
            return LRESULT(0);
        }
        match msg {
            WM_TRAY_CALLBACK => {
                let ev = (lparam.0 & 0xFFFF) as u32;
                match ev {
                    WM_RBUTTONUP => st.show_context_menu(hwnd),
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                        let now = Instant::now();
                        let should_open = st
                            .last_settings_open
                            .get()
                            .is_none_or(|prev| now.duration_since(prev).as_millis() >= 600);
                        if should_open {
                            st.last_settings_open.set(Some(now));
                            st.open_sibling("daimon-settings.exe", "", false);
                        }
                    }
                    _ => {}
                }
                return LRESULT(0);
            }
            WM_CLOSE => {
                st.wake_pipe_and_quit(hwnd);
                return LRESULT(0);
            }
            WM_COMMAND => {
                let id = wparam.0 & 0xFFFF;
                st.handle_command(hwnd, id);
                return LRESULT(0);
            }
            WM_TRAY_QUIT => {
                st.destroy_float_bar();
                st.delete_icon(hwnd);
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            WM_TRAY_SYNC_STATE => {
                let cfg = DaemonConfig::load_or_default(&st.data_dir);
                st.sync_visibility(hwnd, &cfg);
                return LRESULT(0);
            }
            WM_TRAY_GAME_SUPPRESS => {
                st.game_suppressed.set(wparam.0 != 0);
                let cfg = DaemonConfig::load_or_default(&st.data_dir);
                st.sync_visibility(hwnd, &cfg);
                return LRESULT(0);
            }
            WM_TRAY_SET_MODE => {
                let next = if wparam.0 != 0 {
                    InputMode::English
                } else {
                    InputMode::Chinese
                };
                if st.live_mode.get() != next {
                    st.live_mode.set(next);
                    let fh = st.float_hwnd.get();
                    if fh != 0 {
                        let fptr = GetWindowLongPtrW(HWND(fh as *mut c_void), GWLP_USERDATA)
                            as *mut FloatBarState;
                        if !fptr.is_null() {
                            (*fptr).live_mode = next;
                            (*fptr).paint(HWND(fh as *mut c_void));
                        }
                    }
                }
                return LRESULT(0);
            }
            windows::Win32::UI::WindowsAndMessaging::WM_SETTINGCHANGE => {
                let cfg = DaemonConfig::load_or_default(&st.data_dir);
                if cfg.follow_system_theme {
                    if let Some(ref handle) = st.ui_handle {
                        handle.update_appearance(CandidateAppearance::from_config(&cfg));
                    }
                    st.sync_visibility(hwnd, &cfg);
                }
                return LRESULT(0);
            }
            WM_DESTROY => {
                st.destroy_float_bar();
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
        metrics: Arc<DaemonMetrics>,
        ui_handle: Option<CandidateUiHandle>,
        config_generation: Arc<AtomicU64>,
        mode_override_gen: Arc<AtomicU64>,
        mode_override_val: Arc<AtomicU8>,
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
                let hicon = load_embedded_tray_icon(HWND::default());
                let init_cfg = DaemonConfig::load_or_default(&data_dir);
                let mut state = Box::new(TrayState {
                    data_dir,
                    pipe_name,
                    engine,
                    aux_provider,
                    metrics,
                    ui_handle,
                    config_generation,
                    mode_override_gen,
                    mode_override_val,
                    stop_flag,
                    taskbar_created_msg,
                    hicon,
                    tray_added: std::cell::Cell::new(false),
                    float_hwnd: std::cell::Cell::new(0),
                    game_suppressed: std::cell::Cell::new(false),
                    live_mode: std::cell::Cell::new(init_cfg.default_mode),
                    last_settings_open: std::cell::Cell::new(None),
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
                let init_cfg = DaemonConfig::load_or_default(&state.data_dir);
                state.sync_visibility(hwnd, &init_cfg);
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

    pub fn handle(&self) -> TrayHandle {
        TrayHandle {
            hwnd_raw: self.hwnd_raw,
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_and_floating_bar_are_strictly_mutually_exclusive() {
        assert_eq!(resolve_tray_float_visibility(false, false), (true, false));
        assert_eq!(resolve_tray_float_visibility(false, true), (true, false));
        assert_eq!(resolve_tray_float_visibility(true, false), (false, true));
        assert_eq!(resolve_tray_float_visibility(true, true), (false, false));
    }

    #[test]
    fn float_bar_position_clamps_inside_monitor_work_area() {
        assert_eq!(clamp_float_pos(-50, -20, 34, 34, 0, 0, 1920, 1040), (0, 0));
        assert_eq!(
            clamp_float_pos(2000, 1200, 34, 34, 0, 0, 1920, 1040),
            (1886, 1006)
        );
        assert_eq!(
            clamp_float_pos(500, 300, 34, 34, 0, 0, 1920, 1040),
            (500, 300)
        );
    }
}
