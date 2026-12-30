// SPDX-License-Identifier: Apache-2.0
//! Borderless Direct2D + DirectWrite + DWM Liquid Glass Control Center for Daimon IME.
//!
//! 4-Tab Clean Control Center (Game Shield hidden):
//! - Tab 0 (`总览`): Sculpted `DAIMON` lockup, real-time crimson translucent glass memory vial
//!   (polls only while window is open), clean `预览` card with Daimon motto, unified lexicon
//!   data card, connected AI name card, and standalone offline mode switch.
//! - Tab 1 (`外观`): 3 Liquid Glass skins, adjustable smoke opacity, horizontal/vertical layout,
//!   page size, font size, corner radius, 7 input schemes (incl. Wubi 86, Japanese, Korean),
//!   caret damping, and input behavior toggles.
//! - Tab 2 (`词库`): Lexicon & habit statistics, Rime-Ice CDN sources, optional `wubi86.txt`
//!   hint, and one-click sync.
//! - Tab 3 (`AI`): Pure Direct2D theme-matched text inputs (zero Win32 EDIT gray/white contrast
//!   bugs), DPAPI key storage, target language, debounce trigger, timeout, continuation & cache
//!   toggles, plus 11 popular AI presets.

use crate::ai_presets::{find_preset, AI_PRESETS};
use crate::assets_v15;
use crate::emblem;
use crate::ipc_client::{fetch_daemon_stats, send_reload_config, send_test_ai_connection};
use crate::settings_store::{zeroize_string, SettingsConfig};
use daimon_engine::PinyinScheme;
use daimon_ipc::protocol::{DaemonStats, InputMode};
use std::f32::consts::PI;
use std::ffi::c_void;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;
use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_CLASS_ALREADY_EXISTS, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, POINT, RECT,
    WPARAM,
};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_END_CLOSED, D2D1_GRADIENT_STOP,
    D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Brush, ID2D1Factory, ID2D1HwndRenderTarget,
    ID2D1LinearGradientBrush, ID2D1SolidColorBrush,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_GAMMA_2_2, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_ITALIC,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD,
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
    BeginPaint, CreateBitmap, CreateDIBSection, DeleteObject, EndPaint, GetMonitorInfoW,
    InvalidateRect, MonitorFromPoint, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC,
    HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTOPRIMARY, PAINTSTRUCT,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Threading::{
    CreateProcessW, WaitForSingleObject, CREATE_NO_WINDOW, INFINITE, PROCESS_INFORMATION,
    STARTUPINFOW,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow,
    DispatchMessageW, GetMessageW, GetWindowLongPtrW, IsIconic, KillTimer, LoadCursorW,
    PostMessageW, PostQuitMessage, RegisterClassExW, SetTimer, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, TranslateMessage, CREATESTRUCTW, GWLP_USERDATA, HICON, HTCAPTION, HTCLIENT,
    ICONINFO, IDC_ARROW, MSG, SWP_NOACTIVATE, SWP_NOZORDER, SW_MINIMIZE, SW_SHOW, WINDOW_EX_STYLE,
    WM_APP, WM_CHAR, WM_CLOSE, WM_CREATE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_NCCREATE, WM_NCHITTEST, WM_PAINT, WM_SIZE, WM_TIMER,
    WNDCLASSEXW, WS_CLIPCHILDREN, WS_MINIMIZEBOX, WS_POPUP,
};

const WINDOW_CLASS: PCWSTR = w!("DaimonImeSettingsHubV5");
const WINDOW_TITLE: PCWSTR = w!("Daimon IME");

const WIN_W_DIP: f32 = 1100.0;
const WIN_H_DIP: f32 = 700.0;
const RAIL_W: f32 = 108.0;
const PAD: f32 = 24.0;
const MAIN_X: f32 = RAIL_W + PAD;
const MAIN_W: f32 = WIN_W_DIP - RAIL_W - PAD * 2.0;
const SPLIT_LIST_W: f32 = 264.0;
const SPLIT_MAIN_W: f32 = WIN_W_DIP - RAIL_W - SPLIT_LIST_W - PAD * 2.0;
const CARD_RADIUS: f32 = 18.0;

const WM_APP_AI_TEST_DONE: u32 = WM_APP + 10;
const WM_APP_SYNC_DONE: u32 = WM_APP + 11;
const TIMER_VIAL_ANIM: usize = 20;
const TIMER_LIVE_STATS: usize = 21;
const CF_UNICODETEXT_ID: u32 = 13;

const fn c_rgb(r: u8, g: u8, b: u8) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: 1.0,
    }
}

const fn c_rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum UiTheme {
    #[default]
    CrimsonObsidian,
    AmethystNight,
    IvoryGold,
}

impl UiTheme {
    fn from_id(id: &str) -> Self {
        match id.trim() {
            "amethyst_night" | "lunar_frost" => Self::AmethystNight,
            "ivory_gold" | "aurelia_gold" => Self::IvoryGold,
            _ => Self::CrimsonObsidian,
        }
    }

    fn is_light(self) -> bool {
        matches!(self, Self::IvoryGold)
    }

