// SPDX-License-Identifier: Apache-2.0
//! Direct2D + DirectWrite + DWM Dark-Glass Control Center for Daimon IME.
//!
//! Structured after three dashboard layout archetypes:
//! - Tab 0 (Overview): 01 Bento Grid (`64% : 36%` hero row + `1:1:1` support row)
//! - Tab 1 (Appearance & Input): 02 Master-Detail (merged 4-metric bar + `8:4` split)
//! - Tab 2 (Lexicon & Habits): 02 Master-Detail (merged 4-metric bar + `8:4` split)
//! - Tab 3 (AI Assistant): 03 Split View (main single card + fixed `268 DIP` preset rail)
//! - Tab 4 (Game Shield): 03 Split View (main single card + fixed `268 DIP` game rules rail)
//!
//! Zero WebView2 / Electron dependencies, zero network DLLs, and zero flicker
//! (`WS_CLIPCHILDREN` + hover-index invalidation guard). Exits to 0 MB on close.

use crate::ai_presets::{find_preset, AI_PRESETS};
use crate::emblem::{self, SigilStyle};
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
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1LinearGradientBrush,
    ID2D1SolidColorBrush, ID2D1StrokeStyle, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE,
    D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_ROUND, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_GAMMA_2_2, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES,
    D2D1_SWEEP_DIRECTION_CLOCKWISE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_TEXT_METRICS,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateBitmap, CreateDIBSection, CreateFontW, CreateSolidBrush, DeleteObject,
    EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromPoint, SetBkColor, SetTextColor,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, DIB_RGB_COLORS, FF_DONTCARE, FW_NORMAL, HBRUSH, HDC, HFONT, HGDIOBJ,
    MONITORINFO, MONITOR_DEFAULTTOPRIMARY, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateProcessW, WaitForSingleObject, CREATE_NO_WINDOW, INFINITE, PROCESS_INFORMATION,
    STARTUPINFOW,
};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow,
    DispatchMessageW, GetMessageW, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW,
    LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassExW, SendMessageW, SetWindowLongPtrW,
    SetWindowPos, SetWindowTextW, ShowWindow, TranslateMessage, CREATESTRUCTW, ES_AUTOHSCROLL,
    ES_PASSWORD, GWLP_USERDATA, HICON, HMENU, ICONINFO, IDC_ARROW, MSG, SWP_NOZORDER, SW_HIDE,
    SW_SHOW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_CREATE, WM_CTLCOLOREDIT,
    WM_CTLCOLORSTATIC, WM_DESTROY, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_NCCREATE,
    WM_PAINT, WM_SETFONT, WM_SIZE, WNDCLASSEXW, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN,
    WS_MINIMIZEBOX, WS_SYSMENU, WS_TABSTOP,
};

const WINDOW_CLASS: PCWSTR = w!("DaimonImeSettingsHubV3");
const WINDOW_TITLE: PCWSTR = w!("Daimon IME 控制中心");

const WIN_W_DIP: f32 = 1100.0;
const WIN_H_DIP: f32 = 700.0;
const RAIL_W: f32 = 104.0;
const PAD: f32 = 24.0;
const MAIN_X: f32 = RAIL_W + PAD;
const MAIN_W: f32 = WIN_W_DIP - RAIL_W - PAD * 2.0;
const SPLIT_LIST_W: f32 = 268.0;
const SPLIT_MAIN_W: f32 = WIN_W_DIP - RAIL_W - SPLIT_LIST_W - PAD * 2.0;
const CARD_RADIUS: f32 = 18.0;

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

// Obsidian Sanctuary palette (v0.4 Daimon Eclipse)
const BG_CANVAS: D2D1_COLOR_F = c_rgb(0x06, 0x05, 0x09);
const BG_RAIL: D2D1_COLOR_F = c_rgb(0x0A, 0x08, 0x0E);
const BG_CARD_TOP: D2D1_COLOR_F = c_rgb(0x1B, 0x18, 0x22);
const BG_CARD_BOT: D2D1_COLOR_F = c_rgb(0x10, 0x0E, 0x15);
const BG_INSET: D2D1_COLOR_F = c_rgb(0x18, 0x15, 0x1F);
const BG_INPUT: D2D1_COLOR_F = c_rgb(0x10, 0x0E, 0x15);
const BORDER_GLASS: D2D1_COLOR_F = c_rgba(0xF0, 0xBD, 0x68, 0.14);
const BORDER_TOP_RIM: D2D1_COLOR_F = c_rgba(0xF5, 0xD4, 0x8E, 0.34);
const HAIRLINE: D2D1_COLOR_F = c_rgba(0xFF, 0xF0, 0xD6, 0.08);
const CRIMSON: D2D1_COLOR_F = c_rgb(0xE6, 0x3E, 0x56);
const CRIMSON_SOFT: D2D1_COLOR_F = c_rgba(0xE6, 0x3E, 0x56, 0.16);
const CRIMSON_RIM: D2D1_COLOR_F = c_rgba(0xE6, 0x3E, 0x56, 0.62);
const GOLD: D2D1_COLOR_F = c_rgb(0xF0, 0xBD, 0x68);
const GOLD_BRIGHT: D2D1_COLOR_F = c_rgb(0xF5, 0xCE, 0x7F);
const GOLD_DEEP: D2D1_COLOR_F = c_rgb(0xC5, 0x8A, 0x32);
const GOLD_HOV_TOP: D2D1_COLOR_F = c_rgb(0xFF, 0xE0, 0x9E);
const GOLD_HOV_BOT: D2D1_COLOR_F = c_rgb(0xD8, 0x9B, 0x3E);
const FILIGREE_CARD: D2D1_COLOR_F = c_rgba(0xF0, 0xBD, 0x68, 0.42);
const SUCCESS: D2D1_COLOR_F = c_rgb(0x22, 0xC5, 0x5E);
const SUCCESS_BG: D2D1_COLOR_F = c_rgba(0x22, 0xC5, 0x5E, 0.14);
const DANGER: D2D1_COLOR_F = c_rgb(0xEF, 0x44, 0x44);
const DANGER_BG: D2D1_COLOR_F = c_rgba(0xEF, 0x44, 0x44, 0.14);
const WHITE_BTN: D2D1_COLOR_F = c_rgb(0xF5, 0xCE, 0x7F);
const WHITE_BTN_HOVER: D2D1_COLOR_F = c_rgb(0xFF, 0xE0, 0x9E);
const BTN_DARK_TEXT: D2D1_COLOR_F = c_rgb(0x0B, 0x09, 0x0E);
const TEXT_PRIMARY: D2D1_COLOR_F = c_rgb(0xF8, 0xF3, 0xEC);
const TEXT_SECONDARY: D2D1_COLOR_F = c_rgb(0xB4, 0xA8, 0xAE);
const TEXT_MUTED: D2D1_COLOR_F = c_rgb(0x76, 0x6C, 0x75);
const BAR_MUTED: D2D1_COLOR_F = c_rgb(0x24, 0x20, 0x2B);
const BAR_TOP_TICK: D2D1_COLOR_F = c_rgba(0xF5, 0xD4, 0x8E, 0.25);
const SWITCH_OFF: D2D1_COLOR_F = c_rgb(0x2B, 0x26, 0x33);

