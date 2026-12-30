// SPDX-License-Identifier: Apache-2.0
//! Native Windows System Tray icon & frameless glossy Direct2D glass popover
//! menu for `daimon-daemon`.
//!
//! Zero WebView2, zero polling (`GetMessageW` event loop). The popover window is
//! created strictly on right-click and destroyed immediately on dismiss so idle
//! resident memory remains unchanged.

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
use std::time::Instant;
use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_END_CLOSED, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
    D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1LinearGradientBrush,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_OPTIONS,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_GAMMA_2_2,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMNCRP_DISABLED, DWMWA_NCRENDERING_POLICY};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateBitmap, CreateDIBSection, CreateRoundRectRgn, DeleteObject, EndPaint,
    GetMonitorInfoW, MonitorFromPoint, SetWindowRgn, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HDC, HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTOPRIMARY, PAINTSTRUCT,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_NONE, OPEN_EXISTING,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateProcessW, CREATE_NO_WINDOW, PROCESS_INFORMATION, STARTUPINFOW,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, GetWindowLongPtrW, KillTimer, LoadCursorW,
    PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SetCursor,
    SetForegroundWindow, SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, TranslateMessage, CREATESTRUCTW, GWLP_USERDATA, HICON, HMENU, HWND_TOPMOST,
    ICONINFO, IDC_ARROW, IDC_HAND, LWA_ALPHA, MSG, SWP_SHOWWINDOW, SW_SHOW, WA_INACTIVE,
    WINDOW_EX_STYLE, WM_ACTIVATE, WM_APP, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_KILLFOCUS,
    WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCREATE, WM_PAINT, WM_RBUTTONUP,
    WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const TRAY_CLASS: PCWSTR = w!("DaimonImeTrayHostV1");
const MENU_CLASS: PCWSTR = w!("DaimonImeTrayGlassMenuV1");
const WM_TRAY_CALLBACK: u32 = WM_APP + 40;
const WM_TRAY_QUIT: u32 = WM_APP + 41;
const TIMER_MENU_ANIM: usize = 7;
const TRAY_ICON_ID: u32 = 1;

const MENU_W_DIP: f32 = 252.0;
const MENU_H_DIP: f32 = 342.0;
const MENU_RADIUS_DIP: f32 = 14.0;
const MENU_ANIM_MS: f32 = 135.0;
const MENU_SLIDE_DIP: f32 = 8.0;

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

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

#[derive(Clone, Copy)]
struct MenuPalette {
    night: bool,
    bg_top: D2D1_COLOR_F,
    bg_bot: D2D1_COLOR_F,
    border: D2D1_COLOR_F,
    hair: D2D1_COLOR_F,
    ink: D2D1_COLOR_F,
    ink2: D2D1_COLOR_F,
    ink3: D2D1_COLOR_F,
    accent: D2D1_COLOR_F,
    accent_a: D2D1_COLOR_F,
    accent_b: D2D1_COLOR_F,
    accent_soft: D2D1_COLOR_F,
    chip_bg: D2D1_COLOR_F,
    row_hover: D2D1_COLOR_F,
    danger: D2D1_COLOR_F,
    danger_bg: D2D1_COLOR_F,
    success: D2D1_COLOR_F,
}