    fn display_name(self) -> &'static str {
        match self {
            Self::CrimsonObsidian => "绯黑·血月",
            Self::AmethystNight => "紫黑·幽月",
            Self::IvoryGold => "白金·圣月",
        }
    }

    fn mark_colors(self) -> ((u8, u8, u8), (u8, u8, u8)) {
        match self {
            Self::CrimsonObsidian => ((0xFF, 0xE2, 0xEA), (0xFF, 0x4E, 0x74)),
            Self::AmethystNight => ((0xF2, 0xE8, 0xFF), (0xC0, 0x98, 0xFF)),
            Self::IvoryGold => ((0xFF, 0xF0, 0xDC), (0xD6, 0x36, 0x56)),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Palette {
    canvas: D2D1_COLOR_F,
    rail: D2D1_COLOR_F,
    card_top: D2D1_COLOR_F,
    card_bot: D2D1_COLOR_F,
    inset: D2D1_COLOR_F,
    input: D2D1_COLOR_F,
    border: D2D1_COLOR_F,
    spec_rim: D2D1_COLOR_F,
    hairline: D2D1_COLOR_F,
    accent: D2D1_COLOR_F,
    accent_soft: D2D1_COLOR_F,
    accent_rim: D2D1_COLOR_F,
    gold: D2D1_COLOR_F,
    btn_top: D2D1_COLOR_F,
    btn_bot: D2D1_COLOR_F,
    btn_hov_top: D2D1_COLOR_F,
    btn_hov_bot: D2D1_COLOR_F,
    btn_text: D2D1_COLOR_F,
    success: D2D1_COLOR_F,
    success_bg: D2D1_COLOR_F,
    danger: D2D1_COLOR_F,
    danger_bg: D2D1_COLOR_F,
    text: D2D1_COLOR_F,
    sec: D2D1_COLOR_F,
    muted: D2D1_COLOR_F,
    sw_off: D2D1_COLOR_F,
    sw_knob: D2D1_COLOR_F,
    neb_a: D2D1_COLOR_F,
    neb_b: D2D1_COLOR_F,
    spec_spot: D2D1_COLOR_F,
    wordmark_top: D2D1_COLOR_F,
    wordmark_bot: D2D1_COLOR_F,
}

fn palette_for(theme: UiTheme, opacity_pct: u8) -> Palette {
    let smoke = (opacity_pct.clamp(50, 95) as f32) / 100.0;
    let card_a = (smoke - 0.14).clamp(0.36, 0.88);
    let card_b = (smoke - 0.06).clamp(0.42, 0.92);
    match theme {
        UiTheme::CrimsonObsidian => Palette {
            canvas: c_rgba(0x07, 0x05, 0x0A, smoke),
            rail: c_rgba(0x0B, 0x07, 0x10, (smoke - 0.04).clamp(0.44, 0.94)),
            card_top: c_rgba(0x20, 0x16, 0x26, card_a),
            card_bot: c_rgba(0x10, 0x0C, 0x16, card_b),
            inset: c_rgba(0x1C, 0x14, 0x22, (card_a + 0.06).clamp(0.40, 0.90)),
            input: c_rgba(0x0D, 0x09, 0x12, 0.84),
            border: c_rgba(0xFF, 0xD8, 0xE4, 0.16),
            spec_rim: c_rgba(0xFF, 0xE4, 0xEC, 0.42),
            hairline: c_rgba(0xFF, 0xE6, 0xEE, 0.09),
            accent: c_rgb(0xE8, 0x3E, 0x5C),
            accent_soft: c_rgba(0xE8, 0x3E, 0x5C, 0.18),
            accent_rim: c_rgba(0xFF, 0x62, 0x82, 0.72),
            gold: c_rgb(0xF0, 0xC0, 0x70),
            btn_top: c_rgb(0xF8, 0xD4, 0x86),
            btn_bot: c_rgb(0xC2, 0x84, 0x2E),
            btn_hov_top: c_rgb(0xFF, 0xE6, 0xAC),
            btn_hov_bot: c_rgb(0xD8, 0x96, 0x38),
            btn_text: c_rgb(0x0C, 0x08, 0x0D),
            success: c_rgb(0x2A, 0xCC, 0x6E),
            success_bg: c_rgba(0x2A, 0xCC, 0x6E, 0.16),
            danger: c_rgb(0xF4, 0x56, 0x62),
            danger_bg: c_rgba(0xF4, 0x56, 0x62, 0.16),
            text: c_rgb(0xFA, 0xF4, 0xF2),
            sec: c_rgb(0xC4, 0xB4, 0xBC),
            muted: c_rgb(0x88, 0x7A, 0x86),
            sw_off: c_rgba(0x32, 0x28, 0x3A, 0.88),
            sw_knob: c_rgb(0xFA, 0xF4, 0xF2),
            neb_a: c_rgba(0xE4, 0x26, 0x4E, 0.18),
            neb_b: c_rgba(0xF0, 0xBA, 0x5E, 0.08),
            spec_spot: c_rgba(0xFF, 0xE2, 0xEC, 0.13),
            wordmark_top: c_rgb(0xFF, 0xF5, 0xE8),
            wordmark_bot: c_rgb(0xF0, 0xA8, 0x90),
        },
        UiTheme::AmethystNight => Palette {
            canvas: c_rgba(0x07, 0x06, 0x10, smoke),
            rail: c_rgba(0x0B, 0x08, 0x18, (smoke - 0.04).clamp(0.44, 0.94)),
            card_top: c_rgba(0x1E, 0x16, 0x36, card_a),
            card_bot: c_rgba(0x0E, 0x0B, 0x1C, card_b),
            inset: c_rgba(0x1A, 0x13, 0x2E, (card_a + 0.06).clamp(0.40, 0.90)),
            input: c_rgba(0x0B, 0x08, 0x16, 0.84),
            border: c_rgba(0xCE, 0xBE, 0xFF, 0.18),
            spec_rim: c_rgba(0xE4, 0xD8, 0xFF, 0.44),
            hairline: c_rgba(0xE0, 0xD2, 0xFF, 0.09),
            accent: c_rgb(0xA6, 0x7C, 0xFF),
            accent_soft: c_rgba(0xA6, 0x7C, 0xFF, 0.18),
            accent_rim: c_rgba(0xBC, 0x98, 0xFF, 0.72),
            gold: c_rgb(0xF0, 0xC0, 0x70),
            btn_top: c_rgb(0xF8, 0xD4, 0x86),
            btn_bot: c_rgb(0xC2, 0x84, 0x2E),
            btn_hov_top: c_rgb(0xFF, 0xE6, 0xAC),
            btn_hov_bot: c_rgb(0xD8, 0x96, 0x38),
            btn_text: c_rgb(0x0B, 0x08, 0x14),
            success: c_rgb(0x36, 0xD4, 0x86),
            success_bg: c_rgba(0x36, 0xD4, 0x86, 0.16),
            danger: c_rgb(0xF4, 0x5E, 0x78),
            danger_bg: c_rgba(0xF4, 0x5E, 0x78, 0.16),
            text: c_rgb(0xF5, 0xF0, 0xFE),
            sec: c_rgb(0xBA, 0xAE, 0xD2),
            muted: c_rgb(0x82, 0x78, 0x9A),
            sw_off: c_rgba(0x2E, 0x24, 0x46, 0.88),
            sw_knob: c_rgb(0xF5, 0xF0, 0xFE),
            neb_a: c_rgba(0x8C, 0x58, 0xF6, 0.20),
            neb_b: c_rgba(0xF0, 0xBA, 0x5E, 0.08),
            spec_spot: c_rgba(0xE0, 0xD4, 0xFF, 0.14),
            wordmark_top: c_rgb(0xF8, 0xF2, 0xFF),
            wordmark_bot: c_rgb(0xBE, 0xA0, 0xFF),
        },
        UiTheme::IvoryGold => Palette {
            canvas: c_rgba(0xF5, 0xF0, 0xE6, (smoke + 0.06).clamp(0.62, 0.96)),
            rail: c_rgba(0xEC, 0xE4, 0xD6, (smoke + 0.02).clamp(0.58, 0.94)),
            card_top: c_rgba(0xFF, 0xFD, 0xF8, (card_a + 0.10).clamp(0.56, 0.94)),
            card_bot: c_rgba(0xF2, 0xEA, 0xDC, (card_b + 0.06).clamp(0.58, 0.94)),
            inset: c_rgba(0xEA, 0xE0, 0xCE, 0.82),
            input: c_rgba(0xFF, 0xFC, 0xF5, 0.92),
            border: c_rgba(0x9E, 0x76, 0x36, 0.26),
            spec_rim: c_rgba(0xFF, 0xFF, 0xFF, 0.92),
            hairline: c_rgba(0x3C, 0x2C, 0x1E, 0.11),
            accent: c_rgb(0xC2, 0x28, 0x46),
            accent_soft: c_rgba(0xC2, 0x28, 0x46, 0.12),
            accent_rim: c_rgba(0xC2, 0x28, 0x46, 0.62),
            gold: c_rgb(0x96, 0x6A, 0x20),
            btn_top: c_rgb(0xDC, 0xAC, 0x52),
            btn_bot: c_rgb(0xAE, 0x7C, 0x28),
            btn_hov_top: c_rgb(0xEA, 0xBE, 0x68),
            btn_hov_bot: c_rgb(0xBE, 0x8A, 0x34),
            btn_text: c_rgb(0xFF, 0xFA, 0xF0),
            success: c_rgb(0x16, 0x8A, 0x4A),
            success_bg: c_rgba(0x16, 0x8A, 0x4A, 0.12),
            danger: c_rgb(0xBE, 0x2A, 0x3A),
            danger_bg: c_rgba(0xBE, 0x2A, 0x3A, 0.12),
            text: c_rgb(0x1E, 0x17, 0x1B),
            sec: c_rgb(0x4C, 0x3E, 0x42),
            muted: c_rgb(0x74, 0x66, 0x60),
            sw_off: c_rgba(0xCE, 0xC2, 0xAE, 0.95),
            sw_knob: c_rgb(0xFF, 0xFC, 0xF5),
            neb_a: c_rgba(0xC8, 0x32, 0x4C, 0.08),
            neb_b: c_rgba(0xC4, 0x90, 0x3A, 0.10),
            spec_spot: c_rgba(0xFF, 0xFF, 0xFF, 0.28),
            wordmark_top: c_rgb(0x36, 0x1C, 0x22),
            wordmark_bot: c_rgb(0xB4, 0x74, 0x28),
        },
    }
}

#[derive(Debug, Clone, Copy)]
struct RectF {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl RectF {
    const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
    fn to_d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }
    fn rounded(&self, r: f32) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT {
            rect: self.to_d2d(),
            radiusX: r,
            radiusY: r,
        }
    }
}

#[derive(Debug, Clone)]
enum Action {
    Nav(usize),
    Minimize,
    Close,
    ReplaySplash,
    SyncDict,
    SetTheme(&'static str),
    SetOpacity(u8),
    SetLayout(&'static str),
    SetPageSize(u8),
    SetFontSize(u8),
    SetRadius(u8),
    SetScheme(PinyinScheme),
    SetSmoothness(u8),
    ToggleMixedEnglish,
    ToggleFuzzy,
    ToggleTypo,
    ToggleDefaultChinese,
    ToggleOfflineOnly,
    SelectAiPreset(&'static str),
    SelectTargetLang(&'static str),
    SetDebounce(u32),
    SetTimeout(u32),
    ToggleContinuation,
    ToggleAiCache,
    FocusField(usize),
    TestAi,
    SaveAi,
    ClearApiKey,
}

#[derive(Debug, Clone)]
struct HitItem {
    rect: RectF,
    action: Action,
}

#[derive(Debug, Clone)]
enum TestStatus {
    Idle,
    Testing,
    Ok(String),
    Err(String),
}

/// Pure Direct2D text input field (eliminates Win32 EDIT contrast/flicker issues).
struct D2dField {
    value: String,
    placeholder: &'static str,
    password: bool,
    caret: usize,
    select_all: bool,
}

impl D2dField {
    fn new(value: String, placeholder: &'static str, password: bool) -> Self {
        let caret = value.chars().count();
        Self {
            value,
            placeholder,
            password,
            caret,
            select_all: false,
        }
    }

    fn set_text(&mut self, text: &str) {
        self.value = text.to_owned();
        self.caret = self.value.chars().count();
        self.select_all = false;
    }

    fn display_text(&self) -> String {
        if self.password {
            "•".repeat(self.value.chars().count())
        } else {
            self.value.clone()
        }
    }

    fn byte_idx(&self, char_pos: usize) -> usize {
        self.value
            .char_indices()
            .nth(char_pos)
            .map(|(i, _)| i)
            .unwrap_or(self.value.len())
    }

    fn insert_str(&mut self, s: &str) {
        if self.select_all {
            self.value.clear();
            self.caret = 0;
            self.select_all = false;
        }
        let clean: String = s.chars().filter(|c| !c.is_control()).collect();
        if clean.is_empty() {
            return;
        }
        let bi = self.byte_idx(self.caret);
        self.value.insert_str(bi, &clean);
        self.caret += clean.chars().count();
    }

    fn backspace(&mut self) {
        if self.select_all {
            zeroize_string(&mut self.value);
            self.caret = 0;
            self.select_all = false;
            return;
        }
        if self.caret > 0 {
            let end = self.byte_idx(self.caret);
            let start = self.byte_idx(self.caret - 1);
            self.value.replace_range(start..end, "");
            self.caret -= 1;
        }
    }

    fn delete_fwd(&mut self) {
        if self.select_all {
            zeroize_string(&mut self.value);
            self.caret = 0;
            self.select_all = false;
            return;
        }
        let len = self.value.chars().count();
        if self.caret < len {
            let start = self.byte_idx(self.caret);
            let end = self.byte_idx(self.caret + 1);
            self.value.replace_range(start..end, "");
        }
    }
}

struct D2dRes {
    factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    fmt_brand: IDWriteTextFormat,
    fmt_wordmark: IDWriteTextFormat,
    fmt_title: IDWriteTextFormat,
    fmt_heading: IDWriteTextFormat,
    fmt_body_bold: IDWriteTextFormat,
    fmt_small: IDWriteTextFormat,
    fmt_micro: IDWriteTextFormat,
    fmt_hero: IDWriteTextFormat,
    fmt_kpi: IDWriteTextFormat,
    fmt_input: IDWriteTextFormat,
    rt: Option<ID2D1HwndRenderTarget>,
    mark_bmp: Option<(UiTheme, ID2D1Bitmap)>,
    dpi: f32,
}

impl D2dRes {
    fn new(hwnd: HWND) -> Result<Self, String> {
        let factory: ID2D1Factory = unsafe {
            D2D1CreateFactory(
                D2D1_FACTORY_TYPE_SINGLE_THREADED,
                Some(&D2D1_FACTORY_OPTIONS::default()),
            )
            .map_err(|e| format!("D2D1CreateFactory failed: {e}"))?
        };
        let dwrite: IDWriteFactory = unsafe {
            DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory failed: {e}"))?
        };
        let mk = |font: PCWSTR,
                  size: f32,
                  weight: DWRITE_FONT_WEIGHT,
                  style: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_STYLE|
         -> Result<IDWriteTextFormat, String> {
            unsafe {
                dwrite
                    .CreateTextFormat(
                        font,
                        None,
                        weight,
                        style,
                        DWRITE_FONT_STRETCH_NORMAL,
                        size,
                        w!("zh-cn"),
                    )
                    .map_err(|e| format!("CreateTextFormat failed: {e}"))
            }
        };
        let dpi = unsafe {
            let d = GetDpiForWindow(hwnd);
            if d == 0 {
                96.0
            } else {
                d as f32
            }
        };
        let fmt_brand = mk(w!("Georgia"), 13.0, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_STYLE_NORMAL)?;
        let fmt_wordmark = mk(w!("Georgia"), 32.0, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_STYLE_ITALIC)?;
        let fmt_title = mk(w!("Microsoft YaHei UI"), 22.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_FONT_STYLE_NORMAL)?;
        let fmt_heading = mk(w!("Microsoft YaHei UI"), 14.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_FONT_STYLE_NORMAL)?;
        let fmt_body_bold = mk(w!("Microsoft YaHei UI"), 13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_FONT_STYLE_NORMAL)?;
        let fmt_small = mk(w!("Microsoft YaHei UI"), 11.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL)?;
        let fmt_micro = mk(w!("Microsoft YaHei UI"), 10.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL)?;
        let fmt_hero = mk(w!("Georgia"), 36.0, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_STYLE_NORMAL)?;
        let fmt_kpi = mk(w!("Georgia"), 22.0, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_STYLE_NORMAL)?;
        let fmt_input = mk(w!("Microsoft YaHei UI"), 12.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL)?;
        unsafe {
            let _ = fmt_input.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        }
        Ok(Self {
            factory,
            dwrite,
            fmt_brand,
            fmt_wordmark,
            fmt_title,
            fmt_heading,
            fmt_body_bold,
            fmt_small,
            fmt_micro,
            fmt_hero,
            fmt_kpi,
            fmt_input,
            rt: None,
            mark_bmp: None,
            dpi,
        })
    }

    fn ensure_rt(&mut self, hwnd: HWND, w_px: u32, h_px: u32) -> Result<ID2D1HwndRenderTarget, ()> {
        let size = D2D_SIZE_U {
            width: w_px.max(1),
            height: h_px.max(1),
        };
        if let Some(rt) = &self.rt {
            unsafe {
                let _ = rt.Resize(&size);
                rt.SetDpi(self.dpi, self.dpi);
                rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            }
            return Ok(rt.clone());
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
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: size,
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        let rt = unsafe {
            self.factory
                .CreateHwndRenderTarget(&props, &hwnd_props)
                .map_err(|_| ())?
        };
        unsafe {
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        }
        self.mark_bmp = None;
        self.rt = Some(rt.clone());
        Ok(rt)
    }

    fn ensure_mark_bitmap(&mut self, rt: &ID2D1HwndRenderTarget, theme: UiTheme) -> Option<ID2D1Bitmap> {
        if let Some((cached, bmp)) = &self.mark_bmp {
            if *cached == theme {
                return Some(bmp.clone());
            }
        }
        let (moon_rgb, rim_rgb) = theme.mark_colors();
        let bgra = assets_v15::build_combined_mark_bgra(moon_rgb, rim_rgb);
        let size = D2D_SIZE_U {
            width: assets_v15::LAYER_SIZE as u32,
            height: assets_v15::LAYER_SIZE as u32,
        };
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let bmp = unsafe {
            rt.CreateBitmap(
                size,
                Some(bgra.as_ptr() as *const c_void),
                (assets_v15::LAYER_SIZE * 4) as u32,
                &props,
            )
            .ok()?
        };
        self.mark_bmp = Some((theme, bmp.clone()));
        Some(bmp)
    }

    fn make_vertical_gradient(
        &self,
        rt: &ID2D1HwndRenderTarget,
        y0: f32,
        y1: f32,
        c0: D2D1_COLOR_F,
        c1: D2D1_COLOR_F,
    ) -> Option<ID2D1LinearGradientBrush> {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: c0 },
            D2D1_GRADIENT_STOP { position: 1.0, color: c1 },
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

    /// Liquid Glass card with refractive top rim + subtle cursor-tracking specular sheen.
    fn draw_liquid_card(
        &self,
        rt: &ID2D1HwndRenderTarget,
        r: RectF,
        radius: f32,
        pal: &Palette,
        mouse: (f32, f32),
        br_border: &ID2D1SolidColorBrush,
        br_rim: &ID2D1SolidColorBrush,
    ) {
        unsafe {
            if let Some(grad) = self.make_vertical_gradient(rt, r.y, r.y + r.h, pal.card_top, pal.card_bot) {
                rt.FillRoundedRectangle(&r.rounded(radius), &grad);
            }
            // Cursor-tracking liquid specular highlight (qyin-liquid-glass inspired)
            if r.contains(mouse.0, mouse.1) {
                let stops = [
                    D2D1_GRADIENT_STOP { position: 0.0, color: pal.spec_spot },
                    D2D1_GRADIENT_STOP { position: 1.0, color: c_rgba(0, 0, 0, 0.0) },
                ];
                let pt = D2D_POINT_2F { x: mouse.0, y: mouse.1 };
                if let Some(spot) = emblem::make_radial_aura(rt, pt, 165.0, &stops) {
                    rt.PushAxisAlignedClip(&r.to_d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    rt.FillEllipse(&D2D1_ELLIPSE { point: pt, radiusX: 165.0, radiusY: 165.0 }, &spot);
                    rt.PopAxisAlignedClip();
                }
            }
            rt.DrawRoundedRectangle(&r.rounded(radius), br_border, 1.0, None);
            // Crisp liquid refractive top highlight
            emblem::draw_star_divider(
                &self.factory,
                rt,
                r.x + radius * 0.8,
                r.x + r.w - radius * 0.8,
                r.y + 0.9,
                0.0,
                pal.spec_rim,
                br_rim,
            );
        }
    }

    fn draw_liquid_button(
        &self,
        rt: &ID2D1HwndRenderTarget,
        r: RectF,
        label: &str,
        primary: bool,
        hovered: bool,
        pal: &Palette,
        br_border: &ID2D1SolidColorBrush,
        br_rim: &ID2D1SolidColorBrush,
        br_text: &ID2D1SolidColorBrush,
        br_btn_text: &ID2D1SolidColorBrush,
    ) {
        let rad = r.h * 0.5;
        unsafe {
            if primary {
                let c0 = if hovered { pal.btn_hov_top } else { pal.btn_top };
                let c1 = if hovered { pal.btn_hov_bot } else { pal.btn_bot };
                if let Some(grad) = self.make_vertical_gradient(rt, r.y, r.y + r.h, c0, c1) {
                    rt.FillRoundedRectangle(&r.rounded(rad), &grad);
                }
                rt.DrawRoundedRectangle(&r.rounded(rad), br_rim, if hovered { 1.2 } else { 0.9 }, None);
                emblem::draw_star_divider(&self.factory, rt, r.x + rad * 0.6, r.x + r.w - rad * 0.6, r.y + 1.0, 0.0, c_rgba(255, 255, 255, 0.55), br_rim);
            } else {
                let c0 = if hovered { pal.accent_soft } else { pal.inset };
                let c1 = if hovered { pal.card_top } else { pal.card_bot };
                if let Some(grad) = self.make_vertical_gradient(rt, r.y, r.y + r.h, c0, c1) {
                    rt.FillRoundedRectangle(&r.rounded(rad), &grad);
                }
                rt.DrawRoundedRectangle(&r.rounded(rad), if hovered { br_rim } else { br_border }, 1.0, None);
            }
        }
        self.draw_text_centered(
            rt,
            label,
            if primary { &self.fmt_body_bold } else { &self.fmt_small },
            r,
            if primary { br_btn_text } else { br_text },
        );
    }

    fn layout(&self, text: &str, fmt: &IDWriteTextFormat, max_w: f32, max_h: f32) -> Option<(IDWriteTextLayout, DWRITE_TEXT_METRICS)> {
        let wide: Vec<u16> = HSTRING::from(text).as_wide().to_vec();
        let l = unsafe { self.dwrite.CreateTextLayout(&wide, fmt, max_w.max(10.0), max_h.max(16.0)).ok()? };
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { l.GetMetrics(&mut m).ok()? };
        Some((l, m))
    }

    fn draw_text(&self, rt: &ID2D1HwndRenderTarget, text: &str, fmt: &IDWriteTextFormat, r: RectF, brush: &ID2D1SolidColorBrush) {
        if let Some((l, _)) = self.layout(text, fmt, r.w, r.h) {
            unsafe {
                rt.DrawTextLayout(D2D_POINT_2F { x: r.x, y: r.y }, &l, brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
            }
        }
    }

    fn draw_text_centered(&self, rt: &ID2D1HwndRenderTarget, text: &str, fmt: &IDWriteTextFormat, r: RectF, brush: &ID2D1SolidColorBrush) {
        if let Some((l, m)) = self.layout(text, fmt, r.w, r.h) {
            let x = r.x + (r.w - m.widthIncludingTrailingWhitespace) * 0.5;
            let y = r.y + (r.h - m.height) * 0.5 - 0.5;
            unsafe {
                rt.DrawTextLayout(D2D_POINT_2F { x, y }, &l, brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
            }
        }
    }
}

struct AppState {
    data_dir: PathBuf,
    explicit_data_dir: bool,
    pipe_name: String,
    config: SettingsConfig,
    stats: Option<DaemonStats>,
    snapshot_size_mb: f64,
    active_tab: usize,
    hover_hit_idx: Option<usize>,
    mouse_dip: (f32, f32),
    hits: Vec<HitItem>,
    status_text: String,
    sync_running: bool,
    ai_test_status: TestStatus,
    ai_test_result_shared: Arc<Mutex<Option<(bool, u32, String)>>>,
    sync_result_shared: Arc<Mutex<Option<Result<String, String>>>>,
    fields: [D2dField; 3],
    active_field: Option<usize>,
    vial_start: Instant,
    vial_display_mb: f32,
    d2d: D2dRes,
    win_w_px: u32,
    win_h_px: u32,
}

impl AppState {
    fn current_theme(&self) -> UiTheme {
        UiTheme::from_id(&self.config.theme)
    }

    fn apply_dwm_theme(&self, hwnd: HWND) {
        try_apply_dwm_chrome(hwnd, self.current_theme().is_light());
    }

    fn save_and_reload(&mut self, msg: &str) {
        if let Err(e) = self.config.save(&self.data_dir) {
            self.status_text = format!("保存失败：{e}");
        } else if send_reload_config(&self.pipe_name) {
            self.status_text = format!("{msg} · 已即时生效");
        } else {
            self.status_text = format!("{msg} · 守护离线，下次启动生效");
        }
    }

    fn refresh_stats(&mut self) {
        self.stats = fetch_daemon_stats(&self.pipe_name);
        self.snapshot_size_mb = measure_active_dict_mb(&self.data_dir);
        if let Some(ref s) = self.stats {
            let target = s.working_set_kb as f32 / 1024.0;
            if self.vial_display_mb <= 0.01 {
                self.vial_display_mb = target;
            }
        }
    }

    fn populate_ai_fields(&mut self) {
        self.fields[0].set_text(&self.config.ai_endpoint);
        self.fields[1].set_text(&self.config.ai_model);
    }

    fn collect_ai_fields_and_save(&mut self) -> Result<(), String> {
        self.config.ai_endpoint = self.fields[0].value.trim().to_owned();
        self.config.ai_model = self.fields[1].value.trim().to_owned();
        if !self.fields[2].value.trim().is_empty() {
            let mut raw = self.fields[2].value.clone();
            self.fields[2].set_text("");
            if let Err(e) = self.config.set_api_key_and_zeroize(&mut raw) {
                zeroize_string(&mut raw);
                return Err(format!("加密 API Key 失败：{e}"));
            }
            zeroize_string(&mut raw);
        }
        self.config.save(&self.data_dir)?;
        let _ = send_reload_config(&self.pipe_name);
        Ok(())
    }

    fn trigger_sync(&mut self, hwnd: HWND) {
        if self.sync_running {
            return;
        }
        self.config.offline_only = false;
        let _ = self.config.save(&self.data_dir);
        let _ = send_reload_config(&self.pipe_name);
        self.sync_running = true;
        self.status_text = "正在后台同步雾凇拼音词库并编译 mmap 快照...".to_owned();

        let data_dir = self.data_dir.clone();
        let explicit = self.explicit_data_dir;
        let pipe = self.pipe_name.clone();
        let shared = Arc::clone(&self.sync_result_shared);
        let hwnd_raw = hwnd.0 as isize;
        thread::spawn(move || {
            let res = run_sync_worker(&data_dir, explicit, &pipe);
            if let Ok(mut g) = shared.lock() {
                *g = Some(res);
            }
            unsafe {
                let _ = PostMessageW(HWND(hwnd_raw as *mut c_void), WM_APP_SYNC_DONE, WPARAM(0), LPARAM(0));
            }
        });
    }

    fn trigger_ai_test(&mut self, hwnd: HWND) {
        let ep = self.fields[0].value.trim().to_owned();
        let model = self.fields[1].value.trim().to_owned();
        let key_hex = if !self.fields[2].value.trim().is_empty() {
            let mut raw = self.fields[2].value.clone();
            self.fields[2].set_text("");
            match self.config.set_api_key_and_zeroize(&mut raw) {
                Ok(()) => {
                    self.config.ai_endpoint = ep.clone();
                    self.config.ai_model = model.clone();
                    let _ = self.config.save(&self.data_dir);
                    let _ = send_reload_config(&self.pipe_name);
                    self.config.api_key_dpapi_hex.clone()
                }
                Err(e) => {
                    zeroize_string(&mut raw);
                    self.ai_test_status = TestStatus::Err(format!("Key 加密失败：{e}"));
                    return;
                }
            }
        } else {
            self.config.api_key_dpapi_hex.clone()
        };

        self.ai_test_status = TestStatus::Testing;
        self.status_text = "正在发起 AI 连通性测试...".to_owned();
        let pipe = self.pipe_name.clone();
        let shared = Arc::clone(&self.ai_test_result_shared);
        let hwnd_raw = hwnd.0 as isize;
        thread::spawn(move || {
            let res = send_test_ai_connection(&pipe, &ep, &model, &key_hex)
                .unwrap_or_else(|err| (false, 0, err));
            if let Ok(mut g) = shared.lock() {
                *g = Some(res);
            }
            unsafe {
                let _ = PostMessageW(HWND(hwnd_raw as *mut c_void), WM_APP_AI_TEST_DONE, WPARAM(0), LPARAM(0));
            }
        });
    }

    fn handle_action(&mut self, hwnd: HWND, action: Action) {
        match action {
            Action::Nav(tab) => {
                self.active_tab = tab;
                self.hover_hit_idx = None;
                if tab != 3 {
                    self.active_field = None;
                } else {
                    self.populate_ai_fields();
                }
            }
            Action::Minimize => unsafe {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
                return;
            },
            Action::Close => unsafe {
                let _ = DestroyWindow(hwnd);
                return;
            },
            Action::ReplaySplash => {
                let _ = thread::spawn(|| {
                    let _ = crate::splash::run_dual_arc_splash();
                });
                self.status_text = "正在重播开屏动画...".to_owned();
            }
            Action::SyncDict => self.trigger_sync(hwnd),
            Action::SetTheme(theme_id) => {
                self.config.theme = theme_id.to_owned();
                self.apply_dwm_theme(hwnd);
                self.save_and_reload(&format!("已切换至 {}", UiTheme::from_id(theme_id).display_name()));
            }
            Action::SetOpacity(v) => {
                self.config.glass_opacity = v.clamp(50, 95);
                self.save_and_reload(&format!("已调整液态玻璃烟色 {}%", self.config.glass_opacity));
            }
            Action::SetLayout(layout) => {
                self.config.candidate_layout = layout.to_owned();
                self.save_and_reload(if layout == "vertical" {
                    "已切换为竖向候选栏"
                } else {
                    "已切换为横向候选条"
                });
            }
            Action::SetPageSize(ps) => {
                self.config.page_size = match ps {
                    5 => 5,
                    9 => 9,
                    _ => 7,
                };
                self.save_and_reload(&format!("每页候选数已设为 {}", self.config.page_size));
            }
            Action::SetFontSize(sz) => {
                self.config.candidate_font_size = sz.clamp(14, 20);
                self.save_and_reload(&format!("候选字号已设为 {}pt", self.config.candidate_font_size));
            }
            Action::SetRadius(rad) => {
                self.config.candidate_radius = rad.clamp(6, 20);
                self.save_and_reload(&format!("候选圆角已设为 {}px", self.config.candidate_radius));
            }
            Action::SetScheme(scheme) => {
                self.config.scheme = scheme;
                self.save_and_reload(&format!("已切换方案：{}", scheme_display_name(scheme)));
            }
            Action::SetSmoothness(level) => {
                self.config.caret_smoothness = level.clamp(1, 3);
                self.save_and_reload("已调整光标丝滑阻尼");
            }
            Action::ToggleMixedEnglish => {
                self.config.mixed_english = !self.config.mixed_english;
                self.save_and_reload("已更新中英混输");
            }
            Action::ToggleFuzzy => {
                self.config.fuzzy_pinyin = !self.config.fuzzy_pinyin;
                self.save_and_reload("已更新模糊音");
            }
            Action::ToggleTypo => {
                self.config.enable_typo_correction = !self.config.enable_typo_correction;
                self.save_and_reload("已更新拼音纠错");
            }
            Action::ToggleDefaultChinese => {
                self.config.default_mode = if self.config.default_mode == InputMode::Chinese {
                    InputMode::English
                } else {
                    InputMode::Chinese
                };
                self.save_and_reload("已切换默认启动模式");
            }
            Action::ToggleOfflineOnly => {
                self.config.offline_only = !self.config.offline_only;
                self.save_and_reload(if self.config.offline_only {
                    "已开启离线模式"
                } else {
                    "已关闭离线模式（允许按需联网）"
                });
            }
            Action::SelectAiPreset(id) => {
                let p = find_preset(id);
                self.config.ai_provider = p.id.to_owned();
                if p.id != "custom" {
                    self.config.ai_endpoint = p.endpoint.to_owned();
                    self.config.ai_model = p.default_model.to_owned();
                    self.populate_ai_fields();
                }
                self.ai_test_status = TestStatus::Idle;
                self.status_text = format!("已选择 {}（粘贴 Key 后可测试连接）", p.display_name);
            }
            Action::SelectTargetLang(lang) => {
                self.config.translate_target_lang = lang.to_owned();
                self.save_and_reload("已切换翻译目标语种");
            }
            Action::SetDebounce(ms) => {
                self.config.aux_auto_debounce_ms = ms;
                self.save_and_reload("已更新翻译触发方式");
            }
            Action::SetTimeout(ms) => {
                self.config.ai_timeout_ms = ms;
                self.save_and_reload(&format!("已设置 AI 超时 {} 秒", ms / 1000));
            }
            Action::ToggleContinuation => {
                self.config.ai_continuation_enabled = !self.config.ai_continuation_enabled;
                self.save_and_reload("已更新智能续写开关");
            }
            Action::ToggleAiCache => {
                self.config.ai_cache_enabled = !self.config.ai_cache_enabled;
                self.save_and_reload("已更新翻译缓存开关");
            }
            Action::FocusField(idx) => {
                self.active_field = Some(idx.min(2));
            }
            Action::TestAi => self.trigger_ai_test(hwnd),
            Action::SaveAi => match self.collect_ai_fields_and_save() {
                Ok(()) => self.status_text = "AI 配置与加密密钥已保存并热生效".to_owned(),
                Err(e) => self.status_text = e,
            },
            Action::ClearApiKey => {
                self.config.clear_api_key();
                self.fields[2].set_text("");
                self.ai_test_status = TestStatus::Idle;
                self.save_and_reload("已清除加密 API Key");
            }
        }
        unsafe {
            let _ = InvalidateRect(hwnd, None, false);
        }
    }

    fn paint(&mut self, hwnd: HWND) {
        let theme = self.current_theme();
        let pal = palette_for(theme, self.config.glass_opacity);
        let Ok(rt) = self.d2d.ensure_rt(hwnd, self.win_w_px, self.win_h_px) else {
            return;
        };
        let mark_bmp = self.d2d.ensure_mark_bitmap(&rt, theme);

        let mk = |c: D2D1_COLOR_F| unsafe { rt.CreateSolidColorBrush(&c, None).ok() };
        let (
            Some(br_rail),
            Some(br_inset),
            Some(br_input),
            Some(br_border),
            Some(br_rim),
            Some(br_hairline),
            Some(br_accent),
            Some(br_accent_soft),
            Some(br_accent_rim),
            Some(br_gold),
            Some(br_btn_text),
            Some(br_success),
            Some(br_success_bg),
            Some(br_danger),
            Some(br_danger_bg),
            Some(br_text),
            Some(br_sec),
            Some(br_muted),
            Some(br_sw_off),
            Some(br_sw_knob),
        ) = (
            mk(pal.rail),
            mk(pal.inset),
            mk(pal.input),
            mk(pal.border),
            mk(pal.spec_rim),
            mk(pal.hairline),
            mk(pal.accent),
            mk(pal.accent_soft),
            mk(pal.accent_rim),
            mk(pal.gold),
            mk(pal.btn_text),
            mk(pal.success),
            mk(pal.success_bg),
            mk(pal.danger),
            mk(pal.danger_bg),
            mk(pal.text),
            mk(pal.sec),
            mk(pal.muted),
            mk(pal.sw_off),
            mk(pal.sw_knob),
        )
        else {
            return;
        };

        let prev_hover = self.hover_hit_idx;
        let mouse = self.mouse_dip;
        self.hits.clear();

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&pal.canvas));

            // 0. Liquid ambient moon washes
            let neb_a = [
                D2D1_GRADIENT_STOP { position: 0.0, color: pal.neb_a },
                D2D1_GRADIENT_STOP { position: 1.0, color: c_rgba(0, 0, 0, 0.0) },
            ];
            let na_pt = D2D_POINT_2F { x: WIN_W_DIP - 180.0, y: 80.0 };
            if let Some(na) = emblem::make_radial_aura(&rt, na_pt, 420.0, &neb_a) {
                rt.FillEllipse(&D2D1_ELLIPSE { point: na_pt, radiusX: 420.0, radiusY: 420.0 }, &na);
            }
            let neb_b = [
                D2D1_GRADIENT_STOP { position: 0.0, color: pal.neb_b },
                D2D1_GRADIENT_STOP { position: 1.0, color: c_rgba(0, 0, 0, 0.0) },
            ];
            let nb_pt = D2D_POINT_2F { x: RAIL_W + 190.0, y: WIN_H_DIP - 70.0 };
            if let Some(nb) = emblem::make_radial_aura(&rt, nb_pt, 360.0, &neb_b) {
                rt.FillEllipse(&D2D1_ELLIPSE { point: nb_pt, radiusX: 360.0, radiusY: 360.0 }, &nb);
            }

            // 1. Left Rail (108 DIP)
            rt.FillRectangle(
                &D2D_RECT_F { left: 0.0, top: 0.0, right: RAIL_W, bottom: WIN_H_DIP },
                &br_rail,
            );
            rt.DrawLine(
                D2D_POINT_2F { x: RAIL_W, y: 0.0 },
                D2D_POINT_2F { x: RAIL_W, y: WIN_H_DIP },
                &br_hairline,
                1.0,
                None,
            );

            // Prominent high-contrast top-left trademark medallion (#2)
            let med_c = D2D_POINT_2F { x: RAIL_W * 0.5, y: 54.0 };
            let glow_stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: c_rgba(255, 92, 128, if theme.is_light() { 0.22 } else { 0.34 }) },
                D2D1_GRADIENT_STOP { position: 1.0, color: c_rgba(0, 0, 0, 0.0) },
            ];
            if let Some(mg) = emblem::make_radial_aura(&rt, med_c, 46.0, &glow_stops) {
                rt.FillEllipse(&D2D1_ELLIPSE { point: med_c, radiusX: 46.0, radiusY: 46.0 }, &mg);
            }
            let plate = RectF::new(18.0, 18.0, 72.0, 72.0);
            if let Ok(br_plate) = rt.CreateSolidColorBrush(&c_rgba(0x0B, 0x08, 0x10, 0.90), None) {
                rt.FillRoundedRectangle(&plate.rounded(20.0), &br_plate);
            }
            rt.DrawRoundedRectangle(&plate.rounded(20.0), &br_accent_rim, 1.3, None);
            if let Some(ref bmp) = mark_bmp {
                rt.DrawBitmap(
                    bmp,
                    Some(&D2D_RECT_F { left: 20.0, top: 20.0, right: 88.0, bottom: 88.0 }),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
            self.d2d.draw_text_centered(&rt, "DAIMON", &self.d2d.fmt_brand, RectF::new(4.0, 96.0, RAIL_W - 8.0, 18.0), &br_gold);
            emblem::draw_star_divider(&self.d2d.factory, &rt, 18.0, RAIL_W - 18.0, 124.0, 2.2, pal.border, &br_gold);

            // Original 4 tab names — zero Game Shield (#3, #13)
            let nav_names = ["总览", "外观", "词库", "AI"];
            for (idx, lbl) in nav_names.iter().enumerate() {
                let r = RectF::new(14.0, 146.0 + idx as f32 * 66.0, 80.0, 54.0);
                let active = idx == self.active_tab;
                let hovered = prev_hover == Some(self.hits.len());
                if active {
                    if let Some(bar_grad) = self.d2d.make_vertical_gradient(&rt, r.y + 10.0, r.y + r.h - 10.0, pal.accent, pal.gold) {
                        rt.FillRoundedRectangle(&RectF::new(2.0, r.y + 10.0, 3.5, r.h - 20.0).rounded(1.75), &bar_grad);
                    }
                    rt.FillRoundedRectangle(&r.rounded(14.0), &br_accent_soft);
                    rt.DrawRoundedRectangle(&r.rounded(14.0), &br_accent_rim, 1.0, None);
                } else if hovered {
                    rt.FillRoundedRectangle(&r.rounded(14.0), &br_inset);
                    rt.DrawRoundedRectangle(&r.rounded(14.0), &br_border, 0.9, None);
                }
                let ic_col = if active { &br_gold } else { &br_sec };
                draw_rail_icon(&rt, idx, D2D_POINT_2F { x: r.x + r.w * 0.5, y: r.y + 20.0 }, ic_col, if active { &br_accent } else { &br_muted });
                self.d2d.draw_text_centered(&rt, lbl, &self.d2d.fmt_micro, RectF::new(r.x, r.y + 33.0, r.w, 16.0), if active { &br_text } else { &br_muted });
                self.hits.push(HitItem { rect: r, action: Action::Nav(idx) });
            }

            // Quick 3-skin orb switcher
            let orb_specs = [
                ("crimson_obsidian", c_rgb(0xE8, 0x3E, 0x5C)),
                ("amethyst_night", c_rgb(0xA6, 0x7C, 0xFF)),
                ("ivory_gold", c_rgb(0xF5, 0xEC, 0xDA)),
            ];
            for (i, (id, col)) in orb_specs.iter().enumerate() {
                let cx = 28.0 + i as f32 * 26.0;
                let cy = WIN_H_DIP - 74.0;
                let sel = theme == UiTheme::from_id(id);
                if let Ok(br_o) = rt.CreateSolidColorBrush(col, None) {
                    rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: 7.0, radiusY: 7.0 }, &br_o);
                }
                if sel {
                    rt.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: 10.2, radiusY: 10.2 }, &br_gold, 1.3, None);
                } else {
                    rt.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: 7.2, radiusY: 7.2 }, &br_border, 0.8, None);
                }
                self.hits.push(HitItem {
                    rect: RectF::new(cx - 11.0, cy - 11.0, 22.0, 22.0),
                    action: Action::SetTheme(id),
                });
            }

            // Bottom daemon online indicator pill
            let online = self.stats.is_some();
            let sb = RectF::new(19.0, WIN_H_DIP - 44.0, RAIL_W - 38.0, 24.0);
            rt.FillRoundedRectangle(&sb.rounded(12.0), if online { &br_success_bg } else { &br_danger_bg });
            rt.FillEllipse(
                &D2D1_ELLIPSE { point: D2D_POINT_2F { x: sb.x + 13.0, y: sb.y + 12.0 }, radiusX: 3.5, radiusY: 3.5 },
                if online { &br_success } else { &br_danger },
            );
            self.d2d.draw_text(&rt, if online { "在线" } else { "离线" }, &self.d2d.fmt_micro, RectF::new(sb.x + 24.0, sb.y + 5.0, sb.w - 28.0, 14.0), if online { &br_success } else { &br_danger });

            // 2. Active page
            match self.active_tab {
                0 => self.paint_overview(
                    &rt, &pal, mouse, prev_hover, &br_border, &br_rim, &br_hairline,
                    &br_accent, &br_gold, &br_btn_text, &br_success, &br_success_bg,
                    &br_danger, &br_danger_bg, &br_text, &br_sec, &br_muted, &br_sw_off, &br_sw_knob,
                ),
                1 => self.paint_appearance(
                    &rt, &pal, mouse, prev_hover, &br_inset, &br_border, &br_rim, &br_hairline,
                    &br_accent, &br_accent_soft, &br_accent_rim, &br_gold, &br_btn_text,
                    &br_text, &br_sec, &br_muted, &br_sw_off, &br_sw_knob,
                ),
                2 => self.paint_lexicon(
                    &rt, &pal, mouse, prev_hover, &br_inset, &br_border, &br_rim, &br_hairline,
                    &br_gold, &br_btn_text, &br_success, &br_success_bg, &br_text, &br_sec, &br_muted,
                ),
                _ => self.paint_ai(
                    &rt, &pal, mouse, prev_hover, &br_rail, &br_inset, &br_input, &br_border,
                    &br_rim, &br_hairline, &br_accent, &br_accent_soft, &br_accent_rim, &br_gold,
                    &br_btn_text, &br_success, &br_success_bg, &br_danger, &br_danger_bg,
                    &br_text, &br_sec, &br_muted,
                ),
            }

            // Minimal frameless window chrome controls (minimize + close)
            let min_r = RectF::new(WIN_W_DIP - 74.0, 14.0, 26.0, 26.0);
            let cls_r = RectF::new(WIN_W_DIP - 42.0, 14.0, 26.0, 26.0);
            let min_hov = prev_hover == Some(self.hits.len());
            rt.FillRoundedRectangle(&min_r.rounded(13.0), if min_hov { &br_inset } else { &br_hairline });
            rt.DrawLine(D2D_POINT_2F { x: min_r.x + 8.0, y: min_r.y + 13.0 }, D2D_POINT_2F { x: min_r.x + 18.0, y: min_r.y + 13.0 }, &br_sec, 1.3, None);
            self.hits.push(HitItem { rect: min_r, action: Action::Minimize });

            let cls_hov = prev_hover == Some(self.hits.len());
            rt.FillRoundedRectangle(&cls_r.rounded(13.0), if cls_hov { &br_danger_bg } else { &br_hairline });
            let c_br = if cls_hov { &br_danger } else { &br_sec };
            rt.DrawLine(D2D_POINT_2F { x: cls_r.x + 8.5, y: cls_r.y + 8.5 }, D2D_POINT_2F { x: cls_r.x + 17.5, y: cls_r.y + 17.5 }, c_br, 1.3, None);
            rt.DrawLine(D2D_POINT_2F { x: cls_r.x + 17.5, y: cls_r.y + 8.5 }, D2D_POINT_2F { x: cls_r.x + 8.5, y: cls_r.y + 17.5 }, c_br, 1.3, None);
            self.hits.push(HitItem { rect: cls_r, action: Action::Close });

            // Subtle outer liquid glass border frame
            rt.DrawRoundedRectangle(
                &RectF::new(0.5, 0.5, WIN_W_DIP - 1.0, WIN_H_DIP - 1.0).rounded(12.0),
                &br_border,
                1.0,
                None,
            );

            // Quiet bottom status text
            let strip_w = if self.active_tab == 3 { SPLIT_MAIN_W } else { MAIN_W };
            self.d2d.draw_text(&rt, &self.status_text, &self.d2d.fmt_micro, RectF::new(MAIN_X, WIN_H_DIP - 24.0, strip_w, 16.0), &br_muted);

            if rt.EndDraw(None, None).is_err() {
                self.d2d.rt = None;
                self.d2d.mark_bmp = None;
            }
        }
    }

    // -------------------------------------------------------------------------
    // Tab 0: 总览 (#4, #5, #6, #7, #8, #9, #10)
    // -------------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    fn paint_overview(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        pal: &Palette,
        mouse: (f32, f32),
        prev_hover: Option<usize>,
        br_border: &ID2D1SolidColorBrush,
        br_rim: &ID2D1SolidColorBrush,
        br_hairline: &ID2D1SolidColorBrush,
        br_accent: &ID2D1SolidColorBrush,
        br_gold: &ID2D1SolidColorBrush,
        br_btn_text: &ID2D1SolidColorBrush,
        br_success: &ID2D1SolidColorBrush,
        br_success_bg: &ID2D1SolidColorBrush,
        br_danger: &ID2D1SolidColorBrush,
        br_danger_bg: &ID2D1SolidColorBrush,
        br_text: &ID2D1SolidColorBrush,
        br_sec: &ID2D1SolidColorBrush,
        br_muted: &ID2D1SolidColorBrush,
        br_sw_off: &ID2D1SolidColorBrush,
        br_sw_knob: &ID2D1SolidColorBrush,
    ) {
        let stats = self.stats.clone();
        let mem_mb = stats.as_ref().map(|s| s.working_set_kb as f64 / 1024.0).unwrap_or(0.0);
        let lat_us = stats.as_ref().map(|s| s.avg_key_latency_us).unwrap_or(0);
        let dict_n = stats.as_ref().map(|s| s.dict_entries).unwrap_or(0);
        let learned_n = stats.as_ref().map(|s| s.learned_words).unwrap_or(0);
        let online = stats.is_some();

        // #4 Sculpted italic serif DAIMON metallic wordmark (no Chinese title/subtitle, no top-right buttons #5)
        if let Some((layout, _)) = self.d2d.layout("D A I M O N", &self.d2d.fmt_wordmark, 380.0, 48.0) {
            unsafe {
                if let Ok(br_glow) = rt.CreateSolidColorBrush(&c_rgba(0xE8, 0x3E, 0x5C, 0.28), None) {
                    rt.DrawTextLayout(D2D_POINT_2F { x: MAIN_X + 1.0, y: 24.0 }, &layout, &br_glow, D2D1_DRAW_TEXT_OPTIONS_CLIP);
                }
                if let Some(wg) = self.d2d.make_vertical_gradient(rt, 22.0, 62.0, pal.wordmark_top, pal.wordmark_bot) {
                    rt.DrawTextLayout(D2D_POINT_2F { x: MAIN_X, y: 22.0 }, &layout, &wg, D2D1_DRAW_TEXT_OPTIONS_CLIP);
                } else {
                    rt.DrawTextLayout(D2D_POINT_2F { x: MAIN_X, y: 22.0 }, &layout, br_text, D2D1_DRAW_TEXT_OPTIONS_CLIP);
                }
            }
        }

        // Row 1 (58% : 42%)
        let gap = 20.0;
        let row1_y = 82.0;
        let row1_h = 330.0;
        let left_w = ((MAIN_W - gap) * 0.56).round();
        let right_w = MAIN_W - gap - left_w;

        // #7 Real-Time Crimson Translucent Glass Vial Card
        let hero = RectF::new(MAIN_X, row1_y, left_w, row1_h);
        self.d2d.draw_liquid_card(rt, hero, CARD_RADIUS, pal, mouse, br_border, br_rim);
        self.d2d.draw_text(rt, "常驻内存", &self.d2d.fmt_heading, RectF::new(hero.x + 26.0, hero.y + 22.0, 140.0, 22.0), br_sec);

        let phase = self.vial_start.elapsed().as_secs_f32();
        let fill_ratio = if online {
            (self.vial_display_mb / 50.0).clamp(0.08, 0.96)
        } else {
            0.05
        };
        let vial_rect = RectF::new(hero.x + 42.0, hero.y + 62.0, 146.0, 224.0);
        draw_crimson_glass_vial(rt, &self.d2d.factory, vial_rect, fill_ratio, phase, online, pal);

        let info_x = vial_rect.x + vial_rect.w + 38.0;
        let hero_num = if online { format!("{mem_mb:.1} MB") } else { "-- MB".to_owned() };
        self.d2d.draw_text(rt, &hero_num, &self.d2d.fmt_hero, RectF::new(info_x, hero.y + 92.0, 240.0, 46.0), br_text);

        let mem_ok = !online || mem_mb <= 35.0;
        let badge_r = RectF::new(info_x, hero.y + 148.0, 134.0, 24.0);
        unsafe { rt.FillRoundedRectangle(&badge_r.rounded(12.0), if !online { br_danger_bg } else if mem_ok { br_success_bg } else { br_danger_bg }); }
        self.d2d.draw_text_centered(
            rt,
            if !online { "守护离线" } else if mem_ok { "✓ 低于 35MB 红线" } else { "⚠ 内存偏高" },
            &self.d2d.fmt_micro,
            badge_r,
            if !online { br_danger } else if mem_ok { br_success } else { br_danger },
        );

        self.d2d.draw_text(rt, &format!("击键延迟  {lat_us} us"), &self.d2d.fmt_small, RectF::new(info_x, hero.y + 196.0, 220.0, 20.0), br_sec);
        self.d2d.draw_text(rt, "映射方式  OS mmap 零拷贝", &self.d2d.fmt_small, RectF::new(info_x, hero.y + 222.0, 220.0, 20.0), br_muted);
        self.d2d.draw_text(rt, "仅打开本面板时实时监测", &self.d2d.fmt_micro, RectF::new(info_x, hero.y + 252.0, 220.0, 18.0), br_muted);

        // #6 Top-Right `预览` Card (only "预览" title + Daimon motto + skin & layout)
        let aux = RectF::new(MAIN_X + left_w + gap, row1_y, right_w, row1_h);
        self.d2d.draw_liquid_card(rt, aux, CARD_RADIUS, pal, mouse, br_border, br_rim);
        self.d2d.draw_text(rt, "预览", &self.d2d.fmt_heading, RectF::new(aux.x + 24.0, aux.y + 22.0, 120.0, 22.0), br_sec);

        let is_vertical = self.config.candidate_layout == "vertical";
        let pv_h = if is_vertical { 134.0 } else { 88.0 };
        let pv_y = aux.y + if is_vertical { 62.0 } else { 86.0 };
        let pv = RectF::new(aux.x + 24.0, pv_y, aux.w - 48.0, pv_h);
        draw_candidate_preview(
            &self.d2d.factory,
            rt,
            &self.d2d,
            pv,
            self.current_theme(),
            self.config.glass_opacity,
            self.config.candidate_radius,
            is_vertical,
            false,
        );

        let meta_y = aux.y + 232.0;
        unsafe {
            rt.DrawLine(D2D_POINT_2F { x: aux.x + 24.0, y: meta_y - 12.0 }, D2D_POINT_2F { x: aux.x + aux.w - 24.0, y: meta_y - 12.0 }, br_hairline, 1.0, None);
            rt.DrawLine(D2D_POINT_2F { x: aux.x + 24.0, y: meta_y + 30.0 }, D2D_POINT_2F { x: aux.x + aux.w - 24.0, y: meta_y + 30.0 }, br_hairline, 1.0, None);
        }
        self.d2d.draw_text(rt, "当前皮肤", &self.d2d.fmt_small, RectF::new(aux.x + 24.0, meta_y, 84.0, 18.0), br_muted);
        self.d2d.draw_text(rt, self.current_theme().display_name(), &self.d2d.fmt_small, RectF::new(aux.x + aux.w - 118.0, meta_y, 94.0, 18.0), br_text);
        self.d2d.draw_text(rt, "排布方案", &self.d2d.fmt_small, RectF::new(aux.x + 24.0, meta_y + 42.0, 84.0, 18.0), br_muted);
        self.d2d.draw_text(
            rt,
            &format!("{} · {}", if is_vertical { "竖向" } else { "横向" }, scheme_short_name(self.config.scheme)),
            &self.d2d.fmt_small,
            RectF::new(aux.x + aux.w - 118.0, meta_y + 42.0, 94.0, 18.0),
            br_text,
        );

        // Row 2: 1 : 1 : 1 Clean Summary Cards (#8, #9, #10)
        let row2_y = row1_y + row1_h + gap;
        let row2_h = WIN_H_DIP - row2_y - 36.0;
        let cw = (MAIN_W - gap * 2.0) / 3.0;

        // #8 Unified Lexicon Data Card (NO donut ring)
        let c1 = RectF::new(MAIN_X, row2_y, cw, row2_h);
        self.d2d.draw_liquid_card(rt, c1, CARD_RADIUS, pal, mouse, br_border, br_rim);
        self.d2d.draw_text(rt, "词库", &self.d2d.fmt_heading, RectF::new(c1.x + 24.0, c1.y + 20.0, 120.0, 22.0), br_sec);
        let total_lbl = if dict_n >= 10_000 { format!("{:.1}W", dict_n as f64 / 10_000.0) } else { format!("{dict_n}") };
        self.d2d.draw_text(rt, &total_lbl, &self.d2d.fmt_hero, RectF::new(c1.x + 24.0, c1.y + 52.0, cw - 48.0, 46.0), br_text);
        self.d2d.draw_text(rt, &format!("快照 {:.1} MB  ·  个人习惯 {learned_n} 条", self.snapshot_size_mb), &self.d2d.fmt_small, RectF::new(c1.x + 24.0, c1.y + 106.0, cw - 48.0, 20.0), br_muted);
        let sync_btn = RectF::new(c1.x + 24.0, c1.y + row2_h - 52.0, cw - 48.0, 34.0);
        let sy_hov = prev_hover == Some(self.hits.len());
        self.d2d.draw_liquid_button(rt, sync_btn, if self.sync_running { "正在同步..." } else { "同步词库" }, false, sy_hov, pal, br_border, br_rim, br_text, br_btn_text);
        self.hits.push(HitItem { rect: sync_btn, action: Action::SyncDict });

        // #9 Connected AI Name ONLY
        let c2 = RectF::new(MAIN_X + cw + gap, row2_y, cw, row2_h);
        self.d2d.draw_liquid_card(rt, c2, CARD_RADIUS, pal, mouse, br_border, br_rim);
        self.d2d.draw_text(rt, "AI", &self.d2d.fmt_heading, RectF::new(c2.x + 24.0, c2.y + 20.0, 80.0, 22.0), br_sec);
        let preset = find_preset(&self.config.ai_provider);
        let ai_connected = !preset.requires_key || self.config.has_api_key();
        let ai_name = if ai_connected { preset.display_name } else { "未接入" };
        self.d2d.draw_text_centered(
            rt,
            ai_name,
            &self.d2d.fmt_wordmark,
            RectF::new(c2.x + 16.0, c2.y + 62.0, cw - 32.0, 68.0),
            if ai_connected { br_text } else { br_muted },
        );
        self.hits.push(HitItem { rect: c2, action: Action::Nav(3) });

        // #10 Standalone Offline Mode Card (NO game shield text/rules)
        let c3 = RectF::new(MAIN_X + (cw + gap) * 2.0, row2_y, cw, row2_h);
        self.d2d.draw_liquid_card(rt, c3, CARD_RADIUS, pal, mouse, br_border, br_rim);
        self.d2d.draw_text(rt, "离线模式", &self.d2d.fmt_heading, RectF::new(c3.x + 24.0, c3.y + 20.0, 140.0, 22.0), br_sec);
        self.d2d.draw_text(
            rt,
            if self.config.offline_only { "已开启" } else { "已关闭" },
            &self.d2d.fmt_hero,
            RectF::new(c3.x + 24.0, c3.y + 60.0, 180.0, 44.0),
            if self.config.offline_only { br_gold } else { br_text },
        );
        let sw = RectF::new(c3.x + 24.0, c3.y + row2_h - 54.0, 58.0, 30.0);
        draw_toggle(rt, sw, self.config.offline_only, br_accent, br_sw_off, br_sw_knob);
        self.hits.push(HitItem { rect: sw, action: Action::ToggleOfflineOnly });
    }

    // -------------------------------------------------------------------------
    // Tab 1: 外观 (#11, #18, #21)
    // -------------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    fn paint_appearance(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        pal: &Palette,
        mouse: (f32, f32),
        prev_hover: Option<usize>,
        br_inset: &ID2D1SolidColorBrush,
        br_border: &ID2D1SolidColorBrush,
        br_rim: &ID2D1SolidColorBrush,
        br_hairline: &ID2D1SolidColorBrush,
        br_accent: &ID2D1SolidColorBrush,
        br_accent_soft: &ID2D1SolidColorBrush,
        br_accent_rim: &ID2D1SolidColorBrush,
        br_gold: &ID2D1SolidColorBrush,
        br_btn_text: &ID2D1SolidColorBrush,
        br_text: &ID2D1SolidColorBrush,
        br_sec: &ID2D1SolidColorBrush,
        br_muted: &ID2D1SolidColorBrush,
        br_sw_off: &ID2D1SolidColorBrush,
        br_sw_knob: &ID2D1SolidColorBrush,
    ) {
        self.d2d.draw_text(rt, "外观与输入", &self.d2d.fmt_title, RectF::new(MAIN_X, 24.0, 280.0, 30.0), br_text);
        self.d2d.draw_text(rt, "液态玻璃烟色 · 候选框参数 · 7 种输入方案即时生效", &self.d2d.fmt_small, RectF::new(MAIN_X, 54.0, 420.0, 18.0), br_muted);

        let gap = 18.0;
        let lw = ((MAIN_W - gap) * 0.68).round();
        let rw = MAIN_W - gap - lw;
        let top_y = 86.0;
        let card_h = WIN_H_DIP - top_y - 36.0;

        let left = RectF::new(MAIN_X, top_y, lw, card_h);
        self.d2d.draw_liquid_card(rt, left, CARD_RADIUS, pal, mouse, br_border, br_rim);

        // 3 Skins
        self.d2d.draw_text(rt, "皮肤", &self.d2d.fmt_heading, RectF::new(left.x + 24.0, left.y + 18.0, 120.0, 20.0), br_sec);
        let skins = [
            ("crimson_obsidian", UiTheme::CrimsonObsidian, "绯黑 · 血月"),
            ("amethyst_night", UiTheme::AmethystNight, "紫黑 · 幽月"),
            ("ivory_gold", UiTheme::IvoryGold, "白金 · 圣月"),
        ];
        let tw = (left.w - 48.0 - 24.0) / 3.0;
        let cur_t = self.current_theme();
        for (i, (id, t, name)) in skins.iter().enumerate() {
            let tr = RectF::new(left.x + 24.0 + i as f32 * (tw + 12.0), left.y + 44.0, tw, 112.0);
            let sel = cur_t == *t;
            unsafe {
                rt.FillRoundedRectangle(&tr.rounded(12.0), if sel { br_accent_soft } else { br_inset });
                rt.DrawRoundedRectangle(&tr.rounded(12.0), if sel { br_accent_rim } else { br_border }, if sel { 1.3 } else { 1.0 }, None);
            }
            draw_candidate_preview(
                &self.d2d.factory,
                rt,
                &self.d2d,
                RectF::new(tr.x + 8.0, tr.y + 8.0, tr.w - 16.0, 66.0),
                *t,
                self.config.glass_opacity,
                self.config.candidate_radius,
                false,
                true,
            );
            self.d2d.draw_text_centered(rt, name, &self.d2d.fmt_small, RectF::new(tr.x, tr.y + 82.0, tr.w, 22.0), if sel { br_gold } else { br_text });
            self.hits.push(HitItem { rect: tr, action: Action::SetTheme(id) });
        }

        // Liquid Glass Smoke Opacity (#21)
        let row_op_y = left.y + 174.0;
        self.d2d.draw_text(rt, &format!("液态玻璃烟色浓度  {}%", self.config.glass_opacity), &self.d2d.fmt_heading, RectF::new(left.x + 24.0, row_op_y, 260.0, 20.0), br_sec);
        for (i, (pct, lbl)) in [(55u8, "通透"), (68, "轻雾"), (80, "标准"), (88, "深邃"), (95, "浓郁")].into_iter().enumerate() {
            let pr = RectF::new(left.x + 24.0 + i as f32 * 108.0, row_op_y + 28.0, 98.0, 30.0);
            let sel = (self.config.glass_opacity as i32 - pct as i32).abs() <= 4;
            self.draw_pill(rt, pr, lbl, sel, br_accent_soft, br_inset, br_accent_rim, br_border, br_gold, br_sec);
            self.hits.push(HitItem { rect: pr, action: Action::SetOpacity(pct) });
        }

        // Layout + Page Size (#11)
        let row_ly = left.y + 252.0;
        self.d2d.draw_text(rt, "候选排布", &self.d2d.fmt_heading, RectF::new(left.x + 24.0, row_ly, 120.0, 20.0), br_sec);
        for (i, (id, lbl)) in [("horizontal", "横向"), ("vertical", "竖向")].into_iter().enumerate() {
            let pr = RectF::new(left.x + 24.0 + i as f32 * 96.0, row_ly + 28.0, 86.0, 30.0);
            let sel = self.config.candidate_layout == id;
            self.draw_pill(rt, pr, lbl, sel, br_accent_soft, br_inset, br_accent_rim, br_border, br_gold, br_sec);
            self.hits.push(HitItem { rect: pr, action: Action::SetLayout(id) });
        }
        self.d2d.draw_text(rt, "每页候选数", &self.d2d.fmt_heading, RectF::new(left.x + 266.0, row_ly, 120.0, 20.0), br_sec);
        for (i, ps) in [5u8, 7, 9].into_iter().enumerate() {
            let pr = RectF::new(left.x + 266.0 + i as f32 * 88.0, row_ly + 28.0, 78.0, 30.0);
            let sel = self.config.page_size == ps;
            self.draw_pill(rt, pr, &format!("{ps} 项"), sel, br_accent_soft, br_inset, br_accent_rim, br_border, br_gold, br_sec);
            self.hits.push(HitItem { rect: pr, action: Action::SetPageSize(ps) });
        }

        // Font Size + Corner Radius (#11)
        let row_fr = left.y + 330.0;
        self.d2d.draw_text(rt, "候选字号", &self.d2d.fmt_heading, RectF::new(left.x + 24.0, row_fr, 120.0, 20.0), br_sec);
        for (i, (fs, lbl)) in [(14u8, "紧凑"), (16, "标准"), (19, "大字")].into_iter().enumerate() {
            let pr = RectF::new(left.x + 24.0 + i as f32 * 76.0, row_fr + 28.0, 68.0, 30.0);
            let sel = (self.config.candidate_font_size as i32 - fs as i32).abs() <= 1;
            self.draw_pill(rt, pr, lbl, sel, br_accent_soft, br_inset, br_accent_rim, br_border, br_gold, br_sec);
            self.hits.push(HitItem { rect: pr, action: Action::SetFontSize(fs) });
        }
        self.d2d.draw_text(rt, "圆角弧度", &self.d2d.fmt_heading, RectF::new(left.x + 266.0, row_fr, 120.0, 20.0), br_sec);
        for (i, (rad, lbl)) in [(6u8, "方棱"), (12, "适中"), (18, "润圆")].into_iter().enumerate() {
            let pr = RectF::new(left.x + 266.0 + i as f32 * 88.0, row_fr + 28.0, 78.0, 30.0);
            let sel = (self.config.candidate_radius as i32 - rad as i32).abs() <= 2;
            self.draw_pill(rt, pr, lbl, sel, br_accent_soft, br_inset, br_accent_rim, br_border, br_gold, br_sec);
            self.hits.push(HitItem { rect: pr, action: Action::SetRadius(rad) });
        }

        // All 7 Input Schemes (#18)
        let row_sc = left.y + 412.0;
        self.d2d.draw_text(rt, "输入方案（含五笔与多语种）", &self.d2d.fmt_heading, RectF::new(left.x + 24.0, row_sc, 280.0, 20.0), br_sec);
        let schemes = [
            (PinyinScheme::FullPinyin, "全拼"),
            (PinyinScheme::Xiaohe, "小鹤双拼"),
            (PinyinScheme::Ziranma, "自然码"),
            (PinyinScheme::Microsoft, "微软双拼"),
            (PinyinScheme::Wubi86, "五笔 86"),
            (PinyinScheme::JapaneseRomaji, "日语罗马音"),
            (PinyinScheme::Korean2Set, "韩语"),
        ];
        for (i, (sc, lbl)) in schemes.into_iter().enumerate() {
            let row = i / 4;
            let col = i % 4;
            let pr = RectF::new(left.x + 24.0 + col as f32 * 136.0, row_sc + 28.0 + row as f32 * 38.0, 126.0, 30.0);
            let sel = self.config.scheme == sc;
            self.draw_pill(rt, pr, lbl, sel, br_accent_soft, br_inset, br_accent_rim, br_border, br_gold, br_sec);
            self.hits.push(HitItem { rect: pr, action: Action::SetScheme(sc) });
        }

        // Caret Damping
        let row_cm = left.y + 516.0;
        self.d2d.draw_text(rt, "光标阻尼", &self.d2d.fmt_heading, RectF::new(left.x + 24.0, row_cm + 5.0, 90.0, 20.0), br_sec);
        for (i, (lv, lbl)) in [(1u8, "极速"), (2u8, "标准"), (3u8, "柔和")].into_iter().enumerate() {
            let pr = RectF::new(left.x + 120.0 + i as f32 * 96.0, row_cm, 86.0, 30.0);
            let sel = self.config.caret_smoothness == lv;
            self.draw_pill(rt, pr, lbl, sel, br_accent_soft, br_inset, br_accent_rim, br_border, br_gold, br_sec);
            self.hits.push(HitItem { rect: pr, action: Action::SetSmoothness(lv) });
        }

        // Right Toggle Column
        let right = RectF::new(MAIN_X + lw + gap, top_y, rw, card_h);
        self.d2d.draw_liquid_card(rt, right, CARD_RADIUS, pal, mouse, br_border, br_rim);
        self.d2d.draw_text(rt, "输入行为", &self.d2d.fmt_heading, RectF::new(right.x + 22.0, right.y + 18.0, 160.0, 22.0), br_sec);
        let toggles = [
            ("中英混输", "防止 what / GitHub 被误切", self.config.mixed_english, Action::ToggleMixedEnglish),
            ("模糊音", "z/zh · c/ch · s/sh · l/n", self.config.fuzzy_pinyin, Action::ToggleFuzzy),
            ("拼音纠错", "邻键容错 · 换位 · 漏 g", self.config.enable_typo_correction, Action::ToggleTypo),
            ("默认中文", "新窗口初始为中文模式", self.config.default_mode == InputMode::Chinese, Action::ToggleDefaultChinese),
            ("离线模式", "禁止任何后台联网请求", self.config.offline_only, Action::ToggleOfflineOnly),
        ];
        for (i, (title, sub, on, act)) in toggles.into_iter().enumerate() {
            let ry = right.y + 58.0 + i as f32 * 76.0;
            if i > 0 {
                unsafe { rt.DrawLine(D2D_POINT_2F { x: right.x + 22.0, y: ry - 12.0 }, D2D_POINT_2F { x: right.x + right.w - 22.0, y: ry - 12.0 }, br_hairline, 1.0, None); }
            }
            self.d2d.draw_text(rt, title, &self.d2d.fmt_body_bold, RectF::new(right.x + 22.0, ry, right.w - 92.0, 20.0), br_text);
            self.d2d.draw_text(rt, sub, &self.d2d.fmt_micro, RectF::new(right.x + 22.0, ry + 22.0, right.w - 92.0, 16.0), br_muted);
            let sw = RectF::new(right.x + right.w - 64.0, ry + 8.0, 42.0, 22.0);
            draw_toggle(rt, sw, on, br_accent, br_sw_off, br_sw_knob);
            self.hits.push(HitItem { rect: sw, action: act });
        }

        let rp = RectF::new(right.x + 22.0, right.y + card_h - 60.0, right.w - 44.0, 36.0);
        let rp_hov = prev_hover == Some(self.hits.len());
        self.d2d.draw_liquid_button(rt, rp, "重播开屏动画", false, rp_hov, pal, br_border, br_rim, br_gold, br_btn_text);
        self.hits.push(HitItem { rect: rp, action: Action::ReplaySplash });
    }

    // -------------------------------------------------------------------------
    // Tab 2: 词库
    // -------------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    fn paint_lexicon(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        pal: &Palette,
        mouse: (f32, f32),
        prev_hover: Option<usize>,
        br_inset: &ID2D1SolidColorBrush,
        br_border: &ID2D1SolidColorBrush,
        br_rim: &ID2D1SolidColorBrush,
        br_hairline: &ID2D1SolidColorBrush,
        br_gold: &ID2D1SolidColorBrush,
        br_btn_text: &ID2D1SolidColorBrush,
        br_success: &ID2D1SolidColorBrush,
        br_success_bg: &ID2D1SolidColorBrush,
        br_text: &ID2D1SolidColorBrush,
        br_sec: &ID2D1SolidColorBrush,
        br_muted: &ID2D1SolidColorBrush,
    ) {
        self.d2d.draw_text(rt, "词库与习惯", &self.d2d.fmt_title, RectF::new(MAIN_X, 24.0, 280.0, 30.0), br_text);
        self.d2d.draw_text(rt, "外部雾凇拼音按需拉取并 mmap 只读映射 · 支持 wubi86.txt 自定义码表", &self.d2d.fmt_small, RectF::new(MAIN_X, 54.0, 520.0, 18.0), br_muted);

        let dict_n = self.stats.as_ref().map(|s| s.dict_entries).unwrap_or(0);
        let learned_n = self.stats.as_ref().map(|s| s.learned_words).unwrap_or(0);

        let bar = RectF::new(MAIN_X, 88.0, MAIN_W, 108.0);
        self.d2d.draw_liquid_card(rt, bar, CARD_RADIUS, pal, mouse, br_border, br_rim);
        let seg_w = bar.w / 4.0;
        let kpis = [
            ("总词条", format!("{dict_n}"), "≤ 6 音节精简索引"),
            ("快照体积", format!("{:.1} MB", self.snapshot_size_mb), "OS 共享只读页"),
            ("个人习惯", format!("{learned_n} 条"), "实时记录 · 防压制整词"),
            ("加载方式", "OS mmap".to_owned(), "低常驻 · 零拷贝"),
        ];
        for (i, (k, v, sub)) in kpis.iter().enumerate() {
            let sx = bar.x + i as f32 * seg_w;
            if i > 0 {
                unsafe { rt.DrawLine(D2D_POINT_2F { x: sx, y: bar.y + 22.0 }, D2D_POINT_2F { x: sx, y: bar.y + bar.h - 22.0 }, br_hairline, 1.0, None); }
            }
            self.d2d.draw_text(rt, k, &self.d2d.fmt_micro, RectF::new(sx + 24.0, bar.y + 18.0, seg_w - 36.0, 16.0), br_muted);
            self.d2d.draw_text(rt, v, &self.d2d.fmt_kpi, RectF::new(sx + 24.0, bar.y + 40.0, seg_w - 36.0, 30.0), br_text);
            self.d2d.draw_text(rt, sub, &self.d2d.fmt_micro, RectF::new(sx + 24.0, bar.y + 74.0, seg_w - 36.0, 16.0), br_gold);
        }

        let card = RectF::new(MAIN_X, 214.0, MAIN_W, WIN_H_DIP - 250.0);
        self.d2d.draw_liquid_card(rt, card, CARD_RADIUS, pal, mouse, br_border, br_rim);
        self.d2d.draw_text(rt, "同步数据源", &self.d2d.fmt_heading, RectF::new(card.x + 26.0, card.y + 22.0, 220.0, 22.0), br_sec);

        let sources = [
            ("8105.dict.yaml", "通用规范常用汉字全字表（约 8,100+ 字）", "默认启用", true),
            ("base.dict.yaml", "高频现代汉语核心词库（精选 ≤6 音节）", "默认启用", true),
            ("ext.dict.yaml", "冷僻扩展词库（默认关闭避免膨胀）", "默认关闭", false),
            ("wubi86.txt", "可选五笔自定义码表（放入数据目录自动加载）", "按需加载", false),
        ];
        for (i, (name, desc, tag, on)) in sources.iter().enumerate() {
            let ry = card.y + 66.0 + i as f32 * 76.0;
            if i > 0 {
                unsafe { rt.DrawLine(D2D_POINT_2F { x: card.x + 26.0, y: ry - 12.0 }, D2D_POINT_2F { x: card.x + card.w - 26.0, y: ry - 12.0 }, br_hairline, 1.0, None); }
            }
            self.d2d.draw_text(rt, name, &self.d2d.fmt_body_bold, RectF::new(card.x + 26.0, ry + 4.0, 200.0, 20.0), br_text);
            self.d2d.draw_text(rt, desc, &self.d2d.fmt_small, RectF::new(card.x + 26.0, ry + 28.0, card.w - 180.0, 18.0), br_muted);
            let pill = RectF::new(card.x + card.w - 116.0, ry + 12.0, 88.0, 24.0);
            unsafe { rt.FillRoundedRectangle(&pill.rounded(12.0), if *on { br_success_bg } else { br_inset }); }
            self.d2d.draw_text_centered(rt, tag, &self.d2d.fmt_micro, pill, if *on { br_success } else { br_muted });
        }

        let sync_btn = RectF::new(card.x + 26.0, card.y + card.h - 62.0, 200.0, 38.0);
        let sy_hov = prev_hover == Some(self.hits.len());
        self.d2d.draw_liquid_button(rt, sync_btn, if self.sync_running { "正在同步..." } else { "立即同步大词库" }, true, sy_hov, pal, br_border, br_rim, br_text, br_btn_text);
        self.hits.push(HitItem { rect: sync_btn, action: Action::SyncDict });
        self.d2d.draw_text(rt, &format!("数据目录：{}", self.data_dir.display()), &self.d2d.fmt_micro, RectF::new(card.x + 244.0, card.y + card.h - 50.0, card.w - 270.0, 18.0), br_muted);
    }

    // -------------------------------------------------------------------------
    // Tab 3: AI (#12 Pure Direct2D Theme-Matched Inputs + Expanded AI Controls)
    // -------------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    fn paint_ai(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        pal: &Palette,
        mouse: (f32, f32),
        prev_hover: Option<usize>,
        br_rail: &ID2D1SolidColorBrush,
        br_inset: &ID2D1SolidColorBrush,
        br_input: &ID2D1SolidColorBrush,
        br_border: &ID2D1SolidColorBrush,
        br_rim: &ID2D1SolidColorBrush,
        br_hairline: &ID2D1SolidColorBrush,
        br_accent: &ID2D1SolidColorBrush,
        br_accent_soft: &ID2D1SolidColorBrush,
        br_accent_rim: &ID2D1SolidColorBrush,
        br_gold: &ID2D1SolidColorBrush,
        br_btn_text: &ID2D1SolidColorBrush,
        br_success: &ID2D1SolidColorBrush,
        br_success_bg: &ID2D1SolidColorBrush,
        br_danger: &ID2D1SolidColorBrush,
        br_danger_bg: &ID2D1SolidColorBrush,
        br_text: &ID2D1SolidColorBrush,
        br_sec: &ID2D1SolidColorBrush,
        br_muted: &ID2D1SolidColorBrush,
    ) {
        let preset = find_preset(&self.config.ai_provider);
        self.d2d.draw_text(rt, preset.display_name, &self.d2d.fmt_title, RectF::new(MAIN_X, 24.0, 320.0, 30.0), br_text);
        self.d2d.draw_text(rt, preset.note, &self.d2d.fmt_small, RectF::new(MAIN_X, 54.0, 360.0, 18.0), br_muted);

        let btn_test = RectF::new(MAIN_X + SPLIT_MAIN_W - 236.0, 26.0, 108.0, 34.0);
        let t_hov = prev_hover == Some(self.hits.len());
        self.d2d.draw_liquid_button(rt, btn_test, if matches!(self.ai_test_status, TestStatus::Testing) { "测试中..." } else { "测试连接" }, false, t_hov, pal, br_border, br_rim, br_text, br_btn_text);
        self.hits.push(HitItem { rect: btn_test, action: Action::TestAi });

        let btn_save = RectF::new(MAIN_X + SPLIT_MAIN_W - 118.0, 26.0, 118.0, 34.0);
        let s_hov = prev_hover == Some(self.hits.len());
        self.d2d.draw_liquid_button(rt, btn_save, "保存并生效", true, s_hov, pal, br_border, br_rim, br_text, br_btn_text);
        self.hits.push(HitItem { rect: btn_save, action: Action::SaveAi });

        let card = RectF::new(MAIN_X, 86.0, SPLIT_MAIN_W, WIN_H_DIP - 122.0);
        self.d2d.draw_liquid_card(rt, card, CARD_RADIUS, pal, mouse, br_border, br_rim);

        // 3 pure-Direct2D liquid glass input fields (zero Win32 EDIT contrast bugs!)
        let field_specs = [
            (0usize, "Endpoint 接口地址", RectF::new(card.x + 26.0, card.y + 42.0, card.w - 52.0, 36.0)),
            (1usize, "Model 模型名称", RectF::new(card.x + 26.0, card.y + 114.0, card.w - 52.0, 36.0)),
            (2usize, "API Key（DPAPI 本机加密 · 不回显明文）", RectF::new(card.x + 26.0, card.y + 186.0, card.w - 154.0, 36.0)),
        ];
        for (idx, label, r) in field_specs {
            self.d2d.draw_text(rt, label, &self.d2d.fmt_small, RectF::new(r.x, r.y - 21.0, 360.0, 18.0), br_sec);
            let focused = self.active_field == Some(idx);
            unsafe {
                rt.FillRoundedRectangle(&r.rounded(10.0), br_input);
                rt.DrawRoundedRectangle(&r.rounded(10.0), if focused { br_accent_rim } else { br_border }, if focused { 1.3 } else { 1.0 }, None);
            }
            let f = &self.fields[idx];
            let shown = f.display_text();
            let text_r = RectF::new(r.x + 12.0, r.y + 9.0, r.w - 24.0, 20.0);
            if shown.is_empty() {
                self.d2d.draw_text(rt, f.placeholder, &self.d2d.fmt_input, text_r, br_muted);
            } else {
                if focused && f.select_all {
                    if let Some((_, m)) = self.d2d.layout(&shown, &self.d2d.fmt_input, text_r.w, text_r.h) {
                        unsafe {
                            rt.FillRoundedRectangle(&RectF::new(text_r.x - 2.0, text_r.y - 1.0, m.widthIncludingTrailingWhitespace.min(text_r.w) + 4.0, 18.0).rounded(4.0), br_accent_soft);
                        }
                    }
                }
                self.d2d.draw_text(rt, &shown, &self.d2d.fmt_input, text_r, br_text);
            }
            if focused {
                let prefix: String = shown.chars().take(f.caret).collect();
                let cx = if prefix.is_empty() {
                    text_r.x
                } else {
                    text_r.x + self.d2d.layout(&prefix, &self.d2d.fmt_input, text_r.w, text_r.h).map(|(_, m)| m.widthIncludingTrailingWhitespace).unwrap_or(0.0).min(text_r.w)
                };
                unsafe {
                    rt.FillRoundedRectangle(&RectF::new(cx, r.y + 9.0, 1.5, 18.0).rounded(0.75), br_accent);
                }
            }
            self.hits.push(HitItem { rect: r, action: Action::FocusField(idx) });
        }

        let clr_r = RectF::new(card.x + card.w - 116.0, card.y + 186.0, 90.0, 36.0);
        let c_hov = prev_hover == Some(self.hits.len());
        self.d2d.draw_liquid_button(rt, clr_r, "清除 Key", false, c_hov, pal, br_border, br_rim, br_sec, br_btn_text);
        self.hits.push(HitItem { rect: clr_r, action: Action::ClearApiKey });

        let key_state = if !preset.requires_key {
            "✓ 本地服务无需 Key"
        } else if self.config.has_api_key() {
            "✓ 已加密存储，留空保存将保留原 Key"
        } else {
            "点击上方输入框后 Ctrl+V 粘贴 Key"
        };
        self.d2d.draw_text(rt, key_state, &self.d2d.fmt_micro, RectF::new(card.x + 26.0, card.y + 228.0, card.w - 52.0, 16.0), if !preset.requires_key || self.config.has_api_key() { br_success } else { br_muted });

        unsafe {
            rt.DrawLine(D2D_POINT_2F { x: card.x + 26.0, y: card.y + 258.0 }, D2D_POINT_2F { x: card.x + card.w - 26.0, y: card.y + 258.0 }, br_hairline, 1.0, None);
        }

        // Test Result Banner
        let res_r = RectF::new(card.x + 26.0, card.y + 272.0, card.w - 52.0, 38.0);
        match &self.ai_test_status {
            TestStatus::Ok(msg) => {
                unsafe {
                    rt.FillRoundedRectangle(&res_r.rounded(10.0), br_success_bg);
                    rt.DrawRoundedRectangle(&res_r.rounded(10.0), br_success, 1.0, None);
                }
                self.d2d.draw_text(rt, &format!("✓  {msg}"), &self.d2d.fmt_small, RectF::new(res_r.x + 14.0, res_r.y + 10.0, res_r.w - 28.0, 18.0), br_success);
            }
            TestStatus::Err(msg) => {
                unsafe {
                    rt.FillRoundedRectangle(&res_r.rounded(10.0), br_danger_bg);
                    rt.DrawRoundedRectangle(&res_r.rounded(10.0), br_danger, 1.0, None);
                }
                self.d2d.draw_text(rt, &format!("✕  {msg}"), &self.d2d.fmt_small, RectF::new(res_r.x + 14.0, res_r.y + 10.0, res_r.w - 28.0, 18.0), br_danger);
            }
            TestStatus::Testing => {
                unsafe {
                    rt.FillRoundedRectangle(&res_r.rounded(10.0), br_inset);
                    rt.DrawRoundedRectangle(&res_r.rounded(10.0), br_gold, 1.0, None);
                }
                self.d2d.draw_text(rt, "正在发送测试请求...", &self.d2d.fmt_small, RectF::new(res_r.x + 14.0, res_r.y + 10.0, res_r.w - 28.0, 18.0), br_gold);
            }
            TestStatus::Idle => {
                unsafe { rt.FillRoundedRectangle(&res_r.rounded(10.0), br_inset); }
                self.d2d.draw_text(rt, "打字时按 Tab 翻译选中词，再按 Tab 上屏 · Shift+Tab 续写", &self.d2d.fmt_small, RectF::new(res_r.x + 14.0, res_r.y + 11.0, res_r.w - 28.0, 18.0), br_muted);
            }
        }

        // Expanded AI Options (#12)
        self.d2d.draw_text(rt, "翻译目标语种", &self.d2d.fmt_small, RectF::new(card.x + 26.0, card.y + 328.0, 180.0, 18.0), br_sec);
        let langs = [("en", "English"), ("ja", "日本語"), ("ko", "한국어"), ("zh", "简体中文"), ("fr", "Français"), ("de", "Deutsch")];
        for (i, (code, lbl)) in langs.into_iter().enumerate() {
            let lr = RectF::new(card.x + 26.0 + i as f32 * 102.0, card.y + 352.0, 94.0, 28.0);
            let sel = self.config.translate_target_lang.eq_ignore_ascii_case(code);
            self.draw_pill(rt, lr, lbl, sel, br_accent_soft, br_inset, br_accent_rim, br_border, br_gold, br_sec);
            self.hits.push(HitItem { rect: lr, action: Action::SelectTargetLang(code) });
        }

        self.d2d.draw_text(rt, "触发方式", &self.d2d.fmt_small, RectF::new(card.x + 26.0, card.y + 398.0, 120.0, 18.0), br_sec);
        for (i, (ms, lbl)) in [(0u32, "仅手动 Tab"), (400, "停顿 0.4s"), (800, "停顿 0.8s")].into_iter().enumerate() {
            let pr = RectF::new(card.x + 26.0 + i as f32 * 100.0, card.y + 422.0, 92.0, 28.0);
            let sel = self.config.aux_auto_debounce_ms == ms;
            self.draw_pill(rt, pr, lbl, sel, br_accent_soft, br_inset, br_accent_rim, br_border, br_gold, br_sec);
            self.hits.push(HitItem { rect: pr, action: Action::SetDebounce(ms) });
        }

        self.d2d.draw_text(rt, "请求超时", &self.d2d.fmt_small, RectF::new(card.x + 350.0, card.y + 398.0, 120.0, 18.0), br_sec);
        for (i, (ms, lbl)) in [(3000u32, "3 秒"), (6000, "6 秒"), (10000, "10 秒")].into_iter().enumerate() {
            let pr = RectF::new(card.x + 350.0 + i as f32 * 82.0, card.y + 422.0, 74.0, 28.0);
            let sel = (self.config.ai_timeout_ms as i32 - ms as i32).abs() <= 1500;
            self.draw_pill(rt, pr, lbl, sel, br_accent_soft, br_inset, br_accent_rim, br_border, br_gold, br_sec);
            self.hits.push(HitItem { rect: pr, action: Action::SetTimeout(ms) });
        }

        // Bottom 2 toggles
        let ty = card.y + 474.0;
        let br_sw_off_tmp = mk_brush_opt(rt, pal.sw_off);
        let br_sw_knob_tmp = mk_brush_opt(rt, pal.sw_knob);
        if let (Some(sw_off), Some(sw_knob)) = (br_sw_off_tmp, br_sw_knob_tmp) {
            self.d2d.draw_text(rt, "Shift+Tab 智能续写", &self.d2d.fmt_body_bold, RectF::new(card.x + 26.0, ty + 2.0, 160.0, 20.0), br_text);
            let sw1 = RectF::new(card.x + 206.0, ty + 1.0, 42.0, 22.0);
            draw_toggle(rt, sw1, self.config.ai_continuation_enabled, br_accent, &sw_off, &sw_knob);
            self.hits.push(HitItem { rect: sw1, action: Action::ToggleContinuation });

            self.d2d.draw_text(rt, "翻译结果本地缓存", &self.d2d.fmt_body_bold, RectF::new(card.x + 350.0, ty + 2.0, 160.0, 20.0), br_text);
            let sw2 = RectF::new(card.x + 528.0, ty + 1.0, 42.0, 22.0);
            draw_toggle(rt, sw2, self.config.ai_cache_enabled, br_accent, &sw_off, &sw_knob);
            self.hits.push(HitItem { rect: sw2, action: Action::ToggleAiCache });
        }

        // Right 264 DIP AI Preset Rail
        let rx = WIN_W_DIP - SPLIT_LIST_W;
        unsafe {
            rt.FillRectangle(&D2D_RECT_F { left: rx, top: 0.0, right: WIN_W_DIP, bottom: WIN_H_DIP }, br_rail);
            rt.DrawLine(D2D_POINT_2F { x: rx, y: 0.0 }, D2D_POINT_2F { x: rx, y: WIN_H_DIP }, br_hairline, 1.0, None);
        }
        self.d2d.draw_text(rt, "热门 AI 预设", &self.d2d.fmt_heading, RectF::new(rx + 20.0, 46.0, 200.0, 22.0), br_text);
        for (i, p) in AI_PRESETS.iter().enumerate() {
            let pr = RectF::new(rx + 14.0, 78.0 + i as f32 * 52.0, SPLIT_LIST_W - 28.0, 44.0);
            let sel = self.config.ai_provider.eq_ignore_ascii_case(p.id);
            let hov = prev_hover == Some(self.hits.len());
            unsafe {
                if sel {
                    rt.FillRoundedRectangle(&pr.rounded(10.0), br_accent_soft);
                    rt.DrawRoundedRectangle(&pr.rounded(10.0), br_accent_rim, 1.0, None);
                    rt.FillRoundedRectangle(&RectF::new(pr.x + 2.0, pr.y + 10.0, 3.0, pr.h - 20.0).rounded(1.5), br_accent);
                } else if hov {
                    rt.FillRoundedRectangle(&pr.rounded(10.0), br_inset);
                }
            }
            self.d2d.draw_text(rt, p.short_name, &self.d2d.fmt_body_bold, RectF::new(pr.x + 14.0, pr.y + 6.0, pr.w - 70.0, 18.0), if sel { br_text } else { br_sec });
            self.d2d.draw_text(rt, if p.id == "custom" { "自定义端点" } else { p.default_model }, &self.d2d.fmt_micro, RectF::new(pr.x + 14.0, pr.y + 24.0, pr.w - 24.0, 14.0), br_muted);
            if !p.requires_key {
                let tag = RectF::new(pr.x + pr.w - 50.0, pr.y + 7.0, 40.0, 16.0);
                unsafe { rt.FillRoundedRectangle(&tag.rounded(8.0), br_success_bg); }
                self.d2d.draw_text_centered(rt, "免Key", &self.d2d.fmt_micro, tag, br_success);
            }
            self.hits.push(HitItem { rect: pr, action: Action::SelectAiPreset(p.id) });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_pill(
        &self,
        rt: &ID2D1HwndRenderTarget,
        r: RectF,
        lbl: &str,
        sel: bool,
        br_sel: &ID2D1SolidColorBrush,
        br_idle: &ID2D1SolidColorBrush,
        br_rim: &ID2D1SolidColorBrush,
        br_border: &ID2D1SolidColorBrush,
        br_fg_sel: &ID2D1SolidColorBrush,
        br_fg_idle: &ID2D1SolidColorBrush,
    ) {
        let rad = r.h * 0.5;
        unsafe {
            rt.FillRoundedRectangle(&r.rounded(rad), if sel { br_sel } else { br_idle });
            rt.DrawRoundedRectangle(&r.rounded(rad), if sel { br_rim } else { br_border }, 1.0, None);
        }
        self.d2d.draw_text_centered(rt, lbl, &self.d2d.fmt_small, r, if sel { br_fg_sel } else { br_fg_idle });
    }
}

fn mk_brush_opt(rt: &ID2D1HwndRenderTarget, c: D2D1_COLOR_F) -> Option<ID2D1SolidColorBrush> {
    unsafe { rt.CreateSolidColorBrush(&c, None).ok() }
}

/// Renders the real-time translucent blood-crimson glass vial (#7) in Direct2D.
fn draw_crimson_glass_vial(
    rt: &ID2D1HwndRenderTarget,
    factory: &ID2D1Factory,
    r: RectF,
    fill_ratio: f32,
    phase: f32,
    online: bool,
    pal: &Palette,
) {
    let body = RectF::new(r.x + 6.0, r.y + 18.0, r.w - 12.0, r.h - 24.0);
    let neck = RectF::new(r.x + r.w * 0.5 - 24.0, r.y + 2.0, 48.0, 18.0);
    let body_rad = 38.0;

    unsafe {
        // Glass shadow aura
        let aura_c = D2D_POINT_2F { x: body.x + body.w * 0.5, y: body.y + body.h * 0.65 };
        let aura_stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: c_rgba(0xE8, 0x20, 0x48, if online { 0.34 } else { 0.10 }) },
            D2D1_GRADIENT_STOP { position: 1.0, color: c_rgba(0, 0, 0, 0.0) },
        ];
        if let Some(a) = emblem::make_radial_aura(rt, aura_c, 92.0, &aura_stops) {
            rt.FillEllipse(&D2D1_ELLIPSE { point: aura_c, radiusX: 92.0, radiusY: 74.0 }, &a);
        }

        // Empty translucent glass shell
        if let Some(br_glass) = mk_brush_opt(rt, c_rgba(255, 232, 240, 0.08)) {
            rt.FillRoundedRectangle(&body.rounded(body_rad), &br_glass);
            rt.FillRoundedRectangle(&neck.rounded(6.0), &br_glass);
        }

        // Clip liquid wave inside rounded glass body
        if let Ok(clip_geom) = factory.CreateRoundedRectangleGeometry(&body.rounded(body_rad)) {
            let mut layer_params = windows::Win32::Graphics::Direct2D::D2D1_LAYER_PARAMETERS {
                contentBounds: body.to_d2d(),
                geometricMask: std::mem::ManuallyDrop::new(
                    windows::core::Interface::cast::<windows::Win32::Graphics::Direct2D::ID2D1Geometry>(&clip_geom).ok(),
                ),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: windows::Foundation::Numerics::Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: windows::Win32::Graphics::Direct2D::D2D1_LAYER_OPTIONS_NONE,
            };
            if let Ok(layer) = rt.CreateLayer(None) {
                rt.PushLayer(&layer_params, &layer);
                let liq_top = body.y + body.h * (1.0 - fill_ratio);
                let mut pts: Vec<D2D_POINT_2F> = Vec::with_capacity(28);
                let steps = 22usize;
                for i in 0..=steps {
                    let t = i as f32 / steps as f32;
                    let x = body.x + t * body.w;
                    let w1 = (t * PI * 2.0 + phase * 2.1).sin() * 4.5;
                    let w2 = (t * PI * 3.5 - phase * 1.4).sin() * 2.0;
                    pts.push(D2D_POINT_2F { x, y: liq_top + w1 + w2 });
                }
                if let (Ok(geom), Some(br_top_men)) = (factory.CreatePathGeometry(), mk_brush_opt(rt, c_rgba(0xFF, 0x86, 0xA4, 0.85))) {
                    if let Ok(sink) = geom.Open() {
                        sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
                        sink.AddLines(&pts[1..]);
                        sink.AddLine(D2D_POINT_2F { x: body.x + body.w, y: body.y + body.h + 4.0 });
                        sink.AddLine(D2D_POINT_2F { x: body.x, y: body.y + body.h + 4.0 });
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        let _ = sink.Close();
                        let c0 = c_rgba(0xF6, 0x38, 0x62, 0.86);
                        let c1 = c_rgba(0x78, 0x0A, 0x22, 0.94);
                        let stops = [
                            D2D1_GRADIENT_STOP { position: 0.0, color: c0 },
                            D2D1_GRADIENT_STOP { position: 1.0, color: c1 },
                        ];
                        if let Ok(col) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                            let lp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                                startPoint: D2D_POINT_2F { x: 0.0, y: liq_top },
                                endPoint: D2D_POINT_2F { x: 0.0, y: body.y + body.h },
                            };
                            if let Ok(lg) = rt.CreateLinearGradientBrush(&lp, None, &col) {
                                let br_i: ID2D1Brush = windows::core::Interface::cast(&lg).unwrap();
                                rt.FillGeometry(&geom, &br_i, None);
                            }
                        }
                    }
                    // Luminous meniscus wave line
                    for pair in pts.windows(2) {
                        rt.DrawLine(pair[0], pair[1], &br_top_men, 1.8, None);
                    }
                }
                // Rising glowing micro-bubbles
                if online {
                    if let Some(br_bub) = mk_brush_opt(rt, c_rgba(0xFF, 0xCC, 0xDA, 0.56)) {
                        for b in 0..5 {
                            let bf = b as f32;
                            let prog = ((phase * (0.28 + bf * 0.05) + bf * 0.21) % 1.0).clamp(0.0, 1.0);
                            let bx = body.x + 26.0 + bf * 20.0 + (phase * 1.8 + bf).sin() * 4.0;
                            let by = body.y + body.h - 10.0 - prog * (body.h * fill_ratio - 14.0).max(8.0);
                            let br_r = 2.0 + (b % 3) as f32 * 0.9;
                            rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: bx, y: by }, radiusX: br_r, radiusY: br_r }, &br_bub);
                        }
                    }
                }
                rt.PopLayer();
            }
            std::mem::ManuallyDrop::drop(&mut layer_params.geometricMask);
            std::mem::ManuallyDrop::drop(&mut layer_params.opacityBrush);
        }

        // Glass specular reflections & vessel outline
        if let Some(br_spec) = mk_brush_opt(rt, c_rgba(255, 248, 252, 0.44)) {
            rt.DrawLine(D2D_POINT_2F { x: body.x + 14.0, y: body.y + 30.0 }, D2D_POINT_2F { x: body.x + 14.0, y: body.y + body.h - 32.0 }, &br_spec, 3.0, None);
            rt.DrawLine(D2D_POINT_2F { x: body.x + body.w - 13.0, y: body.y + 48.0 }, D2D_POINT_2F { x: body.x + body.w - 13.0, y: body.y + 104.0 }, &br_spec, 1.4, None);
        }
        // 35 MB reference tick line
        let mark_y = body.y + body.h * (1.0 - (35.0 / 50.0));
        if let Some(br_mark) = mk_brush_opt(rt, pal.gold) {
            rt.DrawLine(D2D_POINT_2F { x: body.x + body.w - 18.0, y: mark_y }, D2D_POINT_2F { x: body.x + body.w + 8.0, y: mark_y }, &br_mark, 1.2, None);
        }
        if let Some(br_rim) = mk_brush_opt(rt, c_rgba(255, 232, 240, 0.50)) {
            rt.DrawRoundedRectangle(&body.rounded(body_rad), &br_rim, 1.4, None);
            rt.DrawRoundedRectangle(&neck.rounded(6.0), &br_rim, 1.2, None);
        }
    }
}