// Native EDIT control COLORREF (0x00BBGGRR) matching BG_INPUT (#100E15).
const EDIT_BG_COLORREF: u32 = 0x00150E10;
const EDIT_FG_COLORREF: u32 = 0x00ECF3F8;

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
        let mk = |font: PCWSTR, size: f32, weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT| -> Result<IDWriteTextFormat, String> {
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
            if d == 0 { 96.0 } else { d as f32 }
        };
        let fmt_brand = mk(w!("Georgia"), 12.5, DWRITE_FONT_WEIGHT_BOLD)?;
        let fmt_crest = mk(w!("Georgia"), 9.5, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let fmt_title = mk(w!("Microsoft YaHei UI"), 22.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let fmt_heading = mk(w!("Microsoft YaHei UI"), 14.5, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let fmt_body = mk(w!("Microsoft YaHei UI"), 13.0, DWRITE_FONT_WEIGHT_NORMAL)?;
        let fmt_body_bold = mk(w!("Microsoft YaHei UI"), 13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let fmt_small = mk(w!("Microsoft YaHei UI"), 11.5, DWRITE_FONT_WEIGHT_NORMAL)?;
        let fmt_micro = mk(w!("Microsoft YaHei UI"), 10.5, DWRITE_FONT_WEIGHT_NORMAL)?;
        let fmt_hero = mk(w!("Georgia"), 40.0, DWRITE_FONT_WEIGHT_BOLD)?;
        let fmt_kpi = mk(w!("Georgia"), 22.0, DWRITE_FONT_WEIGHT_BOLD)?;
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
        self.rt = Some(rt.clone());
        Ok(rt)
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
        br_border: &ID2D1SolidColorBrush,
        br_rim: &ID2D1SolidColorBrush,
    ) {
        unsafe {
            if let Some(grad) = self.make_vertical_gradient(rt, r.y, r.y + r.h, BG_CARD_TOP, BG_CARD_BOT) {
                rt.FillRoundedRectangle(&r.rounded(radius), &grad);
            }
            rt.DrawRoundedRectangle(&r.rounded(radius), br_border, 1.0, None);
            // Top-center sacred gold-crimson shimmer hairline
            emblem::draw_star_divider(
                &self.factory,
                rt,
                r.x + radius,
                r.x + r.w - radius,
                r.y + 0.9,
                0.0,
                BORDER_TOP_RIM,
                br_rim,
            );
            // Delicate 6px gold corner filigree brackets
            if let Ok(br_fil) = rt.CreateSolidColorBrush(&FILIGREE_CARD, None) {
                emblem::draw_corner_filigree(rt, r.to_d2d(), 6.0, 6.0, &br_fil, 0.9);
            }
        }
    }

    fn draw_sacred_gold_button(
        &self,
        rt: &ID2D1HwndRenderTarget,
        r: RectF,
        label: &str,
        hovered: bool,
        br_btn_dark: &ID2D1SolidColorBrush,
        br_rim: &ID2D1SolidColorBrush,
    ) {
        let rad = r.h * 0.5;
        let c0 = if hovered { GOLD_HOV_TOP } else { GOLD_BRIGHT };
        let c1 = if hovered { GOLD_HOV_BOT } else { GOLD_DEEP };
        unsafe {
            if let Some(grad) = self.make_vertical_gradient(rt, r.y, r.y + r.h, c0, c1) {
                rt.FillRoundedRectangle(&r.rounded(rad), &grad);
            }
            if hovered {
                rt.DrawRoundedRectangle(&r.rounded(rad), br_rim, 1.1, None);
            }
            rt.DrawLine(
                D2D_POINT_2F { x: r.x + rad * 0.8, y: r.y + 1.0 },
                D2D_POINT_2F { x: r.x + r.w - rad * 0.8, y: r.y + 1.0 },
                br_rim,
                0.8,
                None,
            );
        }
        self.draw_text_centered(rt, label, &self.fmt_body_bold, r, br_btn_dark);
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
    win_w_px: u32,
    win_h_px: u32,
}

impl AppState {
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
        let show = if self.active_tab == 3 { SW_SHOW } else { SW_HIDE };
        unsafe {
            let _ = ShowWindow(self.edt_endpoint, show);
            let _ = ShowWindow(self.edt_model, show);
            let _ = ShowWindow(self.edt_api_key, show);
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
                if tab == 3 {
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
                self.status_text = "正在重播神魔双生觉醒开屏...".to_owned();
            }
            Action::SyncDict => self.trigger_sync(hwnd),
            Action::SetTheme(theme) => {
                self.config.theme = theme.to_owned();
                self.save_and_reload("已切换候选框主题配色");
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
        let Ok(rt) = self.d2d.ensure_rt(hwnd, self.win_w_px, self.win_h_px) else {
            return;
        };
        let mk = |c: D2D1_COLOR_F| unsafe { rt.CreateSolidColorBrush(&c, None).ok() };
        let (
            Some(br_rail),
            Some(br_inset),
            Some(br_input),
            Some(br_border),
            Some(br_rim),
            Some(br_hairline),
            Some(br_crimson),
            Some(br_crimson_soft),
            Some(br_crimson_rim),
            Some(br_gold),
            Some(br_success),
            Some(br_success_bg),
            Some(br_danger),
            Some(br_danger_bg),
            Some(br_white),
            Some(br_white_hov),
            Some(br_btn_dark),
            Some(br_text),
            Some(br_sec),
            Some(br_muted),
            Some(br_bar_muted),
            Some(br_bar_tick),
            Some(br_sw_off),
        ) = (
            mk(BG_RAIL),
            mk(BG_INSET),
            mk(BG_INPUT),
            mk(BORDER_GLASS),
            mk(BORDER_TOP_RIM),
            mk(HAIRLINE),
            mk(CRIMSON),
            mk(CRIMSON_SOFT),
            mk(CRIMSON_RIM),
            mk(GOLD),
            mk(SUCCESS),
            mk(SUCCESS_BG),
            mk(DANGER),
            mk(DANGER_BG),
            mk(WHITE_BTN),
            mk(WHITE_BTN_HOVER),
            mk(BTN_DARK_TEXT),
            mk(TEXT_PRIMARY),
            mk(TEXT_SECONDARY),
            mk(TEXT_MUTED),
            mk(BAR_MUTED),
            mk(BAR_TOP_TICK),
            mk(SWITCH_OFF),
        )
        else {
            return;
        };

        let prev_hover = self.hover_hit_idx;
        self.hits.clear();

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&BG_CANVAS));

            // 0. Obsidian Sanctuary atmospheric nebulae + giant translucent sigil watermark
            let neb_crimson = [
                D2D1_GRADIENT_STOP { position: 0.0, color: c_rgba(0xDA, 0x24, 0x48, 0.11) },
                D2D1_GRADIENT_STOP { position: 1.0, color: c_rgba(0x06, 0x05, 0x09, 0.0) },
            ];
            let nc_pt = D2D_POINT_2F { x: WIN_W_DIP - 140.0, y: 90.0 };
            if let Some(nc) = emblem::make_radial_aura(&rt, nc_pt, 380.0, &neb_crimson) {
                rt.FillEllipse(&D2D1_ELLIPSE { point: nc_pt, radiusX: 380.0, radiusY: 380.0 }, &nc);
            }
            let neb_gold = [
                D2D1_GRADIENT_STOP { position: 0.0, color: c_rgba(0xEC, 0xB6, 0x5A, 0.065) },
                D2D1_GRADIENT_STOP { position: 1.0, color: c_rgba(0x06, 0x05, 0x09, 0.0) },
            ];
            let ng_pt = D2D_POINT_2F { x: RAIL_W + 180.0, y: WIN_H_DIP - 80.0 };
            if let Some(ng) = emblem::make_radial_aura(&rt, ng_pt, 340.0, &neb_gold) {
                rt.FillEllipse(&D2D1_ELLIPSE { point: ng_pt, radiusX: 340.0, radiusY: 340.0 }, &ng);
            }
            emblem::draw_daimon_sigil(
                &self.d2d.factory,
                &rt,
                D2D_POINT_2F { x: WIN_W_DIP - 110.0, y: 125.0 },
                &SigilStyle::watermark(155.0, 0.055),
            );

            // 1. Heraldic Left Rail (104 DIP)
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

            // Full 5-stratum Daimon Eclipse Sigil + classical serif brand mark
            emblem::draw_daimon_sigil(
                &self.d2d.factory,
                &rt,
                D2D_POINT_2F { x: RAIL_W * 0.5, y: 50.0 },
                &SigilStyle::static_emblem(30.0),
            );
            self.d2d.draw_text_centered(
                &rt,
                "DAIMON",
                &self.d2d.fmt_brand,
                RectF::new(4.0, 86.0, RAIL_W - 8.0, 18.0),
                &br_gold,
            );
            self.d2d.draw_text_centered(
                &rt,
                "ECLIPSE",
                &self.d2d.fmt_crest,
                RectF::new(4.0, 103.0, RAIL_W - 8.0, 14.0),
                &br_muted,
            );
            emblem::draw_star_divider(
                &self.d2d.factory,
                &rt,
                16.0,
                RAIL_W - 16.0,
                124.0,
                2.4,
                c_rgba(0xF0, 0xBD, 0x68, 0.45),
                &br_gold,
            );

            let nav_names = ["总览", "外观", "词库", "AI", "护盾"];
            for (idx, short_lbl) in nav_names.iter().enumerate() {
                let r = RectF::new(14.0, 138.0 + idx as f32 * 64.0, 76.0, 54.0);
                let active = idx == self.active_tab;
                let hovered = prev_hover == Some(self.hits.len());
                if active {
                    if let Some(bar_grad) = self.d2d.make_vertical_gradient(&rt, r.y + 10.0, r.y + r.h - 10.0, CRIMSON, GOLD) {
                        rt.FillRoundedRectangle(
                            &RectF::new(2.0, r.y + 10.0, 4.0, r.h - 20.0).rounded(2.0),
                            &bar_grad,
                        );
                    }
                    rt.FillRoundedRectangle(&r.rounded(12.0), &br_crimson_soft);
                    rt.DrawRoundedRectangle(&r.rounded(12.0), &br_crimson_rim, 1.0, None);
                } else if hovered {
                    rt.FillRoundedRectangle(&r.rounded(12.0), &br_inset);
                    rt.DrawRoundedRectangle(&r.rounded(12.0), &br_rim, 0.9, None);
                }
                let ic_col = if active { &br_gold } else { &br_sec };
                draw_rail_icon(&rt, &self.d2d, idx, D2D_POINT_2F { x: r.x + r.w * 0.5, y: r.y + 20.0 }, ic_col, if active { &br_crimson } else { &br_muted });
                self.d2d.draw_text_centered(
                    &rt,
                    short_lbl,
                    &self.d2d.fmt_micro,
                    RectF::new(r.x, r.y + 33.0, r.w, 16.0),
                    if active { &br_gold } else { &br_muted },
                );
                self.hits.push(HitItem { rect: r, action: Action::Nav(idx) });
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

            // 2. Active layout page
            match self.active_tab {
                0 => self.paint_bento_overview(
                    &rt, prev_hover, &br_inset, &br_border, &br_rim, &br_hairline,
                    &br_crimson, &br_crimson_soft, &br_crimson_rim, &br_gold,
                    &br_success, &br_success_bg, &br_white, &br_white_hov, &br_btn_dark,
                    &br_text, &br_sec, &br_muted, &br_bar_muted, &br_bar_tick, &br_sw_off,
                ),
                1 => self.paint_master_appearance(
                    &rt, prev_hover, &br_inset, &br_border, &br_rim, &br_hairline,
                    &br_crimson, &br_crimson_soft, &br_crimson_rim, &br_gold,
                    &br_text, &br_sec, &br_muted, &br_sw_off,
                ),
                2 => self.paint_master_lexicon(
                    &rt, prev_hover, &br_inset, &br_border, &br_rim, &br_hairline,
                    &br_crimson, &br_crimson_soft, &br_crimson_rim, &br_gold, &br_success, &br_success_bg,
                    &br_white, &br_white_hov, &br_btn_dark, &br_text, &br_sec, &br_muted, &br_bar_muted,
                ),
                3 => self.paint_split_ai(
                    &rt, prev_hover, &br_rail, &br_inset, &br_input, &br_border, &br_rim, &br_hairline,
                    &br_crimson, &br_crimson_soft, &br_crimson_rim, &br_gold,
                    &br_success, &br_success_bg, &br_danger, &br_danger_bg,
                    &br_white, &br_white_hov, &br_btn_dark, &br_text, &br_sec, &br_muted,
                ),
                _ => self.paint_split_game_shield(
                    &rt, &br_rail, &br_inset, &br_border, &br_rim, &br_hairline,
                    &br_crimson, &br_crimson_soft, &br_gold, &br_success, &br_success_bg,
                    &br_danger, &br_danger_bg, &br_text, &br_sec, &br_muted, &br_sw_off,
                ),
            }

            // Quiet bottom status strip (aligned with active content width)
            let strip_w = if self.active_tab >= 3 { SPLIT_MAIN_W } else { MAIN_W };
            self.d2d.draw_text(
                &rt,
                &self.status_text,
                &self.d2d.fmt_micro,
                RectF::new(MAIN_X, WIN_H_DIP - 24.0, strip_w, 16.0),
                &br_muted,
            );

            if rt.EndDraw(None, None).is_err() {
                self.d2d.rt = None;
            }
        }
    }

    // -------------------------------------------------------------------------
    // Tab 0: Layout 01 · Bento Grid (64%:36% hero row + 1:1:1 support row)
    // -------------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    fn paint_bento_overview(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        prev_hover: Option<usize>,
        br_inset: &ID2D1SolidColorBrush,
        br_border: &ID2D1SolidColorBrush,
        br_rim: &ID2D1SolidColorBrush,
        br_hairline: &ID2D1SolidColorBrush,
        br_crimson: &ID2D1SolidColorBrush,
        br_crimson_soft: &ID2D1SolidColorBrush,
        br_crimson_rim: &ID2D1SolidColorBrush,
        br_gold: &ID2D1SolidColorBrush,
        br_success: &ID2D1SolidColorBrush,
        br_success_bg: &ID2D1SolidColorBrush,
        br_white: &ID2D1SolidColorBrush,
        br_white_hov: &ID2D1SolidColorBrush,
        br_btn_dark: &ID2D1SolidColorBrush,
        br_text: &ID2D1SolidColorBrush,
        br_sec: &ID2D1SolidColorBrush,
        br_muted: &ID2D1SolidColorBrush,
        br_bar_muted: &ID2D1SolidColorBrush,
        br_bar_tick: &ID2D1SolidColorBrush,
        br_sw_off: &ID2D1SolidColorBrush,
    ) {
        let stats = self.stats.clone();
        let mem_mb = stats.as_ref().map(|s| s.working_set_kb as f64 / 1024.0).unwrap_or(0.0);
        let lat_us = stats.as_ref().map(|s| s.avg_key_latency_us).unwrap_or(0);
        let dict_n = stats.as_ref().map(|s| s.dict_entries).unwrap_or(0);
        let learned_n = stats.as_ref().map(|s| s.learned_words).unwrap_or(0);
        let online = stats.is_some();

        // Top header directly on canvas
        self.d2d.draw_text(rt, "Daimon 总览", &self.d2d.fmt_title, RectF::new(MAIN_X, 20.0, 280.0, 30.0), br_text);
        self.d2d.draw_text(rt, "双生灵 · 轻量游戏智能输入法控制中心", &self.d2d.fmt_small, RectF::new(MAIN_X, 50.0, 360.0, 18.0), br_muted);

        let pill_r = RectF::new(MAIN_X + MAIN_W - 344.0, 24.0, 118.0, 32.0);
        unsafe {
            rt.FillRoundedRectangle(&pill_r.rounded(16.0), if online { br_success_bg } else { br_crimson_soft });
            rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: pill_r.x + 14.0, y: pill_r.y + 16.0 }, radiusX: 3.5, radiusY: 3.5 }, if online { br_success } else { br_crimson });
        }
        self.d2d.draw_text(
            rt,
            if online { "守护在线" } else { "守护离线" },
            &self.d2d.fmt_small,
            RectF::new(pill_r.x + 26.0, pill_r.y + 8.0, 84.0, 16.0),
            if online { br_success } else { br_crimson },
        );

        let replay_r = RectF::new(MAIN_X + MAIN_W - 216.0, 24.0, 118.0, 32.0);
        let rp_hov = prev_hover == Some(self.hits.len());
        unsafe {
            rt.FillRoundedRectangle(&replay_r.rounded(16.0), if rp_hov { br_crimson_soft } else { br_inset });
            rt.DrawRoundedRectangle(&replay_r.rounded(16.0), if rp_hov { br_crimson_rim } else { br_border }, 1.0, None);
        }
        self.d2d.draw_text_centered(rt, "✦ 重播开屏", &self.d2d.fmt_small, replay_r, br_gold);
        self.hits.push(HitItem { rect: replay_r, action: Action::ReplaySplash });

        let ref_r = RectF::new(MAIN_X + MAIN_W - 88.0, 24.0, 88.0, 32.0);
        let ref_hov = prev_hover == Some(self.hits.len());
        self.d2d.draw_sacred_gold_button(rt, ref_r, "刷新", ref_hov, br_btn_dark, br_rim);
        let _ = (br_white, br_white_hov);
        self.hits.push(HitItem { rect: ref_r, action: Action::Refresh });

        // Row 1 (64% : 36%)
        let gap = 18.0;
        let row1_y = 84.0;
        let row1_h = 304.0;
        let left_w = ((MAIN_W - gap) * 0.64).round();
        let right_w = MAIN_W - gap - left_w;

        // Hero Card (Left 64%): Core Memory + Vector Bar Chart
        let hero = RectF::new(MAIN_X, row1_y, left_w, row1_h);
        self.d2d.draw_glass_card(rt, hero, CARD_RADIUS, br_border, br_rim);
        self.d2d.draw_text(rt, "常驻内存占用", &self.d2d.fmt_heading, RectF::new(hero.x + 24.0, hero.y + 20.0, 180.0, 22.0), br_sec);
        let hero_num = if online { format!("{mem_mb:.1} MB") } else { "-- MB".to_owned() };
        self.d2d.draw_text(rt, &hero_num, &self.d2d.fmt_hero, RectF::new(hero.x + 24.0, hero.y + 46.0, 220.0, 48.0), br_text);

        let badge_r = RectF::new(hero.x + 216.0, hero.y + 62.0, 128.0, 22.0);
        let mem_ok = !online || mem_mb <= 35.0;
        unsafe { rt.FillRoundedRectangle(&badge_r.rounded(11.0), if mem_ok { br_success_bg } else { br_crimson_soft }); }
        self.d2d.draw_text_centered(
            rt,
            if !online { "等待启动" } else if mem_ok { "✓ 低于 35MB 红线" } else { "⚠ 建议修剪内存" },
            &self.d2d.fmt_micro,
            badge_r,
            if mem_ok { br_success } else { br_crimson },
        );

        let meta_r = RectF::new(hero.x + hero.w - 196.0, hero.y + 22.0, 172.0, 20.0);
        self.d2d.draw_text(rt, &format!("击键延迟 {lat_us} us · mmap 零拷贝"), &self.d2d.fmt_micro, meta_r, br_muted);

        // Bar chart comparing runtime stages (focus bar highlighted with crimson gradient)
        let bars = [
            ("空闲", 13.4f32, false),
            ("热加载", 24.0f32, false),
            ("打字", 21.5f32, false),
            ("游戏", 14.2f32, false),
            ("同步后", 18.8f32, false),
            ("当前", (mem_mb as f32).clamp(2.0, 90.0), true),
            ("红线", 35.0f32, false),
        ];
        let chart_base_y = hero.y + hero.h - 40.0;
        let chart_max_h = 148.0;
        let max_val = bars.iter().map(|b| b.1).fold(40.0f32, f32::max);
        let bw = 42.0;
        let bgap = (hero.w - 64.0 - bw * bars.len() as f32) / (bars.len() as f32 - 1.0);
        unsafe {
            rt.DrawLine(
                D2D_POINT_2F { x: hero.x + 24.0, y: chart_base_y },
                D2D_POINT_2F { x: hero.x + hero.w - 24.0, y: chart_base_y },
                br_hairline, 1.0, None,
            );
        }
        for (i, (lbl, val, focus)) in bars.iter().enumerate() {
            let bx = hero.x + 32.0 + i as f32 * (bw + bgap);
            let bh = ((val / max_val) * chart_max_h).max(10.0);
            let by = chart_base_y - bh;
            let br_rect = RectF::new(bx, by, bw, bh);
            unsafe {
                if *focus {
                    if let Some(grad) = self.d2d.make_vertical_gradient(rt, by, chart_base_y, CRIMSON, c_rgba(0xE6, 0x3E, 0x56, 0.25)) {
                        rt.FillRoundedRectangle(&br_rect.rounded(8.0), &grad);
                    }
                    let pill = RectF::new(bx - 6.0, by - 26.0, bw + 12.0, 20.0);
                    rt.FillRoundedRectangle(&pill.rounded(10.0), br_crimson_soft);
                    rt.DrawRoundedRectangle(&pill.rounded(10.0), br_crimson_rim, 0.8, None);
                    self.d2d.draw_text_centered(rt, &format!("{val:.0}M"), &self.d2d.fmt_micro, pill, br_text);
                } else {
                    rt.FillRoundedRectangle(&br_rect.rounded(8.0), br_bar_muted);
                    rt.DrawLine(D2D_POINT_2F { x: bx + 8.0, y: by + 1.0 }, D2D_POINT_2F { x: bx + bw - 8.0, y: by + 1.0 }, br_bar_tick, 1.5, None);
                }
            }
            self.d2d.draw_text_centered(rt, lbl, &self.d2d.fmt_micro, RectF::new(bx - 6.0, chart_base_y + 8.0, bw + 12.0, 16.0), if *focus { br_text } else { br_muted });
        }

        // Right Aux Card (36%): Live Candidate Preview + 24-Bar Segmented Readiness
        let aux = RectF::new(MAIN_X + left_w + gap, row1_y, right_w, row1_h);
        self.d2d.draw_glass_card(rt, aux, CARD_RADIUS, br_border, br_rim);
        self.d2d.draw_text(rt, "候选框实景预览", &self.d2d.fmt_heading, RectF::new(aux.x + 22.0, aux.y + 20.0, 200.0, 22.0), br_sec);

        let pv = RectF::new(aux.x + 22.0, aux.y + 54.0, aux.w - 44.0, 76.0);
        draw_candidate_skin_preview(
            &self.d2d.factory,
            rt,
            &self.d2d,
            pv,
            &self.config.theme,
            "ni'hao",
            "1.你好",
            "2.拟好",
            br_text,
            br_sec,
        );

        // 24-bar segmented matrix indicator
        let score = (if online { 6 } else { 0 })
            + (if dict_n >= 5_000 { 6 } else { 2 })
            + (if self.config.has_api_key() || self.config.ai_provider == "ollama" { 6 } else { 2 })
            + (if self.config.game_shield { 6 } else { 0 });
        self.d2d.draw_text(rt, "系统就绪度", &self.d2d.fmt_small, RectF::new(aux.x + 22.0, aux.y + 150.0, 120.0, 18.0), br_sec);
        self.d2d.draw_text(rt, &format!("{}/24", score), &self.d2d.fmt_small, RectF::new(aux.x + aux.w - 64.0, aux.y + 150.0, 42.0, 18.0), br_gold);
        draw_segmented_bars(rt, aux.x + 22.0, aux.y + 174.0, aux.w - 44.0, 22.0, 24, score, br_gold, br_bar_muted);

        unsafe {
            rt.DrawLine(D2D_POINT_2F { x: aux.x + 22.0, y: aux.y + 218.0 }, D2D_POINT_2F { x: aux.x + aux.w - 22.0, y: aux.y + 218.0 }, br_hairline, 1.0, None);
            rt.DrawLine(D2D_POINT_2F { x: aux.x + 22.0, y: aux.y + 258.0 }, D2D_POINT_2F { x: aux.x + aux.w - 22.0, y: aux.y + 258.0 }, br_hairline, 1.0, None);
        }
        self.d2d.draw_text(rt, "当前主题", &self.d2d.fmt_small, RectF::new(aux.x + 22.0, aux.y + 230.0, 80.0, 18.0), br_muted);
        self.d2d.draw_text(rt, theme_display_name(&self.config.theme), &self.d2d.fmt_small, RectF::new(aux.x + aux.w - 110.0, aux.y + 230.0, 88.0, 18.0), br_text);
        self.d2d.draw_text(rt, "拼音方案", &self.d2d.fmt_small, RectF::new(aux.x + 22.0, aux.y + 270.0, 80.0, 18.0), br_muted);
        self.d2d.draw_text(rt, scheme_display_name(self.config.scheme), &self.d2d.fmt_small, RectF::new(aux.x + aux.w - 110.0, aux.y + 270.0, 88.0, 18.0), br_text);

        // Row 2: 1 : 1 : 1 Support Bento Row
        let row2_y = row1_y + row1_h + gap;
        let row2_h = WIN_H_DIP - row2_y - 36.0;
        let cw = (MAIN_W - gap * 2.0) / 3.0;

        // 2a: Donut chart for lexicon
        let c1 = RectF::new(MAIN_X, row2_y, cw, row2_h);
        self.d2d.draw_glass_card(rt, c1, CARD_RADIUS, br_border, br_rim);
        self.d2d.draw_text(rt, "词库结构", &self.d2d.fmt_heading, RectF::new(c1.x + 20.0, c1.y + 18.0, 120.0, 22.0), br_sec);
        let d_center = D2D_POINT_2F { x: c1.x + 74.0, y: c1.y + 114.0 };
        self.d2d.draw_arc(rt, d_center, 44.0, -PI * 0.5, PI * 1.42, br_crimson, 12.0);
        self.d2d.draw_arc(rt, d_center, 44.0, PI * 0.98, PI * 0.36, br_gold, 12.0);
        self.d2d.draw_arc(rt, d_center, 44.0, PI * 1.40, PI * 0.08, br_success, 12.0);
        let total_lbl = if dict_n >= 10_000 { format!("{:.1}W", dict_n as f64 / 10_000.0) } else { format!("{dict_n}") };
        self.d2d.draw_text_centered(rt, &total_lbl, &self.d2d.fmt_kpi, RectF::new(d_center.x - 36.0, d_center.y - 16.0, 72.0, 32.0), br_text);
        self.d2d.draw_text(rt, &format!("快照：{:.1} MB", self.snapshot_size_mb), &self.d2d.fmt_small, RectF::new(c1.x + 136.0, c1.y + 84.0, cw - 150.0, 18.0), br_text);
        self.d2d.draw_text(rt, &format!("个人习惯：{learned_n} 条"), &self.d2d.fmt_small, RectF::new(c1.x + 136.0, c1.y + 110.0, cw - 150.0, 18.0), br_gold);
        self.d2d.draw_text(rt, "映射：OS mmap", &self.d2d.fmt_micro, RectF::new(c1.x + 136.0, c1.y + 136.0, cw - 150.0, 16.0), br_muted);
        let sync_link = RectF::new(c1.x + 20.0, c1.y + row2_h - 46.0, cw - 40.0, 30.0);
        let sl_hov = prev_hover == Some(self.hits.len());
        unsafe {
            rt.FillRoundedRectangle(&sync_link.rounded(15.0), if sl_hov { br_crimson_soft } else { br_inset });
            rt.DrawRoundedRectangle(&sync_link.rounded(15.0), if sl_hov { br_crimson_rim } else { br_border }, 1.0, None);
        }
        self.d2d.draw_text_centered(rt, if self.sync_running { "正在同步..." } else { "同步雾凇拼音词库 ↗" }, &self.d2d.fmt_small, sync_link, br_text);
        self.hits.push(HitItem { rect: sync_link, action: Action::SyncDict });

        // 2b: AI Assistant Card
        let c2 = RectF::new(MAIN_X + cw + gap, row2_y, cw, row2_h);
        self.d2d.draw_glass_card(rt, c2, CARD_RADIUS, br_border, br_rim);
        self.d2d.draw_text(rt, "AI 助手", &self.d2d.fmt_heading, RectF::new(c2.x + 20.0, c2.y + 18.0, 120.0, 22.0), br_sec);
        let p = find_preset(&self.config.ai_provider);
        self.d2d.draw_text(rt, p.display_name, &self.d2d.fmt_kpi, RectF::new(c2.x + 20.0, c2.y + 56.0, cw - 40.0, 32.0), br_text);
        self.d2d.draw_text(rt, &self.config.ai_model, &self.d2d.fmt_small, RectF::new(c2.x + 20.0, c2.y + 92.0, cw - 40.0, 18.0), br_muted);
        let key_ok = !p.requires_key || self.config.has_api_key();
        let kb = RectF::new(c2.x + 20.0, c2.y + 122.0, 112.0, 22.0);
        unsafe { rt.FillRoundedRectangle(&kb.rounded(11.0), if key_ok { br_success_bg } else { br_crimson_soft }); }
        self.d2d.draw_text_centered(rt, if !p.requires_key { "本地免 Key" } else if self.config.has_api_key() { "密钥已加密" } else { "待配置 Key" }, &self.d2d.fmt_micro, kb, if key_ok { br_success } else { br_crimson });
        let ai_link = RectF::new(c2.x + 20.0, c2.y + row2_h - 46.0, cw - 40.0, 30.0);
        let al_hov = prev_hover == Some(self.hits.len());
        unsafe {
            rt.FillRoundedRectangle(&ai_link.rounded(15.0), if al_hov { br_crimson_soft } else { br_inset });
            rt.DrawRoundedRectangle(&ai_link.rounded(15.0), if al_hov { br_crimson_rim } else { br_border }, 1.0, None);
        }
        self.d2d.draw_text_centered(rt, "选择预设与测连 ↗", &self.d2d.fmt_small, ai_link, br_text);
        self.hits.push(HitItem { rect: ai_link, action: Action::Nav(3) });

        // 2c: Game Shield & Privacy
        let c3 = RectF::new(MAIN_X + (cw + gap) * 2.0, row2_y, cw, row2_h);
        self.d2d.draw_glass_card(rt, c3, CARD_RADIUS, br_border, br_rim);
        self.d2d.draw_text(rt, "游戏护盾", &self.d2d.fmt_heading, RectF::new(c3.x + 20.0, c3.y + 18.0, 120.0, 22.0), br_sec);
        self.d2d.draw_text(rt, &format!("{} 款内置规则", self.game_profiles), &self.d2d.fmt_kpi, RectF::new(c3.x + 20.0, c3.y + 56.0, cw - 40.0, 32.0), br_text);
        self.d2d.draw_text(rt, "仅离线模式 (offline_only)", &self.d2d.fmt_small, RectF::new(c3.x + 20.0, c3.y + 114.0, cw - 90.0, 20.0), br_sec);
        let sw = RectF::new(c3.x + cw - 64.0, c3.y + 112.0, 44.0, 22.0);
        draw_toggle(rt, sw, self.config.offline_only, br_crimson, br_sw_off, br_white);
        self.hits.push(HitItem { rect: sw, action: Action::ToggleOfflineOnly });
        let gs_link = RectF::new(c3.x + 20.0, c3.y + row2_h - 46.0, cw - 40.0, 30.0);
        let gl_hov = prev_hover == Some(self.hits.len());
        unsafe {
            rt.FillRoundedRectangle(&gs_link.rounded(15.0), if gl_hov { br_crimson_soft } else { br_inset });
            rt.DrawRoundedRectangle(&gs_link.rounded(15.0), if gl_hov { br_crimson_rim } else { br_border }, 1.0, None);
        }
        self.d2d.draw_text_centered(rt, "查看反作弊规则 ↗", &self.d2d.fmt_small, gs_link, br_text);
        self.hits.push(HitItem { rect: gs_link, action: Action::Nav(4) });
    }

    // -------------------------------------------------------------------------
    // Tab 1: Layout 02 · Master-Detail (merged 4-metric bar + 8:4 split)
    // -------------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    fn paint_master_appearance(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        _prev_hover: Option<usize>,
        br_inset: &ID2D1SolidColorBrush,
        br_border: &ID2D1SolidColorBrush,
        br_rim: &ID2D1SolidColorBrush,
        br_hairline: &ID2D1SolidColorBrush,
        br_crimson: &ID2D1SolidColorBrush,
        br_crimson_soft: &ID2D1SolidColorBrush,
        br_crimson_rim: &ID2D1SolidColorBrush,
        br_gold: &ID2D1SolidColorBrush,
        br_text: &ID2D1SolidColorBrush,
        br_sec: &ID2D1SolidColorBrush,
        br_muted: &ID2D1SolidColorBrush,
        br_sw_off: &ID2D1SolidColorBrush,
    ) {
        self.d2d.draw_text(rt, "外观与输入", &self.d2d.fmt_title, RectF::new(MAIN_X, 20.0, 280.0, 30.0), br_text);
        self.d2d.draw_text(rt, "所有调整保存后通过 IPC 零重启热切换生效", &self.d2d.fmt_small, RectF::new(MAIN_X, 50.0, 380.0, 18.0), br_muted);
        let rp2 = RectF::new(MAIN_X + MAIN_W - 122.0, 24.0, 122.0, 32.0);
        let rp2_hov = _prev_hover == Some(self.hits.len());
        unsafe {
            rt.FillRoundedRectangle(&rp2.rounded(16.0), if rp2_hov { br_crimson_soft } else { br_inset });
            rt.DrawRoundedRectangle(&rp2.rounded(16.0), if rp2_hov { br_crimson_rim } else { br_border }, 1.0, None);
        }
        self.d2d.draw_text_centered(rt, "✦ 重播开屏", &self.d2d.fmt_small, rp2, br_gold);
        self.hits.push(HitItem { rect: rp2, action: Action::ReplaySplash });

        // Merged 4-metric bar (1 single glass card, 3 hairline dividers)
        let bar = RectF::new(MAIN_X, 84.0, MAIN_W, 108.0);
        self.d2d.draw_glass_card(rt, bar, CARD_RADIUS, br_border, br_rim);
        let seg_w = bar.w / 4.0;
        let metrics = [
            ("候选框主题", theme_display_name(&self.config.theme), "D2D 原生渲染"),
            ("输入方案", scheme_display_name(self.config.scheme), "统一音节格解码"),
            ("光标丝滑度", smoothness_label(self.config.caret_smoothness), "常亮无闪烁"),
            ("混输与纠错", if self.config.mixed_english { "已启用" } else { "仅中文" }, "防 what 误切"),
        ];
        for (i, (k, v, sub)) in metrics.iter().enumerate() {
            let sx = bar.x + i as f32 * seg_w;
            if i > 0 {
                unsafe {
                    rt.DrawLine(D2D_POINT_2F { x: sx, y: bar.y + 22.0 }, D2D_POINT_2F { x: sx, y: bar.y + bar.h - 22.0 }, br_hairline, 1.0, None);
                }
            }
            self.d2d.draw_text(rt, k, &self.d2d.fmt_micro, RectF::new(sx + 24.0, bar.y + 18.0, seg_w - 36.0, 16.0), br_muted);
            self.d2d.draw_text(rt, v, &self.d2d.fmt_kpi, RectF::new(sx + 24.0, bar.y + 40.0, seg_w - 36.0, 30.0), br_text);
            self.d2d.draw_text(rt, sub, &self.d2d.fmt_micro, RectF::new(sx + 24.0, bar.y + 74.0, seg_w - 36.0, 16.0), br_gold);
        }

        // 8 : 4 split
        let gap = 18.0;
        let y2 = 210.0;
        let h2 = WIN_H_DIP - y2 - 36.0;
        let lw = ((MAIN_W - gap) * 0.666).round();
        let rw = MAIN_W - gap - lw;

        let left_card = RectF::new(MAIN_X, y2, lw, h2);
        self.d2d.draw_glass_card(rt, left_card, CARD_RADIUS, br_border, br_rim);
        self.d2d.draw_text(rt, "候选框主题（点击即时热切换）", &self.d2d.fmt_heading, RectF::new(left_card.x + 24.0, left_card.y + 20.0, 320.0, 22.0), br_sec);

        let themes = [
            ("crimson_obsidian", "绯月魔尊", "血月绯红 · 圣金神印"),
            ("aurelia_gold", "圣殿神谕", "琥珀圣金 · 象牙神辉"),
            ("lunar_frost", "幽冥苍月", "深渊冥蓝 · 星月寒银"),
        ];
        let tgap = 12.0;
        let tw = (left_card.w - 48.0 - tgap * 2.0) / 3.0;
        for (i, (id, name, desc)) in themes.iter().enumerate() {
            let tr = RectF::new(left_card.x + 24.0 + i as f32 * (tw + tgap), left_card.y + 54.0, tw, 134.0);
            let sel = self.config.theme == *id;
            unsafe {
                rt.FillRoundedRectangle(&tr.rounded(12.0), if sel { br_crimson_soft } else { br_inset });
                rt.DrawRoundedRectangle(&tr.rounded(12.0), if sel { br_crimson_rim } else { br_border }, if sel { 1.3 } else { 1.0 }, None);
            }
            let pv = RectF::new(tr.x + 10.0, tr.y + 10.0, tr.w - 20.0, 62.0);
            draw_candidate_skin_preview(
                &self.d2d.factory,
                rt,
                &self.d2d,
                pv,
                id,
                "daimon",
                "1.双生",
                "2.神印",
                br_text,
                br_sec,
            );
            self.d2d.draw_text(rt, name, &self.d2d.fmt_body_bold, RectF::new(tr.x + 12.0, tr.y + 82.0, tr.w - 24.0, 20.0), if sel { br_gold } else { br_text });
            self.d2d.draw_text(rt, desc, &self.d2d.fmt_micro, RectF::new(tr.x + 12.0, tr.y + 104.0, tr.w - 24.0, 16.0), br_muted);
            self.hits.push(HitItem { rect: tr, action: Action::SetTheme(id) });
        }

        unsafe {
            rt.DrawLine(D2D_POINT_2F { x: left_card.x + 24.0, y: left_card.y + 206.0 }, D2D_POINT_2F { x: left_card.x + left_card.w - 24.0, y: left_card.y + 206.0 }, br_hairline, 1.0, None);
            rt.DrawLine(D2D_POINT_2F { x: left_card.x + 24.0, y: left_card.y + 308.0 }, D2D_POINT_2F { x: left_card.x + left_card.w - 24.0, y: left_card.y + 308.0 }, br_hairline, 1.0, None);
        }

        self.d2d.draw_text(rt, "拼音输入方案", &self.d2d.fmt_heading, RectF::new(left_card.x + 24.0, left_card.y + 224.0, 200.0, 22.0), br_sec);
        let schemes = [
            (PinyinScheme::FullPinyin, "全拼"),
            (PinyinScheme::Xiaohe, "小鹤双拼"),
            (PinyinScheme::Ziranma, "自然码双拼"),
            (PinyinScheme::Microsoft, "微软双拼"),
        ];
        for (i, (sc, lbl)) in schemes.into_iter().enumerate() {
            let sr = RectF::new(left_card.x + 24.0 + i as f32 * 136.0, left_card.y + 258.0, 126.0, 32.0);
            let sel = self.config.scheme == sc;
            unsafe {
                rt.FillRoundedRectangle(&sr.rounded(16.0), if sel { br_crimson_soft } else { br_inset });
                rt.DrawRoundedRectangle(&sr.rounded(16.0), if sel { br_crimson_rim } else { br_border }, 1.0, None);
            }
            self.d2d.draw_text_centered(rt, lbl, &self.d2d.fmt_small, sr, if sel { br_gold } else { br_sec });
            self.hits.push(HitItem { rect: sr, action: Action::SetScheme(sc) });
        }

        self.d2d.draw_text(rt, "常亮光标丝滑阻尼", &self.d2d.fmt_heading, RectF::new(left_card.x + 24.0, left_card.y + 328.0, 200.0, 22.0), br_sec);
        for (i, (lv, lbl)) in [(1u8, "极速跟手"), (2u8, "标准丝滑"), (3u8, "柔和阻尼")].into_iter().enumerate() {
            let sr = RectF::new(left_card.x + 24.0 + i as f32 * 136.0, left_card.y + 362.0, 126.0, 32.0);
            let sel = self.config.caret_smoothness == lv;
            unsafe {
                rt.FillRoundedRectangle(&sr.rounded(16.0), if sel { br_crimson_soft } else { br_inset });
                rt.DrawRoundedRectangle(&sr.rounded(16.0), if sel { br_crimson_rim } else { br_border }, 1.0, None);
            }
            self.d2d.draw_text_centered(rt, lbl, &self.d2d.fmt_small, sr, if sel { br_gold } else { br_sec });
            self.hits.push(HitItem { rect: sr, action: Action::SetSmoothness(lv) });
        }

        // Right 4-col toggle inspector
        let right_card = RectF::new(MAIN_X + lw + gap, y2, rw, h2);
        self.d2d.draw_glass_card(rt, right_card, CARD_RADIUS, br_border, br_rim);
        self.d2d.draw_text(rt, "输入行为开关", &self.d2d.fmt_heading, RectF::new(right_card.x + 22.0, right_card.y + 20.0, 200.0, 22.0), br_sec);
        let toggles = [
            ("中英混输", "防止 what / GitHub 被误切", self.config.mixed_english, Action::ToggleMixedEnglish),
            ("模糊音", "z/zh · c/ch · s/sh · l/n", self.config.fuzzy_pinyin, Action::ToggleFuzzy),
            ("拼音纠错", "邻键容错 · 换位 · 漏 g", self.config.enable_typo_correction, Action::ToggleTypo),
            ("默认中文", "新打开窗口初始为中文模式", self.config.default_mode == InputMode::Chinese, Action::ToggleDefaultChinese),
            ("仅离线模式", "启用后禁止任何后台联网", self.config.offline_only, Action::ToggleOfflineOnly),
        ];
        for (i, (title, sub, on, act)) in toggles.into_iter().enumerate() {
            let ry = right_card.y + 62.0 + i as f32 * 70.0;
            if i > 0 {
                unsafe {
                    rt.DrawLine(D2D_POINT_2F { x: right_card.x + 22.0, y: ry - 10.0 }, D2D_POINT_2F { x: right_card.x + right_card.w - 22.0, y: ry - 10.0 }, br_hairline, 1.0, None);
                }
            }
            self.d2d.draw_text(rt, title, &self.d2d.fmt_body_bold, RectF::new(right_card.x + 22.0, ry, right_card.w - 92.0, 20.0), br_text);
            self.d2d.draw_text(rt, sub, &self.d2d.fmt_micro, RectF::new(right_card.x + 22.0, ry + 22.0, right_card.w - 92.0, 16.0), br_muted);
            let sw = RectF::new(right_card.x + right_card.w - 64.0, ry + 8.0, 42.0, 22.0);
            draw_toggle(rt, sw, on, br_crimson, br_sw_off, br_text);
            self.hits.push(HitItem { rect: sw, action: act });
        }
    }

    // -------------------------------------------------------------------------
    // Tab 2: Layout 02 · Master-Detail (Lexicon & Habits)
    // -------------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    fn paint_master_lexicon(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        prev_hover: Option<usize>,
        br_inset: &ID2D1SolidColorBrush,
        br_border: &ID2D1SolidColorBrush,
        br_rim: &ID2D1SolidColorBrush,
        br_hairline: &ID2D1SolidColorBrush,
        _br_crimson: &ID2D1SolidColorBrush,
        _br_crimson_soft: &ID2D1SolidColorBrush,
        br_crimson_rim: &ID2D1SolidColorBrush,
        br_gold: &ID2D1SolidColorBrush,
        br_success: &ID2D1SolidColorBrush,
        br_success_bg: &ID2D1SolidColorBrush,
        br_white: &ID2D1SolidColorBrush,
        br_white_hov: &ID2D1SolidColorBrush,
        br_btn_dark: &ID2D1SolidColorBrush,
        br_text: &ID2D1SolidColorBrush,
        br_sec: &ID2D1SolidColorBrush,
        br_muted: &ID2D1SolidColorBrush,
        br_bar_muted: &ID2D1SolidColorBrush,
    ) {
        self.d2d.draw_text(rt, "词库与习惯", &self.d2d.fmt_title, RectF::new(MAIN_X, 20.0, 280.0, 30.0), br_text);
        self.d2d.draw_text(rt, "Apache-2.0 纯净仓库 · 外部雾凇拼音仅运行时按需拉取并 mmap 映射", &self.d2d.fmt_small, RectF::new(MAIN_X, 50.0, 520.0, 18.0), br_muted);

        let dict_n = self.stats.as_ref().map(|s| s.dict_entries).unwrap_or(0);
        let learned_n = self.stats.as_ref().map(|s| s.learned_words).unwrap_or(0);

        let bar = RectF::new(MAIN_X, 84.0, MAIN_W, 108.0);
        self.d2d.draw_glass_card(rt, bar, CARD_RADIUS, br_border, br_rim);
        let seg_w = bar.w / 4.0;
        let kpis = [
            ("词库总词条", format!("{dict_n}"), "≤ 6 音节精简索引"),
            ("磁盘快照体积", format!("{:.1} MB", self.snapshot_size_mb), "OS 共享只读页缓存"),
            ("个人学习词条", format!("{learned_n} 条"), "一打即记 · 5s 落盘"),
            ("加载引擎", "OS mmap".to_owned(), "O(1) 零分配早停"),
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

        let gap = 18.0;
        let y2 = 210.0;
        let h2 = WIN_H_DIP - y2 - 36.0;
        let lw = ((MAIN_W - gap) * 0.666).round();
        let rw = MAIN_W - gap - lw;

        let left = RectF::new(MAIN_X, y2, lw, h2);
        self.d2d.draw_glass_card(rt, left, CARD_RADIUS, br_border, br_rim);
        self.d2d.draw_text(rt, "开源词库同步源（jsDelivr CDN + GitHub Raw 双镜像）", &self.d2d.fmt_heading, RectF::new(left.x + 24.0, left.y + 20.0, 440.0, 22.0), br_sec);

        let sources = [
            ("8105.dict.yaml", "通用规范常用汉字全字表（约 8,100+ 字）", "默认启用", true),
            ("base.dict.yaml", "高频现代汉语核心词库（精选 ≤6 音节）", "默认启用", true),
            ("ext.dict.yaml", "海量冷僻扩展词库（手动开启以免增大体积）", "默认关闭", false),
        ];
        for (i, (name, desc, tag, on)) in sources.iter().enumerate() {
            let ry = left.y + 62.0 + i as f32 * 88.0;
            if i > 0 {
                unsafe { rt.DrawLine(D2D_POINT_2F { x: left.x + 24.0, y: ry - 14.0 }, D2D_POINT_2F { x: left.x + left.w - 24.0, y: ry - 14.0 }, br_hairline, 1.0, None); }
            }
            self.d2d.draw_text(rt, name, &self.d2d.fmt_body_bold, RectF::new(left.x + 24.0, ry + 6.0, 180.0, 20.0), br_text);
            self.d2d.draw_text(rt, desc, &self.d2d.fmt_small, RectF::new(left.x + 24.0, ry + 32.0, left.w - 150.0, 18.0), br_muted);
            let pill = RectF::new(left.x + left.w - 104.0, ry + 14.0, 80.0, 24.0);
            unsafe { rt.FillRoundedRectangle(&pill.rounded(12.0), if *on { br_success_bg } else { br_inset }); }
            self.d2d.draw_text_centered(rt, tag, &self.d2d.fmt_micro, pill, if *on { br_success } else { br_muted });
        }

        let right = RectF::new(MAIN_X + lw + gap, y2, rw, h2);
        self.d2d.draw_glass_card(rt, right, CARD_RADIUS, br_border, br_rim);
        self.d2d.draw_text(rt, "同步与维护", &self.d2d.fmt_heading, RectF::new(right.x + 22.0, right.y + 20.0, 200.0, 22.0), br_sec);
        let filled = if dict_n >= 5_000 { 22 } else { 4 };
        draw_segmented_bars(rt, right.x + 22.0, right.y + 62.0, right.w - 44.0, 24.0, 24, filled, br_gold, br_bar_muted);
        self.d2d.draw_text(
            rt,
            if dict_n >= 5_000 { "核心大词库已加载（内存页按需映射）" } else { "当前仅加载内置基础词表" },
            &self.d2d.fmt_small,
            RectF::new(right.x + 22.0, right.y + 100.0, right.w - 44.0, 20.0),
            br_sec,
        );
        self.d2d.draw_text(
            rt,
            &format!("数据目录：\n{}", self.data_dir.display()),
            &self.d2d.fmt_micro,
            RectF::new(right.x + 22.0, right.y + 136.0, right.w - 44.0, 44.0),
            br_muted,
        );

        let sync_btn = RectF::new(right.x + 22.0, right.y + h2 - 64.0, right.w - 44.0, 38.0);
        let s_hov = prev_hover == Some(self.hits.len());
        let _ = (br_white, br_white_hov, br_crimson_rim);
        self.d2d.draw_sacred_gold_button(
            rt,
            sync_btn,
            if self.sync_running { "正在同步并编译..." } else { "立即同步大词库" },
            s_hov,
            br_btn_dark,
            br_rim,
        );
        self.hits.push(HitItem { rect: sync_btn, action: Action::SyncDict });
    }

    // -------------------------------------------------------------------------
    // Tab 3: Layout 03 · Split View Workbench (AI Assistant)
    // -------------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    fn paint_split_ai(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        prev_hover: Option<usize>,
        br_rail: &ID2D1SolidColorBrush,
        br_inset: &ID2D1SolidColorBrush,
        br_input: &ID2D1SolidColorBrush,
        br_border: &ID2D1SolidColorBrush,
        br_rim: &ID2D1SolidColorBrush,
        br_hairline: &ID2D1SolidColorBrush,
        br_crimson: &ID2D1SolidColorBrush,
        br_crimson_soft: &ID2D1SolidColorBrush,
        br_crimson_rim: &ID2D1SolidColorBrush,
        br_gold: &ID2D1SolidColorBrush,
        br_success: &ID2D1SolidColorBrush,
        br_success_bg: &ID2D1SolidColorBrush,
        br_danger: &ID2D1SolidColorBrush,
        br_danger_bg: &ID2D1SolidColorBrush,
        br_white: &ID2D1SolidColorBrush,
        br_white_hov: &ID2D1SolidColorBrush,
        br_btn_dark: &ID2D1SolidColorBrush,
        br_text: &ID2D1SolidColorBrush,
        br_sec: &ID2D1SolidColorBrush,
        br_muted: &ID2D1SolidColorBrush,
    ) {
        let preset = find_preset(&self.config.ai_provider);

        // Unboxed header action bar on canvas (Layout 03)
        self.d2d.draw_text(rt, preset.display_name, &self.d2d.fmt_title, RectF::new(MAIN_X, 24.0, 340.0, 30.0), br_text);
        self.d2d.draw_text(rt, preset.note, &self.d2d.fmt_small, RectF::new(MAIN_X, 56.0, 380.0, 18.0), br_muted);

        let btn_test = RectF::new(MAIN_X + SPLIT_MAIN_W - 236.0, 30.0, 108.0, 34.0);
        let t_hov = prev_hover == Some(self.hits.len());
        unsafe {
            rt.FillRoundedRectangle(&btn_test.rounded(17.0), if t_hov { br_crimson_soft } else { br_inset });
            rt.DrawRoundedRectangle(&btn_test.rounded(17.0), if t_hov { br_crimson_rim } else { br_border }, 1.0, None);
        }
        self.d2d.draw_text_centered(
            rt,
            if matches!(self.ai_test_status, TestStatus::Testing) { "测试中..." } else { "测试连接" },
            &self.d2d.fmt_small,
            btn_test,
            br_text,
        );
        self.hits.push(HitItem { rect: btn_test, action: Action::TestAi });

        let btn_save = RectF::new(MAIN_X + SPLIT_MAIN_W - 118.0, 30.0, 118.0, 34.0);
        let s_hov = prev_hover == Some(self.hits.len());
        let _ = (br_white, br_white_hov);
        self.d2d.draw_sacred_gold_button(rt, btn_save, "保存并生效", s_hov, br_btn_dark, br_rim);
        self.hits.push(HitItem { rect: btn_save, action: Action::SaveAi });

        // Single merged glass card split only by 1px hairlines
        let card = RectF::new(MAIN_X, 96.0, SPLIT_MAIN_W, WIN_H_DIP - 134.0);
        self.d2d.draw_glass_card(rt, card, CARD_RADIUS, br_border, br_rim);

        // Input rows (coordinated with native EDIT child positions below)
        self.d2d.draw_text(rt, "Endpoint 接口地址", &self.d2d.fmt_small, RectF::new(card.x + 28.0, card.y + 30.0, 200.0, 18.0), br_sec);
        let ep_box = RectF::new(card.x + 28.0, card.y + 54.0, card.w - 56.0, 38.0);
        unsafe {
            rt.FillRoundedRectangle(&ep_box.rounded(10.0), br_input);
            rt.DrawRoundedRectangle(&ep_box.rounded(10.0), br_border, 1.0, None);
        }

        self.d2d.draw_text(rt, "Model 模型名称", &self.d2d.fmt_small, RectF::new(card.x + 28.0, card.y + 114.0, 200.0, 18.0), br_sec);
        let md_box = RectF::new(card.x + 28.0, card.y + 138.0, card.w - 56.0, 38.0);
        unsafe {
            rt.FillRoundedRectangle(&md_box.rounded(10.0), br_input);
            rt.DrawRoundedRectangle(&md_box.rounded(10.0), br_border, 1.0, None);
        }

        self.d2d.draw_text(rt, "API Key（DPAPI 本机加密保存 · 绝不回显明文）", &self.d2d.fmt_small, RectF::new(card.x + 28.0, card.y + 198.0, 360.0, 18.0), br_sec);
        let key_box = RectF::new(card.x + 28.0, card.y + 222.0, card.w - 156.0, 38.0);
        unsafe {
            rt.FillRoundedRectangle(&key_box.rounded(10.0), br_input);
            rt.DrawRoundedRectangle(&key_box.rounded(10.0), br_border, 1.0, None);
        }
        let clr_r = RectF::new(key_box.x + key_box.w + 12.0, card.y + 222.0, 88.0, 38.0);
        let c_hov = prev_hover == Some(self.hits.len());
        unsafe {
            rt.FillRoundedRectangle(&clr_r.rounded(10.0), if c_hov { br_crimson_soft } else { br_inset });
            rt.DrawRoundedRectangle(&clr_r.rounded(10.0), if c_hov { br_crimson_rim } else { br_border }, 1.0, None);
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
            RectF::new(card.x + 28.0, card.y + 268.0, card.w - 56.0, 16.0),
            if !preset.requires_key || self.config.has_api_key() { br_success } else { br_muted },
        );

        // 1px hairline dividing inputs from test result & language pills
        unsafe {
            rt.DrawLine(D2D_POINT_2F { x: card.x + 28.0, y: card.y + 306.0 }, D2D_POINT_2F { x: card.x + card.w - 28.0, y: card.y + 306.0 }, br_hairline, 1.0, None);
        }

        let res_r = RectF::new(card.x + 28.0, card.y + 328.0, card.w - 56.0, 44.0);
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

        self.d2d.draw_text(rt, "默认翻译目标语种", &self.d2d.fmt_small, RectF::new(card.x + 28.0, card.y + 402.0, 200.0, 18.0), br_sec);
        for (i, (code, lbl)) in [("en", "English"), ("ja", "日本語"), ("ko", "한국어"), ("zh", "简体中文")].into_iter().enumerate() {
            let lr = RectF::new(card.x + 28.0 + i as f32 * 116.0, card.y + 430.0, 106.0, 32.0);
            let sel = self.config.translate_target_lang.eq_ignore_ascii_case(code);
            unsafe {
                rt.FillRoundedRectangle(&lr.rounded(16.0), if sel { br_crimson_soft } else { br_inset });
                rt.DrawRoundedRectangle(&lr.rounded(16.0), if sel { br_crimson_rim } else { br_border }, 1.0, None);
            }
            self.d2d.draw_text_centered(rt, lbl, &self.d2d.fmt_small, lr, if sel { br_gold } else { br_sec });
            self.hits.push(HitItem { rect: lr, action: Action::SelectTargetLang(code) });
        }

        // Fixed Right Pane (268 DIP): 11 Popular AI Presets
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
                    rt.FillRoundedRectangle(&pr.rounded(10.0), br_crimson_soft);
                    rt.DrawRoundedRectangle(&pr.rounded(10.0), br_crimson_rim, 1.0, None);
                    rt.FillRoundedRectangle(&RectF::new(pr.x + 2.0, pr.y + 10.0, 3.0, pr.h - 20.0).rounded(1.5), br_crimson);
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
    // Tab 4: Layout 03 · Split View Workbench (Game Shield)
    // -------------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    fn paint_split_game_shield(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        br_rail: &ID2D1SolidColorBrush,
        _br_inset: &ID2D1SolidColorBrush,
        br_border: &ID2D1SolidColorBrush,
        br_rim: &ID2D1SolidColorBrush,
        br_hairline: &ID2D1SolidColorBrush,
        br_crimson: &ID2D1SolidColorBrush,
        br_crimson_soft: &ID2D1SolidColorBrush,
        br_gold: &ID2D1SolidColorBrush,
        br_success: &ID2D1SolidColorBrush,
        br_success_bg: &ID2D1SolidColorBrush,
        br_danger: &ID2D1SolidColorBrush,
        br_danger_bg: &ID2D1SolidColorBrush,
        br_text: &ID2D1SolidColorBrush,
        br_sec: &ID2D1SolidColorBrush,
        br_muted: &ID2D1SolidColorBrush,
        br_sw_off: &ID2D1SolidColorBrush,
    ) {
        self.d2d.draw_text(rt, "游戏护盾", &self.d2d.fmt_title, RectF::new(MAIN_X, 24.0, 280.0, 30.0), br_text);
        self.d2d.draw_text(rt, "零注入 · 零渲染钩子 · 零内核驱动 · 强反作弊自动回退", &self.d2d.fmt_small, RectF::new(MAIN_X, 56.0, 440.0, 18.0), br_muted);

        let card = RectF::new(MAIN_X, 96.0, SPLIT_MAIN_W, WIN_H_DIP - 134.0);
        self.d2d.draw_glass_card(rt, card, CARD_RADIUS, br_border, br_rim);

        self.d2d.draw_text(rt, "启用智能游戏护盾", &self.d2d.fmt_heading, RectF::new(card.x + 28.0, card.y + 26.0, 300.0, 22.0), br_text);
        self.d2d.draw_text(rt, "自动识别前景游戏进程并进入英文透传，防止 WASD 锁死", &self.d2d.fmt_small, RectF::new(card.x + 28.0, card.y + 52.0, card.w - 110.0, 18.0), br_muted);
        let sw = RectF::new(card.x + card.w - 72.0, card.y + 34.0, 44.0, 22.0);
        draw_toggle(rt, sw, self.config.game_shield, br_crimson, br_sw_off, br_text);
        self.hits.push(HitItem { rect: sw, action: Action::ToggleGameShield });

        unsafe {
            rt.DrawLine(D2D_POINT_2F { x: card.x + 28.0, y: card.y + 94.0 }, D2D_POINT_2F { x: card.x + card.w - 28.0, y: card.y + 94.0 }, br_hairline, 1.0, None);
            rt.DrawLine(D2D_POINT_2F { x: card.x + 28.0, y: card.y + 306.0 }, D2D_POINT_2F { x: card.x + card.w - 28.0, y: card.y + 306.0 }, br_hairline, 1.0, None);
        }

        self.d2d.draw_text(rt, "反作弊安全红线", &self.d2d.fmt_heading, RectF::new(card.x + 28.0, card.y + 114.0, 240.0, 22.0), br_gold);
        let pledges = [
            "✓  严格零 DLL 注入、零 DirectX / Vulkan Hook、零内存读取",
            "✓  遇 Valorant / Vanguard、FACEIT、5E、完美平台立即回退系统默认输入法",
            "✓  独占全屏且宿主不支持 UILess 时自动切回系统默认输入法",
            "✓  300 ms 内 TSF 握手未建立自动安全退回，绝不卡死输入",
        ];
        for (i, line) in pledges.iter().enumerate() {
            self.d2d.draw_text(rt, line, &self.d2d.fmt_body, RectF::new(card.x + 28.0, card.y + 150.0 + i as f32 * 36.0, card.w - 56.0, 24.0), if i == 0 { br_success } else { br_sec });
        }

        self.d2d.draw_text(rt, "游戏内快捷交互", &self.d2d.fmt_heading, RectF::new(card.x + 28.0, card.y + 328.0, 240.0, 22.0), br_gold);
        let tips = [
            "• 聊天键（Y / U / Enter）唤起中文，发送或 Esc 自动回到英文透传",
            "• ~ 控制台按键锁定英文输入状态，防止误触中文打断指令",
            "• 游戏模式下候选框自动关闭模糊与动画定时器，确保 0 帧率影响",
        ];
        for (i, line) in tips.iter().enumerate() {
            self.d2d.draw_text(rt, line, &self.d2d.fmt_small, RectF::new(card.x + 28.0, card.y + 362.0 + i as f32 * 28.0, card.w - 56.0, 20.0), br_muted);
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
        let _ = br_crimson_soft;
    }
}