fn menu_palette(theme: &str, opacity: u8) -> MenuPalette {
    let smoke = (opacity.clamp(60, 96) as f32) / 100.0;
    match theme.trim() {
        "amethyst_night" | "lunar_frost" => MenuPalette {
            night: true,
            bg_top: rgba(0x20, 0x16, 0x36, (smoke + 0.08).min(0.97)),
            bg_bot: rgba(0x0B, 0x08, 0x16, (smoke + 0.11).min(0.98)),
            border: rgba(0xC6, 0xAC, 0xFF, 0.36),
            hair: rgba(0xE0, 0xD2, 0xFF, 0.11),
            ink: rgba(0xF6, 0xF1, 0xFF, 1.0),
            ink2: rgba(0xB8, 0xAD, 0xCE, 1.0),
            ink3: rgba(0x88, 0x7C, 0xA2, 1.0),
            accent: rgba(0xB4, 0x8E, 0xFF, 1.0),
            accent_a: rgba(0xC8, 0xAA, 0xFF, 1.0),
            accent_b: rgba(0x7E, 0x54, 0xE0, 1.0),
            accent_soft: rgba(0xA6, 0x7C, 0xFF, 0.24),
            chip_bg: rgba(0xE2, 0xD6, 0xFF, 0.10),
            row_hover: rgba(0xE2, 0xD6, 0xFF, 0.11),
            danger: rgba(0xF8, 0x6A, 0x82, 1.0),
            danger_bg: rgba(0xF4, 0x5E, 0x78, 0.18),
            success: rgba(0x36, 0xD4, 0x86, 1.0),
        },
        "ivory_gold" | "aurelia_gold" => MenuPalette {
            night: false,
            bg_top: rgba(0xFF, 0xFD, 0xF8, (smoke + 0.12).min(0.98)),
            bg_bot: rgba(0xF2, 0xEA, 0xDC, (smoke + 0.14).min(0.98)),
            border: rgba(0xBA, 0x8E, 0x42, 0.50),
            hair: rgba(0x28, 0x1E, 0x1A, 0.10),
            ink: rgba(0x1C, 0x16, 0x1B, 1.0),
            ink2: rgba(0x52, 0x48, 0x4C, 1.0),
            ink3: rgba(0x74, 0x68, 0x6A, 1.0),
            accent: rgba(0xC2, 0x28, 0x46, 1.0),
            accent_a: rgba(0xDC, 0x50, 0x6A, 1.0),
            accent_b: rgba(0x9E, 0x1E, 0x38, 1.0),
            accent_soft: rgba(0xC2, 0x28, 0x46, 0.14),
            chip_bg: rgba(0x28, 0x1E, 0x1A, 0.06),
            row_hover: rgba(0xA4, 0x76, 0x38, 0.12),
            danger: rgba(0xBE, 0x2A, 0x3A, 1.0),
            danger_bg: rgba(0xBE, 0x2A, 0x3A, 0.13),
            success: rgba(0x16, 0x8A, 0x4A, 1.0),
        },
        _ => MenuPalette {
            night: true,
            bg_top: rgba(0x24, 0x14, 0x21, (smoke + 0.08).min(0.97)),
            bg_bot: rgba(0x0B, 0x07, 0x10, (smoke + 0.11).min(0.98)),
            border: rgba(0xFF, 0x84, 0x9E, 0.36),
            hair: rgba(0xFF, 0xE6, 0xEE, 0.11),
            ink: rgba(0xFA, 0xF1, 0xF4, 1.0),
            ink2: rgba(0xC0, 0xB0, 0xB8, 1.0),
            ink3: rgba(0x8C, 0x7C, 0x86, 1.0),
            accent: rgba(0xF0, 0x44, 0x68, 1.0),
            accent_a: rgba(0xFF, 0x6B, 0x8A, 1.0),
            accent_b: rgba(0xC2, 0x28, 0x48, 1.0),
            accent_soft: rgba(0xE8, 0x3E, 0x5C, 0.24),
            chip_bg: rgba(0xFF, 0xE8, 0xF0, 0.10),
            row_hover: rgba(0xFF, 0xE8, 0xF0, 0.11),
            danger: rgba(0xFF, 0x5E, 0x72, 1.0),
            danger_bg: rgba(0xF4, 0x56, 0x62, 0.18),
            success: rgba(0x2A, 0xCC, 0x6E, 1.0),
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
}

struct HitItem {
    id: usize,
    rect: RectF,
}

struct TrayMenuState {
    host_hwnd: HWND,
    data_dir: PathBuf,
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    fmt_title: IDWriteTextFormat,
    fmt_body: IDWriteTextFormat,
    fmt_sm: IDWriteTextFormat,
    rt: Option<ID2D1HwndRenderTarget>,
    dpi: f32,
    win_w_px: i32,
    win_h_px: i32,
    anchor_x: i32,
    base_y: i32,
    born_at: Instant,
    anim_done: bool,
    hover_id: Option<usize>,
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
            let col = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()?;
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
                self.dwrite.CreateTextLayout(&wide, fmt, w.max(8.0), 26.0),
                rt.CreateSolidColorBrush(&col, None),
            ) {
                rt.DrawTextLayout(D2D_POINT_2F { x, y }, &layout, &br, D2D1_DRAW_TEXT_OPTIONS_CLIP);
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
                self.dwrite.CreateTextLayout(&wide, fmt, r.w.max(8.0), r.h.max(8.0)),
                rt.CreateSolidColorBrush(&col, None),
            ) {
                let mut m = DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut m).is_ok() {
                    let x = r.x + (r.w - m.widthIncludingTrailingWhitespace) * 0.5;
                    let y = r.y + (r.h - m.height) * 0.5 - 0.5;
                    rt.DrawTextLayout(D2D_POINT_2F { x, y }, &layout, &br, D2D1_DRAW_TEXT_OPTIONS_CLIP);
                }
            }
        }
    }

    fn paint(&mut self, hwnd: HWND) {
        let cfg = DaemonConfig::load_or_default(&self.data_dir);
        let pal = menu_palette(&cfg.theme, cfg.glass_opacity);
        let Some(rt) = self.ensure_rt(hwnd) else {
            return;
        };
        let w = MENU_W_DIP;
        let h = MENU_H_DIP;
        self.hits.clear();

        let fill_rr = |rt: &ID2D1HwndRenderTarget, r: RectF, rad: f32, c: D2D1_COLOR_F| unsafe {
            if let Ok(br) = rt.CreateSolidColorBrush(&c, None) {
                rt.FillRoundedRectangle(&r.rr(rad), &br);
            }
        };
        let stroke_rr = |rt: &ID2D1HwndRenderTarget, r: RectF, rad: f32, c: D2D1_COLOR_F, th: f32| unsafe {
            if let Ok(br) = rt.CreateSolidColorBrush(&c, None) {
                rt.DrawRoundedRectangle(&r.rr(rad), &br, th, None);
            }
        };

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&pal.bg_bot));

            let outer = RectF { x: 0.5, y: 0.5, w: w - 1.0, h: h - 1.0 };
            if let Some(bg) = Self::make_vgrad(&rt, 0.0, h, pal.bg_top, pal.bg_bot) {
                rt.FillRoundedRectangle(&outer.rr(MENU_RADIUS_DIP), &bg);
            }

            // Diagonal glossy crystal sheen
            if let (Ok(geom), Ok(sbr)) = (
                self.d2d.CreatePathGeometry(),
                rt.CreateSolidColorBrush(&rgba(0xFF, 0xFF, 0xFF, if pal.night { 0.05 } else { 0.24 }), None),
            ) {
                if let Ok(sink) = geom.Open() {
                    sink.BeginFigure(D2D_POINT_2F { x: w * 0.04, y: 0.0 }, D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(D2D_POINT_2F { x: w * 0.44, y: 0.0 });
                    sink.AddLine(D2D_POINT_2F { x: w * 0.14, y: h * 0.58 });
                    sink.AddLine(D2D_POINT_2F { x: 0.0, y: h * 0.42 });
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    let _ = sink.Close();
                    rt.FillGeometry(&geom, &sbr, None);
                }
            }
            if let Ok(hi) = rt.CreateSolidColorBrush(&rgba(0xFF, 0xFF, 0xFF, if pal.night { 0.34 } else { 0.80 }), None) {
                rt.DrawLine(D2D_POINT_2F { x: 18.0, y: 1.2 }, D2D_POINT_2F { x: w - 18.0, y: 1.2 }, &hi, 1.0, None);
            }
            stroke_rr(&rt, outer, MENU_RADIUS_DIP, pal.border, 1.0);

            // Header strip: brand + live status dot
            if let Ok(dot) = rt.CreateSolidColorBrush(&pal.success, None) {
                rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: 19.0, y: 21.0 }, radiusX: 3.5, radiusY: 3.5 }, &dot);
            }
            self.draw_text_l(&rt, &self.fmt_title, "DAIMON", 29.0, 12.0, 120.0, pal.ink);
            self.draw_text_l(&rt, &self.fmt_sm, "在线", w - 42.0, 13.5, 32.0, pal.ink3);

            // Open Settings action row
            let r_open = RectF { x: 10.0, y: 38.0, w: w - 20.0, h: 32.0 };
            let hov_open = self.hover_id == Some(ID_OPEN_SETTINGS);
            fill_rr(&rt, r_open, 9.0, if hov_open { pal.accent_soft } else { pal.chip_bg });
            if hov_open {
                stroke_rr(&rt, r_open, 9.0, pal.accent, 0.9);
            }
            self.draw_text_l(&rt, &self.fmt_body, "打开 Daimon 设置", r_open.x + 12.0, r_open.y + 7.5, r_open.w - 24.0, pal.ink);
            self.hits.push(HitItem { id: ID_OPEN_SETTINGS, rect: r_open });

            let draw_hair = |y: f32| {
                if let Ok(hb) = rt.CreateSolidColorBrush(&pal.hair, None) {
                    rt.DrawLine(D2D_POINT_2F { x: 14.0, y }, D2D_POINT_2F { x: w - 14.0, y }, &hb, 1.0, None);
                }
            };
            draw_hair(78.0);

            // Skin 3-pill selector
            self.draw_text_l(&rt, &self.fmt_sm, "皮肤", 14.0, 86.0, 60.0, pal.ink3);
            let pw3 = (w - 28.0 - 12.0) / 3.0;
            let skins = [
                (ID_THEME_CRIMSON, "血月", cfg.theme == "crimson_obsidian"),
                (ID_THEME_AMETHYST, "幽月", matches!(cfg.theme.as_str(), "amethyst_night" | "lunar_frost")),
                (ID_THEME_IVORY, "圣月", matches!(cfg.theme.as_str(), "ivory_gold" | "aurelia_gold")),
            ];
            for (i, (id, lbl, sel)) in skins.into_iter().enumerate() {
                let pr = RectF { x: 14.0 + i as f32 * (pw3 + 6.0), y: 105.0, w: pw3, h: 25.0 };
                let hov = self.hover_id == Some(id);
                fill_rr(&rt, pr, 12.5, if sel { pal.accent_soft } else if hov { pal.row_hover } else { pal.chip_bg });
                if sel { stroke_rr(&rt, pr, 12.5, pal.accent, 1.0); }
                self.draw_text_c(&rt, &self.fmt_sm, lbl, pr, if sel { pal.ink } else { pal.ink2 });
                self.hits.push(HitItem { id, rect: pr });
            }

            // Layout 2-pill selector
            self.draw_text_l(&rt, &self.fmt_sm, "排布", 14.0, 138.0, 60.0, pal.ink3);
            let pw2 = (w - 28.0 - 6.0) / 2.0;
            for (i, (id, lbl, sel)) in [
                (ID_LAYOUT_HORIZ, "横向", cfg.candidate_layout != "vertical"),
                (ID_LAYOUT_VERT, "竖向", cfg.candidate_layout == "vertical"),
            ].into_iter().enumerate() {
                let pr = RectF { x: 14.0 + i as f32 * (pw2 + 6.0), y: 157.0, w: pw2, h: 25.0 };
                let hov = self.hover_id == Some(id);
                fill_rr(&rt, pr, 12.5, if sel { pal.accent_soft } else if hov { pal.row_hover } else { pal.chip_bg });
                if sel { stroke_rr(&rt, pr, 12.5, pal.accent, 1.0); }
                self.draw_text_c(&rt, &self.fmt_sm, lbl, pr, if sel { pal.ink } else { pal.ink2 });
                self.hits.push(HitItem { id, rect: pr });
            }

            // Input scheme 2-row grid
            self.draw_text_l(&rt, &self.fmt_sm, "输入方案", 14.0, 190.0, 80.0, pal.ink3);
            let pw4 = (w - 28.0 - 15.0) / 4.0;
            let schemes = [
                (ID_SCHEME_FULL, "全拼", cfg.scheme == PinyinScheme::FullPinyin),
                (ID_SCHEME_XIAOHE, "小鹤", cfg.scheme == PinyinScheme::Xiaohe),
                (ID_SCHEME_ZIRANMA, "自然码", cfg.scheme == PinyinScheme::Ziranma),
                (ID_SCHEME_MS, "微软", cfg.scheme == PinyinScheme::Microsoft),
                (ID_SCHEME_WUBI, "五笔86", cfg.scheme == PinyinScheme::Wubi86),
                (ID_SCHEME_JP, "日语", cfg.scheme == PinyinScheme::JapaneseRomaji),
                (ID_SCHEME_KR, "韩语", cfg.scheme == PinyinScheme::Korean2Set),
            ];
            for (i, (id, lbl, sel)) in schemes.into_iter().enumerate() {
                let row = i / 4;
                let col = i % 4;
                let pr = RectF {
                    x: 14.0 + col as f32 * (pw4 + 5.0),
                    y: 209.0 + row as f32 * 27.0,
                    w: pw4,
                    h: 22.0,
                };
                let hov = self.hover_id == Some(id);
                fill_rr(&rt, pr, 7.0, if sel { pal.accent_soft } else if hov { pal.row_hover } else { pal.chip_bg });
                if sel { stroke_rr(&rt, pr, 7.0, pal.accent, 0.9); }
                self.draw_text_c(&rt, &self.fmt_sm, lbl, pr, if sel { pal.ink } else { pal.ink2 });
                self.hits.push(HitItem { id, rect: pr });
            }

            draw_hair(264.0);

            // Offline toggle row
            let r_off = RectF { x: 10.0, y: 270.0, w: w - 20.0, h: 28.0 };
            if self.hover_id == Some(ID_TOGGLE_OFFLINE) {
                fill_rr(&rt, r_off, 8.0, pal.row_hover);
            }
            self.draw_text_l(&rt, &self.fmt_body, "离线模式", r_off.x + 8.0, r_off.y + 5.5, 140.0, pal.ink);
            let sw = RectF { x: r_off.x + r_off.w - 42.0, y: r_off.y + 5.0, w: 34.0, h: 18.0 };
            if cfg.offline_only {
                if let Some(sg) = Self::make_vgrad(&rt, sw.y, sw.y + sw.h, pal.accent_a, pal.accent_b) {
                    rt.FillRoundedRectangle(&sw.rr(9.0), &sg);
                }
            } else {
                fill_rr(&rt, sw, 9.0, pal.chip_bg);
                stroke_rr(&rt, sw, 9.0, pal.hair, 1.0);
            }
            let kx = if cfg.offline_only { sw.x + sw.w - 15.5 } else { sw.x + 2.5 };
            fill_rr(&rt, RectF { x: kx, y: sw.y + 2.5, w: 13.0, h: 13.0 }, 6.5, rgba(0xFF, 0xFF, 0xFF, 1.0));
            self.hits.push(HitItem { id: ID_TOGGLE_OFFLINE, rect: r_off });

            // Sync dict & Exit rows
            let r_sync = RectF { x: 10.0, y: 299.0, w: w * 0.54 - 12.0, h: 30.0 };
            let r_exit = RectF { x: w * 0.54 + 2.0, y: 299.0, w: w * 0.46 - 12.0, h: 30.0 };
            fill_rr(&rt, r_sync, 8.0, if self.hover_id == Some(ID_SYNC_DICT) { pal.accent_soft } else { pal.chip_bg });
            self.draw_text_c(&rt, &self.fmt_sm, "同步大词库", r_sync, pal.ink);
            self.hits.push(HitItem { id: ID_SYNC_DICT, rect: r_sync });

            let hov_exit = self.hover_id == Some(ID_EXIT);
            fill_rr(&rt, r_exit, 8.0, if hov_exit { pal.danger_bg } else { pal.chip_bg });
            self.draw_text_c(&rt, &self.fmt_sm, "退出 Daimon", r_exit, if hov_exit { pal.danger } else { pal.ink2 });
            self.hits.push(HitItem { id: ID_EXIT, rect: r_exit });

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
            if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_KILLFOCUS => {
            let _ = DestroyWindow(hwnd);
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
                let scale = st.dpi / 96.0;
                let slide = ((1.0 - e) * MENU_SLIDE_DIP * scale).round() as i32;
                let alpha = (e * 248.0).round().clamp(0.0, 255.0) as u8;
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
                let _ = SetWindowPos(hwnd, HWND_TOPMOST, st.anchor_x, st.base_y + slide, st.win_w_px, st.win_h_px, SWP_SHOWWINDOW);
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
            let hov = st.hits.iter().find(|h| h.rect.contains(mx, my)).map(|h| h.id);
            if let Ok(cur) = LoadCursorW(None, if hov.is_some() { IDC_HAND } else { IDC_ARROW }) {
                SetCursor(cur);
            }
            if hov != st.hover_id {
                st.hover_id = hov;
                st.paint(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let scale = (st.dpi / 96.0).max(0.5);
            let mx = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
            let my = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
            if let Some(hit_id) = st.hits.iter().find(|h| h.rect.contains(mx, my)).map(|h| h.id) {
                let host = st.host_hwnd;
                let _ = PostMessageW(host, windows::Win32::UI::WindowsAndMessaging::WM_COMMAND, WPARAM(hit_id), LPARAM(0));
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
                );
                if keeps_open {
                    st.paint(hwnd);
                } else {
                    let _ = DestroyWindow(hwnd);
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
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(ptr));
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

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
        let Ok(cur) = std::env::current_exe() else { return; };
        let Some(dir) = cur.parent() else { return; };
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
            if CreateProcessW(None, PWSTR(cmd_w.as_mut_ptr()), None, None, false, flags, None, None, &si, &mut pi).is_ok() {
                let _ = CloseHandle(pi.hThread);
                let _ = CloseHandle(pi.hProcess);
            }
        }
    }

    fn wake_pipe_and_quit(&self, hwnd: HWND) {
        self.stop_flag.store(true, Ordering::SeqCst);
        let pipe_w = HSTRING::from(self.pipe_name.as_str());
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

    fn show_context_menu(&self, host_hwnd: HWND) {
        unsafe {
            let Ok(hinstance) = GetModuleHandleW(None) else { return; };
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(menu_wnd_proc),
                hInstance: hinstance.into(),
                lpszClassName: MENU_CLASS,
                ..Default::default()
            };
            let _ = RegisterClassExW(&wc);

            let Ok(d2d) = D2D1CreateFactory::<ID2D1Factory>(
                D2D1_FACTORY_TYPE_SINGLE_THREADED,
                Some(&D2D1_FACTORY_OPTIONS::default()),
            ) else { return; };
            let Ok(dwrite) = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) else { return; };
            let Ok(fmt_title) = dwrite.CreateTextFormat(w!("Georgia"), None, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, 13.5, w!("zh-cn")) else { return; };
            let Ok(fmt_body) = dwrite.CreateTextFormat(w!("Microsoft YaHei UI"), None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, 12.0, w!("zh-cn")) else { return; };
            let Ok(fmt_sm) = dwrite.CreateTextFormat(w!("Microsoft YaHei UI"), None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, 10.6, w!("zh-cn")) else { return; };
            let _ = fmt_body.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let _ = fmt_sm.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let work = if GetMonitorInfoW(mon, &mut mi).as_bool() {
                mi.rcWork
            } else {
                RECT { left: 0, top: 0, right: 1920, bottom: 1040 }
            };

            let dpi = {
                let d = GetDpiForWindow(host_hwnd);
                if d == 0 { 96.0 } else { d as f32 }
            };
            let scale = (dpi / 96.0).max(0.75);
            let win_w = (MENU_W_DIP * scale).ceil() as i32;
            let win_h = (MENU_H_DIP * scale).ceil() as i32;
            let rad_px = (MENU_RADIUS_DIP * 2.0 * scale).round() as i32;
            let x = (pt.x - win_w / 2).clamp(work.left + 8, (work.right - win_w - 8).max(work.left + 8));
            let base_y = (pt.y - win_h - 8).clamp(work.top + 8, (work.bottom - win_h - 8).max(work.top + 8));

            let st = Box::new(TrayMenuState {
                host_hwnd,
                data_dir: self.data_dir.clone(),
                d2d,
                dwrite,
                fmt_title,
                fmt_body,
                fmt_sm,
                rt: None,
                dpi,
                win_w_px: win_w,
                win_h_px: win_h,
                anchor_x: x,
                base_y,
                born_at: Instant::now(),
                anim_done: false,
                hover_id: None,
                hits: Vec::new(),
            });
            let raw_st = Box::into_raw(st);
            let Ok(hwnd) = CreateWindowExW(
                WINDOW_EX_STYLE(WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_LAYERED.0),
                MENU_CLASS,
                w!("Daimon Menu"),
                WS_POPUP,
                x,
                base_y + (MENU_SLIDE_DIP * scale).round() as i32,
                win_w,
                win_h,
                host_hwnd,
                HMENU::default(),
                hinstance,
                Some(raw_st as *mut c_void),
            ) else {
                drop(Box::from_raw(raw_st));
                return;
            };
            let nc_policy = DWMNCRP_DISABLED;
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_NCRENDERING_POLICY, &nc_policy as *const _ as *const c_void, size_of::<i32>() as u32);
            let rgn = CreateRoundRectRgn(0, 0, win_w + 1, win_h + 1, rad_px, rad_px);
            if !rgn.is_invalid() && SetWindowRgn(hwnd, rgn, false) == 0 {
                let _ = DeleteObject(rgn);
            }
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 10, LWA_ALPHA);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            (*raw_st).paint(hwnd);
            let _ = SetTimer(hwnd, TIMER_MENU_ANIM, 16, None);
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
            let bg = (15.2 - dist).clamp(0.0, 1.0);
            let mut r = 12.0f32;
            let mut g = 8.0f32;
            let mut b = 16.0f32;
            let rim = (1.0 - (dist - 14.0).abs()).clamp(0.0, 1.0);
            r = r * (1.0 - rim) + 240.0 * rim;
            g = g * (1.0 - rim) + 64.0 * rim;
            b = b * (1.0 - rim) + 96.0 * rim;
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
            windows::Win32::UI::WindowsAndMessaging::WM_COMMAND => {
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