fn scheme_display_name(s: PinyinScheme) -> &'static str {
    match s {
        PinyinScheme::FullPinyin => "全拼",
        PinyinScheme::Xiaohe => "小鹤双拼",
        PinyinScheme::Ziranma => "自然码双拼",
        PinyinScheme::Microsoft => "微软双拼",
        PinyinScheme::Wubi86 => "五笔 86",
        PinyinScheme::JapaneseRomaji => "日语罗马音",
        PinyinScheme::Korean2Set => "韩语 (두벌식)",
    }
}

fn scheme_short_name(s: PinyinScheme) -> &'static str {
    match s {
        PinyinScheme::FullPinyin => "全拼",
        PinyinScheme::Xiaohe => "小鹤",
        PinyinScheme::Ziranma => "自然码",
        PinyinScheme::Microsoft => "微软",
        PinyinScheme::Wubi86 => "五笔",
        PinyinScheme::JapaneseRomaji => "日语",
        PinyinScheme::Korean2Set => "韩语",
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_candidate_preview(
    factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    d2d: &D2dRes,
    pv: RectF,
    theme: UiTheme,
    opacity_pct: u8,
    radius_px: u8,
    vertical: bool,
    compact: bool,
) {
    let smoke = (opacity_pct.clamp(50, 95) as f32) / 100.0;
    let rad = (radius_px.clamp(6, 20) as f32).min(16.0);
    let (bg_t, bg_b, border, crest_mid, pill_t, pill_b, acc, pre_fg, txt_fg, idx_fg, badge_fg, badge_bg) = match theme {
        UiTheme::AmethystNight => (
            c_rgba(0x1A, 0x12, 0x30, smoke), c_rgba(0x0B, 0x08, 0x16, (smoke + 0.05).min(0.98)),
            c_rgba(0xB0, 0x86, 0xFF, 0.58), c_rgba(0xCC, 0xAE, 0xFF, 0.90),
            c_rgba(0x40, 0x2A, 0x6E, 0.94), c_rgba(0x22, 0x16, 0x3C, 0.96),
            c_rgb(0xB4, 0x8A, 0xFF), c_rgb(0xF2, 0xEC, 0xFF),
            c_rgb(0xEA, 0xE4, 0xF8), c_rgb(0xDC, 0xC8, 0xFF),
            c_rgb(0xD4, 0xBE, 0xFF), c_rgba(0x2A, 0x1C, 0x4A, 0.92),
        ),
        UiTheme::IvoryGold => (
            c_rgba(0xFC, 0xF9, 0xF2, (smoke + 0.08).min(0.98)), c_rgba(0xED, 0xE5, 0xD6, (smoke + 0.10).min(0.98)),
            c_rgba(0xB6, 0x8A, 0x3E, 0.62), c_rgba(0xC8, 0x36, 0x52, 0.86),
            c_rgba(0xFF, 0xFE, 0xFA, 0.98), c_rgba(0xF2, 0xE8, 0xD8, 0.96),
            c_rgb(0xC4, 0x2A, 0x48), c_rgb(0x1E, 0x17, 0x1C),
            c_rgb(0x2A, 0x20, 0x24), c_rgb(0xA4, 0x20, 0x3C),
            c_rgb(0xA4, 0x20, 0x3C), c_rgba(0xF2, 0xE4, 0xCE, 0.96),
        ),
        UiTheme::CrimsonObsidian => (
            c_rgba(0x1C, 0x0E, 0x16, smoke), c_rgba(0x0B, 0x08, 0x0F, (smoke + 0.05).min(0.98)),
            c_rgba(0xE8, 0x4A, 0x68, 0.58), c_rgba(0xFF, 0x68, 0x8A, 0.90),
            c_rgba(0x54, 0x1B, 0x30, 0.94), c_rgba(0x2B, 0x0E, 0x19, 0.96),
            c_rgb(0xFF, 0x48, 0x68), c_rgb(0xFA, 0xF0, 0xF3),
            c_rgb(0xF2, 0xE9, 0xEC), c_rgb(0xFF, 0x8A, 0xA2),
            c_rgb(0xFF, 0x8A, 0xA2), c_rgba(0x36, 0x12, 0x1F, 0.92),
        ),
    };
    unsafe {
        let (Some(br_bdr), Some(br_acc), Some(br_pre), Some(br_txt), Some(br_idx), Some(br_bfg), Some(br_bbg)) = (
            mk_brush_opt(rt, border),
            mk_brush_opt(rt, acc),
            mk_brush_opt(rt, pre_fg),
            mk_brush_opt(rt, txt_fg),
            mk_brush_opt(rt, idx_fg),
            mk_brush_opt(rt, badge_fg),
            mk_brush_opt(rt, badge_bg),
        ) else {
            return;
        };

        if let Some(bg_grad) = d2d.make_vertical_gradient(rt, pv.y, pv.y + pv.h, bg_t, bg_b) {
            rt.FillRoundedRectangle(&pv.rounded(rad), &bg_grad);
        }
        emblem::draw_star_divider(factory, rt, pv.x + pv.w * 0.14, pv.x + pv.w * 0.86, pv.y + 1.0, 0.0, crest_mid, &br_acc);
        rt.DrawRoundedRectangle(&pv.rounded(rad), &br_bdr, 1.0, None);

        let py = pv.y + 9.0;
        let pre_txt = if compact { "daimon" } else { "daimon · 栖月灵徽" };
        d2d.draw_text(rt, pre_txt, if compact { &d2d.fmt_micro } else { &d2d.fmt_small }, RectF::new(pv.x + 12.0, py, pv.w - 50.0, 16.0), &br_pre);
        let cx = pv.x + if compact { 52.0 } else { 112.0 };
        rt.FillRoundedRectangle(&RectF::new(cx, py + 1.5, 1.5, 13.0).rounded(0.75), &br_acc);

        let br_rect = RectF::new(pv.x + pv.w - 32.0, py, 21.0, 15.0);
        rt.FillRoundedRectangle(&br_rect.rounded(4.0), &br_bbg);
        d2d.draw_text_centered(rt, "中", &d2d.fmt_micro, br_rect, &br_bfg);

        let div_y = pv.y + 30.0;
        emblem::draw_star_divider(factory, rt, pv.x + 10.0, pv.x + pv.w - 10.0, div_y, 2.0, border, &br_acc);

        if vertical {
            let rows = [("1.守护与锋芒并行", false), ("2.暗影微光", false), ("3.双生之刃", true)];
            for (i, (label, is_star)) in rows.iter().enumerate() {
                let ry = div_y + 7.0 + i as f32 * 28.0;
                let row_r = RectF::new(pv.x + 10.0, ry, pv.w - 20.0, 24.0);
                if i == 0 {
                    if let Some(pg) = d2d.make_vertical_gradient(rt, row_r.y, row_r.y + row_r.h, pill_t, pill_b) {
                        rt.FillRoundedRectangle(&row_r.rounded(6.0), &pg);
                    }
                    rt.DrawRoundedRectangle(&row_r.rounded(6.0), &br_acc, 0.85, None);
                    rt.FillRoundedRectangle(&RectF::new(row_r.x + 1.5, row_r.y + 4.0, 2.2, row_r.h - 8.0).rounded(1.1), &br_acc);
                }
                d2d.draw_text(rt, label, &d2d.fmt_small, RectF::new(row_r.x + 10.0, row_r.y + 3.5, row_r.w - 34.0, 16.0), if i == 0 { &br_idx } else { &br_txt });
                if *is_star {
                    d2d.draw_text_centered(rt, "✦", &d2d.fmt_small, RectF::new(row_r.x + row_r.w - 24.0, row_r.y + 3.0, 18.0, 16.0), &br_bfg);
                }
            }
        } else {
            let mp = RectF::new(pv.x + 10.0, div_y + 11.0, if compact { 46.0 } else { 112.0 }, 26.0);
            if let Some(pg) = d2d.make_vertical_gradient(rt, mp.y, mp.y + mp.h, pill_t, pill_b) {
                rt.FillRoundedRectangle(&mp.rounded(6.0), &pg);
            }
            rt.DrawRoundedRectangle(&mp.rounded(6.0), &br_acc, 0.85, None);
            let c_fmt = if compact { &d2d.fmt_micro } else { &d2d.fmt_small };
            let ty = mp.y + if compact { 5.0 } else { 4.5 };
            d2d.draw_text_centered(rt, if compact { "1.守护" } else { "1.守护与锋芒并行" }, c_fmt, mp, &br_idx);
            let x2 = mp.x + mp.w + if compact { 5.0 } else { 10.0 };
            d2d.draw_text(rt, if compact { "2.微光" } else { "2.暗影微光" }, c_fmt, RectF::new(x2, ty, 70.0, 16.0), &br_txt);
            let x3 = x2 + if compact { 39.0 } else { 68.0 };
            d2d.draw_text(rt, if compact { "3.刃 ✦" } else { "3.双生之刃 ✦" }, c_fmt, RectF::new(x3, ty, (pv.x + pv.w - 8.0 - x3).max(20.0), 16.0), if compact { &br_txt } else { &br_bfg });
        }
    }
}

fn draw_rail_icon(
    rt: &ID2D1HwndRenderTarget,
    idx: usize,
    c: D2D_POINT_2F,
    br: &ID2D1SolidColorBrush,
    br_acc: &ID2D1SolidColorBrush,
) {
    unsafe {
        match idx {
            0 => {
                rt.DrawRoundedRectangle(&RectF::new(c.x - 8.0, c.y - 7.0, 9.0, 6.0).rounded(1.5), br, 1.4, None);
                rt.DrawRoundedRectangle(&RectF::new(c.x + 3.0, c.y - 7.0, 5.0, 14.0).rounded(1.5), br_acc, 1.4, None);
                rt.DrawRoundedRectangle(&RectF::new(c.x - 8.0, c.y + 1.0, 9.0, 6.0).rounded(1.5), br, 1.4, None);
            }
            1 => {
                rt.DrawLine(D2D_POINT_2F { x: c.x - 8.0, y: c.y - 4.0 }, D2D_POINT_2F { x: c.x + 8.0, y: c.y - 4.0 }, br, 1.4, None);
                rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: c.x - 2.0, y: c.y - 4.0 }, radiusX: 2.5, radiusY: 2.5 }, br_acc);
                rt.DrawLine(D2D_POINT_2F { x: c.x - 8.0, y: c.y + 4.0 }, D2D_POINT_2F { x: c.x + 8.0, y: c.y + 4.0 }, br, 1.4, None);
                rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: c.x + 3.0, y: c.y + 4.0 }, radiusX: 2.5, radiusY: 2.5 }, br);
            }
            2 => {
                rt.DrawRoundedRectangle(&RectF::new(c.x - 7.0, c.y - 7.0, 14.0, 14.0).rounded(2.5), br, 1.4, None);
                rt.DrawLine(D2D_POINT_2F { x: c.x - 3.5, y: c.y - 2.0 }, D2D_POINT_2F { x: c.x + 3.5, y: c.y - 2.0 }, br_acc, 1.4, None);
                rt.DrawLine(D2D_POINT_2F { x: c.x - 3.5, y: c.y + 2.5 }, D2D_POINT_2F { x: c.x + 2.5, y: c.y + 2.5 }, br, 1.4, None);
            }
            _ => {
                rt.DrawEllipse(&D2D1_ELLIPSE { point: c, radiusX: 6.5, radiusY: 6.5 }, br_acc, 1.4, None);
                rt.FillEllipse(&D2D1_ELLIPSE { point: c, radiusX: 2.3, radiusY: 2.3 }, br);
            }
        }
    }
}

