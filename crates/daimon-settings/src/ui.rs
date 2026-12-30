// SPDX-License-Identifier: Apache-2.0
//! Direct2D + DirectWrite + DWM Frosted-Glass Control Center for Daimon IME (v1.5 Eclipse Atelier).
//!
//! 4-Tab Atelier Layout:
//! - Tab 0 (`灵台`): Bento overview (resident RAM + v1.5 trademark crest + live candidate preview + 1:1:1 summary row)
//! - Tab 1 (`月相`): Appearance & input studio (3 v1.5 skins, horizontal/vertical layout, scheme, caret damping, toggles)
//! - Tab 2 (`言灵`): Split workbench (lexicon mmap sync strip + DPAPI AI config + 11 preset rail)
//! - Tab 3 (`结界`): Split workbench (game shield, anti-cheat redlines, Steam/CEF double-key shield + rules rail)
//!
//! Zero WebView2 / Electron dependencies, zero network DLLs, and zero flicker
//! (`WS_CLIPCHILDREN` + hover-index invalidation guard). Exits to 0 MB on close.

use crate::ai_presets::{find_preset, AI_PRESETS};
use crate::assets_v15;
use crate::emblem;
use crate::ipc_client::{fetch_daemon_stats, send_reload_config, send_test_ai_connection};
use crate::settings_store::{zeroize_string, zeroize_u16, SettingsConfig};
use daimon_engine::{GameProfileRegistry, PinyinScheme};
use daimon_ipc::protocol::{DaemonStats, InputMode};
use std::f32::consts::PI;
use std::ffi::c_void;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, COLORREF, ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN,
    D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1LinearGradientBrush,
    ID2D1SolidColorBrush, ID2D1StrokeStyle, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE,
    D2D1_ARC_SIZE_SMALL, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES,
    D2D1_CAP_STYLE_ROUND, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_GAMMA_2_2, D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES,
    D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_METRICS,
};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMSBT_TRANSIENTWINDOW,
    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DWM_SYSTEMBACKDROP_TYPE, DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateBitmap, CreateDIBSection, CreateFontW, CreateSolidBrush, DeleteObject,
    EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromPoint, SetBkColor, SetTextColor,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, DIB_RGB_COLORS, FF_DONTCARE, FW_NORMAL, HBRUSH, HDC, HFONT, HGDIOBJ,
    MONITORINFO, MONITOR_DEFAULTTOPRIMARY, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::{
    CreateProcessW, WaitForSingleObject, CREATE_NO_WINDOW, INFINITE, PROCESS_INFORMATION,
    STARTUPINFOW,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow,
    DispatchMessageW, GetMessageW, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW,
    LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassExW, SendMessageW, SetWindowLongPtrW,
    SetWindowPos, SetWindowTextW, ShowWindow, TranslateMessage, CREATESTRUCTW, ES_AUTOHSCROLL,
    ES_PASSWORD, GWLP_USERDATA, HICON, HMENU, ICONINFO, IDC_ARROW, MSG, SWP_NOACTIVATE,
    SWP_NOZORDER, SW_HIDE, SW_SHOW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_CREATE,
    WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDOWN,
    WM_MOUSEMOVE, WM_NCCREATE, WM_PAINT, WM_SETFONT, WM_SIZE, WNDCLASSEXW, WS_CAPTION, WS_CHILD,
    WS_CLIPCHILDREN, WS_MINIMIZEBOX, WS_SYSMENU, WS_TABSTOP,
};

const WINDOW_CLASS: PCWSTR = w!("DaimonImeSettingsHubV4");
const WINDOW_TITLE: PCWSTR = w!("Daimon IME 控制中心");

const WIN_W_DIP: f32 = 1100.0;
const WIN_H_DIP: f32 = 700.0;
const RAIL_W: f32 = 104.0;
const PAD: f32 = 24.0;
const MAIN_X: f32 = RAIL_W + PAD;
const MAIN_W: f32 = WIN_W_DIP - RAIL_W - PAD * 2.0;
const SPLIT_LIST_W: f32 = 268.0;
const SPLIT_MAIN_W: f32 = WIN_W_DIP - RAIL_W - SPLIT_LIST_W - PAD * 2.0;
const CARD_RADIUS: f32 = 16.0;

// Shared native EDIT geometry relative to the Tab 2 main card (`MAIN_X, 96.0`).
const ORACLE_CARD_Y: f32 = 96.0;
const EDIT_EP_Y: f32 = 116.0;
const EDIT_MD_Y: f32 = 192.0;
const EDIT_KEY_Y: f32 = 268.0;

const WM_APP_AI_TEST_DONE: u32 = WM_APP + 10;
const WM_APP_SYNC_DONE: u32 = WM_APP + 11;

const ID_EDT_ENDPOINT: isize = 701;
const ID_EDT_MODEL: isize = 702;
const ID_EDT_API_KEY: isize = 703;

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
            Self::CrimsonObsidian => ((0xF6, 0xD2, 0xDA), (0xF2, 0x42, 0x66)),
            Self::AmethystNight => ((0xE6, 0xDA, 0xFA), (0xB0, 0x86, 0xFF)),
            Self::IvoryGold => ((0xFC, 0xE8, 0xD2), (0xC6, 0x2E, 0x4A)),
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
    top_rim: D2D1_COLOR_F,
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
    bar_muted: D2D1_COLOR_F,
    bar_tick: D2D1_COLOR_F,
    sw_off: D2D1_COLOR_F,
    sw_knob: D2D1_COLOR_F,
    neb_a: D2D1_COLOR_F,
    neb_b: D2D1_COLOR_F,
    edit_bg_ref: u32,
    edit_fg_ref: u32,
}

fn palette_for(theme: UiTheme) -> Palette {
    match theme {
        UiTheme::CrimsonObsidian => Palette {
            canvas: c_rgba(0x07, 0x05, 0x0A, 0.84),
            rail: c_rgba(0x0B, 0x08, 0x10, 0.78),
            card_top: c_rgba(0x1B, 0x14, 0x1F, 0.74),
            card_bot: c_rgba(0x0F, 0x0C, 0x14, 0.82),
            inset: c_rgba(0x19, 0x13, 0x1E, 0.78),
            input: c_rgb(0x10, 0x0D, 0x15),
            border: c_rgba(0xF0, 0xB8, 0xC6, 0.14),
            top_rim: c_rgba(0xFF, 0x90, 0xAA, 0.34),
            hairline: c_rgba(0xFF, 0xE6, 0xEE, 0.08),
            accent: c_rgb(0xE8, 0x3E, 0x5C),
            accent_soft: c_rgba(0xE8, 0x3E, 0x5C, 0.16),
            accent_rim: c_rgba(0xFF, 0x5A, 0x7A, 0.62),
            gold: c_rgb(0xF0, 0xBD, 0x68),
            btn_top: c_rgb(0xF5, 0xCE, 0x7F),
            btn_bot: c_rgb(0xC5, 0x8A, 0x32),
            btn_hov_top: c_rgb(0xFF, 0xE0, 0x9E),
            btn_hov_bot: c_rgb(0xD8, 0x9B, 0x3E),
            btn_text: c_rgb(0x0C, 0x08, 0x0D),
            success: c_rgb(0x28, 0xC8, 0x68),
            success_bg: c_rgba(0x28, 0xC8, 0x68, 0.14),
            danger: c_rgb(0xF2, 0x54, 0x5B),
            danger_bg: c_rgba(0xF2, 0x54, 0x5B, 0.14),
            text: c_rgb(0xF9, 0xF3, 0xF0),
            sec: c_rgb(0xBA, 0xAC, 0xB4),
            muted: c_rgb(0x7C, 0x70, 0x7A),
            bar_muted: c_rgba(0x2A, 0x22, 0x30, 0.72),
            bar_tick: c_rgba(0xFF, 0xB8, 0xCA, 0.25),
            sw_off: c_rgba(0x2C, 0x24, 0x34, 0.90),
            sw_knob: c_rgb(0xF9, 0xF3, 0xF0),
            neb_a: c_rgba(0xDA, 0x24, 0x48, 0.14),
            neb_b: c_rgba(0xEC, 0xB6, 0x5A, 0.07),
            edit_bg_ref: 0x00150D10,
            edit_fg_ref: 0x00F0F3F9,
        },
        UiTheme::AmethystNight => Palette {
            canvas: c_rgba(0x07, 0x06, 0x0E, 0.84),
            rail: c_rgba(0x0B, 0x08, 0x16, 0.78),
            card_top: c_rgba(0x18, 0x12, 0x2C, 0.74),
            card_bot: c_rgba(0x0E, 0x0B, 0x1A, 0.82),
            inset: c_rgba(0x16, 0x11, 0x26, 0.78),
            input: c_rgb(0x0E, 0x0B, 0x19),
            border: c_rgba(0xC2, 0xAC, 0xFF, 0.16),
            top_rim: c_rgba(0xC6, 0xAE, 0xFF, 0.36),
            hairline: c_rgba(0xE0, 0xD2, 0xFF, 0.08),
            accent: c_rgb(0xA4, 0x7A, 0xFF),
            accent_soft: c_rgba(0xA4, 0x7A, 0xFF, 0.17),
            accent_rim: c_rgba(0xB8, 0x94, 0xFF, 0.64),
            gold: c_rgb(0xF0, 0xBD, 0x68),
            btn_top: c_rgb(0xF5, 0xCE, 0x7F),
            btn_bot: c_rgb(0xC5, 0x8A, 0x32),
            btn_hov_top: c_rgb(0xFF, 0xE0, 0x9E),
            btn_hov_bot: c_rgb(0xD8, 0x9B, 0x3E),
            btn_text: c_rgb(0x0B, 0x08, 0x14),
            success: c_rgb(0x34, 0xD0, 0x82),
            success_bg: c_rgba(0x34, 0xD0, 0x82, 0.14),
            danger: c_rgb(0xF2, 0x5C, 0x74),
            danger_bg: c_rgba(0xF2, 0x5C, 0x74, 0.14),
            text: c_rgb(0xF4, 0xF0, 0xFC),
            sec: c_rgb(0xB2, 0xA8, 0xC8),
            muted: c_rgb(0x76, 0x6E, 0x8C),
            bar_muted: c_rgba(0x25, 0x1E, 0x3C, 0.72),
            bar_tick: c_rgba(0xCC, 0xB8, 0xFF, 0.25),
            sw_off: c_rgba(0x28, 0x20, 0x3F, 0.90),
            sw_knob: c_rgb(0xF4, 0xF0, 0xFC),
            neb_a: c_rgba(0x88, 0x58, 0xF2, 0.16),
            neb_b: c_rgba(0xEC, 0xB6, 0x5A, 0.06),
            edit_bg_ref: 0x00190B0E,
            edit_fg_ref: 0x00FCF0F4,
        },
        UiTheme::IvoryGold => Palette {
            canvas: c_rgba(0xF4, 0xEF, 0xE4, 0.90),
            rail: c_rgba(0xEC, 0xE5, 0xD7, 0.88),
            card_top: c_rgba(0xFF, 0xFD, 0xF8, 0.88),
            card_bot: c_rgba(0xF5, 0xEE, 0xE0, 0.88),
            inset: c_rgba(0xEB, 0xE2, 0xD2, 0.84),
            input: c_rgb(0xFF, 0xFC, 0xF5),
            border: c_rgba(0x9E, 0x76, 0x36, 0.24),
            top_rim: c_rgba(0xFF, 0xFF, 0xFF, 0.82),
            hairline: c_rgba(0x3C, 0x2C, 0x1E, 0.10),
            accent: c_rgb(0xC2, 0x28, 0x46),
            accent_soft: c_rgba(0xC2, 0x28, 0x46, 0.11),
            accent_rim: c_rgba(0xC2, 0x28, 0x46, 0.56),
            gold: c_rgb(0x9A, 0x6E, 0x24),
            btn_top: c_rgb(0xD8, 0xA8, 0x4C),
            btn_bot: c_rgb(0xAE, 0x7E, 0x2C),
            btn_hov_top: c_rgb(0xE6, 0xBA, 0x62),
            btn_hov_bot: c_rgb(0xBC, 0x8A, 0x34),
            btn_text: c_rgb(0xFF, 0xFA, 0xF0),
            success: c_rgb(0x16, 0x8A, 0x4A),
            success_bg: c_rgba(0x16, 0x8A, 0x4A, 0.12),
            danger: c_rgb(0xBE, 0x2A, 0x3A),
            danger_bg: c_rgba(0xBE, 0x2A, 0x3A, 0.11),
            text: c_rgb(0x1E, 0x17, 0x1B),
            sec: c_rgb(0x4E, 0x41, 0x44),
            muted: c_rgb(0x7E, 0x70, 0x68),
            bar_muted: c_rgba(0xDE, 0xD4, 0xC2, 0.80),
            bar_tick: c_rgba(0x9A, 0x6E, 0x24, 0.28),
            sw_off: c_rgba(0xD4, 0xC8, 0xB4, 0.96),
            sw_knob: c_rgb(0xFF, 0xFC, 0xF5),
            neb_a: c_rgba(0xC8, 0x32, 0x4C, 0.06),
            neb_b: c_rgba(0xC4, 0x90, 0x3A, 0.08),
            edit_bg_ref: 0x00F5FCFF,
            edit_fg_ref: 0x001B171E,
        },
    }
}

