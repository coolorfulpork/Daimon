// SPDX-License-Identifier: Apache-2.0
//! Native borderless candidate window rendered with Win32 + Direct2D + DirectWrite.
//!
//! Runs on a dedicated event-driven UI thread (`GetMessageW`) to maintain 0% CPU
//! when idle. Always created with `WS_POPUP` and
//! `WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW` so it never steals focus
//! from host applications or games.

use crate::aux_provider::AuxSlot;
use crate::motion::{
    ease_out_cubic, shimmer_phase, should_glide_caret, should_snap_fast_typing,
    CriticallyDampedSpring,
};
use daimon_ipc::protocol::{CaretRect, CompositionState, InputMode};
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_END_CLOSED, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
    D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Brush, ID2D1Factory, ID2D1HwndRenderTarget,
    ID2D1LinearGradientBrush, ID2D1SolidColorBrush, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_GAMMA_2_2, D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_HIT_TEST_METRICS,
    DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DWM_SYSTEMBACKDROP_TYPE, DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
    PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{SetProcessWorkingSetSizeEx, SETPROCESSWORKINGSETSIZEEX_FLAGS};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, KillTimer, PostMessageW, PostQuitMessage, RegisterClassExW, SetTimer,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, CREATESTRUCTW, GWLP_USERDATA,
    HWND_TOPMOST, MA_NOACTIVATE, MSG, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE,
    WM_APP, WM_DESTROY, WM_ERASEBKGND, WM_MOUSEACTIVATE, WM_NCCREATE, WM_PAINT, WM_TIMER,
    WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

const WM_APP_UPDATE: u32 = WM_APP + 1;
const WM_APP_QUIT: u32 = WM_APP + 2;
const TIMER_ANIM: usize = 1;
const TIMER_TRIM_MEM: usize = 2;
const ANIM_TICK_MS: u32 = 16;
const IDLE_TRIM_MS: u32 = 15_000;

// Spring frequencies (rad/s) and motion timings per docs/MOTION_SPEC.md.
const PILL_SPRING_OMEGA: f32 = 36.0;
const WINDOW_GLIDE_OMEGA: f32 = 48.0;
const ENTRANCE_DURATION_MS: f32 = 110.0;
const AUX_REVEAL_DURATION_MS: f32 = 140.0;
const SPRING_SETTLE_EPS: f32 = 0.25;

fn caret_omega_for_smoothness(smoothness: u8) -> f32 {
    match smoothness {
        1 => 62.0,
        3 => 34.0,
        _ => 46.0,
    }
}

const CLASS_NAME: PCWSTR = w!("DaimonImeCandidateWindow");

// Layout constants in DIPs (device-independent pixels at 96 DPI).
const PAD_X: f32 = 12.0;
const PAD_Y: f32 = 8.0;
const PREEDIT_HEIGHT: f32 = 22.0;
const DIVIDER_GAP: f32 = 7.0;
const CANDIDATE_ROW_HEIGHT: f32 = 32.0;
const AUX_DIVIDER_GAP: f32 = 6.0;
const AUX_ROW_HEIGHT: f32 = 24.0;
const AUX_LABEL_GAP: f32 = 8.0;
const CANDIDATE_GAP: f32 = 8.0;
const ITEM_PAD_X: f32 = 10.0;
const ITEM_PAD_Y: f32 = 3.0;
const CORNER_RADIUS: f32 = 12.0;
const GAME_CORNER_RADIUS: f32 = 6.0;
const ITEM_RADIUS: f32 = 7.0;
const MIN_WIDTH: f32 = 210.0;
const MAX_WIDTH: f32 = 780.0;
const MONITOR_MARGIN: i32 = 8;
const CARET_OFFSET_Y: i32 = 6;
const CARET_BAR_WIDTH: f32 = 2.0;
const CARET_BAR_HEIGHT: f32 = 15.0;

const fn color_rgb(r: u8, g: u8, b: u8) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (r as f32) / 255.0,
        g: (g as f32) / 255.0,
        b: (b as f32) / 255.0,
        a: 1.0,
    }
}

const fn color_rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (r as f32) / 255.0,
        g: (g as f32) / 255.0,
        b: (b as f32) / 255.0,
        a,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DaimonTheme {
    #[default]
    CrimsonObsidian,
    AureliaGold,
    LunarFrost,
}