fn draw_toggle(
    rt: &ID2D1HwndRenderTarget,
    r: RectF,
    on: bool,
    br_on: &ID2D1SolidColorBrush,
    br_off: &ID2D1SolidColorBrush,
    br_knob: &ID2D1SolidColorBrush,
) {
    let rad = r.h * 0.5;
    unsafe {
        rt.FillRoundedRectangle(&r.rounded(rad), if on { br_on } else { br_off });
        let kx = if on { r.x + r.w - rad } else { r.x + rad };
        rt.FillEllipse(
            &D2D1_ELLIPSE { point: D2D_POINT_2F { x: kx, y: r.y + rad }, radiusX: rad - 3.0, radiusY: rad - 3.0 },
            br_knob,
        );
    }
}

fn clipboard_get_text(hwnd: HWND) -> Option<String> {
    unsafe {
        if OpenClipboard(hwnd).is_err() {
            return None;
        }
        let res = (|| -> Option<String> {
            let h = GetClipboardData(CF_UNICODETEXT_ID).ok()?;
            let ptr = GlobalLock(HGLOBAL(h.0)) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while *ptr.add(len) != 0 && len < 4096 {
                len += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(HGLOBAL(h.0));
            Some(s)
        })();
        let _ = CloseClipboard();
        res
    }
}

fn clipboard_set_text(hwnd: HWND, text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        if OpenClipboard(hwnd).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) {
            let ptr = GlobalLock(hmem) as *mut u16;
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                let _ = GlobalUnlock(hmem);
                let _ = SetClipboardData(CF_UNICODETEXT_ID, HANDLE(hmem.0));
            }
        }
        let _ = CloseClipboard();
    }
}