const GAME_CATALOG: &[(&str, &str, bool)] = &[
    ("cs2.exe", "Counter-Strike 2", false),
    ("csgo.exe", "CS:GO (Legacy)", false),
    ("valorant.exe", "Valorant", true),
    ("valorant-win64-shipping.exe", "Valorant Client", true),
    ("league of legends.exe", "League of Legends", false),
    ("dota2.exe", "Dota 2", false),
    ("apex_legends.exe", "Apex Legends", false),
    ("r5apex.exe", "Apex Legends (Win64)", false),
    ("overwatch.exe", "Overwatch 2", false),
    ("tslgame.exe", "PUBG", true),
    ("naraka.exe", "永劫无间", false),
    ("dnf.exe", "地下城与勇士", false),
    ("faceitclient.exe", "FACEIT AC", true),
    ("5earena.exe", "5E 对战平台", true),
    ("perfectworldarena.exe", "完美世界竞技平台", true),
    ("genshinimpact.exe", "原神", false),
];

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
    Refresh,
    ReplaySplash,
    SyncDict,
    SetTheme(&'static str),
    SetLayout(&'static str),
    SetScheme(PinyinScheme),
    SetSmoothness(u8),
    ToggleMixedEnglish,
    ToggleFuzzy,
    ToggleTypo,
    ToggleDefaultChinese,
    ToggleOfflineOnly,
    ToggleGameShield,
    SelectAiPreset(&'static str),
    SelectTargetLang(&'static str),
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

struct D2dRes {
    factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    fmt_brand: IDWriteTextFormat,
    fmt_crest: IDWriteTextFormat,
    fmt_title: IDWriteTextFormat,
    fmt_heading: IDWriteTextFormat,
    fmt_body: IDWriteTextFormat,
    fmt_body_bold: IDWriteTextFormat,
    fmt_small: IDWriteTextFormat,
    fmt_micro: IDWriteTextFormat,
    fmt_hero: IDWriteTextFormat,
    fmt_kpi: IDWriteTextFormat,
    round_stroke: Option<ID2D1StrokeStyle>,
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
        let mk = |font: PCWSTR, size: f32, weight: DWRITE_FONT_WEIGHT| -> Result<IDWriteTextFormat, String> {
            unsafe {
                dwrite
                    .CreateTextFormat(
                        font,
                        None,
                        weight,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        size,
                        w!("zh-cn"),
                    )
                    .map_err(|e| format!("CreateTextFormat failed: {e}"))
            }
        };
        let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            ..Default::default()
        };
        let round_stroke = unsafe { factory.CreateStrokeStyle(&stroke_props, None).ok() };
        let dpi = unsafe {
            let d = GetDpiForWindow(hwnd);
            if d == 0 {
                96.0
            } else {
                d as f32
            }
        };
        let fmt_brand = mk(w!("Georgia"), 12.5, DWRITE_FONT_WEIGHT_BOLD)?;
        let fmt_crest = mk(w!("Georgia"), 8.8, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let fmt_title = mk(w!("Microsoft YaHei UI"), 22.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let fmt_heading = mk(w!("Microsoft YaHei UI"), 14.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let fmt_body = mk(w!("Microsoft YaHei UI"), 13.0, DWRITE_FONT_WEIGHT_NORMAL)?;
        let fmt_body_bold = mk(w!("Microsoft YaHei UI"), 13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let fmt_small = mk(w!("Microsoft YaHei UI"), 11.5, DWRITE_FONT_WEIGHT_NORMAL)?;
        let fmt_micro = mk(w!("Microsoft YaHei UI"), 10.2, DWRITE_FONT_WEIGHT_NORMAL)?;
        let fmt_hero = mk(w!("Georgia"), 38.0, DWRITE_FONT_WEIGHT_BOLD)?;
        let fmt_kpi = mk(w!("Georgia"), 21.0, DWRITE_FONT_WEIGHT_BOLD)?;
        Ok(Self {
            factory,
            dwrite,
            fmt_brand,
            fmt_crest,
            fmt_title,
            fmt_heading,
            fmt_body,
            fmt_body_bold,
            fmt_small,
            fmt_micro,
            fmt_hero,
            fmt_kpi,
            round_stroke,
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
        if let Some((cached_theme, bmp)) = &self.mark_bmp {
            if *cached_theme == theme {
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
            let collection = rt
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                .ok()?;
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: 0.0, y: y0 },
                endPoint: D2D_POINT_2F { x: 0.0, y: y1 },
            };
            rt.CreateLinearGradientBrush(&props, None, &collection).ok()
        }
    }

    fn draw_glass_card(
        &self,
        rt: &ID2D1HwndRenderTarget,
        r: RectF,
        radius: f32,
        pal: &Palette,
        br_border: &ID2D1SolidColorBrush,
        br_rim: &ID2D1SolidColorBrush,
    ) {
        unsafe {
            if let Some(grad) = self.make_vertical_gradient(rt, r.y, r.y + r.h, pal.card_top, pal.card_bot) {
                rt.FillRoundedRectangle(&r.rounded(radius), &grad);
            }
            rt.DrawRoundedRectangle(&r.rounded(radius), br_border, 1.0, None);
            emblem::draw_star_divider(
                &self.factory,
                rt,
                r.x + radius,
                r.x + r.w - radius,
                r.y + 0.9,
                0.0,
                pal.top_rim,
                br_rim,
            );
        }
    }

    fn draw_primary_button(
        &self,
        rt: &ID2D1HwndRenderTarget,
        r: RectF,
        label: &str,
        hovered: bool,
        pal: &Palette,
        br_btn_text: &ID2D1SolidColorBrush,
        br_rim: &ID2D1SolidColorBrush,
    ) {
        let rad = r.h * 0.5;
        let c0 = if hovered { pal.btn_hov_top } else { pal.btn_top };
        let c1 = if hovered { pal.btn_hov_bot } else { pal.btn_bot };
        unsafe {
            if let Some(grad) = self.make_vertical_gradient(rt, r.y, r.y + r.h, c0, c1) {
                rt.FillRoundedRectangle(&r.rounded(rad), &grad);
            }
            if hovered {
                rt.DrawRoundedRectangle(&r.rounded(rad), br_rim, 1.0, None);
            }
        }
        self.draw_text_centered(rt, label, &self.fmt_body_bold, r, br_btn_text);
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

    fn draw_arc(
        &self,
        rt: &ID2D1HwndRenderTarget,
        center: D2D_POINT_2F,
        radius: f32,
        start_rad: f32,
        sweep_rad: f32,
        brush: &ID2D1SolidColorBrush,
        thickness: f32,
    ) {
        if sweep_rad.abs() < 0.02 {
            return;
        }
        let end_rad = start_rad + sweep_rad;
        let sp = D2D_POINT_2F {
            x: center.x + radius * start_rad.cos(),
            y: center.y + radius * start_rad.sin(),
        };
        let ep = D2D_POINT_2F {
            x: center.x + radius * end_rad.cos(),
            y: center.y + radius * end_rad.sin(),
        };
        let arc_size = if sweep_rad.abs() > PI {
            D2D1_ARC_SIZE_LARGE
        } else {
            D2D1_ARC_SIZE_SMALL
        };
        unsafe {
            let Ok(geom) = self.factory.CreatePathGeometry() else { return; };
            let Ok(sink) = geom.Open() else { return; };
            sink.BeginFigure(sp, D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: ep,
                size: D2D_SIZE_F { width: radius, height: radius },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: arc_size,
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            let _ = sink.Close();
            rt.DrawGeometry(&geom, brush, thickness, self.round_stroke.as_ref());
        }
    }
}

struct AppState {
    data_dir: PathBuf,
    explicit_data_dir: bool,
    pipe_name: String,
    config: SettingsConfig,
    stats: Option<DaemonStats>,
    game_profiles: usize,
    snapshot_size_mb: f64,
    active_tab: usize,
    hover_hit_idx: Option<usize>,
    hits: Vec<HitItem>,
    status_text: String,
    sync_running: bool,
    ai_test_status: TestStatus,
    ai_test_result_shared: Arc<Mutex<Option<(bool, u32, String)>>>,
    sync_result_shared: Arc<Mutex<Option<Result<String, String>>>>,
    d2d: D2dRes,
    edt_endpoint: HWND,
    edt_model: HWND,
    edt_api_key: HWND,
    edit_font: HFONT,
    edit_bg_brush: HBRUSH,
    edit_bg_ref: u32,
    edit_fg_ref: u32,
    win_w_px: u32,
    win_h_px: u32,
}

impl AppState {
    fn current_theme(&self) -> UiTheme {
        UiTheme::from_id(&self.config.theme)
    }

    fn apply_theme_chrome(&mut self, hwnd: HWND) {
        let theme = self.current_theme();
        let pal = palette_for(theme);
        try_apply_dwm_chrome(hwnd, theme.is_light());
        if self.edit_bg_ref != pal.edit_bg_ref || self.edit_fg_ref != pal.edit_fg_ref {
            self.edit_bg_ref = pal.edit_bg_ref;
            self.edit_fg_ref = pal.edit_fg_ref;
            unsafe {
                if !self.edit_bg_brush.0.is_null() {
                    let _ = DeleteObject(HGDIOBJ(self.edit_bg_brush.0));
                }
                self.edit_bg_brush = CreateSolidBrush(COLORREF(self.edit_bg_ref));
                let _ = InvalidateRect(self.edt_endpoint, None, true);
                let _ = InvalidateRect(self.edt_model, None, true);
                let _ = InvalidateRect(self.edt_api_key, None, true);
            }
        }
    }

    fn save_and_reload(&mut self, msg: &str) {
        if let Err(e) = self.config.save(&self.data_dir) {
            self.status_text = format!("保存失败：{e}");
        } else if send_reload_config(&self.pipe_name) {
            self.status_text = format!("{msg} · 已即时热生效");
        } else {
            self.status_text = format!("{msg} · 守护离线，下次启动生效");
        }
    }

    fn sync_edit_visibility(&self) {
        let show = if self.active_tab == 2 { SW_SHOW } else { SW_HIDE };
        unsafe {
            let _ = ShowWindow(self.edt_endpoint, show);
            let _ = ShowWindow(self.edt_model, show);
            let _ = ShowWindow(self.edt_api_key, show);
        }
    }

    fn layout_edits(&mut self, dpi: u32) {
        let scale = (dpi as f32 / 96.0).max(0.5);
        let sc = |v: f32| (v * scale).round() as i32;
        let new_font = unsafe {
            CreateFontW(
                -((13.0 * scale).round() as i32),
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET.0 as u32,
                OUT_DEFAULT_PRECIS.0 as u32,
                CLIP_DEFAULT_PRECIS.0 as u32,
                CLEARTYPE_QUALITY.0 as u32,
                (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
                w!("Microsoft YaHei UI"),
            )
        };
        if !new_font.0.is_null() {
            unsafe {
                let _ = SendMessageW(self.edt_endpoint, WM_SETFONT, WPARAM(new_font.0 as usize), LPARAM(1));
                let _ = SendMessageW(self.edt_model, WM_SETFONT, WPARAM(new_font.0 as usize), LPARAM(1));
                let _ = SendMessageW(self.edt_api_key, WM_SETFONT, WPARAM(new_font.0 as usize), LPARAM(1));
                if !self.edit_font.0.is_null() {
                    let _ = DeleteObject(HGDIOBJ(self.edit_font.0));
                }
            }
            self.edit_font = new_font;
        }
        let ex = sc(MAIN_X + 40.0);
        let full_w = sc(SPLIT_MAIN_W - 80.0);
        let key_w = sc(SPLIT_MAIN_W - 180.0);
        let eh = sc(21.0);
        unsafe {
            let _ = SetWindowPos(self.edt_endpoint, HWND::default(), ex, sc(ORACLE_CARD_Y + EDIT_EP_Y + 8.0), full_w, eh, SWP_NOZORDER | SWP_NOACTIVATE);
            let _ = SetWindowPos(self.edt_model, HWND::default(), ex, sc(ORACLE_CARD_Y + EDIT_MD_Y + 8.0), full_w, eh, SWP_NOZORDER | SWP_NOACTIVATE);
            let _ = SetWindowPos(self.edt_api_key, HWND::default(), ex, sc(ORACLE_CARD_Y + EDIT_KEY_Y + 8.0), key_w, eh, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }

    fn refresh_stats(&mut self) {
        self.stats = fetch_daemon_stats(&self.pipe_name);
        self.game_profiles = GameProfileRegistry::load_with_overrides(&self.data_dir).len();
        self.snapshot_size_mb = measure_active_dict_mb(&self.data_dir);
    }

    fn populate_ai_edits(&self) {
        set_window_text(self.edt_endpoint, &self.config.ai_endpoint);
        set_window_text(self.edt_model, &self.config.ai_model);
    }

    fn collect_ai_fields_and_save(&mut self) -> Result<(), String> {
        let ep = get_window_text(self.edt_endpoint);
        let model = get_window_text(self.edt_model);
        let mut raw_key = get_window_text_and_zeroize_control(self.edt_api_key);
        self.config.ai_endpoint = ep.trim().to_owned();
        self.config.ai_model = model.trim().to_owned();
        if !raw_key.trim().is_empty() {
            if let Err(e) = self.config.set_api_key_and_zeroize(&mut raw_key) {
                zeroize_string(&mut raw_key);
                return Err(format!("加密 API Key 失败：{e}"));
            }
        }
        zeroize_string(&mut raw_key);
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
        self.status_text = "正在后台同步雾凇拼音（8105 + base）并编译 mmap 快照...".to_owned();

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
        let ep = get_window_text(self.edt_endpoint).trim().to_owned();
        let model = get_window_text(self.edt_model).trim().to_owned();
        let mut raw_key = get_window_text_and_zeroize_control(self.edt_api_key);
        let key_hex = if !raw_key.trim().is_empty() {
            match self.config.set_api_key_and_zeroize(&mut raw_key) {
                Ok(()) => {
                    self.config.ai_endpoint = ep.clone();
                    self.config.ai_model = model.clone();
                    let _ = self.config.save(&self.data_dir);
                    let _ = send_reload_config(&self.pipe_name);
                    self.config.api_key_dpapi_hex.clone()
                }
                Err(e) => {
                    zeroize_string(&mut raw_key);
                    self.ai_test_status = TestStatus::Err(format!("Key 加密失败：{e}"));
                    return;
                }
            }
        } else {
            zeroize_string(&mut raw_key);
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
                if tab == 2 {
                    self.populate_ai_edits();
                }
                self.sync_edit_visibility();
            }
            Action::Refresh => {
                self.refresh_stats();
                self.status_text = "已刷新实时遥测数据".to_owned();
            }
            Action::ReplaySplash => {
                let _ = thread::spawn(|| {
                    let _ = crate::splash::run_dual_arc_splash();
                });
                self.status_text = "正在重播栖月灵徽开屏...".to_owned();
            }
            Action::SyncDict => self.trigger_sync(hwnd),
            Action::SetTheme(theme_id) => {
                self.config.theme = theme_id.to_owned();
                self.apply_theme_chrome(hwnd);
                self.save_and_reload(&format!("已切换至 {}", UiTheme::from_id(theme_id).display_name()));
            }
            Action::SetLayout(layout) => {
                self.config.candidate_layout = layout.to_owned();
                self.save_and_reload(if layout == "vertical" {
                    "已切换候选框为竖向排布"
                } else {
                    "已切换候选框为横向排布"
                });
            }
            Action::SetScheme(scheme) => {
                self.config.scheme = scheme;
                self.save_and_reload("已切换拼音方案");
            }
            Action::SetSmoothness(level) => {
                self.config.caret_smoothness = level.clamp(1, 3);
                self.save_and_reload("已调整常亮光标丝滑度");
            }
            Action::ToggleMixedEnglish => {
                self.config.mixed_english = !self.config.mixed_english;
                self.save_and_reload("已更新中英混输设置");
            }
            Action::ToggleFuzzy => {
                self.config.fuzzy_pinyin = !self.config.fuzzy_pinyin;
                self.save_and_reload("已更新模糊音设置");
            }
            Action::ToggleTypo => {
                self.config.enable_typo_correction = !self.config.enable_typo_correction;
                self.save_and_reload("已更新拼音纠错设置");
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
                    "已开启仅离线模式"
                } else {
                    "已允许用户触发联网"
                });
            }
            Action::ToggleGameShield => {
                self.config.game_shield = !self.config.game_shield;
                self.save_and_reload("已更新游戏护盾开关");
            }
            Action::SelectAiPreset(id) => {
                let p = find_preset(id);
                self.config.ai_provider = p.id.to_owned();
                if p.id != "custom" {
                    self.config.ai_endpoint = p.endpoint.to_owned();
                    self.config.ai_model = p.default_model.to_owned();
                    self.populate_ai_edits();
                }
                self.ai_test_status = TestStatus::Idle;
                self.status_text = format!("已切换预设：{}（粘贴 Key 后点击测试连接）", p.display_name);
            }
            Action::SelectTargetLang(lang) => {
                self.config.translate_target_lang = lang.to_owned();
                self.save_and_reload("已切换翻译目标语种");
            }
            Action::TestAi => self.trigger_ai_test(hwnd),
            Action::SaveAi => match self.collect_ai_fields_and_save() {
                Ok(()) => self.status_text = "AI 配置与 DPAPI 密钥已保存并热生效".to_owned(),
                Err(e) => self.status_text = e,
            },
            Action::ClearApiKey => {
                self.config.clear_api_key();
                let _ = get_window_text_and_zeroize_control(self.edt_api_key);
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
        let pal = palette_for(theme);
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
            Some(br_bar_muted),
            Some(br_bar_tick),
            Some(br_sw_off),
            Some(br_sw_knob),
        ) = (
            mk(pal.rail),
            mk(pal.inset),
            mk(pal.input),
            mk(pal.border),
            mk(pal.top_rim),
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
            mk(pal.bar_muted),
            mk(pal.bar_tick),
            mk(pal.sw_off),
            mk(pal.sw_knob),
        )
        else {
            return;
        };

        let prev_hover = self.hover_hit_idx;
        self.hits.clear();

        unsafe {
            rt.BeginDraw();
            // Clear to translucent frosted canvas so DWM Acrylic gently shows through.
            rt.Clear(Some(&pal.canvas));

            // 0. Subtle atmospheric moon-nebula washes
            let neb_a = [
                D2D1_GRADIENT_STOP { position: 0.0, color: pal.neb_a },
                D2D1_GRADIENT_STOP { position: 1.0, color: c_rgba(0, 0, 0, 0.0) },
            ];
            let na_pt = D2D_POINT_2F { x: WIN_W_DIP - 160.0, y: 80.0 };
            if let Some(na) = emblem::make_radial_aura(&rt, na_pt, 400.0, &neb_a) {
                rt.FillEllipse(&D2D1_ELLIPSE { point: na_pt, radiusX: 400.0, radiusY: 400.0 }, &na);
            }
            let neb_b = [
                D2D1_GRADIENT_STOP { position: 0.0, color: pal.neb_b },
                D2D1_GRADIENT_STOP { position: 1.0, color: c_rgba(0, 0, 0, 0.0) },
            ];
            let nb_pt = D2D_POINT_2F { x: RAIL_W + 200.0, y: WIN_H_DIP - 90.0 };
            if let Some(nb) = emblem::make_radial_aura(&rt, nb_pt, 360.0, &neb_b) {
                rt.FillEllipse(&D2D1_ELLIPSE { point: nb_pt, radiusX: 360.0, radiusY: 360.0 }, &nb);
            }

            // 1. Left Rail (104 DIP)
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

            // Approved v1.5 faceless horned-scythe-on-moon trademark badge
            if let Some(ref bmp) = mark_bmp {
                let plate = RectF::new(22.0, 20.0, 60.0, 60.0);
                if let Ok(br_plate) = rt.CreateSolidColorBrush(&c_rgba(0x0B, 0x09, 0x0F, if theme.is_light() { 0.90 } else { 0.65 }), None) {
                    rt.FillRoundedRectangle(&plate.rounded(14.0), &br_plate);
                }
                rt.DrawRoundedRectangle(&plate.rounded(14.0), &br_border, 0.9, None);
                rt.DrawBitmap(
                    bmp,
                    Some(&D2D_RECT_F { left: 26.0, top: 24.0, right: 78.0, bottom: 76.0 }),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
            self.d2d.draw_text_centered(&rt, "DAIMON", &self.d2d.fmt_brand, RectF::new(4.0, 88.0, RAIL_W - 8.0, 18.0), &br_gold);
            self.d2d.draw_text_centered(&rt, "ATELIER", &self.d2d.fmt_crest, RectF::new(4.0, 106.0, RAIL_W - 8.0, 14.0), &br_muted);
            emblem::draw_star_divider(&self.d2d.factory, &rt, 16.0, RAIL_W - 16.0, 128.0, 2.2, pal.border, &br_gold);

            let nav_names = ["灵台", "月相", "言灵", "结界"];
            for (idx, lbl) in nav_names.iter().enumerate() {
                let r = RectF::new(14.0, 148.0 + idx as f32 * 66.0, 76.0, 54.0);
                let active = idx == self.active_tab;
                let hovered = prev_hover == Some(self.hits.len());
                if active {
                    if let Some(bar_grad) = self.d2d.make_vertical_gradient(&rt, r.y + 10.0, r.y + r.h - 10.0, pal.accent, pal.gold) {
                        rt.FillRoundedRectangle(
                            &RectF::new(2.0, r.y + 10.0, 3.5, r.h - 20.0).rounded(1.75),
                            &bar_grad,
                        );
                    }
                    rt.FillRoundedRectangle(&r.rounded(12.0), &br_accent_soft);
                    rt.DrawRoundedRectangle(&r.rounded(12.0), &br_accent_rim, 1.0, None);
                } else if hovered {
                    rt.FillRoundedRectangle(&r.rounded(12.0), &br_inset);
                    rt.DrawRoundedRectangle(&r.rounded(12.0), &br_border, 0.9, None);
                }
                let ic_col = if active { &br_gold } else { &br_sec };
                draw_rail_icon(&rt, &self.d2d, idx, D2D_POINT_2F { x: r.x + r.w * 0.5, y: r.y + 20.0 }, ic_col, if active { &br_accent } else { &br_muted });
                self.d2d.draw_text_centered(
                    &rt,
                    lbl,
                    &self.d2d.fmt_micro,
                    RectF::new(r.x, r.y + 33.0, r.w, 16.0),
                    if active { &br_text } else { &br_muted },
                );
                self.hits.push(HitItem { rect: r, action: Action::Nav(idx) });
            }

            // Quick 3-skin orb switcher in left rail
            let orb_specs = [
                ("crimson_obsidian", c_rgb(0xE8, 0x3E, 0x5C)),
                ("amethyst_night", c_rgb(0xA4, 0x7A, 0xFF)),
                ("ivory_gold", c_rgb(0xF5, 0xEC, 0xDA)),
            ];
            for (i, (id, col)) in orb_specs.iter().enumerate() {
                let cx = 26.0 + i as f32 * 26.0;
                let cy = WIN_H_DIP - 74.0;
                let sel = theme == UiTheme::from_id(id);
                if let Ok(br_o) = rt.CreateSolidColorBrush(col, None) {
                    rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: 7.0, radiusY: 7.0 }, &br_o);
                }
                if sel {
                    rt.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: 10.0, radiusY: 10.0 }, &br_gold, 1.3, None);
                } else {
                    rt.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: 7.2, radiusY: 7.2 }, &br_border, 0.8, None);
                }
                self.hits.push(HitItem {
                    rect: RectF::new(cx - 11.0, cy - 11.0, 22.0, 22.0),
                    action: Action::SetTheme(id),
                });
            }

            // Bottom daemon status badge
            let online = self.stats.is_some();
            let sb = RectF::new(18.0, WIN_H_DIP - 44.0, RAIL_W - 36.0, 24.0);
            rt.FillRoundedRectangle(&sb.rounded(12.0), if online { &br_success_bg } else { &br_danger_bg });
            rt.FillEllipse(
                &D2D1_ELLIPSE { point: D2D_POINT_2F { x: sb.x + 13.0, y: sb.y + 12.0 }, radiusX: 3.5, radiusY: 3.5 },
                if online { &br_success } else { &br_danger },
            );
            self.d2d.draw_text(
                &rt,
                if online { "在线" } else { "离线" },
                &self.d2d.fmt_micro,
                RectF::new(sb.x + 24.0, sb.y + 5.0, sb.w - 28.0, 14.0),
                if online { &br_success } else { &br_danger },
            );

            // 2. Active page
            match self.active_tab {
                0 => self.paint_sanctuary(
                    &rt, &pal, mark_bmp.as_ref(), prev_hover, &br_inset, &br_border, &br_rim,
                    &br_hairline, &br_accent, &br_accent_soft, &br_accent_rim, &br_gold,
                    &br_btn_text, &br_success, &br_success_bg, &br_text, &br_sec, &br_muted,
                    &br_bar_muted, &br_bar_tick, &br_sw_off, &br_sw_knob,
                ),
                1 => self.paint_atelier(
                    &rt, &pal, prev_hover, &br_inset, &br_border, &br_rim, &br_hairline,
                    &br_accent, &br_accent_soft, &br_accent_rim, &br_gold, &br_text, &br_sec,
                    &br_muted, &br_sw_off, &br_sw_knob,
                ),
                2 => self.paint_oracle(
                    &rt, &pal, prev_hover, &br_rail, &br_inset, &br_input, &br_border, &br_rim,
                    &br_hairline, &br_accent, &br_accent_soft, &br_accent_rim, &br_gold,
                    &br_btn_text, &br_success, &br_success_bg, &br_danger, &br_danger_bg,
                    &br_text, &br_sec, &br_muted,
                ),
                _ => self.paint_shield(
                    &rt, &pal, &br_rail, &br_border, &br_rim, &br_hairline, &br_accent, &br_gold,
                    &br_success, &br_success_bg, &br_danger, &br_danger_bg, &br_text, &br_sec,
                    &br_muted, &br_sw_off, &br_sw_knob,
                ),
            }

            // Quiet bottom status strip
            let strip_w = if self.active_tab >= 2 { SPLIT_MAIN_W } else { MAIN_W };
            self.d2d.draw_text(
                &rt,
                &self.status_text,
                &self.d2d.fmt_micro,
                RectF::new(MAIN_X, WIN_H_DIP - 24.0, strip_w, 16.0),
                &br_muted,
            );

            if rt.EndDraw(None, None).is_err() {
                self.d2d.rt = None;
                self.d2d.mark_bmp = None;
            }
        }
    }

    // -------------------------------------------------------------------------
    // Tab 0: 灵台 (Overview Bento + Approved v1.5 Trademark Hero Crest)
    // -------------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    fn paint_sanctuary(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        pal: &Palette,
        mark_bmp: Option<&ID2D1Bitmap>,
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
        br_success: &ID2D1SolidColorBrush,
        br_success_bg: &ID2D1SolidColorBrush,
        br_text: &ID2D1SolidColorBrush,
        br_sec: &ID2D1SolidColorBrush,
        br_muted: &ID2D1SolidColorBrush,
        br_bar_muted: &ID2D1SolidColorBrush,
        br_bar_tick: &ID2D1SolidColorBrush,
        br_sw_off: &ID2D1SolidColorBrush,
        br_sw_knob: &ID2D1SolidColorBrush,
    ) {
        let stats = self.stats.clone();
        let mem_mb = stats.as_ref().map(|s| s.working_set_kb as f64 / 1024.0).unwrap_or(0.0);
        let lat_us = stats.as_ref().map(|s| s.avg_key_latency_us).unwrap_or(0);
        let dict_n = stats.as_ref().map(|s| s.dict_entries).unwrap_or(0);
        let learned_n = stats.as_ref().map(|s| s.learned_words).unwrap_or(0);
        let online = stats.is_some();

        self.d2d.draw_text(rt, "Daimon 灵台", &self.d2d.fmt_title, RectF::new(MAIN_X, 20.0, 280.0, 30.0), br_text);
        self.d2d.draw_text(rt, "栖月灵徽 · 高清磨砂 · 轻量游戏智能输入法", &self.d2d.fmt_small, RectF::new(MAIN_X, 50.0, 360.0, 18.0), br_muted);

        let pill_r = RectF::new(MAIN_X + MAIN_W - 344.0, 24.0, 118.0, 32.0);
        unsafe {
            rt.FillRoundedRectangle(&pill_r.rounded(16.0), if online { br_success_bg } else { br_accent_soft });
            rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: pill_r.x + 14.0, y: pill_r.y + 16.0 }, radiusX: 3.5, radiusY: 3.5 }, if online { br_success } else { br_accent });
        }
        self.d2d.draw_text(rt, if online { "守护在线" } else { "守护离线" }, &self.d2d.fmt_small, RectF::new(pill_r.x + 26.0, pill_r.y + 8.0, 84.0, 16.0), if online { br_success } else { br_accent });

        let replay_r = RectF::new(MAIN_X + MAIN_W - 216.0, 24.0, 118.0, 32.0);
        let rp_hov = prev_hover == Some(self.hits.len());
        unsafe {
            rt.FillRoundedRectangle(&replay_r.rounded(16.0), if rp_hov { br_accent_soft } else { br_inset });
            rt.DrawRoundedRectangle(&replay_r.rounded(16.0), if rp_hov { br_accent_rim } else { br_border }, 1.0, None);
        }
        self.d2d.draw_text_centered(rt, "✦ 重播开屏", &self.d2d.fmt_small, replay_r, br_gold);
        self.hits.push(HitItem { rect: replay_r, action: Action::ReplaySplash });

        let ref_r = RectF::new(MAIN_X + MAIN_W - 88.0, 24.0, 88.0, 32.0);
        let ref_hov = prev_hover == Some(self.hits.len());
        self.d2d.draw_primary_button(rt, ref_r, "刷新", ref_hov, pal, br_btn_text, br_rim);
        self.hits.push(HitItem { rect: ref_r, action: Action::Refresh });

        // Row 1 (62% : 38%)
        let gap = 18.0;
        let row1_y = 84.0;
        let row1_h = 304.0;
        let left_w = ((MAIN_W - gap) * 0.62).round();
        let right_w = MAIN_W - gap - left_w;

        // Hero card: RAM + 7-stage bar chart + approved v1.5 trademark crest
        let hero = RectF::new(MAIN_X, row1_y, left_w, row1_h);
        self.d2d.draw_glass_card(rt, hero, CARD_RADIUS, pal, br_border, br_rim);

        if let Some(bmp) = mark_bmp {
            let ms = 148.0;
            unsafe {
                rt.DrawBitmap(
                    bmp,
                    Some(&D2D_RECT_F {
                        left: hero.x + hero.w - ms - 12.0,
                        top: hero.y + 8.0,
                        right: hero.x + hero.w - 12.0,
                        bottom: hero.y + 8.0 + ms,
                    }),
                    if self.current_theme().is_light() { 0.38 } else { 0.28 },
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
        }

        self.d2d.draw_text(rt, "常驻内存占用", &self.d2d.fmt_heading, RectF::new(hero.x + 24.0, hero.y + 20.0, 180.0, 22.0), br_sec);
        let hero_num = if online { format!("{mem_mb:.1} MB") } else { "-- MB".to_owned() };
        self.d2d.draw_text(rt, &hero_num, &self.d2d.fmt_hero, RectF::new(hero.x + 24.0, hero.y + 46.0, 220.0, 48.0), br_text);

        let badge_r = RectF::new(hero.x + 216.0, hero.y + 60.0, 128.0, 22.0);
        let mem_ok = !online || mem_mb <= 35.0;
        unsafe { rt.FillRoundedRectangle(&badge_r.rounded(11.0), if mem_ok { br_success_bg } else { br_accent_soft }); }
        self.d2d.draw_text_centered(
            rt,
            if !online { "等待启动" } else if mem_ok { "✓ 低于 35MB 红线" } else { "⚠ 建议修剪内存" },
            &self.d2d.fmt_micro,
            badge_r,
            if mem_ok { br_success } else { br_accent },
        );
        self.d2d.draw_text(rt, &format!("击键延迟 {lat_us} us · OS mmap · 0% 空闲 CPU"), &self.d2d.fmt_micro, RectF::new(hero.x + 24.0, hero.y + 98.0, 280.0, 18.0), br_muted);

        let bars = [
            ("空闲", 12.0f32, false),
            ("热加载", 22.0f32, false),
            ("打字", 18.5f32, false),
            ("游戏", 13.0f32, false),
            ("同步后", 17.5f32, false),
            ("当前", (mem_mb as f32).clamp(2.0, 90.0), true),
            ("红线", 35.0f32, false),
        ];
        let chart_base_y = hero.y + hero.h - 38.0;
        let chart_max_h = 128.0;
        let max_val = bars.iter().map(|b| b.1).fold(40.0f32, f32::max);
        let bw = 42.0;
        let bgap = (hero.w - 64.0 - bw * bars.len() as f32) / (bars.len() as f32 - 1.0);
        unsafe {
            rt.DrawLine(D2D_POINT_2F { x: hero.x + 24.0, y: chart_base_y }, D2D_POINT_2F { x: hero.x + hero.w - 24.0, y: chart_base_y }, br_hairline, 1.0, None);
        }
        for (i, (lbl, val, focus)) in bars.iter().enumerate() {
            let bx = hero.x + 32.0 + i as f32 * (bw + bgap);
            let bh = ((val / max_val) * chart_max_h).max(10.0);
            let by = chart_base_y - bh;
            let br_rect = RectF::new(bx, by, bw, bh);
            unsafe {
                if *focus {
                    if let Some(grad) = self.d2d.make_vertical_gradient(rt, by, chart_base_y, pal.accent, c_rgba(pal.accent.r.mul_add(255.0, 0.0) as u8, pal.accent.g.mul_add(255.0, 0.0) as u8, pal.accent.b.mul_add(255.0, 0.0) as u8, 0.25)) {
                        rt.FillRoundedRectangle(&br_rect.rounded(7.0), &grad);
                    }
                    let pill = RectF::new(bx - 6.0, by - 25.0, bw + 12.0, 19.0);
                    rt.FillRoundedRectangle(&pill.rounded(9.5), br_accent_soft);
                    rt.DrawRoundedRectangle(&pill.rounded(9.5), br_accent_rim, 0.8, None);
                    self.d2d.draw_text_centered(rt, &format!("{val:.0}M"), &self.d2d.fmt_micro, pill, br_text);
                } else {
                    rt.FillRoundedRectangle(&br_rect.rounded(7.0), br_bar_muted);
                    rt.DrawLine(D2D_POINT_2F { x: bx + 8.0, y: by + 1.0 }, D2D_POINT_2F { x: bx + bw - 8.0, y: by + 1.0 }, br_bar_tick, 1.5, None);
                }
            }
            self.d2d.draw_text_centered(rt, lbl, &self.d2d.fmt_micro, RectF::new(bx - 6.0, chart_base_y + 8.0, bw + 12.0, 16.0), if *focus { br_text } else { br_muted });
        }

        // Right card: Live Candidate Bar Preview (Slot #3 [荐] + horizontal/vertical!)
        let aux = RectF::new(MAIN_X + left_w + gap, row1_y, right_w, row1_h);
        self.d2d.draw_glass_card(rt, aux, CARD_RADIUS, pal, br_border, br_rim);
        self.d2d.draw_text(rt, "候选框实景预览", &self.d2d.fmt_heading, RectF::new(aux.x + 22.0, aux.y + 20.0, 200.0, 22.0), br_sec);

        let is_vertical = self.config.candidate_layout == "vertical";
        let pv = RectF::new(aux.x + 22.0, aux.y + 52.0, aux.w - 44.0, if is_vertical { 112.0 } else { 78.0 });
        draw_candidate_skin_preview(&self.d2d.factory, rt, &self.d2d, pv, self.current_theme(), is_vertical);

        let meter_y = if is_vertical { aux.y + 178.0 } else { aux.y + 150.0 };
        let score = (if online { 6 } else { 0 })
            + (if dict_n >= 5_000 { 6 } else { 2 })
            + (if self.config.has_api_key() || self.config.ai_provider == "ollama" { 6 } else { 2 })
            + (if self.config.game_shield { 6 } else { 0 });
        self.d2d.draw_text(rt, "系统就绪度", &self.d2d.fmt_small, RectF::new(aux.x + 22.0, meter_y, 120.0, 18.0), br_sec);
        self.d2d.draw_text(rt, &format!("{score}/24"), &self.d2d.fmt_small, RectF::new(aux.x + aux.w - 64.0, meter_y, 42.0, 18.0), br_gold);
        draw_segmented_bars(rt, aux.x + 22.0, meter_y + 22.0, aux.w - 44.0, 16.0, 24, score, br_gold, br_bar_muted);

        let info_y = aux.y + 228.0;
        unsafe {
            rt.DrawLine(D2D_POINT_2F { x: aux.x + 22.0, y: info_y - 6.0 }, D2D_POINT_2F { x: aux.x + aux.w - 22.0, y: info_y - 6.0 }, br_hairline, 1.0, None);
            rt.DrawLine(D2D_POINT_2F { x: aux.x + 22.0, y: info_y + 30.0 }, D2D_POINT_2F { x: aux.x + aux.w - 22.0, y: info_y + 30.0 }, br_hairline, 1.0, None);
        }
        self.d2d.draw_text(rt, "当前月相", &self.d2d.fmt_small, RectF::new(aux.x + 22.0, info_y + 4.0, 80.0, 18.0), br_muted);
        self.d2d.draw_text(rt, self.current_theme().display_name(), &self.d2d.fmt_small, RectF::new(aux.x + aux.w - 110.0, info_y + 4.0, 88.0, 18.0), br_text);
        self.d2d.draw_text(rt, "排布 · 方案", &self.d2d.fmt_small, RectF::new(aux.x + 22.0, info_y + 40.0, 84.0, 18.0), br_muted);
        self.d2d.draw_text(
            rt,
            &format!("{} · {}", if is_vertical { "竖向" } else { "横向" }, scheme_short_name(self.config.scheme)),
            &self.d2d.fmt_small,
            RectF::new(aux.x + aux.w - 116.0, info_y + 40.0, 94.0, 18.0),
            br_text,
        );

        // Row 2: 1 : 1 : 1 Summary Bento
        let row2_y = row1_y + row1_h + gap;
        let row2_h = WIN_H_DIP - row2_y - 36.0;
        let cw = (MAIN_W - gap * 2.0) / 3.0;

        // 2a: Lexicon Donut
        let c1 = RectF::new(MAIN_X, row2_y, cw, row2_h);
        self.d2d.draw_glass_card(rt, c1, CARD_RADIUS, pal, br_border, br_rim);
        self.d2d.draw_text(rt, "词库与习惯", &self.d2d.fmt_heading, RectF::new(c1.x + 20.0, c1.y + 18.0, 120.0, 22.0), br_sec);
        let d_center = D2D_POINT_2F { x: c1.x + 72.0, y: c1.y + 114.0 };
        self.d2d.draw_arc(rt, d_center, 42.0, -PI * 0.5, PI * 1.42, br_accent, 11.0);
        self.d2d.draw_arc(rt, d_center, 42.0, PI * 0.98, PI * 0.36, br_gold, 11.0);
        self.d2d.draw_arc(rt, d_center, 42.0, PI * 1.40, PI * 0.08, br_success, 11.0);
        let total_lbl = if dict_n >= 10_000 { format!("{:.1}W", dict_n as f64 / 10_000.0) } else { format!("{dict_n}") };
        self.d2d.draw_text_centered(rt, &total_lbl, &self.d2d.fmt_kpi, RectF::new(d_center.x - 34.0, d_center.y - 16.0, 68.0, 32.0), br_text);
        self.d2d.draw_text(rt, &format!("快照：{:.1} MB", self.snapshot_size_mb), &self.d2d.fmt_small, RectF::new(c1.x + 132.0, c1.y + 84.0, cw - 146.0, 18.0), br_text);
        self.d2d.draw_text(rt, &format!("个人习惯：{learned_n} 条"), &self.d2d.fmt_small, RectF::new(c1.x + 132.0, c1.y + 110.0, cw - 146.0, 18.0), br_gold);
        self.d2d.draw_text(rt, "三号位 [荐] 预测已启用", &self.d2d.fmt_micro, RectF::new(c1.x + 132.0, c1.y + 136.0, cw - 146.0, 16.0), br_muted);
        let sync_link = RectF::new(c1.x + 20.0, c1.y + row2_h - 46.0, cw - 40.0, 30.0);
        let sl_hov = prev_hover == Some(self.hits.len());
        unsafe {
            rt.FillRoundedRectangle(&sync_link.rounded(15.0), if sl_hov { br_accent_soft } else { br_inset });
            rt.DrawRoundedRectangle(&sync_link.rounded(15.0), if sl_hov { br_accent_rim } else { br_border }, 1.0, None);
        }
        self.d2d.draw_text_centered(rt, if self.sync_running { "正在同步..." } else { "同步雾凇词库 ↗" }, &self.d2d.fmt_small, sync_link, br_text);
        self.hits.push(HitItem { rect: sync_link, action: Action::SyncDict });

        // 2b: Oracle AI
        let c2 = RectF::new(MAIN_X + cw + gap, row2_y, cw, row2_h);
        self.d2d.draw_glass_card(rt, c2, CARD_RADIUS, pal, br_border, br_rim);
        self.d2d.draw_text(rt, "言灵 AI", &self.d2d.fmt_heading, RectF::new(c2.x + 20.0, c2.y + 18.0, 120.0, 22.0), br_sec);
        let p = find_preset(&self.config.ai_provider);
        self.d2d.draw_text(rt, p.display_name, &self.d2d.fmt_kpi, RectF::new(c2.x + 20.0, c2.y + 58.0, cw - 40.0, 30.0), br_text);
        self.d2d.draw_text(rt, &self.config.ai_model, &self.d2d.fmt_small, RectF::new(c2.x + 20.0, c2.y + 92.0, cw - 40.0, 18.0), br_muted);
        let key_ok = !p.requires_key || self.config.has_api_key();
        let kb = RectF::new(c2.x + 20.0, c2.y + 122.0, 112.0, 22.0);
        unsafe { rt.FillRoundedRectangle(&kb.rounded(11.0), if key_ok { br_success_bg } else { br_accent_soft }); }
        self.d2d.draw_text_centered(rt, if !p.requires_key { "本地免 Key" } else if self.config.has_api_key() { "密钥已加密" } else { "待配置 Key" }, &self.d2d.fmt_micro, kb, if key_ok { br_success } else { br_accent });
        let ai_link = RectF::new(c2.x + 20.0, c2.y + row2_h - 46.0, cw - 40.0, 30.0);
        let al_hov = prev_hover == Some(self.hits.len());
        unsafe {
            rt.FillRoundedRectangle(&ai_link.rounded(15.0), if al_hov { br_accent_soft } else { br_inset });
            rt.DrawRoundedRectangle(&ai_link.rounded(15.0), if al_hov { br_accent_rim } else { br_border }, 1.0, None);
        }
        self.d2d.draw_text_centered(rt, "进入言灵工作台 ↗", &self.d2d.fmt_small, ai_link, br_text);
        self.hits.push(HitItem { rect: ai_link, action: Action::Nav(2) });

        // 2c: Game Shield + Double-Key Guard Badge
        let c3 = RectF::new(MAIN_X + (cw + gap) * 2.0, row2_y, cw, row2_h);
        self.d2d.draw_glass_card(rt, c3, CARD_RADIUS, pal, br_border, br_rim);
        self.d2d.draw_text(rt, "结界与护盾", &self.d2d.fmt_heading, RectF::new(c3.x + 20.0, c3.y + 18.0, 120.0, 22.0), br_sec);
        self.d2d.draw_text(rt, &format!("{} 款内置规则", self.game_profiles), &self.d2d.fmt_kpi, RectF::new(c3.x + 20.0, c3.y + 58.0, cw - 40.0, 30.0), br_text);
        let dk = RectF::new(c3.x + 20.0, c3.y + 92.0, 146.0, 20.0);
        unsafe { rt.FillRoundedRectangle(&dk.rounded(10.0), br_success_bg); }
        self.d2d.draw_text_centered(rt, "✓ 防连击 TestKey 护盾", &self.d2d.fmt_micro, dk, br_success);
        self.d2d.draw_text(rt, "仅离线模式", &self.d2d.fmt_small, RectF::new(c3.x + 20.0, c3.y + 126.0, cw - 90.0, 20.0), br_sec);
        let sw = RectF::new(c3.x + cw - 64.0, c3.y + 124.0, 44.0, 22.0);
        draw_toggle(rt, sw, self.config.offline_only, br_accent, br_sw_off, br_sw_knob);
        self.hits.push(HitItem { rect: sw, action: Action::ToggleOfflineOnly });
        let gs_link = RectF::new(c3.x + 20.0, c3.y + row2_h - 46.0, cw - 40.0, 30.0);
        let gl_hov = prev_hover == Some(self.hits.len());
        unsafe {
            rt.FillRoundedRectangle(&gs_link.rounded(15.0), if gl_hov { br_accent_soft } else { br_inset });
            rt.DrawRoundedRectangle(&gs_link.rounded(15.0), if gl_hov { br_accent_rim } else { br_border }, 1.0, None);
        }
        self.d2d.draw_text_centered(rt, "查看结界规则 ↗", &self.d2d.fmt_small, gs_link, br_text);
        self.hits.push(HitItem { rect: gs_link, action: Action::Nav(3) });
    }

    // -------------------------------------------------------------------------
    // Tab 1: 月相 (Appearance & Input Studio: 3 v1.5 Skins + H/V Layout)
    // -------------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    fn paint_atelier(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        pal: &Palette,
        prev_hover: Option<usize>,
        br_inset: &ID2D1SolidColorBrush,
        br_border: &ID2D1SolidColorBrush,
        br_rim: &ID2D1SolidColorBrush,
        br_hairline: &ID2D1SolidColorBrush,
        br_accent: &ID2D1SolidColorBrush,
        br_accent_soft: &ID2D1SolidColorBrush,
        br_accent_rim: &ID2D1SolidColorBrush,
        br_gold: &ID2D1SolidColorBrush,
        br_text: &ID2D1SolidColorBrush,
        br_sec: &ID2D1SolidColorBrush,
        br_muted: &ID2D1SolidColorBrush,
        br_sw_off: &ID2D1SolidColorBrush,
        br_sw_knob: &ID2D1SolidColorBrush,
    ) {
        self.d2d.draw_text(rt, "月相 · 外观与手感", &self.d2d.fmt_title, RectF::new(MAIN_X, 20.0, 320.0, 30.0), br_text);
        self.d2d.draw_text(rt, "桌面磨砂透感 · 游戏零模糊平面条 · 保存即热生效", &self.d2d.fmt_small, RectF::new(MAIN_X, 50.0, 420.0, 18.0), br_muted);

        let rp = RectF::new(MAIN_X + MAIN_W - 122.0, 24.0, 122.0, 32.0);
        let rp_hov = prev_hover == Some(self.hits.len());
        unsafe {
            rt.FillRoundedRectangle(&rp.rounded(16.0), if rp_hov { br_accent_soft } else { br_inset });
            rt.DrawRoundedRectangle(&rp.rounded(16.0), if rp_hov { br_accent_rim } else { br_border }, 1.0, None);
        }
        self.d2d.draw_text_centered(rt, "✦ 重播开屏", &self.d2d.fmt_small, rp, br_gold);
        self.hits.push(HitItem { rect: rp, action: Action::ReplaySplash });

        // Merged 4-metric bar
        let bar = RectF::new(MAIN_X, 84.0, MAIN_W, 102.0);
        self.d2d.draw_glass_card(rt, bar, CARD_RADIUS, pal, br_border, br_rim);
        let seg_w = bar.w / 4.0;
        let metrics = [
            ("月相皮肤", self.current_theme().display_name(), "DWM 磨砂玻璃"),
            ("候选排布", if self.config.candidate_layout == "vertical" { "竖向列表" } else { "横向浮条" }, "三号位 [荐] 固定"),
            ("拼音方案", scheme_display_name(self.config.scheme), "统一音节格解码"),
            ("光标阻尼", smoothness_label(self.config.caret_smoothness), "1.5px 常亮丝滑"),
        ];
        for (i, (k, v, sub)) in metrics.iter().enumerate() {
            let sx = bar.x + i as f32 * seg_w;
            if i > 0 {
                unsafe { rt.DrawLine(D2D_POINT_2F { x: sx, y: bar.y + 20.0 }, D2D_POINT_2F { x: sx, y: bar.y + bar.h - 20.0 }, br_hairline, 1.0, None); }
            }
            self.d2d.draw_text(rt, k, &self.d2d.fmt_micro, RectF::new(sx + 22.0, bar.y + 16.0, seg_w - 32.0, 16.0), br_muted);
            self.d2d.draw_text(rt, v, &self.d2d.fmt_kpi, RectF::new(sx + 22.0, bar.y + 37.0, seg_w - 32.0, 28.0), br_text);
            self.d2d.draw_text(rt, sub, &self.d2d.fmt_micro, RectF::new(sx + 22.0, bar.y + 70.0, seg_w - 32.0, 16.0), br_gold);
        }

        let gap = 18.0;
        let y2 = 204.0;
        let h2 = WIN_H_DIP - y2 - 36.0;
        let lw = ((MAIN_W - gap) * 0.67).round();
        let rw = MAIN_W - gap - lw;

        let left_card = RectF::new(MAIN_X, y2, lw, h2);
        self.d2d.draw_glass_card(rt, left_card, CARD_RADIUS, pal, br_border, br_rim);
        self.d2d.draw_text(rt, "三款月相皮肤（点击即时热切换）", &self.d2d.fmt_heading, RectF::new(left_card.x + 24.0, left_card.y + 18.0, 320.0, 22.0), br_sec);

        let skins = [
            ("crimson_obsidian", UiTheme::CrimsonObsidian, "绯黑 · 血月", "黑曜磨砂 · 绯红月刃"),
            ("amethyst_night", UiTheme::AmethystNight, "紫黑 · 幽月", "幽冥紫夜 · 香槟流金"),
            ("ivory_gold", UiTheme::IvoryGold, "白金 · 圣月", "瓷白磨砂 · 鎏金墨印"),
        ];
        let tgap = 12.0;
        let tw = (left_card.w - 48.0 - tgap * 2.0) / 3.0;
        let cur_theme = self.current_theme();
        for (i, (id, t, name, desc)) in skins.iter().enumerate() {
            let tr = RectF::new(left_card.x + 24.0 + i as f32 * (tw + tgap), left_card.y + 48.0, tw, 134.0);
            let sel = cur_theme == *t;
            unsafe {
                rt.FillRoundedRectangle(&tr.rounded(12.0), if sel { br_accent_soft } else { br_inset });
                rt.DrawRoundedRectangle(&tr.rounded(12.0), if sel { br_accent_rim } else { br_border }, if sel { 1.3 } else { 1.0 }, None);
            }
            let pv = RectF::new(tr.x + 8.0, tr.y + 8.0, tr.w - 16.0, 68.0);
            draw_candidate_skin_preview(&self.d2d.factory, rt, &self.d2d, pv, *t, false);
            self.d2d.draw_text(rt, name, &self.d2d.fmt_body_bold, RectF::new(tr.x + 12.0, tr.y + 86.0, tr.w - 24.0, 20.0), if sel { br_gold } else { br_text });
            self.d2d.draw_text(rt, desc, &self.d2d.fmt_micro, RectF::new(tr.x + 12.0, tr.y + 108.0, tr.w - 24.0, 16.0), br_muted);
            self.hits.push(HitItem { rect: tr, action: Action::SetTheme(id) });
        }

        unsafe {
            rt.DrawLine(D2D_POINT_2F { x: left_card.x + 24.0, y: left_card.y + 198.0 }, D2D_POINT_2F { x: left_card.x + left_card.w - 24.0, y: left_card.y + 198.0 }, br_hairline, 1.0, None);
            rt.DrawLine(D2D_POINT_2F { x: left_card.x + 24.0, y: left_card.y + 284.0 }, D2D_POINT_2F { x: left_card.x + left_card.w - 24.0, y: left_card.y + 284.0 }, br_hairline, 1.0, None);
            rt.DrawLine(D2D_POINT_2F { x: left_card.x + 24.0, y: left_card.y + 370.0 }, D2D_POINT_2F { x: left_card.x + left_card.w - 24.0, y: left_card.y + 370.0 }, br_hairline, 1.0, None);
        }

        // Candidate Layout Toggle (Horizontal / Vertical)
        self.d2d.draw_text(rt, "候选框排布方式", &self.d2d.fmt_heading, RectF::new(left_card.x + 24.0, left_card.y + 210.0, 200.0, 22.0), br_sec);
        for (i, (id, lbl)) in [("horizontal", "横向浮条"), ("vertical", "竖向列表")].into_iter().enumerate() {
            let sr = RectF::new(left_card.x + 24.0 + i as f32 * 144.0, left_card.y + 240.0, 132.0, 30.0);
            let sel = self.config.candidate_layout == id;
            unsafe {
                rt.FillRoundedRectangle(&sr.rounded(15.0), if sel { br_accent_soft } else { br_inset });
                rt.DrawRoundedRectangle(&sr.rounded(15.0), if sel { br_accent_rim } else { br_border }, 1.0, None);
            }
            self.d2d.draw_text_centered(rt, lbl, &self.d2d.fmt_small, sr, if sel { br_gold } else { br_sec });
            self.hits.push(HitItem { rect: sr, action: Action::SetLayout(id) });
        }

        // Pinyin Scheme
        self.d2d.draw_text(rt, "拼音输入方案", &self.d2d.fmt_heading, RectF::new(left_card.x + 24.0, left_card.y + 296.0, 200.0, 22.0), br_sec);
        let schemes = [
            (PinyinScheme::FullPinyin, "全拼"),
            (PinyinScheme::Xiaohe, "小鹤双拼"),
            (PinyinScheme::Ziranma, "自然码双拼"),
            (PinyinScheme::Microsoft, "微软双拼"),
        ];
        for (i, (sc, lbl)) in schemes.into_iter().enumerate() {
            let sr = RectF::new(left_card.x + 24.0 + i as f32 * 136.0, left_card.y + 326.0, 126.0, 30.0);
            let sel = self.config.scheme == sc;
            unsafe {
                rt.FillRoundedRectangle(&sr.rounded(15.0), if sel { br_accent_soft } else { br_inset });
                rt.DrawRoundedRectangle(&sr.rounded(15.0), if sel { br_accent_rim } else { br_border }, 1.0, None);
            }
            self.d2d.draw_text_centered(rt, lbl, &self.d2d.fmt_small, sr, if sel { br_gold } else { br_sec });
            self.hits.push(HitItem { rect: sr, action: Action::SetScheme(sc) });
        }

        // Caret Smoothness
        self.d2d.draw_text(rt, "常亮光标丝滑阻尼", &self.d2d.fmt_heading, RectF::new(left_card.x + 24.0, left_card.y + 382.0, 200.0, 22.0), br_sec);
        for (i, (lv, lbl)) in [(1u8, "极速跟手"), (2u8, "标准丝滑"), (3u8, "柔和阻尼")].into_iter().enumerate() {
            let sr = RectF::new(left_card.x + 24.0 + i as f32 * 136.0, left_card.y + 412.0, 126.0, 30.0);
            let sel = self.config.caret_smoothness == lv;
            unsafe {
                rt.FillRoundedRectangle(&sr.rounded(15.0), if sel { br_accent_soft } else { br_inset });
                rt.DrawRoundedRectangle(&sr.rounded(15.0), if sel { br_accent_rim } else { br_border }, 1.0, None);
            }
            self.d2d.draw_text_centered(rt, lbl, &self.d2d.fmt_small, sr, if sel { br_gold } else { br_sec });
            self.hits.push(HitItem { rect: sr, action: Action::SetSmoothness(lv) });
        }

        // Right toggle inspector
        let right_card = RectF::new(MAIN_X + lw + gap, y2, rw, h2);
        self.d2d.draw_glass_card(rt, right_card, CARD_RADIUS, pal, br_border, br_rim);
        self.d2d.draw_text(rt, "输入行为开关", &self.d2d.fmt_heading, RectF::new(right_card.x + 22.0, right_card.y + 18.0, 200.0, 22.0), br_sec);
        let toggles = [
            ("中英混输", "防止 what / GitHub 被误切", self.config.mixed_english, Action::ToggleMixedEnglish),
            ("模糊音", "z/zh · c/ch · s/sh · l/n", self.config.fuzzy_pinyin, Action::ToggleFuzzy),
            ("拼音纠错", "邻键容错 · 换位 · 漏 g", self.config.enable_typo_correction, Action::ToggleTypo),
            ("默认中文", "新窗口初始为中文模式", self.config.default_mode == InputMode::Chinese, Action::ToggleDefaultChinese),
            ("仅离线模式", "启用后禁止任何后台联网", self.config.offline_only, Action::ToggleOfflineOnly),
        ];
        for (i, (title, sub, on, act)) in toggles.into_iter().enumerate() {
            let ry = right_card.y + 58.0 + i as f32 * 68.0;
            if i > 0 {
                unsafe { rt.DrawLine(D2D_POINT_2F { x: right_card.x + 22.0, y: ry - 10.0 }, D2D_POINT_2F { x: right_card.x + right_card.w - 22.0, y: ry - 10.0 }, br_hairline, 1.0, None); }
            }
            self.d2d.draw_text(rt, title, &self.d2d.fmt_body_bold, RectF::new(right_card.x + 22.0, ry, right_card.w - 92.0, 20.0), br_text);
            self.d2d.draw_text(rt, sub, &self.d2d.fmt_micro, RectF::new(right_card.x + 22.0, ry + 22.0, right_card.w - 92.0, 16.0), br_muted);
            let sw = RectF::new(right_card.x + right_card.w - 64.0, ry + 8.0, 42.0, 22.0);
            draw_toggle(rt, sw, on, br_accent, br_sw_off, br_sw_knob);
            self.hits.push(HitItem { rect: sw, action: act });
        }

        let tip_r = RectF::new(right_card.x + 18.0, right_card.y + h2 - 54.0, right_card.w - 36.0, 38.0);
        unsafe { rt.FillRoundedRectangle(&tip_r.rounded(10.0), br_inset); }
        self.d2d.draw_text_centered(rt, "三号候选位固定 [荐] 联想下一词", &self.d2d.fmt_micro, tip_r, br_gold);
    }

    // -------------------------------------------------------------------------
    // Tab 2: 言灵 (Lexicon Sync Strip + AI Oracle Workbench + 11 Presets Rail)
    // -------------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    fn paint_oracle(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        pal: &Palette,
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
        let dict_n = self.stats.as_ref().map(|s| s.dict_entries).unwrap_or(0);
        let learned_n = self.stats.as_ref().map(|s| s.learned_words).unwrap_or(0);

        self.d2d.draw_text(rt, &format!("言灵 · {}", preset.display_name), &self.d2d.fmt_title, RectF::new(MAIN_X, 24.0, 380.0, 30.0), br_text);
        self.d2d.draw_text(rt, preset.note, &self.d2d.fmt_small, RectF::new(MAIN_X, 56.0, 410.0, 18.0), br_muted);

        let btn_test = RectF::new(MAIN_X + SPLIT_MAIN_W - 236.0, 30.0, 108.0, 34.0);
        let t_hov = prev_hover == Some(self.hits.len());
        unsafe {
            rt.FillRoundedRectangle(&btn_test.rounded(17.0), if t_hov { br_accent_soft } else { br_inset });
            rt.DrawRoundedRectangle(&btn_test.rounded(17.0), if t_hov { br_accent_rim } else { br_border }, 1.0, None);
        }
        self.d2d.draw_text_centered(rt, if matches!(self.ai_test_status, TestStatus::Testing) { "测试中..." } else { "测试连接" }, &self.d2d.fmt_small, btn_test, br_text);
        self.hits.push(HitItem { rect: btn_test, action: Action::TestAi });

        let btn_save = RectF::new(MAIN_X + SPLIT_MAIN_W - 118.0, 30.0, 118.0, 34.0);
        let s_hov = prev_hover == Some(self.hits.len());
        self.d2d.draw_primary_button(rt, btn_save, "保存并生效", s_hov, pal, br_btn_text, br_rim);
        self.hits.push(HitItem { rect: btn_save, action: Action::SaveAi });

        let card = RectF::new(MAIN_X, ORACLE_CARD_Y, SPLIT_MAIN_W, WIN_H_DIP - 134.0);
        self.d2d.draw_glass_card(rt, card, CARD_RADIUS, pal, br_border, br_rim);

        // Top integrated Lexicon sync bar
        self.d2d.draw_text(
            rt,
            &format!("词库：{dict_n} 条  ·  快照：{:.1} MB  ·  个人习惯：{learned_n} 条  ·  OS mmap", self.snapshot_size_mb),
            &self.d2d.fmt_small,
            RectF::new(card.x + 28.0, card.y + 24.0, card.w - 196.0, 20.0),
            br_sec,
        );
        self.d2d.draw_text(
            rt,
            "雾凇拼音 8105 + base · jsDelivr/GitHub 双镜像按需编译",
            &self.d2d.fmt_micro,
            RectF::new(card.x + 28.0, card.y + 46.0, card.w - 196.0, 16.0),
            br_muted,
        );
        let sync_btn = RectF::new(card.x + card.w - 160.0, card.y + 24.0, 132.0, 32.0);
        let sy_hov = prev_hover == Some(self.hits.len());
        unsafe {
            rt.FillRoundedRectangle(&sync_btn.rounded(16.0), if sy_hov { br_accent_soft } else { br_inset });
            rt.DrawRoundedRectangle(&sync_btn.rounded(16.0), if sy_hov { br_accent_rim } else { br_border }, 1.0, None);
        }
        self.d2d.draw_text_centered(rt, if self.sync_running { "正在同步..." } else { "同步大词库" }, &self.d2d.fmt_small, sync_btn, br_gold);
        self.hits.push(HitItem { rect: sync_btn, action: Action::SyncDict });

        unsafe {
            rt.DrawLine(D2D_POINT_2F { x: card.x + 28.0, y: card.y + 76.0 }, D2D_POINT_2F { x: card.x + card.w - 28.0, y: card.y + 76.0 }, br_hairline, 1.0, None);
        }

        // Native EDIT field backdrops (aligned with layout_edits constants)
        self.d2d.draw_text(rt, "Endpoint 接口地址", &self.d2d.fmt_small, RectF::new(card.x + 28.0, card.y + EDIT_EP_Y - 22.0, 200.0, 18.0), br_sec);
        let ep_box = RectF::new(card.x + 28.0, card.y + EDIT_EP_Y, card.w - 56.0, 36.0);
        unsafe {
            rt.FillRoundedRectangle(&ep_box.rounded(10.0), br_input);
            rt.DrawRoundedRectangle(&ep_box.rounded(10.0), br_border, 1.0, None);
        }

        self.d2d.draw_text(rt, "Model 模型名称", &self.d2d.fmt_small, RectF::new(card.x + 28.0, card.y + EDIT_MD_Y - 22.0, 200.0, 18.0), br_sec);
        let md_box = RectF::new(card.x + 28.0, card.y + EDIT_MD_Y, card.w - 56.0, 36.0);
        unsafe {
            rt.FillRoundedRectangle(&md_box.rounded(10.0), br_input);
            rt.DrawRoundedRectangle(&md_box.rounded(10.0), br_border, 1.0, None);
        }

        self.d2d.draw_text(rt, "API Key（DPAPI 本机加密保存 · 绝不回显明文）", &self.d2d.fmt_small, RectF::new(card.x + 28.0, card.y + EDIT_KEY_Y - 22.0, 360.0, 18.0), br_sec);
        let key_box = RectF::new(card.x + 28.0, card.y + EDIT_KEY_Y, card.w - 156.0, 36.0);
        unsafe {
            rt.FillRoundedRectangle(&key_box.rounded(10.0), br_input);
            rt.DrawRoundedRectangle(&key_box.rounded(10.0), br_border, 1.0, None);
        }
        let clr_r = RectF::new(key_box.x + key_box.w + 12.0, card.y + EDIT_KEY_Y, 88.0, 36.0);
        let c_hov = prev_hover == Some(self.hits.len());
        unsafe {
            rt.FillRoundedRectangle(&clr_r.rounded(10.0), if c_hov { br_accent_soft } else { br_inset });
            rt.DrawRoundedRectangle(&clr_r.rounded(10.0), if c_hov { br_accent_rim } else { br_border }, 1.0, None);
        }
        self.d2d.draw_text_centered(rt, "清除 Key", &self.d2d.fmt_small, clr_r, br_sec);
        self.hits.push(HitItem { rect: clr_r, action: Action::ClearApiKey });

        let key_state_txt = if !preset.requires_key {
            "✓ 本地服务无需 Key"
        } else if self.config.has_api_key() {
            "✓ 已加密存储，留空保存将保留原 Key"
        } else {
            "尚未配置 Key，请直接 Ctrl+V 粘贴后点击测试连接"
        };
        self.d2d.draw_text(
            rt,
            key_state_txt,
            &self.d2d.fmt_micro,
            RectF::new(card.x + 28.0, card.y + EDIT_KEY_Y + 44.0, card.w - 56.0, 16.0),
            if !preset.requires_key || self.config.has_api_key() { br_success } else { br_muted },
        );

        unsafe {
            rt.DrawLine(D2D_POINT_2F { x: card.x + 28.0, y: card.y + 344.0 }, D2D_POINT_2F { x: card.x + card.w - 28.0, y: card.y + 344.0 }, br_hairline, 1.0, None);
        }

        let res_r = RectF::new(card.x + 28.0, card.y + 362.0, card.w - 56.0, 44.0);
        match &self.ai_test_status {
            TestStatus::Ok(msg) => {
                unsafe {
                    rt.FillRoundedRectangle(&res_r.rounded(12.0), br_success_bg);
                    rt.DrawRoundedRectangle(&res_r.rounded(12.0), br_success, 1.0, None);
                }
                self.d2d.draw_text(rt, &format!("✓  {msg}"), &self.d2d.fmt_body, RectF::new(res_r.x + 16.0, res_r.y + 12.0, res_r.w - 32.0, 20.0), br_success);
            }
            TestStatus::Err(msg) => {
                unsafe {
                    rt.FillRoundedRectangle(&res_r.rounded(12.0), br_danger_bg);
                    rt.DrawRoundedRectangle(&res_r.rounded(12.0), br_danger, 1.0, None);
                }
                self.d2d.draw_text(rt, &format!("✕  {msg}"), &self.d2d.fmt_body, RectF::new(res_r.x + 16.0, res_r.y + 12.0, res_r.w - 32.0, 20.0), br_danger);
            }
            TestStatus::Testing => {
                unsafe {
                    rt.FillRoundedRectangle(&res_r.rounded(12.0), br_inset);
                    rt.DrawRoundedRectangle(&res_r.rounded(12.0), br_gold, 1.0, None);
                }
                self.d2d.draw_text(rt, "正在通过守护进程发送轻量 ping 探测...", &self.d2d.fmt_body, RectF::new(res_r.x + 16.0, res_r.y + 12.0, res_r.w - 32.0, 20.0), br_gold);
            }
            TestStatus::Idle => {
                unsafe { rt.FillRoundedRectangle(&res_r.rounded(12.0), br_inset); }
                self.d2d.draw_text(rt, "打字时按 Tab 翻译当前选中词，再按 Tab 上屏 · Shift+Tab 续写", &self.d2d.fmt_small, RectF::new(res_r.x + 16.0, res_r.y + 13.0, res_r.w - 32.0, 20.0), br_muted);
            }
        }

        self.d2d.draw_text(rt, "默认翻译目标语种", &self.d2d.fmt_small, RectF::new(card.x + 28.0, card.y + 428.0, 200.0, 18.0), br_sec);
        for (i, (code, lbl)) in [("en", "English"), ("ja", "日本語"), ("ko", "한국어"), ("zh", "简体中文")].into_iter().enumerate() {
            let lr = RectF::new(card.x + 28.0 + i as f32 * 116.0, card.y + 456.0, 106.0, 32.0);
            let sel = self.config.translate_target_lang.eq_ignore_ascii_case(code);
            unsafe {
                rt.FillRoundedRectangle(&lr.rounded(16.0), if sel { br_accent_soft } else { br_inset });
                rt.DrawRoundedRectangle(&lr.rounded(16.0), if sel { br_accent_rim } else { br_border }, 1.0, None);
            }
            self.d2d.draw_text_centered(rt, lbl, &self.d2d.fmt_small, lr, if sel { br_gold } else { br_sec });
            self.hits.push(HitItem { rect: lr, action: Action::SelectTargetLang(code) });
        }

        self.d2d.draw_text(
            rt,
            &format!("数据目录：{} · 个人习惯实时落盘，单字权重已限幅防压制词组", self.data_dir.display()),
            &self.d2d.fmt_micro,
            RectF::new(card.x + 28.0, card.y + card.h - 34.0, card.w - 56.0, 18.0),
            br_muted,
        );

        // Fixed Right Pane (268 DIP): 11 AI Presets
        let rx = WIN_W_DIP - SPLIT_LIST_W;
        unsafe {
            rt.FillRectangle(&D2D_RECT_F { left: rx, top: 0.0, right: WIN_W_DIP, bottom: WIN_H_DIP }, br_rail);
            rt.DrawLine(D2D_POINT_2F { x: rx, y: 0.0 }, D2D_POINT_2F { x: rx, y: WIN_H_DIP }, br_hairline, 1.0, None);
        }
        self.d2d.draw_text(rt, "热门 AI 预设（11）", &self.d2d.fmt_heading, RectF::new(rx + 20.0, 24.0, 220.0, 22.0), br_text);
        self.d2d.draw_text(rt, "一键切换，无需手输接口", &self.d2d.fmt_micro, RectF::new(rx + 20.0, 48.0, 220.0, 16.0), br_muted);

        for (i, p) in AI_PRESETS.iter().enumerate() {
            let pr = RectF::new(rx + 14.0, 76.0 + i as f32 * 52.0, SPLIT_LIST_W - 28.0, 44.0);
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
            self.d2d.draw_text(rt, p.short_name, &self.d2d.fmt_body_bold, RectF::new(pr.x + 14.0, pr.y + 6.0, pr.w - 72.0, 18.0), if sel { br_text } else { br_sec });
            self.d2d.draw_text(rt, if p.id == "custom" { "自定义端点" } else { p.default_model }, &self.d2d.fmt_micro, RectF::new(pr.x + 14.0, pr.y + 24.0, pr.w - 24.0, 14.0), br_muted);
            if !p.requires_key {
                let tag = RectF::new(pr.x + pr.w - 52.0, pr.y + 7.0, 42.0, 16.0);
                unsafe { rt.FillRoundedRectangle(&tag.rounded(8.0), br_success_bg); }
                self.d2d.draw_text_centered(rt, "免Key", &self.d2d.fmt_micro, tag, br_success);
            }
            self.hits.push(HitItem { rect: pr, action: Action::SelectAiPreset(p.id) });
        }
    }

    // -------------------------------------------------------------------------
    // Tab 3: 结界 (Game Shield + Steam/CEF Double-Key Shield + Rules Rail)
    // -------------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    fn paint_shield(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        pal: &Palette,
        br_rail: &ID2D1SolidColorBrush,
        br_border: &ID2D1SolidColorBrush,
        br_rim: &ID2D1SolidColorBrush,
        br_hairline: &ID2D1SolidColorBrush,
        br_accent: &ID2D1SolidColorBrush,
        br_gold: &ID2D1SolidColorBrush,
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
        self.d2d.draw_text(rt, "结界 · 游戏护盾", &self.d2d.fmt_title, RectF::new(MAIN_X, 24.0, 280.0, 30.0), br_text);
        self.d2d.draw_text(rt, "零注入 · 零渲染钩子 · 零内核驱动 · Steam/CEF 防连击", &self.d2d.fmt_small, RectF::new(MAIN_X, 56.0, 460.0, 18.0), br_muted);

        let card = RectF::new(MAIN_X, 96.0, SPLIT_MAIN_W, WIN_H_DIP - 134.0);
        self.d2d.draw_glass_card(rt, card, CARD_RADIUS, pal, br_border, br_rim);

        self.d2d.draw_text(rt, "启用智能游戏护盾", &self.d2d.fmt_heading, RectF::new(card.x + 28.0, card.y + 26.0, 300.0, 22.0), br_text);
        self.d2d.draw_text(rt, "自动识别前景游戏进程并进入英文透传，防止 WASD 锁死", &self.d2d.fmt_small, RectF::new(card.x + 28.0, card.y + 52.0, card.w - 110.0, 18.0), br_muted);
        let sw = RectF::new(card.x + card.w - 72.0, card.y + 34.0, 44.0, 22.0);
        draw_toggle(rt, sw, self.config.game_shield, br_accent, br_sw_off, br_sw_knob);
        self.hits.push(HitItem { rect: sw, action: Action::ToggleGameShield });

        unsafe {
            rt.DrawLine(D2D_POINT_2F { x: card.x + 28.0, y: card.y + 94.0 }, D2D_POINT_2F { x: card.x + card.w - 28.0, y: card.y + 94.0 }, br_hairline, 1.0, None);
            rt.DrawLine(D2D_POINT_2F { x: card.x + 28.0, y: card.y + 324.0 }, D2D_POINT_2F { x: card.x + card.w - 28.0, y: card.y + 324.0 }, br_hairline, 1.0, None);
        }

        self.d2d.draw_text(rt, "反作弊与防连击红线", &self.d2d.fmt_heading, RectF::new(card.x + 28.0, card.y + 114.0, 260.0, 22.0), br_gold);
        let pledges = [
            "✓  严格零 DLL 注入、零 DirectX / Vulkan Hook、零内存读取",
            "✓  遇 Valorant / Vanguard、FACEIT、5E、完美平台立即回退系统默认输入法",
            "✓  只读 TestKey 探测 + 16ms/40ms 去重护盾，根治副屏/Steam 聊天双键连击",
            "✓  独占全屏且宿主不支持 UILess 时自动切回系统默认输入法",
            "✓  300 ms 内 TSF 握手未建立自动安全退回，绝不卡死输入",
        ];
        for (i, line) in pledges.iter().enumerate() {
            self.d2d.draw_text(rt, line, &self.d2d.fmt_body, RectF::new(card.x + 28.0, card.y + 148.0 + i as f32 * 33.0, card.w - 56.0, 24.0), if i == 0 || i == 2 { br_success } else { br_sec });
        }

        self.d2d.draw_text(rt, "游戏内快捷交互", &self.d2d.fmt_heading, RectF::new(card.x + 28.0, card.y + 344.0, 240.0, 22.0), br_gold);
        let tips = [
            "• 聊天键（Y / U / Enter）唤起中文，发送或 Esc 自动回到英文透传",
            "• ~ 控制台按键锁定英文输入状态，防止误触中文打断指令",
            "• 游戏模式下候选框自动关闭 DWM 磨砂与动画定时器，确保零帧率影响",
        ];
        for (i, line) in tips.iter().enumerate() {
            self.d2d.draw_text(rt, line, &self.d2d.fmt_small, RectF::new(card.x + 28.0, card.y + 378.0 + i as f32 * 28.0, card.w - 56.0, 20.0), br_muted);
        }

        // Right fixed 268 DIP game rules list
        let rx = WIN_W_DIP - SPLIT_LIST_W;
        unsafe {
            rt.FillRectangle(&D2D_RECT_F { left: rx, top: 0.0, right: WIN_W_DIP, bottom: WIN_H_DIP }, br_rail);
            rt.DrawLine(D2D_POINT_2F { x: rx, y: 0.0 }, D2D_POINT_2F { x: rx, y: WIN_H_DIP }, br_hairline, 1.0, None);
        }
        self.d2d.draw_text(rt, &format!("内置规则（{}）", self.game_profiles), &self.d2d.fmt_heading, RectF::new(rx + 20.0, 24.0, 220.0, 22.0), br_text);
        self.d2d.draw_text(rt, "支持 games.toml 自定义覆盖", &self.d2d.fmt_micro, RectF::new(rx + 20.0, 48.0, 220.0, 16.0), br_muted);

        for (i, (exe, title, strict)) in GAME_CATALOG.iter().enumerate() {
            let gy = 76.0 + i as f32 * 36.0;
            if gy + 32.0 > WIN_H_DIP - 10.0 {
                break;
            }
            if i > 0 {
                unsafe { rt.DrawLine(D2D_POINT_2F { x: rx + 20.0, y: gy - 3.0 }, D2D_POINT_2F { x: WIN_W_DIP - 20.0, y: gy - 3.0 }, br_hairline, 1.0, None); }
            }
            self.d2d.draw_text(rt, title, &self.d2d.fmt_small, RectF::new(rx + 20.0, gy + 2.0, 140.0, 16.0), br_text);
            self.d2d.draw_text(rt, exe, &self.d2d.fmt_micro, RectF::new(rx + 20.0, gy + 17.0, 150.0, 14.0), br_muted);
            let b = RectF::new(WIN_W_DIP - 82.0, gy + 8.0, 62.0, 18.0);
            unsafe { rt.FillRoundedRectangle(&b.rounded(9.0), if *strict { br_danger_bg } else { br_success_bg }); }
            self.d2d.draw_text_centered(rt, if *strict { "自动回退" } else { "聊天护盾" }, &self.d2d.fmt_micro, b, if *strict { br_danger } else { br_success });
        }
    }
}

fn scheme_display_name(s: PinyinScheme) -> &'static str {
    match s {
        PinyinScheme::FullPinyin => "全拼",
        PinyinScheme::Xiaohe => "小鹤双拼",
        PinyinScheme::Ziranma => "自然码双拼",
        PinyinScheme::Microsoft => "微软双拼",
    }
}