impl DaimonTheme {
    pub fn from_name(name: &str) -> Self {
        match name.trim() {
            "aurelia_gold" => Self::AureliaGold,
            "lunar_frost" => Self::LunarFrost,
            _ => Self::CrimsonObsidian,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct DaimonPalette {
    bg: D2D1_COLOR_F,
    bg_top: D2D1_COLOR_F,
    bg_bot: D2D1_COLOR_F,
    border: D2D1_COLOR_F,
    inner_glow: D2D1_COLOR_F,
    crest_edge: D2D1_COLOR_F,
    crest_mid: D2D1_COLOR_F,
    filigree: D2D1_COLOR_F,
    divider: D2D1_COLOR_F,
    preedit: D2D1_COLOR_F,
    caret: D2D1_COLOR_F,
    caret_core: D2D1_COLOR_F,
    caret_halo: D2D1_COLOR_F,
    mode_zh_bg: D2D1_COLOR_F,
    mode_zh_fg: D2D1_COLOR_F,
    mode_en_bg: D2D1_COLOR_F,
    mode_en_fg: D2D1_COLOR_F,
    index: D2D1_COLOR_F,
    index_sel: D2D1_COLOR_F,
    text: D2D1_COLOR_F,
    text_sel: D2D1_COLOR_F,
    pill_bg: D2D1_COLOR_F,
    pill_bg_top: D2D1_COLOR_F,
    pill_bg_bot: D2D1_COLOR_F,
    pill_top_rim: D2D1_COLOR_F,
    pill_border: D2D1_COLOR_F,
    pill_accent_bar: D2D1_COLOR_F,
    aux_text: D2D1_COLOR_F,
    aux_label: D2D1_COLOR_F,
    aux_shimmer: D2D1_COLOR_F,
    game_bg: D2D1_COLOR_F,
    game_border: D2D1_COLOR_F,
    game_pill_bg: D2D1_COLOR_F,
}

fn palette_for(theme: DaimonTheme) -> DaimonPalette {
    match theme {
        // 绯月魔尊 (Crimson Obsidian)
        DaimonTheme::CrimsonObsidian => DaimonPalette {
            bg: color_rgb(0x11, 0x0B, 0x11),
            bg_top: color_rgb(0x1B, 0x0D, 0x15),
            bg_bot: color_rgb(0x0B, 0x09, 0x0E),
            border: color_rgba(0x8A, 0x30, 0x48, 0.95),
            inner_glow: color_rgba(0xF0, 0xBD, 0x68, 0.14),
            crest_edge: color_rgba(0xE6, 0x3E, 0x56, 0.0),
            crest_mid: color_rgba(0xF2, 0xC1, 0x66, 0.90),
            filigree: color_rgba(0xE8, 0xB5, 0x5E, 0.72),
            divider: color_rgba(0x52, 0x24, 0x32, 0.85),
            preedit: color_rgb(0xF7, 0xE6, 0xE9),
            caret: color_rgb(0xFF, 0x4D, 0x6A),
            caret_core: color_rgb(0xFF, 0xF3, 0xD6),
            caret_halo: color_rgba(0xFF, 0x4D, 0x6A, 0.30),
            mode_zh_bg: color_rgba(0x36, 0x13, 0x1F, 0.96),
            mode_zh_fg: color_rgb(0xF5, 0xCD, 0x7A),
            mode_en_bg: color_rgba(0x16, 0x22, 0x38, 0.96),
            mode_en_fg: color_rgb(0x9C, 0xC4, 0xFF),
            index: color_rgb(0x92, 0x7D, 0x86),
            index_sel: color_rgb(0xF5, 0xCD, 0x7A),
            text: color_rgb(0xF0, 0xE7, 0xEA),
            text_sel: color_rgb(0xFF, 0xF8, 0xF2),
            pill_bg: color_rgb(0x3B, 0x17, 0x22),
            pill_bg_top: color_rgb(0x4D, 0x1A, 0x2B),
            pill_bg_bot: color_rgb(0x2A, 0x0E, 0x18),
            pill_top_rim: color_rgba(0xFF, 0xC6, 0x99, 0.34),
            pill_border: color_rgba(0xE8, 0x4A, 0x66, 0.85),
            pill_accent_bar: color_rgb(0xFF, 0x4D, 0x6A),
            aux_text: color_rgb(0xF2, 0xE2, 0xE5),
            aux_label: color_rgb(0xF2, 0xC1, 0x66),
            aux_shimmer: color_rgb(0xF2, 0xC1, 0x66),
            game_bg: color_rgb(0x0C, 0x0B, 0x10),
            game_border: color_rgb(0xFF, 0x4D, 0x6A),
            game_pill_bg: color_rgb(0x4A, 0x18, 0x26),
        },
        // 圣殿神谕 (Aurelia Gold)
        DaimonTheme::AureliaGold => DaimonPalette {
            bg: color_rgb(0x13, 0x10, 0x0B),
            bg_top: color_rgb(0x1C, 0x16, 0x0C),
            bg_bot: color_rgb(0x0C, 0x0A, 0x08),
            border: color_rgba(0x8F, 0x6D, 0x34, 0.95),
            inner_glow: color_rgba(0xFF, 0xE6, 0xA8, 0.16),
            crest_edge: color_rgba(0xD4, 0x9B, 0x42, 0.0),
            crest_mid: color_rgba(0xFF, 0xE6, 0xA8, 0.92),
            filigree: color_rgba(0xF5, 0xCC, 0x7A, 0.72),
            divider: color_rgba(0x4E, 0x3E, 0x24, 0.85),
            preedit: color_rgb(0xF7, 0xEC, 0xD6),
            caret: color_rgb(0xF0, 0xBD, 0x68),
            caret_core: color_rgb(0xFF, 0xFD, 0xF5),
            caret_halo: color_rgba(0xF0, 0xBD, 0x68, 0.30),
            mode_zh_bg: color_rgba(0x36, 0x28, 0x12, 0.96),
            mode_zh_fg: color_rgb(0xFF, 0xE3, 0xA3),
            mode_en_bg: color_rgba(0x1B, 0x24, 0x36, 0.96),
            mode_en_fg: color_rgb(0xA6, 0xCA, 0xFA),
            index: color_rgb(0x96, 0x89, 0x73),
            index_sel: color_rgb(0xFF, 0xE3, 0xA3),
            text: color_rgb(0xF2, 0xEC, 0xDF),
            text_sel: color_rgb(0xFF, 0xFC, 0xF2),
            pill_bg: color_rgb(0x36, 0x2A, 0x16),
            pill_bg_top: color_rgb(0x46, 0x34, 0x18),
            pill_bg_bot: color_rgb(0x27, 0x1D, 0x0D),
            pill_top_rim: color_rgba(0xFF, 0xEC, 0xB8, 0.36),
            pill_border: color_rgba(0xE6, 0xB0, 0x55, 0.86),
            pill_accent_bar: color_rgb(0xF5, 0xCC, 0x7A),
            aux_text: color_rgb(0xF0, 0xE6, 0xD2),
            aux_label: color_rgb(0xF5, 0xCC, 0x7A),
            aux_shimmer: color_rgb(0xFF, 0xE6, 0xA8),
            game_bg: color_rgb(0x0D, 0x0C, 0x0A),
            game_border: color_rgb(0xF0, 0xBD, 0x68),
            game_pill_bg: color_rgb(0x42, 0x32, 0x18),
        },
        // 幽冥苍月 (Lunar Frost)
        DaimonTheme::LunarFrost => DaimonPalette {
            bg: color_rgb(0x0B, 0x10, 0x1C),
            bg_top: color_rgb(0x0F, 0x15, 0x26),
            bg_bot: color_rgb(0x08, 0x0B, 0x13),
            border: color_rgba(0x3E, 0x64, 0x99, 0.95),
            inner_glow: color_rgba(0x9B, 0xC7, 0xFF, 0.16),
            crest_edge: color_rgba(0x63, 0x9B, 0xF5, 0.0),
            crest_mid: color_rgba(0xC4, 0xE0, 0xFF, 0.92),
            filigree: color_rgba(0x9B, 0xC7, 0xFF, 0.72),
            divider: color_rgba(0x2B, 0x3D, 0x5A, 0.85),
            preedit: color_rgb(0xDF, 0xEB, 0xFA),
            caret: color_rgb(0x78, 0xB4, 0xFF),
            caret_core: color_rgb(0xF2, 0xF8, 0xFF),
            caret_halo: color_rgba(0x78, 0xB4, 0xFF, 0.30),
            mode_zh_bg: color_rgba(0x16, 0x28, 0x45, 0.96),
            mode_zh_fg: color_rgb(0xB8, 0xDA, 0xFF),
            mode_en_bg: color_rgba(0x1F, 0x27, 0x38, 0.96),
            mode_en_fg: color_rgb(0xC4, 0xD8, 0xF5),
            index: color_rgb(0x76, 0x89, 0xA6),
            index_sel: color_rgb(0xB8, 0xDA, 0xFF),
            text: color_rgb(0xEC, 0xF2, 0xFA),
            text_sel: color_rgb(0xFF, 0xFF, 0xFF),
            pill_bg: color_rgb(0x1C, 0x33, 0x54),
            pill_bg_top: color_rgb(0x1E, 0x36, 0x5C),
            pill_bg_bot: color_rgb(0x12, 0x20, 0x38),
            pill_top_rim: color_rgba(0xD0, 0xE6, 0xFF, 0.34),
            pill_border: color_rgba(0x6B, 0xA6, 0xFF, 0.85),
            pill_accent_bar: color_rgb(0x8C, 0xC2, 0xFF),
            aux_text: color_rgb(0xD8, 0xE6, 0xF8),
            aux_label: color_rgb(0x8C, 0xC2, 0xFF),
            aux_shimmer: color_rgb(0xC4, 0xE0, 0xFF),
            game_bg: color_rgb(0x0B, 0x0E, 0x15),
            game_border: color_rgb(0x78, 0xB4, 0xFF),
            game_pill_bg: color_rgb(0x21, 0x3F, 0x6A),
        },
    }
}

fn make_linear_grad_v(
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

fn make_linear_grad_h3(
    rt: &ID2D1HwndRenderTarget,
    x0: f32,
    x1: f32,
    y: f32,
    c_edge: D2D1_COLOR_F,
    c_mid: D2D1_COLOR_F,
) -> Option<ID2D1LinearGradientBrush> {
    let stops = [
        D2D1_GRADIENT_STOP { position: 0.0, color: c_edge },
        D2D1_GRADIENT_STOP { position: 0.5, color: c_mid },
        D2D1_GRADIENT_STOP { position: 1.0, color: c_edge },
    ];
    unsafe {
        let col = rt
            .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            .ok()?;
        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F { x: x0, y },
            endPoint: D2D_POINT_2F { x: x1, y },
        };
        rt.CreateLinearGradientBrush(&props, None, &col).ok()
    }
}

fn fill_diamond(
    factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    brush: &ID2D1SolidColorBrush,
) {
    let pts = [
        D2D_POINT_2F { x: cx, y: cy - ry },
        D2D_POINT_2F { x: cx + rx, y: cy },
        D2D_POINT_2F { x: cx, y: cy + ry },
        D2D_POINT_2F { x: cx - rx, y: cy },
    ];
    let Ok(br) = windows::core::Interface::cast::<ID2D1Brush>(brush) else {
        return;
    };
    unsafe {
        let Ok(geom) = factory.CreatePathGeometry() else { return; };
        let Ok(sink) = geom.Open() else { return; };
        sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLines(&pts[1..]);
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        let _ = sink.Close();
        rt.FillGeometry(&geom, &br, None);
    }
}

fn draw_corner_ticks(
    rt: &ID2D1HwndRenderTarget,
    rect: D2D_RECT_F,
    arm: f32,
    inset: f32,
    brush: &ID2D1SolidColorBrush,
    stroke: f32,
) {
    let x0 = rect.left + inset;
    let y0 = rect.top + inset;
    let x1 = rect.right - inset;
    let y1 = rect.bottom - inset;
    unsafe {
        rt.DrawLine(D2D_POINT_2F { x: x0, y: y0 }, D2D_POINT_2F { x: x0 + arm, y: y0 }, brush, stroke, None);
        rt.DrawLine(D2D_POINT_2F { x: x0, y: y0 }, D2D_POINT_2F { x: x0, y: y0 + arm }, brush, stroke, None);
        rt.DrawLine(D2D_POINT_2F { x: x1 - arm, y: y0 }, D2D_POINT_2F { x: x1, y: y0 }, brush, stroke, None);
        rt.DrawLine(D2D_POINT_2F { x: x1, y: y0 }, D2D_POINT_2F { x: x1, y: y0 + arm }, brush, stroke, None);
        rt.DrawLine(D2D_POINT_2F { x: x0, y: y1 }, D2D_POINT_2F { x: x0 + arm, y: y1 }, brush, stroke, None);
        rt.DrawLine(D2D_POINT_2F { x: x0, y: y1 - arm }, D2D_POINT_2F { x: x0, y: y1 }, brush, stroke, None);
        rt.DrawLine(D2D_POINT_2F { x: x1 - arm, y: y1 }, D2D_POINT_2F { x: x1, y: y1 }, brush, stroke, None);
        rt.DrawLine(D2D_POINT_2F { x: x1, y: y1 - arm }, D2D_POINT_2F { x: x1, y: y1 }, brush, stroke, None);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiSnapshot {
    pub composition: Option<CompositionState>,
    pub caret: CaretRect,
    pub mode: InputMode,
    pub uiless: bool,
    pub has_focus: bool,
    pub aux_slot: Option<AuxSlot>,
    pub theme: DaimonTheme,
    pub caret_smoothness: u8,
}

fn compute_window_dip_height_animated(has_candidates: bool, aux_reveal_progress: f32) -> f32 {
    let base_h = if has_candidates {
        PAD_Y * 2.0 + PREEDIT_HEIGHT + DIVIDER_GAP + CANDIDATE_ROW_HEIGHT
    } else {
        PAD_Y * 2.0 + PREEDIT_HEIGHT
    };
    let progress = if aux_reveal_progress.is_finite() {
        aux_reveal_progress.clamp(0.0, 1.0)
    } else {
        0.0
    };
    base_h + (AUX_DIVIDER_GAP + AUX_ROW_HEIGHT) * progress
}

fn compute_window_dip_height(has_candidates: bool, has_aux_slot: bool) -> f32 {
    compute_window_dip_height_animated(has_candidates, if has_aux_slot { 1.0 } else { 0.0 })
}

/// Returns `true` only when the 16 ms animation timer is actively required.
/// Guarantees 0% idle CPU by returning `false` whenever the window is hidden,
/// in static zero-animation mode (e.g., Game Tactical Strip), or all springs
/// and transitions have settled.
fn needs_animation_timer(
    visible: bool,
    is_game_mode: bool,
    springs_settled: bool,
    entrance_active: bool,
    aux_anim_active: bool,
    aux_loading: bool,
) -> bool {
    if !visible || is_game_mode {
        return false;
    }
    !springs_settled || entrance_active || aux_anim_active || aux_loading
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RenderSnapshotKey {
    snapshot: UiSnapshot,
    dpi_u32: u32,
}

fn is_snapshot_visible(snap: &UiSnapshot) -> bool {
    matches!(&snap.composition, Some(c) if snap.has_focus && !snap.uiless && !c.preedit.is_empty())
}

fn should_skip_present(
    last_visible: bool,
    last_rendered: Option<&RenderSnapshotKey>,
    current: &RenderSnapshotKey,
    has_render_target: bool,
) -> bool {
    if !is_snapshot_visible(&current.snapshot) {
        return !last_visible;
    }
    last_visible && has_render_target && last_rendered == Some(current)
}

/// Thread-safe handle used by IPC worker threads to push UI updates.
#[derive(Clone)]
pub struct CandidateUiHandle {
    hwnd_raw: isize,
    state: Arc<Mutex<UiSnapshot>>,
}

impl CandidateUiHandle {
    pub fn update(
        &self,
        composition: Option<CompositionState>,
        caret: CaretRect,
        mode: InputMode,
        has_focus: bool,
        uiless: bool,
    ) {
        self.update_with_aux(composition, caret, mode, has_focus, uiless, None);
    }

    pub fn update_with_aux(
        &self,
        composition: Option<CompositionState>,
        caret: CaretRect,
        mode: InputMode,
        has_focus: bool,
        uiless: bool,
        aux_slot: Option<AuxSlot>,
    ) {
        if let Ok(mut guard) = self.state.lock() {
            guard.composition = composition;
            guard.caret = caret;
            guard.mode = mode;
            guard.has_focus = has_focus;
            guard.uiless = uiless;
            guard.aux_slot = aux_slot;
        }
        let hwnd = HWND(self.hwnd_raw as *mut c_void);
        unsafe {
            let _ = PostMessageW(hwnd, WM_APP_UPDATE, WPARAM(0), LPARAM(0));
        }
    }

    pub fn set_aux_slot(&self, aux_slot: Option<AuxSlot>) {
        let should_post = if let Ok(mut guard) = self.state.lock() {
            if guard.composition.is_some() {
                guard.aux_slot = aux_slot;
                true
            } else {
                guard.aux_slot = None;
                false
            }
        } else {
            false
        };
        if should_post {
            let hwnd = HWND(self.hwnd_raw as *mut c_void);
            unsafe {
                let _ = PostMessageW(hwnd, WM_APP_UPDATE, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub fn update_appearance(&self, theme_name: &str, caret_smoothness: u8) {
        if let Ok(mut guard) = self.state.lock() {
            guard.theme = DaimonTheme::from_name(theme_name);
            guard.caret_smoothness = caret_smoothness.clamp(1, 3);
        }
        let hwnd = HWND(self.hwnd_raw as *mut c_void);
        unsafe {
            let _ = PostMessageW(hwnd, WM_APP_UPDATE, WPARAM(0), LPARAM(0));
        }
    }

    pub fn hide(&self) {
        if let Ok(mut guard) = self.state.lock() {
            guard.composition = None;
            guard.aux_slot = None;
        }
        let hwnd = HWND(self.hwnd_raw as *mut c_void);
        unsafe {
            let _ = PostMessageW(hwnd, WM_APP_UPDATE, WPARAM(0), LPARAM(0));
        }
    }
}

/// Owns the dedicated candidate window UI thread and shuts it down on drop.
pub struct CandidateUi {
    handle: CandidateUiHandle,
    thread: Option<JoinHandle<()>>,
}

impl CandidateUi {
    pub fn start() -> Result<Self, String> {
        let state = Arc::new(Mutex::new(UiSnapshot {
            composition: None,
            caret: CaretRect::default(),
            mode: InputMode::Chinese,
            uiless: false,
            has_focus: false,
            aux_slot: None,
            theme: DaimonTheme::CrimsonObsidian,
            caret_smoothness: 2,
        }));
        let state_thread = Arc::clone(&state);
        let (tx, rx) = mpsc::sync_channel::<Result<isize, String>>(1);

        let thread = thread::Builder::new()
            .name("daimon-ui".to_owned())
            .spawn(move || run_ui_thread(state_thread, tx))
            .map_err(|e| format!("failed to spawn UI thread: {e}"))?;

        let hwnd_raw = rx
            .recv()
            .map_err(|_| "UI thread terminated before initialization".to_owned())??;

        Ok(Self {
            handle: CandidateUiHandle { hwnd_raw, state },
            thread: Some(thread),
        })
    }

    pub fn handle(&self) -> CandidateUiHandle {
        self.handle.clone()
    }

    pub fn shutdown(&mut self) {
        let hwnd = HWND(self.handle.hwnd_raw as *mut c_void);
        unsafe {
            let _ = PostMessageW(hwnd, WM_APP_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for CandidateUi {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct WindowResources {
    d2d_factory: ID2D1Factory,
    dwrite_factory: IDWriteFactory,
    preedit_format: IDWriteTextFormat,
    mode_format: IDWriteTextFormat,
    index_format: IDWriteTextFormat,
    cand_format: IDWriteTextFormat,
    aux_label_format: IDWriteTextFormat,
    aux_text_format: IDWriteTextFormat,
    render_target: Option<ID2D1HwndRenderTarget>,
    dpi: f32,
}

impl WindowResources {
    fn new(hwnd: HWND) -> Result<Self, String> {
        let d2d_factory: ID2D1Factory = unsafe {
            D2D1CreateFactory(
                D2D1_FACTORY_TYPE_SINGLE_THREADED,
                Some(&D2D1_FACTORY_OPTIONS::default()),
            )
            .map_err(|e| format!("D2D1CreateFactory failed: {e}"))?
        };
        let dwrite_factory: IDWriteFactory = unsafe {
            DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory failed: {e}"))?
        };

        let locale = w!("zh-cn");
        let font = w!("Microsoft YaHei UI");

        let preedit_format = unsafe {
            dwrite_factory
                .CreateTextFormat(
                    font,
                    None,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    14.0,
                    locale,
                )
                .map_err(|e| format!("CreateTextFormat(preedit) failed: {e}"))?
        };
        let mode_format = unsafe {
            dwrite_factory
                .CreateTextFormat(
                    font,
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    11.0,
                    locale,
                )
                .map_err(|e| format!("CreateTextFormat(mode) failed: {e}"))?
        };
        let index_format = unsafe {
            dwrite_factory
                .CreateTextFormat(
                    font,
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    12.5,
                    locale,
                )
                .map_err(|e| format!("CreateTextFormat(index) failed: {e}"))?
        };
        let cand_format = unsafe {
            dwrite_factory
                .CreateTextFormat(
                    font,
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    15.0,
                    locale,
                )
                .map_err(|e| format!("CreateTextFormat(cand) failed: {e}"))?
        };
        let aux_label_format = unsafe {
            dwrite_factory
                .CreateTextFormat(
                    font,
                    None,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    11.5,
                    locale,
                )
                .map_err(|e| format!("CreateTextFormat(aux_label) failed: {e}"))?
        };
        let aux_text_format = unsafe {
            let fmt = dwrite_factory
                .CreateTextFormat(
                    font,
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    12.5,
                    locale,
                )
                .map_err(|e| format!("CreateTextFormat(aux_text) failed: {e}"))?;
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            if let Ok(ellipsis) = dwrite_factory.CreateEllipsisTrimmingSign(&fmt) {
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                let _ = fmt.SetTrimming(&trimming, &ellipsis);
            }
            fmt
        };

        let dpi = unsafe {
            let d = GetDpiForWindow(hwnd);
            if d == 0 {
                96.0
            } else {
                d as f32
            }
        };

        Ok(Self {
            d2d_factory,
            dwrite_factory,
            preedit_format,
            mode_format,
            index_format,
            cand_format,
            aux_label_format,
            aux_text_format,
            render_target: None,
            dpi,
        })
    }

    fn ensure_target(&mut self, hwnd: HWND, width_px: u32, height_px: u32) -> Result<ID2D1HwndRenderTarget, ()> {
        let size = D2D_SIZE_U {
            width: width_px.max(1),
            height: height_px.max(1),
        };
        if let Some(rt) = &self.render_target {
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
            self.d2d_factory
                .CreateHwndRenderTarget(&props, &hwnd_props)
                .map_err(|_| ())?
        };
        self.render_target = Some(rt.clone());
        Ok(rt)
    }

    fn create_layout(&self, text: &str, format: &IDWriteTextFormat, max_w: f32) -> Option<(IDWriteTextLayout, DWRITE_TEXT_METRICS)> {
        let wide: Vec<u16> = HSTRING::from(text).as_wide().to_vec();
        let layout = unsafe {
            self.dwrite_factory
                .CreateTextLayout(&wide, format, max_w, 64.0)
                .ok()?
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            layout.GetMetrics(&mut metrics).ok()?;
        }
        Some((layout, metrics))
    }
}

struct MotionState {
    pill_x: CriticallyDampedSpring,
    pill_w: CriticallyDampedSpring,
    pill_initialized: bool,
    caret_x: CriticallyDampedSpring,
    caret_initialized: bool,
    win_x: CriticallyDampedSpring,
    win_y: CriticallyDampedSpring,
    win_pos_initialized: bool,
    entrance_start: Option<Instant>,
    entrance_progress: f32,
    last_target_pos: Option<(i32, i32)>,
    last_update_at: Option<Instant>,
    last_tick_at: Option<Instant>,
    last_preedit: String,
    last_page_index: u16,
    aux_present: bool,
    aux_progress: f32,
    aux_anim_start: Option<Instant>,
    aux_anim_from: f32,
    aux_shimmer_start: Instant,
    timer_active: bool,
    trim_timer_active: bool,
    last_game_mode: Option<bool>,
}

impl MotionState {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            pill_x: CriticallyDampedSpring::new(PAD_X, PILL_SPRING_OMEGA),
            pill_w: CriticallyDampedSpring::new(0.0, PILL_SPRING_OMEGA),
            pill_initialized: false,
            caret_x: CriticallyDampedSpring::new(PAD_X, caret_omega_for_smoothness(2)),
            caret_initialized: false,
            win_x: CriticallyDampedSpring::new(0.0, WINDOW_GLIDE_OMEGA),
            win_y: CriticallyDampedSpring::new(0.0, WINDOW_GLIDE_OMEGA),
            win_pos_initialized: false,
            entrance_start: None,
            entrance_progress: 1.0,
            last_target_pos: None,
            last_update_at: None,
            last_tick_at: None,
            last_preedit: String::new(),
            last_page_index: 0,
            aux_present: false,
            aux_progress: 0.0,
            aux_anim_start: None,
            aux_anim_from: 0.0,
            aux_shimmer_start: now,
            timer_active: false,
            trim_timer_active: false,
            last_game_mode: None,
        }
    }

    fn reset_on_hide(&mut self) {
        self.pill_initialized = false;
        self.caret_initialized = false;
        self.win_pos_initialized = false;
        self.entrance_start = None;
        self.entrance_progress = 0.0;
        self.last_target_pos = None;
        self.last_tick_at = None;
        self.last_preedit.clear();
        self.aux_present = false;
        self.aux_progress = 0.0;
        self.aux_anim_start = None;
        self.aux_anim_from = 0.0;
    }

    fn all_springs_settled(&self) -> bool {
        self.pill_x.is_settled(SPRING_SETTLE_EPS)
            && self.pill_w.is_settled(SPRING_SETTLE_EPS)
            && self.caret_x.is_settled(SPRING_SETTLE_EPS)
            && self.win_x.is_settled(SPRING_SETTLE_EPS)
            && self.win_y.is_settled(SPRING_SETTLE_EPS)
    }

    fn snap_if_settled(&mut self) {
        if self.pill_x.is_settled(SPRING_SETTLE_EPS) {
            self.pill_x.snap();
        }
        if self.pill_w.is_settled(SPRING_SETTLE_EPS) {
            self.pill_w.snap();
        }
        if self.caret_x.is_settled(SPRING_SETTLE_EPS) {
            self.caret_x.snap();
        }
        if self.win_x.is_settled(SPRING_SETTLE_EPS) {
            self.win_x.snap();
        }
        if self.win_y.is_settled(SPRING_SETTLE_EPS) {
            self.win_y.snap();
        }
    }

    fn start_timer(&mut self, hwnd: HWND) {
        if !self.timer_active {
            unsafe {
                let _ = SetTimer(hwnd, TIMER_ANIM, ANIM_TICK_MS, None);
            }
            self.timer_active = true;
            self.last_tick_at = Some(Instant::now());
        }
    }

    fn stop_timer(&mut self, hwnd: HWND) {
        if self.timer_active {
            unsafe {
                let _ = KillTimer(hwnd, TIMER_ANIM);
            }
            self.timer_active = false;
            self.last_tick_at = None;
        }
    }

    fn schedule_trim_timer(&mut self, hwnd: HWND) {
        if !self.trim_timer_active {
            unsafe {
                let _ = SetTimer(hwnd, TIMER_TRIM_MEM, IDLE_TRIM_MS, None);
            }
            self.trim_timer_active = true;
        }
    }

    fn cancel_trim_timer(&mut self, hwnd: HWND) {
        if self.trim_timer_active {
            unsafe {
                let _ = KillTimer(hwnd, TIMER_TRIM_MEM);
            }
            self.trim_timer_active = false;
        }
    }
}

struct WindowState {
    snapshot: Arc<Mutex<UiSnapshot>>,
    resources: WindowResources,
    motion: MotionState,
    last_pos_x: i32,
    last_pos_y: i32,
    last_width_px: u32,
    last_height_px: u32,
    last_dip_w: f32,
    last_dip_h: f32,
    last_visible: bool,
    last_rendered: Option<RenderSnapshotKey>,
}

fn sync_anim_timer(hwnd: HWND, ws: &mut WindowState, snap: &UiSnapshot) {
    let is_game_mode = snap.mode == InputMode::GamePassThrough;
    let aux_loading = snap.aux_slot.as_ref().is_some_and(|a| a.loading);
    let should_run = needs_animation_timer(
        ws.last_visible,
        is_game_mode,
        ws.motion.all_springs_settled(),
        ws.motion.entrance_start.is_some(),
        ws.motion.aux_anim_start.is_some(),
        aux_loading,
    );
    if should_run {
        ws.motion.start_timer(hwnd);
    } else {
        ws.motion.stop_timer(hwnd);
    }
}

fn measure_caret_x(
    resources: &WindowResources,
    preedit: &str,
    caret_pos: usize,
    max_preedit_w: f32,
) -> f32 {
    if preedit.is_empty() || caret_pos == 0 {
        return PAD_X;
    }
    if let Some((layout, metrics)) =
        resources.create_layout(preedit, &resources.preedit_format, max_preedit_w)
    {
        let char_count = preedit.chars().count();
        if caret_pos >= char_count {
            return PAD_X + metrics.widthIncludingTrailingWhitespace.min(max_preedit_w) + 1.5;
        }
        let utf16_pos: usize = preedit.chars().take(caret_pos).map(char::len_utf16).sum();
        let mut pt_x = 0.0f32;
        let mut pt_y = 0.0f32;
        let mut hit = DWRITE_HIT_TEST_METRICS::default();
        if unsafe { layout.HitTestTextPosition(utf16_pos as u32, false, &mut pt_x, &mut pt_y, &mut hit) }.is_ok() {
            return PAD_X + pt_x.clamp(0.0, max_preedit_w) + 1.0;
        }
    }
    PAD_X
}

fn measure_and_position(hwnd: HWND, ws: &mut WindowState) {
    let snap = match ws.snapshot.lock() {
        Ok(g) => g.clone(),
        Err(_) => return,
    };

    let dpi_u32 = unsafe {
        let d = GetDpiForWindow(hwnd);
        if d == 0 {
            96
        } else {
            d
        }
    };
    let render_key = RenderSnapshotKey {
        snapshot: snap.clone(),
        dpi_u32,
    };

    if should_skip_present(
        ws.last_visible,
        ws.last_rendered.as_ref(),
        &render_key,
        ws.resources.render_target.is_some(),
    ) {
        if !ws.last_visible {
            ws.motion.stop_timer(hwnd);
        }
        return;
    }

    let comp = match snap.composition.as_ref() {
        Some(c) if is_snapshot_visible(&snap) => c,
        _ => {
            ws.motion.stop_timer(hwnd);
            ws.motion.reset_on_hide();
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            if ws.last_visible {
                ws.motion.schedule_trim_timer(hwnd);
            }
            ws.last_visible = false;
            ws.last_rendered = None;
            return;
        }
    };

    ws.motion.cancel_trim_timer(hwnd);

    let now = Instant::now();
    let elapsed_ms = ws
        .motion
        .last_update_at
        .map(|prev| now.saturating_duration_since(prev).as_millis() as u64)
        .unwrap_or(u64::MAX);
    ws.motion.last_update_at = Some(now);

    let is_game_mode = snap.mode == InputMode::GamePassThrough;
    let was_hidden = !ws.last_visible;
    if was_hidden {
        if is_game_mode {
            ws.motion.entrance_start = None;
            ws.motion.entrance_progress = 1.0;
        } else {
            ws.motion.entrance_start = Some(now);
            ws.motion.entrance_progress = 0.0;
        }
    }
    ws.motion.caret_x.omega = caret_omega_for_smoothness(snap.caret_smoothness);

    if ws.motion.last_game_mode != Some(is_game_mode) {
        try_apply_dwm_polarity(hwnd, is_game_mode);
        ws.motion.last_game_mode = Some(is_game_mode);
    }

    let dpi = dpi_u32 as f32;
    ws.resources.dpi = dpi;
    let scale = dpi / 96.0;

    // Measure desired DIP width from preedit + candidate items.
    let preedit_w = ws
        .resources
        .create_layout(&comp.preedit, &ws.resources.preedit_format, 600.0)
        .map(|(_, m)| m.widthIncludingTrailingWhitespace)
        .unwrap_or(60.0);

    let mut row_w = 0.0f32;
    let mut cursor_x = PAD_X;
    let mut selected_pill: Option<(f32, f32)> = None;
    let selected = comp.selected as usize;

    for (i, item) in comp.candidates.iter().enumerate() {
        let idx_str = format!("{}.", i + 1);
        let idx_w = ws
            .resources
            .create_layout(&idx_str, &ws.resources.index_format, 40.0)
            .map(|(_, m)| m.widthIncludingTrailingWhitespace)
            .unwrap_or(14.0);
        let txt_w = ws
            .resources
            .create_layout(&item.text, &ws.resources.cand_format, 240.0)
            .map(|(_, m)| m.widthIncludingTrailingWhitespace)
            .unwrap_or(28.0);
        let item_w = ITEM_PAD_X * 2.0 + idx_w + 3.0 + txt_w;
        if i == selected {
            selected_pill = Some((cursor_x, item_w));
        }
        cursor_x += item_w + CANDIDATE_GAP;
        row_w += item_w;
        if i + 1 < comp.candidates.len() {
            row_w += CANDIDATE_GAP;
        }
    }

    // Measure desired DIP width solely from preedit + top 1..7 candidates so
    // the dedicated bottom AuxSlot row never widens or shifts local candidates.
    let badge_reserve = if comp.total_candidates as usize > comp.candidates.len() {
        84.0
    } else {
        44.0
    };
    let dip_w = (PAD_X * 2.0 + (preedit_w + badge_reserve).max(row_w)).clamp(MIN_WIDTH, MAX_WIDTH);

    let fast_snap = should_snap_fast_typing(elapsed_ms) || is_game_mode || was_hidden;

    // 1. Guardian Pill Spring.
    if let Some((sel_x, sel_w)) = selected_pill {
        ws.motion.pill_x.set_target(sel_x);
        ws.motion.pill_w.set_target(sel_w);
        if is_game_mode || was_hidden || !ws.motion.pill_initialized || comp.page_index != ws.motion.last_page_index
        {
            ws.motion.pill_x.snap();
            ws.motion.pill_w.snap();
            ws.motion.pill_initialized = true;
        }
    } else {
        ws.motion.pill_initialized = false;
    }
    ws.motion.last_page_index = comp.page_index;

    // 2. Always-On Smooth Gliding Preedit Caret (never blinks, never fast-snaps while visible).
    let max_preedit_w = (dip_w - PAD_X * 2.0 - badge_reserve).max(12.0);
    let caret_target_x = measure_caret_x(
        &ws.resources,
        &comp.preedit,
        comp.caret_pos as usize,
        max_preedit_w,
    );
    ws.motion.caret_x.set_target(caret_target_x);
    if is_game_mode || was_hidden || !ws.motion.caret_initialized {
        ws.motion.caret_x.snap();
        ws.motion.caret_initialized = true;
    }
    if comp.preedit != ws.motion.last_preedit {
        ws.motion.last_preedit = comp.preedit.clone();
    }

    // 3. Auxiliary Slot Breath Reveal (strictly downward 140 ms ease-out cubic).
    let has_aux = snap.aux_slot.is_some();
    if has_aux && !ws.motion.aux_present {
        ws.motion.aux_present = true;
        ws.motion.aux_shimmer_start = now;
        if is_game_mode || !ws.last_visible {
            ws.motion.aux_progress = 1.0;
            ws.motion.aux_anim_start = None;
        } else {
            ws.motion.aux_anim_from = ws.motion.aux_progress;
            ws.motion.aux_anim_start = Some(now);
        }
    } else if !has_aux && ws.motion.aux_present {
        ws.motion.aux_present = false;
        ws.motion.aux_progress = 0.0;
        ws.motion.aux_anim_start = None;
        ws.motion.aux_anim_from = 0.0;
    }

    let dip_h = compute_window_dip_height_animated(!comp.candidates.is_empty(), ws.motion.aux_progress);
    let win_w = (dip_w * scale).ceil() as i32;
    let win_h = (dip_h * scale).ceil() as i32;
    ws.last_width_px = win_w.max(1) as u32;
    ws.last_height_px = win_h.max(1) as u32;
    ws.last_dip_w = dip_w;
    ws.last_dip_h = dip_h;

    // 4. Caret-Follow Glide (same-line small steps glide; wrap/window change/first show snap).
    let (target_x, target_y) = compute_clamped_position(snap.caret, win_w, win_h);
    ws.motion.win_x.set_target(target_x as f32);
    ws.motion.win_y.set_target(target_y as f32);
    let glide_eligible = ws
        .motion
        .last_target_pos
        .is_some_and(|(px, py)| should_glide_caret(px, py, target_x, target_y));
    if fast_snap || !ws.motion.win_pos_initialized || !glide_eligible {
        ws.motion.win_x.snap();
        ws.motion.win_y.snap();
        ws.motion.win_pos_initialized = true;
    }
    ws.motion.last_target_pos = Some((target_x, target_y));

    let cur_x = ws.motion.win_x.value.round() as i32;
    let cur_y = ws.motion.win_y.value.round() as i32;
    ws.last_pos_x = cur_x;
    ws.last_pos_y = cur_y;

    unsafe {
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            cur_x,
            cur_y,
            win_w,
            win_h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    let painted = paint_window(hwnd, ws, &snap, comp, dip_w, dip_h);
    ws.last_visible = true;
    ws.last_rendered = if painted { Some(render_key) } else { None };
    sync_anim_timer(hwnd, ws, &snap);
}

fn tick_animation(hwnd: HWND, ws: &mut WindowState) {
    if !ws.last_visible {
        ws.motion.stop_timer(hwnd);
        return;
    }

    let snap = match ws.snapshot.lock() {
        Ok(g) => g.clone(),
        Err(_) => {
            ws.motion.stop_timer(hwnd);
            return;
        }
    };

    let comp = match snap.composition.as_ref() {
        Some(c) if is_snapshot_visible(&snap) => c,
        _ => {
            ws.motion.stop_timer(hwnd);
            ws.motion.reset_on_hide();
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            ws.last_visible = false;
            ws.last_rendered = None;
            return;
        }
    };

    let now = Instant::now();
    let dt = ws
        .motion
        .last_tick_at
        .map(|prev| now.saturating_duration_since(prev).as_secs_f32())
        .unwrap_or(0.016)
        .clamp(0.001, 0.05);
    ws.motion.last_tick_at = Some(now);

    ws.motion.pill_x.step(dt);
    ws.motion.pill_w.step(dt);
    ws.motion.caret_x.step(dt);
    ws.motion.win_x.step(dt);
    ws.motion.win_y.step(dt);
    ws.motion.snap_if_settled();

    if let Some(ent_start) = ws.motion.entrance_start {
        let elapsed_ms = now.saturating_duration_since(ent_start).as_secs_f32() * 1000.0;
        let t = (elapsed_ms / ENTRANCE_DURATION_MS).clamp(0.0, 1.0);
        ws.motion.entrance_progress = ease_out_cubic(t);
        if t >= 1.0 {
            ws.motion.entrance_progress = 1.0;
            ws.motion.entrance_start = None;
        }
    }

    if let Some(anim_start) = ws.motion.aux_anim_start {
        let elapsed_ms = now.saturating_duration_since(anim_start).as_secs_f32() * 1000.0;
        let t = (elapsed_ms / AUX_REVEAL_DURATION_MS).clamp(0.0, 1.0);
        let eased = ease_out_cubic(t);
        ws.motion.aux_progress = ws.motion.aux_anim_from + (1.0 - ws.motion.aux_anim_from) * eased;
        if t >= 1.0 {
            ws.motion.aux_progress = 1.0;
            ws.motion.aux_anim_start = None;
        }
    }

    let scale = (ws.resources.dpi / 96.0).max(0.5);
    let dip_w = ws.last_dip_w.max(MIN_WIDTH);
    let dip_h =
        compute_window_dip_height_animated(!comp.candidates.is_empty(), ws.motion.aux_progress);
    let win_w = ws.last_width_px.max(1) as i32;
    let win_h = (dip_h * scale).ceil().max(1.0) as i32;
    let cur_x = ws.motion.win_x.value.round() as i32;
    let cur_y = ws.motion.win_y.value.round() as i32;

    if cur_x != ws.last_pos_x
        || cur_y != ws.last_pos_y
        || (win_h as u32) != ws.last_height_px
    {
        ws.last_pos_x = cur_x;
        ws.last_pos_y = cur_y;
        ws.last_height_px = win_h as u32;
        ws.last_dip_h = dip_h;
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                cur_x,
                cur_y,
                win_w,
                win_h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }

    paint_window(hwnd, ws, &snap, comp, dip_w, dip_h);
    sync_anim_timer(hwnd, ws, &snap);
}

fn compute_clamped_position(caret: CaretRect, win_w: i32, win_h: i32) -> (i32, i32) {
    let caret_missing =
        caret.left == 0 && caret.top == 0 && caret.right == 0 && caret.bottom == 0;
    let anchor = if caret_missing {
        POINT { x: 0, y: 0 }
    } else {
        POINT {
            x: caret.left,
            y: caret.bottom,
        }
    };

    let monitor = unsafe { MonitorFromPoint(anchor, MONITOR_DEFAULTTOPRIMARY) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let ok = unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() };
    let work = if ok {
        info.rcWork
    } else {
        windows::Win32::Foundation::RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        }
    };

    let (mut x, mut y) = if caret_missing {
        let cx = work.left + ((work.right - work.left) - win_w) / 2;
        let cy = work.bottom - win_h - 96;
        (cx, cy)
    } else {
        let base_y = if caret.bottom > caret.top {
            caret.bottom + CARET_OFFSET_Y
        } else {
            caret.top + 28
        };
        (caret.left, base_y)
    };

    // Flip above caret if below would overflow the monitor work area.
    if !caret_missing && y + win_h > work.bottom - MONITOR_MARGIN {
        let above = caret.top - win_h - CARET_OFFSET_Y;
        if above >= work.top + MONITOR_MARGIN {
            y = above;
        }
    }

    let max_x = (work.right - win_w - MONITOR_MARGIN).max(work.left + MONITOR_MARGIN);
    let max_y = (work.bottom - win_h - MONITOR_MARGIN).max(work.top + MONITOR_MARGIN);
    x = x.clamp(work.left + MONITOR_MARGIN, max_x);
    y = y.clamp(work.top + MONITOR_MARGIN, max_y);
    (x, y)
}

fn paint_window(
    hwnd: HWND,
    ws: &mut WindowState,
    snap: &UiSnapshot,
    comp: &CompositionState,
    dip_w: f32,
    dip_h: f32,
) -> bool {
    let rt = match ws
        .resources
        .ensure_target(hwnd, ws.last_width_px, ws.last_height_px)
    {
        Ok(rt) => rt,
        Err(_) => return false,
    };

    let is_game_mode = snap.mode == InputMode::GamePassThrough;
    let pal = palette_for(snap.theme);
    let entrance = if is_game_mode {
        1.0
    } else {
        ws.motion.entrance_progress.clamp(0.0, 1.0)
    };
    let content_alpha = 0.48 + 0.52 * entrance;
    let float_y = if is_game_mode {
        0.0
    } else {
        (1.0 - entrance) * 3.5
    };

    let scale_alpha = |c: D2D1_COLOR_F, factor: f32| D2D1_COLOR_F {
        a: (c.a * factor).clamp(0.0, 1.0),
        ..c
    };

    let bg_color = if is_game_mode { pal.game_bg } else { pal.bg };
    let border_color = if is_game_mode {
        pal.game_border
    } else {
        scale_alpha(pal.border, content_alpha)
    };
    let hi_color = if is_game_mode {
        pal.game_pill_bg
    } else {
        scale_alpha(pal.pill_bg, content_alpha)
    };
    let pill_border_color = if is_game_mode {
        pal.game_border
    } else {
        scale_alpha(pal.pill_border, content_alpha)
    };
    let accent_bar_color = if is_game_mode {
        pal.game_border
    } else {
        scale_alpha(pal.pill_accent_bar, content_alpha)
    };
    // Always-on glowing blade caret (alpha strictly 1.0 when settled, zero blinking).
    let caret_color = scale_alpha(pal.caret, content_alpha);
    let caret_core_color = scale_alpha(pal.caret_core, content_alpha);
    let caret_halo_color = scale_alpha(pal.caret_halo, content_alpha);

    let aux_alpha = (ws.motion.aux_progress * content_alpha).clamp(0.0, 1.0);
    let aux_txt_color = scale_alpha(pal.aux_text, aux_alpha);
    let aux_lbl_color = scale_alpha(pal.aux_label, aux_alpha);
    let aux_loading_lbl_color = scale_alpha(pal.index, aux_alpha);

    let make_brush = |c: D2D1_COLOR_F| -> Option<ID2D1SolidColorBrush> {
        unsafe { rt.CreateSolidColorBrush(&c, None).ok() }
    };

    let (
        Some(bg_brush),
        Some(border_brush),
        Some(glow_brush),
        Some(filigree_brush),
        Some(div_brush),
        Some(pre_brush),
        Some(caret_brush),
        Some(caret_core_brush),
        Some(caret_halo_brush),
        Some(mode_bg_brush),
        Some(mode_fg_brush),
        Some(mode_rim_brush),
        Some(idx_brush),
        Some(idx_sel_brush),
        Some(txt_brush),
        Some(txt_sel_brush),
        Some(hi_brush),
        Some(pill_border_brush),
        Some(pill_top_rim_brush),
        Some(accent_bar_brush),
        Some(aux_txt_brush),
        Some(aux_lbl_brush),
        Some(aux_loading_lbl_brush),
        Some(aux_shimmer_brush),
    ) = (
        make_brush(bg_color),
        make_brush(border_color),
        make_brush(scale_alpha(pal.inner_glow, content_alpha)),
        make_brush(scale_alpha(pal.filigree, content_alpha)),
        make_brush(scale_alpha(pal.divider, content_alpha)),
        make_brush(scale_alpha(pal.preedit, content_alpha)),
        make_brush(caret_color),
        make_brush(caret_core_color),
        make_brush(caret_halo_color),
        make_brush(scale_alpha(
            match snap.mode {
                InputMode::English => pal.mode_en_bg,
                _ => pal.mode_zh_bg,
            },
            content_alpha,
        )),
        make_brush(scale_alpha(
            match snap.mode {
                InputMode::English => pal.mode_en_fg,
                _ => pal.mode_zh_fg,
            },
            content_alpha,
        )),
        make_brush(scale_alpha(pal.filigree, content_alpha * 0.58)),
        make_brush(scale_alpha(pal.index, content_alpha)),
        make_brush(scale_alpha(pal.index_sel, content_alpha)),
        make_brush(scale_alpha(pal.text, content_alpha)),
        make_brush(scale_alpha(pal.text_sel, content_alpha)),
        make_brush(hi_color),
        make_brush(pill_border_color),
        make_brush(scale_alpha(pal.pill_top_rim, content_alpha)),
        make_brush(accent_bar_color),
        make_brush(aux_txt_color),
        make_brush(aux_lbl_color),
        make_brush(aux_loading_lbl_color),
        make_brush(scale_alpha(pal.aux_shimmer, content_alpha)),
    ) else {
        return false;
    };

    let radius = if is_game_mode {
        GAME_CORNER_RADIUS
    } else {
        CORNER_RADIUS
    };
    let border_stroke = if is_game_mode { 1.5 } else { 1.0 };

    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&bg_color));

        let outer_rect = D2D_RECT_F {
            left: 0.5,
            top: 0.5,
            right: dip_w - 0.5,
            bottom: dip_h - 0.5,
        };
        let outer = D2D1_ROUNDED_RECT {
            rect: outer_rect,
            radiusX: radius,
            radiusY: radius,
        };
        if is_game_mode {
            rt.FillRoundedRectangle(&outer, &bg_brush);
        } else if let Some(bg_grad) = make_linear_grad_v(&rt, 0.0, dip_h, pal.bg_top, pal.bg_bot) {
            rt.FillRoundedRectangle(&outer, &bg_grad);
        } else {
            rt.FillRoundedRectangle(&outer, &bg_brush);
        }

        if !is_game_mode {
            let inner_glow = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: 1.5,
                    top: 1.5,
                    right: dip_w - 1.5,
                    bottom: dip_h - 1.5,
                },
                radiusX: (radius - 1.0).max(2.0),
                radiusY: (radius - 1.0).max(2.0),
            };
            rt.DrawRoundedRectangle(&inner_glow, &glow_brush, 0.9, None);

            // Top Crown Light Crest (3-stop gradient bar)
            if let Some(crown_grad) = make_linear_grad_h3(
                &rt,
                dip_w * 0.16,
                dip_w * 0.84,
                1.2,
                pal.crest_edge,
                scale_alpha(pal.crest_mid, content_alpha),
            ) {
                rt.DrawLine(
                    D2D_POINT_2F { x: dip_w * 0.16, y: 1.2 },
                    D2D_POINT_2F { x: dip_w * 0.84, y: 1.2 },
                    &crown_grad,
                    2.0,
                    None,
                );
            }

            // Four subtle corner filigree L-ticks
            draw_corner_ticks(&rt, outer_rect, 5.5, 4.5, &filigree_brush, 1.0);
        }
        rt.DrawRoundedRectangle(&outer, &border_brush, border_stroke, None);

        // Preedit line + always-on dual-layer smooth glowing blade caret.
        let badge_reserve = if comp.total_candidates as usize > comp.candidates.len() {
            94.0
        } else {
            54.0
        };
        let max_preedit_w = (dip_w - PAD_X * 2.0 - badge_reserve).max(12.0);
        if let Some((layout, _)) =
            ws.resources
                .create_layout(&comp.preedit, &ws.resources.preedit_format, max_preedit_w)
        {
            rt.DrawTextLayout(
                D2D_POINT_2F {
                    x: PAD_X,
                    y: PAD_Y + float_y,
                },
                &layout,
                &pre_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }

        if !comp.preedit.is_empty() {
            let cx = ws
                .motion
                .caret_x
                .value
                .clamp(PAD_X, dip_w - PAD_X - badge_reserve + 8.0);
            let cy_top = PAD_Y + float_y + 2.5;
            // Outer halo
            let halo_rect = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - 1.5,
                    top: cy_top - 1.0,
                    right: cx + CARET_BAR_WIDTH + 1.5,
                    bottom: cy_top + CARET_BAR_HEIGHT + 1.0,
                },
                radiusX: 2.5,
                radiusY: 2.5,
            };
            rt.FillRoundedRectangle(&halo_rect, &caret_halo_brush);
            // Main blade
            let caret_rect = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx,
                    top: cy_top,
                    right: cx + CARET_BAR_WIDTH + 0.2,
                    bottom: cy_top + CARET_BAR_HEIGHT,
                },
                radiusX: 1.0,
                radiusY: 1.0,
            };
            rt.FillRoundedRectangle(&caret_rect, &caret_brush);
            // Luminous inner hot core (non-game mode)
            if !is_game_mode {
                let core_rect = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx + 0.6,
                        top: cy_top + 1.2,
                        right: cx + 1.6,
                        bottom: cy_top + CARET_BAR_HEIGHT - 1.2,
                    },
                    radiusX: 0.5,
                    radiusY: 0.5,
                };
                rt.FillRoundedRectangle(&core_rect, &caret_core_brush);
            }
        }

        // Relic Mode Badge on top-right (`◇ 中` / `◇ EN` or flat `G` in game mode)
        let mode_label = match snap.mode {
            InputMode::Chinese => "中",
            InputMode::English => "EN",
            InputMode::GamePassThrough => "G",
        };
        let badge_w = if is_game_mode { 24.0 } else { 34.0 };
        let badge_h = 17.0;
        let badge_x = dip_w - PAD_X - badge_w;
        let badge_y = PAD_Y + float_y + 2.0;
        let badge_rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: badge_x,
                top: badge_y,
                right: badge_x + badge_w,
                bottom: badge_y + badge_h,
            },
            radiusX: 5.0,
            radiusY: 5.0,
        };
        rt.FillRoundedRectangle(&badge_rr, &mode_bg_brush);
        if !is_game_mode {
            rt.DrawRoundedRectangle(&badge_rr, &mode_rim_brush, 0.85, None);
            fill_diamond(
                &ws.resources.d2d_factory,
                &rt,
                badge_x + 8.5,
                badge_y + badge_h * 0.5,
                3.0,
                3.4,
                &mode_fg_brush,
            );
        }
        if let Some((layout, metrics)) =
            ws.resources
                .create_layout(mode_label, &ws.resources.mode_format, 24.0)
        {
            let mx = if is_game_mode {
                badge_x + (badge_w - metrics.widthIncludingTrailingWhitespace) * 0.5
            } else {
                badge_x + 14.0 + ((badge_w - 17.0) - metrics.widthIncludingTrailingWhitespace) * 0.5
            };
            let my = badge_y + (badge_h - metrics.height) * 0.5 - 0.5;
            rt.DrawTextLayout(
                D2D_POINT_2F { x: mx, y: my },
                &layout,
                &mode_fg_brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }

        let total = comp.total_candidates as usize;
        let page_sz = comp.candidates.len().max(1);
        if total > page_sz {
            let pages = total.div_ceil(7.max(page_sz));
            let page_text = format!("{}/{}", comp.page_index as usize + 1, pages.max(comp.page_index as usize + 1));
            if let Some((layout, metrics)) =
                ws.resources
                    .create_layout(&page_text, &ws.resources.mode_format, 48.0)
            {
                let px = badge_x - 8.0 - metrics.widthIncludingTrailingWhitespace;
                rt.DrawTextLayout(
                    D2D_POINT_2F {
                        x: px,
                        y: PAD_Y + float_y + 3.0,
                    },
                    &layout,
                    &idx_brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
        }

        // Center-bright star divider + candidates (top 1..7 row coordinates stay locked).
        if !comp.candidates.is_empty() {
            let div_y = PAD_Y + PREEDIT_HEIGHT + 2.0;
            if !is_game_mode {
                if let Some(div_grad) = make_linear_grad_h3(
                    &rt,
                    PAD_X,
                    dip_w - PAD_X,
                    div_y,
                    pal.crest_edge,
                    scale_alpha(pal.crest_mid, content_alpha * 0.65),
                ) {
                    rt.DrawLine(
                        D2D_POINT_2F { x: PAD_X, y: div_y },
                        D2D_POINT_2F { x: dip_w - PAD_X, y: div_y },
                        &div_grad,
                        1.0,
                        None,
                    );
                }
                fill_diamond(
                    &ws.resources.d2d_factory,
                    &rt,
                    dip_w * 0.5,
                    div_y,
                    3.0,
                    2.6,
                    &filigree_brush,
                );
            } else {
                rt.DrawLine(
                    D2D_POINT_2F { x: PAD_X, y: div_y },
                    D2D_POINT_2F {
                        x: dip_w - PAD_X,
                        y: div_y,
                    },
                    &div_brush,
                    1.0,
                    None,
                );
            }

            let row_top = PAD_Y + PREEDIT_HEIGHT + DIVIDER_GAP + float_y * 0.5;
            let selected = comp.selected as usize;

            // Sacred Relic Pill Spring: gradient selection capsule + specular top rim + diamond accent notch.
            if ws.motion.pill_initialized && ws.motion.pill_w.value > 1.0 {
                let pill_left = ws.motion.pill_x.value;
                let pill_right = pill_left + ws.motion.pill_w.value;
                let pill_top = row_top + ITEM_PAD_Y - 1.0;
                let pill_bottom = row_top + CANDIDATE_ROW_HEIGHT - ITEM_PAD_Y + 1.0;
                let pill = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: pill_left,
                        top: pill_top,
                        right: pill_right,
                        bottom: pill_bottom,
                    },
                    radiusX: ITEM_RADIUS,
                    radiusY: ITEM_RADIUS,
                };
                if !is_game_mode {
                    if let Some(p_grad) = make_linear_grad_v(
                        &rt,
                        pill_top,
                        pill_bottom,
                        scale_alpha(pal.pill_bg_top, content_alpha),
                        scale_alpha(pal.pill_bg_bot, content_alpha),
                    ) {
                        rt.FillRoundedRectangle(&pill, &p_grad);
                    } else {
                        rt.FillRoundedRectangle(&pill, &hi_brush);
                    }
                    rt.DrawRoundedRectangle(&pill, &pill_border_brush, 1.0, None);
                    // Specular top highlight rim
                    if pill_right - pill_left > 14.0 {
                        rt.DrawLine(
                            D2D_POINT_2F { x: pill_left + 7.0, y: pill_top + 0.8 },
                            D2D_POINT_2F { x: pill_right - 7.0, y: pill_top + 0.8 },
                            &pill_top_rim_brush,
                            0.9,
                            None,
                        );
                    }
                } else {
                    rt.FillRoundedRectangle(&pill, &hi_brush);
                    rt.DrawRoundedRectangle(&pill, &pill_border_brush, 1.0, None);
                }

                let bar = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: pill_left + 1.5,
                        top: pill_top + 5.0,
                        right: pill_left + 4.5,
                        bottom: pill_bottom - 5.0,
                    },
                    radiusX: 1.5,
                    radiusY: 1.5,
                };
                rt.FillRoundedRectangle(&bar, &accent_bar_brush);
                if !is_game_mode {
                    fill_diamond(
                        &ws.resources.d2d_factory,
                        &rt,
                        pill_left + 3.0,
                        (pill_top + pill_bottom) * 0.5,
                        2.8,
                        2.8,
                        &caret_core_brush,
                    );
                }
            }

            let mut cursor_x = PAD_X;
            for (i, item) in comp.candidates.iter().enumerate() {
                let is_sel = i == selected;
                let idx_str = format!("{}.", i + 1);
                let idx_layout = ws
                    .resources
                    .create_layout(&idx_str, &ws.resources.index_format, 32.0);
                let cand_layout = ws
                    .resources
                    .create_layout(&item.text, &ws.resources.cand_format, 240.0);

                let idx_w = idx_layout
                    .as_ref()
                    .map(|(_, m)| m.widthIncludingTrailingWhitespace)
                    .unwrap_or(14.0);
                let cand_w = cand_layout
                    .as_ref()
                    .map(|(_, m)| m.widthIncludingTrailingWhitespace)
                    .unwrap_or(28.0);
                let item_w = ITEM_PAD_X * 2.0 + idx_w + 3.0 + cand_w;

                if let Some((l, _)) = idx_layout {
                    rt.DrawTextLayout(
                        D2D_POINT_2F {
                            x: cursor_x + ITEM_PAD_X,
                            y: row_top + 7.0,
                        },
                        &l,
                        if is_sel { &idx_sel_brush } else { &idx_brush },
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }

                if let Some((l, _)) = cand_layout {
                    rt.DrawTextLayout(
                        D2D_POINT_2F {
                            x: cursor_x + ITEM_PAD_X + idx_w + 3.0,
                            y: row_top + 5.0,
                        },
                        &l,
                        if is_sel { &txt_sel_brush } else { &txt_brush },
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }

                cursor_x += item_w + CANDIDATE_GAP;
            }
        }

        // Dedicated bottom AuxSlot row (strictly vertical downward breath reveal).
        if let Some(ref aux) = snap.aux_slot {
            if aux_alpha > 0.01 {
                let base_bottom =
                    compute_window_dip_height(!comp.candidates.is_empty(), false) - PAD_Y;
                let clip_rect = D2D_RECT_F {
                    left: 0.0,
                    top: base_bottom,
                    right: dip_w,
                    bottom: dip_h,
                };
                rt.PushAxisAlignedClip(&clip_rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

                let aux_div_y = base_bottom + 2.0;
                if !is_game_mode {
                    if let Some(aux_grad) = make_linear_grad_h3(
                        &rt,
                        PAD_X,
                        dip_w - PAD_X,
                        aux_div_y,
                        pal.crest_edge,
                        scale_alpha(pal.crest_mid, aux_alpha * 0.55),
                    ) {
                        rt.DrawLine(
                            D2D_POINT_2F { x: PAD_X, y: aux_div_y },
                            D2D_POINT_2F { x: dip_w - PAD_X, y: aux_div_y },
                            &aux_grad,
                            1.0,
                            None,
                        );
                    }
                    fill_diamond(
                        &ws.resources.d2d_factory,
                        &rt,
                        dip_w * 0.5,
                        aux_div_y,
                        2.5,
                        2.2,
                        &filigree_brush,
                    );
                } else {
                    rt.DrawLine(
                        D2D_POINT_2F {
                            x: PAD_X,
                            y: aux_div_y,
                        },
                        D2D_POINT_2F {
                            x: dip_w - PAD_X,
                            y: aux_div_y,
                        },
                        &div_brush,
                        1.0,
                        None,
                    );
                }

                // 2 px scanning shimmer micro-light while loading.
                if aux.loading {
                    let track_w = (dip_w - PAD_X * 2.0).max(8.0);
                    if is_game_mode {
                        rt.DrawLine(
                            D2D_POINT_2F {
                                x: PAD_X,
                                y: aux_div_y,
                            },
                            D2D_POINT_2F {
                                x: dip_w - PAD_X,
                                y: aux_div_y,
                            },
                            &aux_shimmer_brush,
                            2.0,
                            None,
                        );
                    } else {
                        let phase = shimmer_phase(
                            ws.motion.aux_shimmer_start.elapsed().as_secs_f32(),
                        );
                        let seg_w = (track_w * 0.28).clamp(28.0, 96.0).min(track_w);
                        let raw_left = PAD_X - seg_w + phase * (track_w + seg_w);
                        let left = raw_left.max(PAD_X);
                        let right = (raw_left + seg_w).min(dip_w - PAD_X);
                        if right > left + 1.0 {
                            let shimmer_rect = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left,
                                    top: aux_div_y - 1.0,
                                    right,
                                    bottom: aux_div_y + 1.0,
                                },
                                radiusX: 1.0,
                                radiusY: 1.0,
                            };
                            rt.FillRoundedRectangle(&shimmer_rect, &aux_shimmer_brush);
                        }
                    }
                }

                let aux_row_top = base_bottom + AUX_DIVIDER_GAP;
                let label_layout = ws.resources.create_layout(
                    &aux.label,
                    &ws.resources.aux_label_format,
                    96.0,
                );
                let label_w = label_layout
                    .as_ref()
                    .map(|(_, m)| m.widthIncludingTrailingWhitespace)
                    .unwrap_or(42.0);
                if let Some((l, _)) = label_layout {
                    rt.DrawTextLayout(
                        D2D_POINT_2F {
                            x: PAD_X,
                            y: aux_row_top + 4.0,
                        },
                        &l,
                        if aux.loading {
                            &aux_loading_lbl_brush
                        } else {
                            &aux_lbl_brush
                        },
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                }

                let text_x = PAD_X + label_w + AUX_LABEL_GAP;
                let avail_w = (dip_w - PAD_X - text_x).max(16.0);
                // Flatten newlines and clamp extreme input length before layout creation.
                let single_line: String = aux
                    .text
                    .chars()
                    .map(|c| if c == '\n' || c == '\r' || c == '\t' { ' ' } else { c })
                    .take(160)
                    .collect();
                if let Some((l, _)) = ws.resources.create_layout(
                    &single_line,
                    &ws.resources.aux_text_format,
                    avail_w,
                ) {
                    rt.DrawTextLayout(
                        D2D_POINT_2F {
                            x: text_x,
                            y: aux_row_top + 3.0,
                        },
                        &l,
                        if aux.loading {
                            &aux_loading_lbl_brush
                        } else {
                            &aux_txt_brush
                        },
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                }

                rt.PopAxisAlignedClip();
            }
        }

        if rt.EndDraw(None, None).is_err() {
            // Recreate render target on device lost during next update.
            ws.resources.render_target = None;
            false
        } else {
            true
        }
    }
}

unsafe extern "system" fn wnd_proc(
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
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_APP_UPDATE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowState;
            if !ptr.is_null() {
                measure_and_position(hwnd, &mut *ptr);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowState;
            if wparam.0 == TIMER_ANIM {
                if !ptr.is_null() {
                    tick_animation(hwnd, &mut *ptr);
                } else {
                    let _ = KillTimer(hwnd, TIMER_ANIM);
                }
            } else if wparam.0 == TIMER_TRIM_MEM {
                let _ = KillTimer(hwnd, TIMER_TRIM_MEM);
                if !ptr.is_null() {
                    (*ptr).motion.trim_timer_active = false;
                    if !(*ptr).last_visible {
                        let _ = SetProcessWorkingSetSizeEx(
                            GetCurrentProcess(),
                            usize::MAX,
                            usize::MAX,
                            SETPROCESSWORKINGSETSIZEEX_FLAGS(0),
                        );
                    }
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowState;
            if !ptr.is_null() {
                let ws = &mut *ptr;
                let snap_opt = ws.snapshot.lock().ok().map(|g| g.clone());
                if let Some(snap) = snap_opt {
                    if let Some(comp) = &snap.composition {
                        let scale = (ws.resources.dpi / 96.0).max(0.5);
                        let dip_w = (ws.last_width_px as f32) / scale;
                        let dip_h = (ws.last_height_px as f32) / scale;
                        paint_window(hwnd, ws, &snap, comp, dip_w, dip_h);
                    }
                }
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_APP_QUIT => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowState;
            if !ptr.is_null() {
                (*ptr).motion.stop_timer(hwnd);
                (*ptr).motion.cancel_trim_timer(hwnd);
            } else {
                let _ = KillTimer(hwnd, TIMER_ANIM);
                let _ = KillTimer(hwnd, TIMER_TRIM_MEM);
            }
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowState;
            if !ptr.is_null() {
                (*ptr).motion.stop_timer(hwnd);
                (*ptr).motion.cancel_trim_timer(hwnd);
            } else {
                let _ = KillTimer(hwnd, TIMER_ANIM);
                let _ = KillTimer(hwnd, TIMER_TRIM_MEM);
            }
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn try_apply_dwm_polarity(hwnd: HWND, is_game_mode: bool) {
    // Gracefully ignored on Windows 10 where Win11 DWM backdrop/corner attributes are unsupported.
    let corner: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
    let dark: i32 = 1;
    let backdrop: DWM_SYSTEMBACKDROP_TYPE = if is_game_mode {
        DWMSBT_NONE
    } else {
        DWMSBT_TRANSIENTWINDOW
    };
    unsafe {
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
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop as *const _ as *const c_void,
            size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
        );
    }
}

fn run_ui_thread(snapshot: Arc<Mutex<UiSnapshot>>, ready_tx: mpsc::SyncSender<Result<isize, String>>) {
    let hinstance = match unsafe { GetModuleHandleW(None) } {
        Ok(h) => h,
        Err(e) => {
            let _ = ready_tx.send(Err(format!("GetModuleHandleW failed: {e}")));
            return;
        }
    };

    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance.into(),
        lpszClassName: CLASS_NAME,
        ..Default::default()
    };

    unsafe {
        let _ = RegisterClassExW(&wc);
    }

    // Create the popup window with strict no-activate + click-through flags so
    // games/apps keep focus and transparent margins never block pointer clicks.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT,
            CLASS_NAME,
            w!("Daimon Candidate"),
            WS_POPUP,
            0,
            0,
            240,
            64,
            HWND::default(),
            None,
            hinstance,
            None,
        )
    };
    let hwnd = match hwnd {
        Ok(h) => h,
        Err(e) => {
            let _ = ready_tx.send(Err(format!("CreateWindowExW failed: {e}")));
            return;
        }
    };

    try_apply_dwm_polarity(hwnd, false);

    let resources = match WindowResources::new(hwnd) {
        Ok(r) => r,
        Err(e) => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            let _ = ready_tx.send(Err(e));
            return;
        }
    };

    let mut ws = Box::new(WindowState {
        snapshot,
        resources,
        motion: MotionState::new(),
        last_pos_x: 0,
        last_pos_y: 0,
        last_width_px: 240,
        last_height_px: 64,
        last_dip_w: 240.0,
        last_dip_h: 64.0,
        last_visible: false,
        last_rendered: None,
    });
    ws.motion.last_game_mode = Some(false);
    unsafe {
        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            (&mut *ws as *mut WindowState) as isize,
        );
    }

    let _ = ready_tx.send(Ok(hwnd.0 as isize));

    // Blocking GetMessageW loop ensures 0% CPU when idle.
    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    }
    drop(ws);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aux_provider::AuxKind;
    use daimon_ipc::protocol::CandidateItem;

    fn sample_snapshot(
        preedit: &str,
        selected: u16,
        x: i32,
        has_focus: bool,
        aux_slot: Option<AuxSlot>,
    ) -> UiSnapshot {
        UiSnapshot {
            composition: if preedit.is_empty() {
                None
            } else {
                Some(CompositionState {
                    preedit: preedit.to_owned(),
                    caret_pos: preedit.chars().count() as u16,
                    candidates: vec![
                        CandidateItem {
                            text: "你好".to_owned(),
                            comment: None,
                        },
                        CandidateItem {
                            text: "拟好".to_owned(),
                            comment: None,
                        },
                    ],
                    selected,
                    page_index: 0,
                    total_candidates: 2,
                })
            },
            caret: CaretRect {
                left: x,
                top: 100,
                right: x + 2,
                bottom: 120,
            },
            mode: InputMode::Chinese,
            uiless: false,
            has_focus,
            aux_slot,
            theme: DaimonTheme::CrimsonObsidian,
            caret_smoothness: 2,
        }
    }

    #[test]
    fn dirty_check_skips_identical_visible_and_hidden_frames() {
        let base = RenderSnapshotKey {
            snapshot: sample_snapshot("nihao", 0, 200, true, None),
            dpi_u32: 96,
        };
        // Identical visible snapshot skips present.
        assert!(should_skip_present(true, Some(&base), &base, true));
        // Missing render target forces present.
        assert!(!should_skip_present(true, Some(&base), &base, false));

        // Changing selection, caret coordinates, or DPI invalidates cache.
        let sel_changed = RenderSnapshotKey {
            snapshot: sample_snapshot("nihao", 1, 200, true, None),
            dpi_u32: 96,
        };
        assert!(!should_skip_present(true, Some(&base), &sel_changed, true));

        let pos_changed = RenderSnapshotKey {
            snapshot: sample_snapshot("nihao", 0, 240, true, None),
            dpi_u32: 96,
        };
        assert!(!should_skip_present(true, Some(&base), &pos_changed, true));

        let dpi_changed = RenderSnapshotKey {
            snapshot: sample_snapshot("nihao", 0, 200, true, None),
            dpi_u32: 144,
        };
        assert!(!should_skip_present(true, Some(&base), &dpi_changed, true));

        // Hidden -> hidden skips redundant ShowWindow(SW_HIDE).
        let hidden = RenderSnapshotKey {
            snapshot: sample_snapshot("", 0, 200, false, None),
            dpi_u32: 96,
        };
        assert!(should_skip_present(false, None, &hidden, true));
        // Visible -> hidden must NOT skip so the window hides.
        assert!(!should_skip_present(true, Some(&base), &hidden, true));
    }

    #[test]
    fn aux_slot_dirty_check_and_zero_extra_height_when_none() {
        let base = RenderSnapshotKey {
            snapshot: sample_snapshot("nihao", 0, 200, true, None),
            dpi_u32: 96,
        };
        let loading = RenderSnapshotKey {
            snapshot: sample_snapshot(
                "nihao",
                0,
                200,
                true,
                Some(AuxSlot::loading(AuxKind::Translation, "en")),
            ),
            dpi_u32: 96,
        };
        let ready = RenderSnapshotKey {
            snapshot: sample_snapshot(
                "nihao",
                0,
                200,
                true,
                Some(AuxSlot::ready(AuxKind::Translation, "Hello", "en")),
            ),
            dpi_u32: 96,
        };

        // Transition None -> loading -> ready must trigger repaint each time.
        assert!(!should_skip_present(true, Some(&base), &loading, true));
        assert!(!should_skip_present(true, Some(&loading), &ready, true));
        // Identical ready aux slot skips redundant repaint.
        assert!(should_skip_present(true, Some(&ready), &ready, true));

        // Height invariant: None adds zero height; Some expands strictly downward.
        let h_none = compute_window_dip_height(true, false);
        let h_some = compute_window_dip_height(true, true);
        assert_eq!(h_none, PAD_Y * 2.0 + PREEDIT_HEIGHT + DIVIDER_GAP + CANDIDATE_ROW_HEIGHT);
        assert_eq!(h_some, h_none + AUX_DIVIDER_GAP + AUX_ROW_HEIGHT);

        let h_mid = compute_window_dip_height_animated(true, 0.5);
        assert!((h_mid - (h_none + (AUX_DIVIDER_GAP + AUX_ROW_HEIGHT) * 0.5)).abs() < 1e-4);
    }

    #[test]
    fn animation_timer_gate_enforces_zero_idle_cpu_and_game_shield() {
        // Hidden window must never keep timer active.
        assert!(!needs_animation_timer(false, false, false, true, true, true));
        // Game Tactical Strip disables blur and animation timers to protect frame times.
        assert!(!needs_animation_timer(true, true, false, true, true, true));
        // Visible window runs timer while springs/entrance/aux/shimmer are active.
        assert!(needs_animation_timer(true, false, false, false, false, false));
        assert!(needs_animation_timer(true, false, true, true, false, false));
        assert!(needs_animation_timer(true, false, true, false, true, false));
        assert!(needs_animation_timer(true, false, true, false, false, true));
        // Settled window kills timer (always-on caret uses zero timer ticks!).
        assert!(!needs_animation_timer(true, false, true, false, false, false));
    }
}