fn measure_active_dict_mb(data_dir: &Path) -> f64 {
    let ptr = data_dir.join("active_dict.txt");
    let target = std::fs::read_to_string(&ptr)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && !s.contains('/') && !s.contains('\\'))
        .map(|name| data_dir.join(name))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| data_dir.join("active.ddict"));
    std::fs::metadata(target)
        .map(|m| m.len() as f64 / (1024.0 * 1024.0))
        .unwrap_or(0.0)
}

fn run_sync_worker(data_dir: &Path, explicit_data_dir: bool, pipe_name: &str) -> Result<String, String> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let sync_exe = exe_dir.join("daimon-sync.exe");
    if !sync_exe.is_file() {
        return Err(format!("找不到 {}", sync_exe.display()));
    }
    let mut cmd = format!("\"{}\" --force-online", sync_exe.display());
    if explicit_data_dir {
        cmd.push_str(&format!(" --data-dir \"{}\"", data_dir.display()));
    }
    if !pipe_name.trim().is_empty() {
        cmd.push_str(&format!(" --pipe-name \"{}\"", pipe_name.trim()));
    }
    let mut cmd_w: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
    let si = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut pi = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessW(
            None,
            PWSTR(cmd_w.as_mut_ptr()),
            None,
            None,
            false,
            CREATE_NO_WINDOW,
            None,
            None,
            &si,
            &mut pi,
        )
        .map_err(|e| format!("启动同步程序失败：{e}"))?;
        let _ = WaitForSingleObject(pi.hProcess, INFINITE);
        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
    }
    match fetch_daemon_stats(pipe_name) {
        Some(st) => Ok(format!("同步完成 · 词条 {} · 当前常驻 {:.1} MB", st.dict_entries, st.working_set_kb as f64 / 1024.0)),
        None => Ok("同步完成（守护启动后自动映射最新词库）".to_owned()),
    }
}