fn scheme_short_name(s: PinyinScheme) -> &'static str {
    match s {
        PinyinScheme::FullPinyin => "全拼",
        PinyinScheme::Xiaohe => "小鹤",
        PinyinScheme::Ziranma => "自然码",
        PinyinScheme::Microsoft => "微软",
    }
}

fn smoothness_label(lv: u8) -> &'static str {
    match lv {
        1 => "极速跟手",
        3 => "柔和阻尼",
        _ => "标准丝滑",
    }
}

fn draw_candidate_skin_preview(
    factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    d2d: &D2dRes,
    pv: RectF,
    theme: UiTheme,
    vertical: bool,
) {
    let (bg_t, bg_b, border, crest_mid, pill_t, pill_b, acc, pre_fg, txt_fg, idx_fg, badge_fg, badge_bg) = match theme {
        UiTheme::AmethystNight => (
            c_rgba(0x16, 0x10, 0x28, 0.92), c_rgba(0x0A, 0x07, 0x14, 0.96),
            c_rgba(0xA8, 0x80, 0xFF, 0.56), c_rgba(0xC6, 0xA8, 0xFF, 0.88),
            c_rgba(0x3A, 0x26, 0x64, 0.94), c_rgba(0x20, 0x15, 0x38, 0.96),
            c_rgb(0xB0, 0x86, 0xFF), c_rgb(0xF0, 0xEB, 0xFF),
            c_rgb(0xEA, 0xE4, 0xF8), c_rgb(0xD8, 0xC4, 0xFF),
            c_rgb(0xCE, 0xB8, 0xFF), c_rgba(0x2A, 0x1C, 0x4A, 0.92),
        ),
        UiTheme::IvoryGold => (
            c_rgba(0xFC, 0xF9, 0xF2, 0.96), c_rgba(0xED, 0xE5, 0xD6, 0.96),
            c_rgba(0xB6, 0x8A, 0x3E, 0.62), c_rgba(0xC8, 0x36, 0x52, 0.84),
            c_rgba(0xFF, 0xFE, 0xFA, 0.98), c_rgba(0xF2, 0xE8, 0xD8, 0.96),
            c_rgb(0xC4, 0x2A, 0x48), c_rgb(0x1E, 0x17, 0x1C),
            c_rgb(0x2A, 0x20, 0x24), c_rgb(0xA4, 0x20, 0x3C),
            c_rgb(0xA4, 0x20, 0x3C), c_rgba(0xF2, 0xE4, 0xCE, 0.96),
        ),
        UiTheme::CrimsonObsidian => (
            c_rgba(0x18, 0x0D, 0x14, 0.92), c_rgba(0x0B, 0x08, 0x0F, 0.96),
            c_rgba(0xE8, 0x4A, 0x68, 0.56), c_rgba(0xFF, 0x64, 0x86, 0.88),
            c_rgba(0x52, 0x1A, 0x2E, 0.94), c_rgba(0x2B, 0x0E, 0x19, 0.96),
            c_rgb(0xFF, 0x48, 0x68), c_rgb(0xFA, 0xF0, 0xF3),
            c_rgb(0xF2, 0xE9, 0xEC), c_rgb(0xFF, 0x8A, 0xA2),
            c_rgb(0xFF, 0x8A, 0xA2), c_rgba(0x36, 0x12, 0x1F, 0.92),
        ),
    };
    let compact = pv.w < 210.0;
    unsafe {
        let (Ok(br_bdr), Ok(br_acc), Ok(br_pre), Ok(br_txt), Ok(br_idx), Ok(br_bfg), Ok(br_bbg)) = (
            rt.CreateSolidColorBrush(&border, None),
            rt.CreateSolidColorBrush(&acc, None),
            rt.CreateSolidColorBrush(&pre_fg, None),
            rt.CreateSolidColorBrush(&txt_fg, None),
            rt.CreateSolidColorBrush(&idx_fg, None),
            rt.CreateSolidColorBrush(&badge_fg, None),
            rt.CreateSolidColorBrush(&badge_bg, None),
        ) else {
            return;
        };

        if let Some(bg_grad) = d2d.make_vertical_gradient(rt, pv.y, pv.y + pv.h, bg_t, bg_b) {
            rt.FillRoundedRectangle(&pv.rounded(10.0), &bg_grad);
        }
        emblem::draw_star_divider(factory, rt, pv.x + pv.w * 0.14, pv.x + pv.w * 0.86, pv.y + 1.0, 0.0, crest_mid, &br_acc);
        rt.DrawRoundedRectangle(&pv.rounded(10.0), &br_bdr, 1.0, None);

        // Preedit + razor-sharp 1.5px crystal caret
        let py = pv.y + 8.0;
        let fmt_pre = if compact { &d2d.fmt_micro } else { &d2d.fmt_small };
        d2d.draw_text(rt, "xian'shi", fmt_pre, RectF::new(pv.x + 11.0, py, 82.0, 16.0), &br_pre);
        let cx = pv.x + if compact { 53.0 } else { 57.0 };
        rt.FillRoundedRectangle(&RectF::new(cx, py + 1.5, 1.5, 13.0).rounded(0.75), &br_acc);

        // Mode badge
        let br_rect = RectF::new(pv.x + pv.w - 32.0, py, 22.0, 15.0);
        rt.FillRoundedRectangle(&br_rect.rounded(4.0), &br_bbg);
        d2d.draw_text_centered(rt, "中", &d2d.fmt_micro, br_rect, &br_bfg);

        let div_y = pv.y + 28.0;
        emblem::draw_star_divider(factory, rt, pv.x + 10.0, pv.x + pv.w - 10.0, div_y, 2.0, border, &br_acc);

        if vertical {
            let rows = [("1.显示", false), ("2.现实", false), ("3.显示器", true)];
            for (i, (label, is_rec)) in rows.iter().enumerate() {
                let ry = div_y + 6.0 + i as f32 * 24.0;
                let row_r = RectF::new(pv.x + 9.0, ry, pv.w - 18.0, 21.0);
                if i == 0 {
                    if let Some(pg) = d2d.make_vertical_gradient(rt, row_r.y, row_r.y + row_r.h, pill_t, pill_b) {
                        rt.FillRoundedRectangle(&row_r.rounded(6.0), &pg);
                    }
                    rt.DrawRoundedRectangle(&row_r.rounded(6.0), &br_acc, 0.85, None);
                    rt.FillRoundedRectangle(&RectF::new(row_r.x + 1.5, row_r.y + 4.0, 2.2, row_r.h - 8.0).rounded(1.1), &br_acc);
                }
                d2d.draw_text(rt, label, &d2d.fmt_small, RectF::new(row_r.x + 8.0, row_r.y + 2.5, 90.0, 16.0), if i == 0 { &br_idx } else { &br_txt });
                if *is_rec {
                    let tag = RectF::new(row_r.x + row_r.w - 28.0, row_r.y + 3.0, 22.0, 15.0);
                    rt.FillRoundedRectangle(&tag.rounded(4.0), &br_bbg);
                    d2d.draw_text_centered(rt, "荐", &d2d.fmt_micro, tag, &br_bfg);
                }
            }
        } else {
            // Horizontal pill row showing Slot #3 [荐]
            let mp = RectF::new(pv.x + 9.0, div_y + 9.0, if compact { 44.0 } else { 58.0 }, 24.0);
            if let Some(pg) = d2d.make_vertical_gradient(rt, mp.y, mp.y + mp.h, pill_t, pill_b) {
                rt.FillRoundedRectangle(&mp.rounded(6.0), &pg);
            }
            rt.DrawRoundedRectangle(&mp.rounded(6.0), &br_acc, 0.85, None);
            let c_fmt = if compact { &d2d.fmt_micro } else { &d2d.fmt_small };
            let ty = mp.y + if compact { 4.5 } else { 3.5 };
            d2d.draw_text_centered(rt, "1.显示", c_fmt, mp, &br_idx);
            let x2 = mp.x + mp.w + if compact { 5.0 } else { 10.0 };
            d2d.draw_text(rt, "2.现实", c_fmt, RectF::new(x2, ty, 52.0, 16.0), &br_txt);
            let x3 = x2 + if compact { 39.0 } else { 50.0 };
            let avail = (pv.x + pv.w - 8.0) - x3;
            if avail >= 52.0 {
                d2d.draw_text(rt, if compact { "3.显示" } else { "3.显示器" }, c_fmt, RectF::new(x3, ty, avail - 20.0, 16.0), &br_txt);
                let tag = RectF::new(pv.x + pv.w - 26.0, mp.y + 4.5, 17.0, 15.0);
                rt.FillRoundedRectangle(&tag.rounded(4.0), &br_bbg);
                d2d.draw_text_centered(rt, "荐", &d2d.fmt_micro, tag, &br_bfg);
            }
        }
    }
}