fn theme_display_name(id: &str) -> &'static str {
    match id {
        "aurelia_gold" => "圣殿神谕",
        "lunar_frost" => "幽冥苍月",
        _ => "绯月魔尊",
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

fn smoothness_label(lv: u8) -> &'static str {
    match lv {
        1 => "极速跟手",
        3 => "柔和阻尼",
        _ => "标准丝滑",
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_candidate_skin_preview(
    factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    d2d: &D2dRes,
    pv: RectF,
    theme_id: &str,
    preedit: &str,
    cand1: &str,
    cand2: &str,
    br_text: &ID2D1SolidColorBrush,
    br_sec: &ID2D1SolidColorBrush,
) {
    let (bg_t, bg_b, border, crest_mid, fil, pill_t, pill_b, acc, idx_fg) = match theme_id {
        "aurelia_gold" => (
            c_rgb(0x1C, 0x16, 0x0C), c_rgb(0x0C, 0x0A, 0x08),
            c_rgba(0x8F, 0x6D, 0x34, 0.95), c_rgba(0xFF, 0xE6, 0xA8, 0.92),
            c_rgba(0xF5, 0xCC, 0x7A, 0.72),
            c_rgb(0x46, 0x34, 0x18), c_rgb(0x27, 0x1D, 0x0D),
            c_rgb(0xF0, 0xBD, 0x68), c_rgb(0xFF, 0xE3, 0xA3),
        ),
        "lunar_frost" => (
            c_rgb(0x0F, 0x15, 0x26), c_rgb(0x08, 0x0B, 0x13),
            c_rgba(0x3E, 0x64, 0x99, 0.95), c_rgba(0xC4, 0xE0, 0xFF, 0.92),
            c_rgba(0x9B, 0xC7, 0xFF, 0.72),
            c_rgb(0x1E, 0x36, 0x5C), c_rgb(0x12, 0x20, 0x38),
            c_rgb(0x78, 0xB4, 0xFF), c_rgb(0xB8, 0xDA, 0xFF),
        ),
        _ => (
            c_rgb(0x1B, 0x0D, 0x15), c_rgb(0x0B, 0x09, 0x0E),
            c_rgba(0x8A, 0x30, 0x48, 0.95), c_rgba(0xF2, 0xC1, 0x66, 0.90),
            c_rgba(0xE8, 0xB5, 0x5E, 0.72),
            c_rgb(0x4D, 0x1A, 0x2B), c_rgb(0x2A, 0x0E, 0x18),
            c_rgb(0xFF, 0x4D, 0x6A), c_rgb(0xF5, 0xCD, 0x7A),
        ),
    };
    let compact = pv.h < 68.0;
    unsafe {
        let (Ok(br_bdr), Ok(br_fil), Ok(br_acc), Ok(br_idx), Ok(br_core)) = (
            rt.CreateSolidColorBrush(&border, None),
            rt.CreateSolidColorBrush(&fil, None),
            rt.CreateSolidColorBrush(&acc, None),
            rt.CreateSolidColorBrush(&idx_fg, None),
            rt.CreateSolidColorBrush(&c_rgb(0xFF, 0xF6, 0xE0), None),
        ) else { return; };

        if let Some(bg_grad) = d2d.make_vertical_gradient(rt, pv.y, pv.y + pv.h, bg_t, bg_b) {
            rt.FillRoundedRectangle(&pv.rounded(10.0), &bg_grad);
        }
        // Top crown light crest
        emblem::draw_star_divider(
            factory, rt,
            pv.x + pv.w * 0.14, pv.x + pv.w * 0.86, pv.y + 1.1,
            0.0, crest_mid, &br_fil,
        );
        emblem::draw_corner_filigree(rt, pv.to_d2d(), 5.0, 4.0, &br_fil, 0.9);
        rt.DrawRoundedRectangle(&pv.rounded(10.0), &br_bdr, 1.0, None);

        // Preedit + dual-layer smooth glowing blade caret
        let py = if compact { pv.y + 7.0 } else { pv.y + 10.0 };
        let fmt_pre = if compact { &d2d.fmt_micro } else { &d2d.fmt_body };
        d2d.draw_text(rt, preedit, fmt_pre, RectF::new(pv.x + 12.0, py, 80.0, 18.0), br_text);
        let cx = pv.x + if compact { 52.0 } else { 54.0 };
        rt.FillRoundedRectangle(&RectF::new(cx - 1.0, py + 1.0, 4.2, if compact { 12.0 } else { 15.0 }).rounded(1.5), &br_acc);
        rt.FillRoundedRectangle(&RectF::new(cx + 0.6, py + 2.0, 1.0, if compact { 10.0 } else { 13.0 }).rounded(0.5), &br_core);

        // Relic ◇ 中 mode badge
        let bw = 28.0;
        let bh = 15.0;
        let br_rect = RectF::new(pv.x + pv.w - bw - 9.0, py, bw, bh);
        rt.DrawRoundedRectangle(&br_rect.rounded(4.0), &br_fil, 0.75, None);
        emblem::fill_diamond(factory, rt, br_rect.x + 6.5, br_rect.y + bh * 0.5, 2.2, 2.6, &br_idx);
        d2d.draw_text(rt, "中", &d2d.fmt_micro, RectF::new(br_rect.x + 12.0, br_rect.y + 0.5, 16.0, 14.0), &br_idx);

        // Center-bright star divider ◇
        let div_y = pv.y + if compact { 26.0 } else { 32.0 };
        emblem::draw_star_divider(
            factory, rt,
            pv.x + 10.0, pv.x + pv.w - 10.0, div_y,
            2.4, c_rgba(crest_mid.r.mul_add(255.0, 0.0) as u8, crest_mid.g.mul_add(255.0, 0.0) as u8, crest_mid.b.mul_add(255.0, 0.0) as u8, 0.62), &br_fil,
        );

        // Sacred Relic Selection Pill
        let mp = if compact {
            RectF::new(pv.x + 9.0, div_y + 6.0, 56.0, 22.0)
        } else {
            RectF::new(pv.x + 11.0, div_y + 9.0, 74.0, 26.0)
        };
        if let Some(pg) = d2d.make_vertical_gradient(rt, mp.y, mp.y + mp.h, pill_t, pill_b) {
            rt.FillRoundedRectangle(&mp.rounded(6.0), &pg);
        }
        rt.DrawRoundedRectangle(&mp.rounded(6.0), &br_acc, 0.9, None);
        rt.FillRoundedRectangle(&RectF::new(mp.x + 1.5, mp.y + 4.0, 2.6, mp.h - 8.0).rounded(1.3), &br_acc);
        emblem::fill_diamond(factory, rt, mp.x + 2.8, mp.y + mp.h * 0.5, 2.2, 2.2, &br_core);

        let c_fmt = if compact { &d2d.fmt_micro } else { &d2d.fmt_small };
        let ty = mp.y + if compact { 3.5 } else { 4.5 };
        d2d.draw_text(rt, cand1, c_fmt, RectF::new(mp.x + 9.0, ty, mp.w - 12.0, 16.0), &br_idx);
        d2d.draw_text(rt, cand2, c_fmt, RectF::new(mp.x + mp.w + 8.0, ty, 60.0, 16.0), br_sec);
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
                // Bento Grid icon
                rt.DrawRoundedRectangle(&RectF::new(c.x - 8.0, c.y - 7.0, 9.0, 6.0).rounded(1.5), br, 1.4, None);
                rt.DrawRoundedRectangle(&RectF::new(c.x + 3.0, c.y - 7.0, 5.0, 14.0).rounded(1.5), br_acc, 1.4, None);
                rt.DrawRoundedRectangle(&RectF::new(c.x - 8.0, c.y + 1.0, 9.0, 6.0).rounded(1.5), br, 1.4, None);
            }
            1 => {
                // Appearance / sliders icon
                rt.DrawLine(D2D_POINT_2F { x: c.x - 8.0, y: c.y - 4.0 }, D2D_POINT_2F { x: c.x + 8.0, y: c.y - 4.0 }, br, 1.4, None);
                rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: c.x - 2.0, y: c.y - 4.0 }, radiusX: 2.5, radiusY: 2.5 }, br_acc);
                rt.DrawLine(D2D_POINT_2F { x: c.x - 8.0, y: c.y + 4.0 }, D2D_POINT_2F { x: c.x + 8.0, y: c.y + 4.0 }, br, 1.4, None);
                rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: c.x + 3.0, y: c.y + 4.0 }, radiusX: 2.5, radiusY: 2.5 }, br);
            }
            2 => {
                // Lexicon / layers icon
                rt.DrawRoundedRectangle(&RectF::new(c.x - 7.0, c.y - 7.0, 14.0, 14.0).rounded(2.5), br, 1.4, None);
                rt.DrawLine(D2D_POINT_2F { x: c.x - 3.5, y: c.y - 2.0 }, D2D_POINT_2F { x: c.x + 3.5, y: c.y - 2.0 }, br_acc, 1.4, None);
                rt.DrawLine(D2D_POINT_2F { x: c.x - 3.5, y: c.y + 2.5 }, D2D_POINT_2F { x: c.x + 2.5, y: c.y + 2.5 }, br, 1.4, None);
            }
            3 => {
                // AI Spark icon
                d2d.draw_arc(rt, c, 6.5, -PI * 0.4, PI * 1.45, br_acc, 1.6);
                rt.FillEllipse(&D2D1_ELLIPSE { point: c, radiusX: 2.0, radiusY: 2.0 }, br);
            }
            _ => {
                // Shield icon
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
            x, y, w, h,
            parent,
            HMENU(id as *mut c_void),
            GetModuleHandleW(None).unwrap_or_default(),
            None,
        )
        .unwrap_or_default()
    };
    if !hwnd.0.is_null() {
        unsafe { let _ = SendMessageW(hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1)); }
    }
    hwnd
}