/// Applies Win11 native DWM rounded corners + transient frosted backdrop cleanly
/// (zero undocumented API lookups to keep security scanners quiet).
fn try_apply_dwm_chrome(hwnd: HWND, is_light: bool) {
    let dark: i32 = if is_light { 0 } else { 1 };
    let corner: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
    let backdrop: DWM_SYSTEMBACKDROP_TYPE = DWMSBT_TRANSIENTWINDOW;
    let margins = MARGINS {
        cxLeftWidth: -1,
        cxRightWidth: -1,
        cyTopHeight: -1,
        cyBottomHeight: -1,
    };
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as *const c_void, size_of::<i32>() as u32);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const _ as *const c_void, size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop as *const _ as *const c_void, size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32);
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = lparam.0 as *const CREATESTRUCTW;
            if !cs.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*cs).lpCreateParams as isize);
            }
            LRESULT(1)
        }
        WM_CREATE => LRESULT(0),
        WM_ERASEBKGND => LRESULT(1),
        WM_NCHITTEST => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
            if !ptr.is_null() {
                let st = &*ptr;
                let scale = (st.d2d.dpi / 96.0).max(0.5);
                let mut pt = POINT {
                    x: (lparam.0 & 0xFFFF) as i16 as i32,
                    y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
                };
                let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
                let px = pt.x as f32 / scale;
                let py = pt.y as f32 / scale;
                // Allow native smooth dragging on empty top band (excluding close/min & buttons)
                if py >= 0.0 && py <= 46.0 && px < WIN_W_DIP - 84.0 && !st.hits.iter().any(|h| h.rect.contains(px, py)) {
                    return LRESULT(HTCAPTION as isize);
                }
            }
            LRESULT(HTCLIENT as isize)
        }
        WM_SIZE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
            if !ptr.is_null() {
                (*ptr).win_w_px = ((lparam.0 & 0xFFFF) as u32).max(1);
                (*ptr).win_h_px = (((lparam.0 >> 16) & 0xFFFF) as u32).max(1);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
            let new_dpi = (wparam.0 & 0xFFFF) as u32;
            if !ptr.is_null() && new_dpi >= 72 {
                let st = &mut *ptr;
                st.d2d.dpi = new_dpi as f32;
                let suggested = lparam.0 as *const RECT;
                if !suggested.is_null() {
                    let r = *suggested;
                    let _ = SetWindowPos(hwnd, HWND::default(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
            if !ptr.is_null() && !IsIconic(hwnd).as_bool() {
                let st = &mut *ptr;
                if wparam.0 == TIMER_LIVE_STATS {
                    st.refresh_stats();
                    if st.active_tab == 0 || st.active_tab == 2 {
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                } else if wparam.0 == TIMER_VIAL_ANIM && st.active_tab == 0 {
                    if let Some(ref s) = st.stats {
                        let target = s.working_set_kb as f32 / 1024.0;
                        st.vial_display_mb += (target - st.vial_display_mb) * 0.16;
                    }
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
            if !ptr.is_null() {
                let st = &mut *ptr;
                let scale = (st.d2d.dpi / 96.0).max(0.5);
                let px = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
                let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
                st.mouse_dip = (px, py);
                st.hover_hit_idx = st.hits.iter().position(|h| h.rect.contains(px, py));
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
            if !ptr.is_null() {
                let st = &mut *ptr;
                let scale = (st.d2d.dpi / 96.0).max(0.5);
                let px = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
                let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
                if let Some(hit) = st.hits.iter().find(|h| h.rect.contains(px, py)).cloned() {
                    st.handle_action(hwnd, hit.action);
                } else if st.active_field.is_some() {
                    st.active_field = None;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
            if !ptr.is_null() {
                let st = &mut *ptr;
                if let Some(fi) = st.active_field {
                    let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                    let vk = wparam.0 as u32;
                    match vk {
                        0x08 => st.fields[fi].backspace(),
                        0x2E => st.fields[fi].delete_fwd(),
                        0x25 => {
                            st.fields[fi].select_all = false;
                            if st.fields[fi].caret > 0 {
                                st.fields[fi].caret -= 1;
                            }
                        }
                        0x27 => {
                            st.fields[fi].select_all = false;
                            let len = st.fields[fi].value.chars().count();
                            if st.fields[fi].caret < len {
                                st.fields[fi].caret += 1;
                            }
                        }
                        0x24 => {
                            st.fields[fi].select_all = false;
                            st.fields[fi].caret = 0;
                        }
                        0x23 => {
                            st.fields[fi].select_all = false;
                            st.fields[fi].caret = st.fields[fi].value.chars().count();
                        }
                        0x09 => {
                            st.active_field = Some((fi + 1) % 3);
                        }
                        0x41 if ctrl => st.fields[fi].select_all = true,
                        0x56 if ctrl => {
                            if let Some(txt) = clipboard_get_text(hwnd) {
                                st.fields[fi].insert_str(&txt);
                            }
                        }
                        0x43 if ctrl && !st.fields[fi].password => {
                            clipboard_set_text(hwnd, &st.fields[fi].value);
                        }
                        0x58 if ctrl && !st.fields[fi].password => {
                            clipboard_set_text(hwnd, &st.fields[fi].value);
                            st.fields[fi].set_text("");
                        }
                        _ => return LRESULT(0),
                    }
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_CHAR => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
            if !ptr.is_null() {
                let st = &mut *ptr;
                if let Some(fi) = st.active_field {
                    let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                    if !ctrl {
                        if let Some(ch) = char::from_u32(wparam.0 as u32) {
                            if !ch.is_control() {
                                let mut buf = [0u8; 4];
                                st.fields[fi].insert_str(ch.encode_utf8(&mut buf));
                                let _ = InvalidateRect(hwnd, None, false);
                            }
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_APP_AI_TEST_DONE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
            if !ptr.is_null() {
                let st = &mut *ptr;
                if let Some((ok, _ms, message)) = st.ai_test_result_shared.lock().ok().and_then(|mut g| g.take()) {
                    st.ai_test_status = if ok { TestStatus::Ok(message.clone()) } else { TestStatus::Err(message.clone()) };
                    st.status_text = message;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_APP_SYNC_DONE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
            if !ptr.is_null() {
                let st = &mut *ptr;
                st.sync_running = false;
                if let Some(res) = st.sync_result_shared.lock().ok().and_then(|mut g| g.take()) {
                    st.status_text = match res {
                        Ok(msg) => msg,
                        Err(err) => format!("同步失败：{err}"),
                    };
                    st.refresh_stats();
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
            if !ptr.is_null() {
                (*ptr).paint(hwnd);
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(hwnd, TIMER_VIAL_ANIM);
            let _ = KillTimer(hwnd, TIMER_LIVE_STATS);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn create_daimon_app_icon(size: i32) -> HICON {
    if size <= 0 {
        return HICON::default();
    }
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
    let src_sz = assets_v15::LAYER_SIZE;
    let src = assets_v15::build_combined_mark_bgra((0xFF, 0xE2, 0xEA), (0xFF, 0x4E, 0x74));
    let pixels = unsafe { std::slice::from_raw_parts_mut(bits_ptr as *mut u32, (size * size) as usize) };
    let s = size as f32;
    let pad = s * 0.04;
    let inner = s - pad * 2.0;
    let corner_r = s * 0.24;
    for y in 0..size {
        for x in 0..size {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let qx = (px - s * 0.5).abs() - (s * 0.5 - 1.0 - corner_r);
            let qy = (py - s * 0.5).abs() - (s * 0.5 - 1.0 - corner_r);
            let dist = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - corner_r;
            let bg_cov = (0.7 - dist).clamp(0.0, 1.0);
            let mut out_r = 0x0A as f32;
            let mut out_g = 0x07 as f32;
            let mut out_b = 0x0E as f32;
            let mut out_a = bg_cov;
            let rim = (1.0 - (dist + 0.8).abs()).clamp(0.0, 1.0) * 0.88 * bg_cov;
            out_r = out_r * (1.0 - rim) + 0xF0 as f32 * rim;
            out_g = out_g * (1.0 - rim) + 0x42 as f32 * rim;
            out_b = out_b * (1.0 - rim) + 0x6A as f32 * rim;
            if bg_cov > 0.0 && px >= pad && px < pad + inner && py >= pad && py < pad + inner {
                let fx0 = ((px - 0.5 - pad) / inner * src_sz as f32).clamp(0.0, (src_sz - 1) as f32);
                let fx1 = ((px + 0.5 - pad) / inner * src_sz as f32).clamp(fx0 + 1.0, src_sz as f32);
                let fy0 = ((py - 0.5 - pad) / inner * src_sz as f32).clamp(0.0, (src_sz - 1) as f32);
                let fy1 = ((py + 0.5 - pad) / inner * src_sz as f32).clamp(fy0 + 1.0, src_sz as f32);
                let (mut sb, mut sg, mut sr, mut sa, mut cnt) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
                for sy in (fy0.floor() as usize)..(fy1.ceil() as usize).min(src_sz) {
                    for sx in (fx0.floor() as usize)..(fx1.ceil() as usize).min(src_sz) {
                        let o = (sy * src_sz + sx) * 4;
                        sb += src[o] as f32;
                        sg += src[o + 1] as f32;
                        sr += src[o + 2] as f32;
                        sa += src[o + 3] as f32;
                        cnt += 1.0;
                    }
                }
                if cnt > 0.0 {
                    let a_norm = (sa / cnt) / 255.0;
                    out_r = (sr / cnt) + out_r * (1.0 - a_norm);
                    out_g = (sg / cnt) + out_g * (1.0 - a_norm);
                    out_b = (sb / cnt) + out_b * (1.0 - a_norm);
                    out_a = (a_norm + bg_cov * (1.0 - a_norm)).clamp(0.0, 1.0);
                }
            }
            let a = (out_a * 255.0).round().clamp(0.0, 255.0) as u32;
            let r = (out_r * bg_cov).round().clamp(0.0, 255.0) as u32;
            let g = (out_g * bg_cov).round().clamp(0.0, 255.0) as u32;
            let b = (out_b * bg_cov).round().clamp(0.0, 255.0) as u32;
            pixels[(y * size + x) as usize] = (a << 24) | (r << 16) | (g << 8) | b;
        }
    }
    let mask_bytes = vec![0u8; ((size + 15) / 16 * 2 * size) as usize];
    let hbm_mask = unsafe { CreateBitmap(size, size, 1, 1, Some(mask_bytes.as_ptr() as *const c_void)) };
    let ii = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: hbm_mask, hbmColor: hbm_color };
    let hicon = unsafe { CreateIconIndirect(&ii).unwrap_or_default() };
    unsafe {
        let _ = DeleteObject(HGDIOBJ(hbm_color.0));
        if !hbm_mask.0.is_null() {
            let _ = DeleteObject(HGDIOBJ(hbm_mask.0));
        }
    }
    hicon
}

/// Runs the borderless Liquid Glass Daimon Control Center and exits cleanly to 0 MB on close.
pub fn run_window(data_dir: PathBuf, explicit_data_dir: bool, pipe_name: String) -> Result<(), String> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let hinstance = unsafe { GetModuleHandleW(None) }.map_err(|e| format!("GetModuleHandleW failed: {e}"))?;
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() };
    let icon_lg = create_daimon_app_icon(64);
    let icon_sm = create_daimon_app_icon(32);

    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance.into(),
        hIcon: icon_lg,
        hIconSm: icon_sm,
        hCursor: cursor,
        lpszClassName: WINDOW_CLASS,
        ..Default::default()
    };
    unsafe {
        if RegisterClassExW(&wc) == 0 {
            let err = windows::core::Error::from_win32();
            if err.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                return Err(format!("RegisterClassExW failed: {err}"));
            }
        }
    }

    let monitor = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let work = if unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() } {
        info.rcWork
    } else {
        RECT { left: 0, top: 0, right: 1920, bottom: 1040 }
    };

    // Borderless frameless popup window (#1) — zero native title bar.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            WINDOW_CLASS,
            WINDOW_TITLE,
            WS_POPUP | WS_MINIMIZEBOX | WS_CLIPCHILDREN,
            0,
            0,
            WIN_W_DIP as i32,
            WIN_H_DIP as i32,
            HWND::default(),
            None,
            hinstance,
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

    let config = SettingsConfig::load_or_default(&data_dir);
    try_apply_dwm_chrome(hwnd, UiTheme::from_id(&config.theme).is_light());

    let dpi = unsafe {
        let d = GetDpiForWindow(hwnd);
        if d == 0 { 96 } else { d }
    };
    let scale = dpi as f32 / 96.0;
    let client_w = (WIN_W_DIP * scale).ceil() as i32;
    let client_h = (WIN_H_DIP * scale).ceil() as i32;
    let pos_x = work.left + ((work.right - work.left) - client_w) / 2;
    let pos_y = work.top + ((work.bottom - work.top) - client_h) / 2;

    let d2d = D2dRes::new(hwnd)?;
    let stats = fetch_daemon_stats(&pipe_name);
    let initial_mb = stats.as_ref().map(|s| s.working_set_kb as f32 / 1024.0).unwrap_or(0.0);
    let snapshot_size_mb = measure_active_dict_mb(&data_dir);

    let fields = [
        D2dField::new(config.ai_endpoint.clone(), "https://api.deepseek.com/v1/chat/completions", false),
        D2dField::new(config.ai_model.clone(), "deepseek-chat", false),
        D2dField::new(String::new(), "Ctrl+V 粘贴 API Key（留空保留原密钥）", true),
    ];

    let mut state = Box::new(AppState {
        data_dir,
        explicit_data_dir,
        pipe_name,
        config,
        stats,
        snapshot_size_mb,
        active_tab: 0,
        hover_hit_idx: None,
        mouse_dip: (-100.0, -100.0),
        hits: Vec::new(),
        status_text: "就绪 · 液态玻璃原生控制中心".to_owned(),
        sync_running: false,
        ai_test_status: TestStatus::Idle,
        ai_test_result_shared: Arc::new(Mutex::new(None)),
        sync_result_shared: Arc::new(Mutex::new(None)),
        fields,
        active_field: None,
        vial_start: Instant::now(),
        vial_display_mb: initial_mb,
        d2d,
        win_w_px: client_w.max(1) as u32,
        win_h_px: client_h.max(1) as u32,
    });

    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&mut *state as *mut AppState) as isize);
        let _ = SetWindowPos(hwnd, HWND::default(), pos_x, pos_y, client_w, client_h, SWP_NOZORDER);
        let _ = ShowWindow(hwnd, SW_SHOW);
        // Live monitoring runs ONLY while this panel window is open (#7).
        let _ = SetTimer(hwnd, TIMER_VIAL_ANIM, 33, None);
        let _ = SetTimer(hwnd, TIMER_LIVE_STATS, 1000, None);
    }

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    }
    drop(state);
    unsafe {
        if !icon_lg.0.is_null() {
            let _ = DestroyIcon(icon_lg);
        }
        if !icon_sm.0.is_null() {
            let _ = DestroyIcon(icon_sm);
        }
    }
    Ok(())
}