fn draw_segmented_bars(
    rt: &ID2D1HwndRenderTarget,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    total: usize,
    filled: usize,
    br_on: &ID2D1SolidColorBrush,
    br_off: &ID2D1SolidColorBrush,
) {
    if total == 0 {
        return;
    }
    let gap = 3.0;
    let bw = ((w - gap * (total as f32 - 1.0)) / total as f32).max(2.0);
    for i in 0..total {
        let rr = RectF::new(x + i as f32 * (bw + gap), y, bw, h).rounded(2.0);
        unsafe {
            rt.FillRoundedRectangle(&rr, if i < filled { br_on } else { br_off });
        }
    }
}

fn draw_rail_icon(
    rt: &ID2D1HwndRenderTarget,
    d2d: &D2dRes,
    idx: usize,
    c: D2D_POINT_2F,
    br: &ID2D1SolidColorBrush,
    br_acc: &ID2D1SolidColorBrush,
) {
    unsafe {
        match idx {
            0 => {
                // 灵台 Bento Grid icon
                rt.DrawRoundedRectangle(&RectF::new(c.x - 8.0, c.y - 7.0, 9.0, 6.0).rounded(1.5), br, 1.4, None);
                rt.DrawRoundedRectangle(&RectF::new(c.x + 3.0, c.y - 7.0, 5.0, 14.0).rounded(1.5), br_acc, 1.4, None);
                rt.DrawRoundedRectangle(&RectF::new(c.x - 8.0, c.y + 1.0, 9.0, 6.0).rounded(1.5), br, 1.4, None);
            }
            1 => {
                // 月相 Crescent/Sliders icon
                d2d.draw_arc(rt, c, 6.8, -PI * 0.65, PI * 1.35, br, 1.6);
                d2d.draw_arc(rt, D2D_POINT_2F { x: c.x + 2.5, y: c.y - 1.2 }, 5.0, -PI * 0.6, PI * 1.15, br_acc, 1.3);
            }
            2 => {
                // 言灵 Oracle Spark icon
                d2d.draw_arc(rt, c, 6.5, -PI * 0.4, PI * 1.45, br_acc, 1.6);
                rt.FillEllipse(&D2D1_ELLIPSE { point: c, radiusX: 2.0, radiusY: 2.0 }, br);
            }
            _ => {
                // 结界 Shield icon
                rt.DrawRoundedRectangle(&RectF::new(c.x - 6.5, c.y - 7.0, 13.0, 13.0).rounded(4.0), br, 1.4, None);
                rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: c.x, y: c.y - 0.5 }, radiusX: 2.2, radiusY: 2.2 }, br_acc);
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
        Some(st) => Ok(format!(
            "同步完成 · 词条 {} · 当前常驻 {:.1} MB",
            st.dict_entries,
            st.working_set_kb as f64 / 1024.0
        )),
        None => Ok("同步完成（守护进程启动后自动映射最新词库）".to_owned()),
    }
}