fn set_window_text(hwnd: HWND, text: &str) {
    let wide = HSTRING::from(text);
    unsafe { let _ = SetWindowTextW(hwnd, &wide); }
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

fn try_apply_dwm_dark_chrome(hwnd: HWND) {
    let dark: i32 = 1;
    let corner: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as *const c_void, size_of::<i32>() as u32);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const _ as *const c_void, size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32);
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
                let _ = SetTextColor(hdc, COLORREF(EDIT_FG_COLORREF));
                let _ = SetBkColor(hdc, COLORREF(EDIT_BG_COLORREF));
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
        WM_MOUSEMOVE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
            if !ptr.is_null() {
                let st = &mut *ptr;
                let scale = (st.d2d.dpi / 96.0).max(0.5);
                let px = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
                let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
                // Only repaint when the hovered interactive element actually changes.
                // Prevents any flicker over child EDIT controls or empty canvas.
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

fn create_daimon_app_icon(size: i32) -> HICON {
    if size <= 0 {
        return HICON::default();
    }
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size, // top-down BGRA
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

    let s = size as f32;
    let cx = s * 0.5;
    let cy = s * 0.5;
    let bg_r = s * 0.47;
    let ring_r = s * 0.37;
    let blade_r = s * 0.30;
    let blade_max_t = s * 0.085;

    let pixels = unsafe {
        std::slice::from_raw_parts_mut(bits_ptr as *mut u32, (size * size) as usize)
    };
    let blend = |dst: [f32; 4], r: f32, g: f32, b: f32, a: f32| -> [f32; 4] {
        let sa = a.clamp(0.0, 1.0);
        let out_a = sa + dst[3] * (1.0 - sa);
        if out_a <= 1e-5 {
            return [0.0; 4];
        }
        [
            (r * sa + dst[0] * dst[3] * (1.0 - sa)) / out_a,
            (g * sa + dst[1] * dst[3] * (1.0 - sa)) / out_a,
            (b * sa + dst[2] * dst[3] * (1.0 - sa)) / out_a,
            out_a,
        ]
    };

    let arc_t = |ang: f32, start: f32, sweep: f32| -> Option<f32> {
        let d = (ang - start).rem_euclid(2.0 * PI);
        if d <= sweep { Some(d / sweep) } else { None }
    };

    for y in 0..size {
        for x in 0..size {
            let px = x as f32 + 0.5 - cx;
            let py = y as f32 + 0.5 - cy;
            let dist = (px * px + py * py).sqrt();
            let ang = py.atan2(px);
            let mut col = [0.0f32; 4];

            // Obsidian circular sanctuary backdrop with subtle crimson-gold rim.
            let bg_cov = (bg_r + 0.7 - dist).clamp(0.0, 1.0);
            if bg_cov > 0.0 {
                let radial = (1.0 - (dist / bg_r)).clamp(0.0, 1.0);
                col = blend(col, (0x0A as f32 + radial * 0x16 as f32) / 255.0, (0x07 as f32 + radial * 0x05 as f32) / 255.0, (0x0D as f32 + radial * 0x0B as f32) / 255.0, bg_cov);
            }
            let rim_cov = (1.0 - (dist - (bg_r - 0.8)).abs()).clamp(0.0, 1.0);
            if rim_cov > 0.0 {
                col = blend(col, 0x8E as f32 / 255.0, 0x30 as f32 / 255.0, 0x4A as f32 / 255.0, rim_cov * 0.9);
            }

            // Outer golden astrolabe ring + 4 cardinal spikes.
            let ast_cov = (0.95 - (dist - ring_r).abs()).clamp(0.0, 1.0);
            if ast_cov > 0.0 {
                col = blend(col, 0xF0 as f32 / 255.0, 0xBD as f32 / 255.0, 0x68 as f32 / 255.0, ast_cov * 0.65);
            }
            let adx = px.abs();
            let ady = py.abs();
            let spike_v = ady >= ring_r * 0.84 && ady <= ring_r * 1.18 && adx <= (ring_r * 1.18 - ady) * 0.22;
            let spike_h = adx >= ring_r * 0.84 && adx <= ring_r * 1.18 && ady <= (ring_r * 1.18 - adx) * 0.22;
            if spike_v || spike_h {
                col = blend(col, 0xF5 as f32 / 255.0, 0xD4 as f32 / 255.0, 0x8E as f32 / 255.0, 0.95);
            }

            // Twin tapered crescent blades (demonic crimson left, guardian gold right).
            if let Some(t) = arc_t(ang, PI * 0.62, PI * 0.84) {
                let thick = blade_max_t * (t * PI).sin().powf(0.88);
                let r_in = blade_r - thick;
                let cov = (blade_r + 0.6 - dist).min(dist - (r_in - 0.6)).clamp(0.0, 1.0);
                if cov > 0.0 {
                    col = blend(col, 0xF2 as f32 / 255.0, 0x3B as f32 / 255.0, 0x5E as f32 / 255.0, cov);
                }
            }
            if let Some(t) = arc_t(ang, -PI * 0.38, PI * 0.84) {
                let thick = blade_max_t * (t * PI).sin().powf(0.88);
                let r_in = blade_r - thick;
                let cov = (blade_r + 0.6 - dist).min(dist - (r_in - 0.6)).clamp(0.0, 1.0);
                if cov > 0.0 {
                    col = blend(col, 0xF5 as f32 / 255.0, 0xCE as f32 / 255.0, 0x7F as f32 / 255.0, cov);
                }
            }

            // Split crimson/gold diamond prism eye.
            let pw = s * 0.11;
            let ph = s * 0.175;
            let diam_d = adx / pw + ady / ph;
            if diam_d <= 1.05 {
                let cov = ((1.05 - diam_d) * 8.0).clamp(0.0, 1.0);
                if px < 0.0 {
                    col = blend(col, 0xF2 as f32 / 255.0, 0x3B as f32 / 255.0, 0x5E as f32 / 255.0, cov);
                } else {
                    col = blend(col, 0xFC as f32 / 255.0, 0xE5 as f32 / 255.0, 0xB4 as f32 / 255.0, cov);
                }
            }

            // Blazing 4-point center starburst.
            let star = (adx <= s * 0.14 && ady <= (s * 0.14 - adx) * 0.18)
                || (ady <= s * 0.18 && adx <= (s * 0.18 - ady) * 0.16);
            if star {
                col = blend(col, 0xFF as f32 / 255.0, 0xF6 as f32 / 255.0, 0xE0 as f32 / 255.0, 0.94);
            }

            let a = (col[3] * 255.0).round().clamp(0.0, 255.0) as u32;
            let r = (col[0] * 255.0).round().clamp(0.0, 255.0) as u32;
            let g = (col[1] * 255.0).round().clamp(0.0, 255.0) as u32;
            let b = (col[2] * 255.0).round().clamp(0.0, 255.0) as u32;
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

    // WS_CLIPCHILDREN strictly isolates native EDIT children from Direct2D repaints (zero flicker).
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
            0, 0,
            WIN_W_DIP as i32,
            WIN_H_DIP as i32,
            HWND::default(),
            None,
            hinstance,
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

    try_apply_dwm_dark_chrome(hwnd);

    let dpi = unsafe {
        let d = GetDpiForWindow(hwnd);
        if d == 0 { 96 } else { d }
    };
    let scale = dpi as f32 / 96.0;
    let client_w = (WIN_W_DIP * scale).ceil() as i32;
    let client_h = (WIN_H_DIP * scale).ceil() as i32;
    let mut rc = RECT { left: 0, top: 0, right: client_w, bottom: client_h };
    unsafe { let _ = AdjustWindowRectExForDpi(&mut rc, style, false, ex_style, dpi); }
    let outer_w = rc.right - rc.left;
    let outer_h = rc.bottom - rc.top;
    let pos_x = work.left + ((work.right - work.left) - outer_w) / 2;
    let pos_y = work.top + ((work.bottom - work.top) - outer_h) / 2;

    let d2d = D2dRes::new(hwnd)?;
    let edit_font = unsafe {
        CreateFontW(
            -((13.5 * scale).round() as i32),
            0, 0, 0, FW_NORMAL.0 as i32, 0, 0, 0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            w!("Microsoft YaHei UI"),
        )
    };
    let edit_bg_brush = unsafe { CreateSolidBrush(COLORREF(EDIT_BG_COLORREF)) };

    let sc = |v: f32| (v * scale).round() as i32;
    let card_x = MAIN_X;
    let card_y = 96.0;
    let card_w = SPLIT_MAIN_W;
    let edt_endpoint = create_dark_edit(hwnd, sc(card_x + 40.0), sc(card_y + 62.0), sc(card_w - 80.0), sc(22.0), ID_EDT_ENDPOINT, false, edit_font);
    let edt_model = create_dark_edit(hwnd, sc(card_x + 40.0), sc(card_y + 146.0), sc(card_w - 80.0), sc(22.0), ID_EDT_MODEL, false, edit_font);
    let edt_api_key = create_dark_edit(hwnd, sc(card_x + 40.0), sc(card_y + 230.0), sc(card_w - 180.0), sc(22.0), ID_EDT_API_KEY, true, edit_font);

    let config = SettingsConfig::load_or_default(&data_dir);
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
        status_text: "就绪 · 暗黑玻璃原生控制中心（zero WebView2）".to_owned(),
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