fn create_dark_edit(parent: HWND, x: i32, y: i32, w: i32, h: i32, id: isize, password: bool, font: HFONT) -> HWND {
    let mut style = WS_CHILD.0 | WS_TABSTOP.0 | ES_AUTOHSCROLL as u32;
    if password {
        style |= ES_PASSWORD as u32;
    }
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            w!(""),
            WINDOW_STYLE(style),
            x,
            y,
            w,
            h,
            parent,
            HMENU(id as *mut c_void),
            GetModuleHandleW(None).unwrap_or_default(),
            None,
        )
        .unwrap_or_default()
    };
    if !hwnd.0.is_null() {
        unsafe {
            let _ = SendMessageW(hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
        }
    }
    hwnd
}

fn set_window_text(hwnd: HWND, text: &str) {
    let wide = HSTRING::from(text);
    unsafe {
        let _ = SetWindowTextW(hwnd, &wide);
    }
}

fn get_window_text(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let copied = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..copied.max(0) as usize])
    }
}

fn get_window_text_and_zeroize_control(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let copied = GetWindowTextW(hwnd, &mut buf);
        let text = String::from_utf16_lossy(&buf[..copied.max(0) as usize]);
        zeroize_u16(&mut buf);
        let _ = SetWindowTextW(hwnd, w!(""));
        text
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

unsafe fn try_apply_win10_acrylic(hwnd: HWND, is_light: bool) {
    let Ok(user32) = GetModuleHandleW(w!("user32.dll")) else {
        return;
    };
    let Some(proc) = GetProcAddress(user32, windows::core::s!("SetWindowCompositionAttribute")) else {
        return;
    };
    type FnSetWca = unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> i32;
    let set_wca: FnSetWca = std::mem::transmute(proc);
    let mut policy = AccentPolicy {
        accent_state: 4, // ACCENT_ENABLE_ACRYLICBLURBEHIND
        accent_flags: 2,
        gradient_color: if is_light { 0xCC_E4_EF_F4 } else { 0xB8_0A_05_07 },
        animation_id: 0,
    };
    let mut data = WindowCompositionAttribData {
        attrib: 19, // WCA_ACCENT_POLICY
        pv_data: &mut policy as *mut _ as *mut c_void,
        cb_data: size_of::<AccentPolicy>(),
    };
    let _ = set_wca(hwnd, &mut data);
}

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
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const c_void,
            size_of::<i32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const c_void,
            size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
        if DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop as *const _ as *const c_void,
            size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
        )
        .is_err()
        {
            try_apply_win10_acrylic(hwnd, is_light);
        }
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
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
            if !ptr.is_null() {
                let hdc = HDC(wparam.0 as *mut c_void);
                let _ = SetTextColor(hdc, COLORREF((*ptr).edit_fg_ref));
                let _ = SetBkColor(hdc, COLORREF((*ptr).edit_bg_ref));
                return LRESULT((*ptr).edit_bg_brush.0 as isize);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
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
                    let _ = SetWindowPos(
                        hwnd,
                        HWND::default(),
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                st.layout_edits(new_dpi);
                let _ = InvalidateRect(hwnd, None, false);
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
                let new_idx = st.hits.iter().position(|h| h.rect.contains(px, py));
                if new_idx != st.hover_hit_idx {
                    st.hover_hit_idx = new_idx;
                    let _ = InvalidateRect(hwnd, None, false);
                }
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
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
            if !ptr.is_null() {
                let st = &mut *ptr;
                if !st.edit_font.0.is_null() {
                    let _ = DeleteObject(HGDIOBJ(st.edit_font.0));
                }
                if !st.edit_bg_brush.0.is_null() {
                    let _ = DeleteObject(HGDIOBJ(st.edit_bg_brush.0));
                }
            }
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Generates the taskbar/window HICON directly from the approved v1.5 faceless
/// horned-scythe-on-moon trademark (box-filtered inside an obsidian squircle).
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
    let src = assets_v15::build_combined_mark_bgra((0xF6, 0xD2, 0xDA), (0xF2, 0x42, 0x66));
    let pixels = unsafe {
        std::slice::from_raw_parts_mut(bits_ptr as *mut u32, (size * size) as usize)
    };

    let s = size as f32;
    let pad = s * 0.06;
    let inner = s - pad * 2.0;
    let corner_r = s * 0.23;

    for y in 0..size {
        for x in 0..size {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            // Signed distance to rounded squircle backdrop
            let qx = (px - s * 0.5).abs() - (s * 0.5 - 1.0 - corner_r);
            let qy = (py - s * 0.5).abs() - (s * 0.5 - 1.0 - corner_r);
            let dist = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - corner_r;
            let bg_cov = (0.7 - dist).clamp(0.0, 1.0);

            let mut out_r = 0x0A as f32;
            let mut out_g = 0x07 as f32;
            let mut out_b = 0x0E as f32;
            let mut out_a = bg_cov;

            // Subtle crimson-gold rim on squircle perimeter
            let rim = (1.0 - (dist + 0.8).abs()).clamp(0.0, 1.0) * 0.72 * bg_cov;
            out_r = out_r * (1.0 - rim) + 0xD8 as f32 * rim;
            out_g = out_g * (1.0 - rim) + 0x3C as f32 * rim;
            out_b = out_b * (1.0 - rim) + 0x5E as f32 * rim;

            // Area-averaged trademark sample (super crisp at 32px / 64px)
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
                    // src is premultiplied BGRA
                    let pr = sr / cnt;
                    let pg = sg / cnt;
                    let pb = sb / cnt;
                    out_r = pr + out_r * (1.0 - a_norm);
                    out_g = pg + out_g * (1.0 - a_norm);
                    out_b = pb + out_b * (1.0 - a_norm);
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

    let mask_stride = ((size + 15) / 16) * 2;
    let mask_bytes = vec![0u8; (mask_stride * size) as usize];
    let hbm_mask = unsafe {
        CreateBitmap(size, size, 1, 1, Some(mask_bytes.as_ptr() as *const c_void))
    };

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

/// Runs the Direct2D Daimon Control Center window loop and exits cleanly on close.
pub fn run_window(data_dir: PathBuf, explicit_data_dir: bool, pipe_name: String) -> Result<(), String> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let hinstance = unsafe { GetModuleHandleW(None) }
        .map_err(|e| format!("GetModuleHandleW failed: {e}"))?;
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

    let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
    let ex_style = WINDOW_EX_STYLE(0);
    let monitor = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let work = if unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() } {
        info.rcWork
    } else {
        RECT { left: 0, top: 0, right: 1920, bottom: 1040 }
    };

    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            WINDOW_CLASS,
            WINDOW_TITLE,
            style,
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
    let initial_theme = UiTheme::from_id(&config.theme);
    let initial_pal = palette_for(initial_theme);
    try_apply_dwm_chrome(hwnd, initial_theme.is_light());

    let dpi = unsafe {
        let d = GetDpiForWindow(hwnd);
        if d == 0 {
            96
        } else {
            d
        }
    };
    let scale = dpi as f32 / 96.0;
    let client_w = (WIN_W_DIP * scale).ceil() as i32;
    let client_h = (WIN_H_DIP * scale).ceil() as i32;
    let mut rc = RECT { left: 0, top: 0, right: client_w, bottom: client_h };
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut rc, style, false, ex_style, dpi);
    }
    let outer_w = rc.right - rc.left;
    let outer_h = rc.bottom - rc.top;
    let pos_x = work.left + ((work.right - work.left) - outer_w) / 2;
    let pos_y = work.top + ((work.bottom - work.top) - outer_h) / 2;

    let d2d = D2dRes::new(hwnd)?;
    let edit_font = unsafe {
        CreateFontW(
            -((13.0 * scale).round() as i32),
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            w!("Microsoft YaHei UI"),
        )
    };
    let edit_bg_brush = unsafe { CreateSolidBrush(COLORREF(initial_pal.edit_bg_ref)) };

    let sc = |v: f32| (v * scale).round() as i32;
    let ex = sc(MAIN_X + 40.0);
    let full_w = sc(SPLIT_MAIN_W - 80.0);
    let key_w = sc(SPLIT_MAIN_W - 180.0);
    let eh = sc(21.0);
    let edt_endpoint = create_dark_edit(hwnd, ex, sc(ORACLE_CARD_Y + EDIT_EP_Y + 8.0), full_w, eh, ID_EDT_ENDPOINT, false, edit_font);
    let edt_model = create_dark_edit(hwnd, ex, sc(ORACLE_CARD_Y + EDIT_MD_Y + 8.0), full_w, eh, ID_EDT_MODEL, false, edit_font);
    let edt_api_key = create_dark_edit(hwnd, ex, sc(ORACLE_CARD_Y + EDIT_KEY_Y + 8.0), key_w, eh, ID_EDT_API_KEY, true, edit_font);

    let stats = fetch_daemon_stats(&pipe_name);
    let game_profiles = GameProfileRegistry::load_with_overrides(&data_dir).len();
    let snapshot_size_mb = measure_active_dict_mb(&data_dir);

    let mut state = Box::new(AppState {
        data_dir,
        explicit_data_dir,
        pipe_name,
        config,
        stats,
        game_profiles,
        snapshot_size_mb,
        active_tab: 0,
        hover_hit_idx: None,
        hits: Vec::new(),
        status_text: "就绪 · Daimon 栖月灵徽原生磨砂控制中心（zero WebView2）".to_owned(),
        sync_running: false,
        ai_test_status: TestStatus::Idle,
        ai_test_result_shared: Arc::new(Mutex::new(None)),
        sync_result_shared: Arc::new(Mutex::new(None)),
        d2d,
        edt_endpoint,
        edt_model,
        edt_api_key,
        edit_font,
        edit_bg_brush,
        edit_bg_ref: initial_pal.edit_bg_ref,
        edit_fg_ref: initial_pal.edit_fg_ref,
        win_w_px: client_w.max(1) as u32,
        win_h_px: client_h.max(1) as u32,
    });
    state.populate_ai_edits();
    state.sync_edit_visibility();

    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&mut *state as *mut AppState) as isize);
        let _ = SetWindowPos(hwnd, HWND::default(), pos_x, pos_y, outer_w, outer_h, SWP_NOZORDER);
        let _ = ShowWindow(hwnd, SW_SHOW);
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
