// SPDX-License-Identifier: Apache-2.0
//! Native Direct2D + DirectWrite Dual-Arc Awakening Splash for `daimon-sync`.
//!
//! Renders a centered `240x140` DIP borderless, no-activate, click-through
//! layered window (`WS_POPUP` + `WS_EX_NOACTIVATE | WS_EX_TOPMOST |
//! WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_LAYERED`) with PerMonitorV2
//! HiDPI scaling. Plays a ~1.2 s choreography (dual-arc emblem convergence,
//! light sweep + `DAIMON` wordmark reveal, smooth fade-out) and destroys itself
//! Retained splash configuration types and timing helpers.
//! The rendered opening splash window now plays in `daimon-settings` when
//! the user opens the settings dashboard.
#![allow(dead_code)]

use std::f32::consts::PI;
use std::ffi::c_void;
use std::mem::size_of;
use std::time::Instant;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN,
    D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
    ID2D1StrokeStyle, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_ROUND,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_FACTORY_OPTIONS,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_METRICS,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DWM_SYSTEMBACKDROP_TYPE, DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
    PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, KillTimer, PostQuitMessage, RegisterClassExW, SetLayeredWindowAttributes,
    SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, CREATESTRUCTW,
    GWLP_USERDATA, HWND_TOPMOST, LWA_ALPHA, MA_NOACTIVATE, MSG, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SW_SHOWNOACTIVATE, WM_DESTROY, WM_ERASEBKGND, WM_MOUSEACTIVATE, WM_NCCREATE, WM_PAINT,
    WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

const CLASS_NAME: PCWSTR = w!("DaimonImeAwakeningSplash");
const TIMER_SPLASH_ID: usize = 1;
const ANIM_TICK_MS: u32 = 16;

/// Splash dimensions in DIPs (96 DPI).
pub const SPLASH_WIDTH_DIP: f32 = 240.0;
pub const SPLASH_HEIGHT_DIP: f32 = 140.0;
const CORNER_RADIUS_DIP: f32 = 14.0;

/// Choreography phase boundaries in milliseconds.
pub const PHASE_ARC_END_MS: u64 = 450;
pub const PHASE_SWEEP_END_MS: u64 = 850;
pub const SPLASH_DURATION_MS: u64 = 1200;

const MAX_LAYER_ALPHA: f32 = 242.0;

/// User preference controlling when the Dual-Arc Awakening Splash is displayed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SplashMode {
    #[default]
    FirstLaunch,
    EveryBoot,
    Silent,
}

impl SplashMode {
    /// Parses a `config.toml` `splash_mode` value, falling back to `FirstLaunch`.
    pub fn from_config_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "every_boot" | "everyboot" | "always" => Self::EveryBoot,
            "silent" | "off" | "none" | "disabled" => Self::Silent,
            "first_launch" | "firstlaunch" => Self::FirstLaunch,
            _ => Self::FirstLaunch,
        }
    }

    /// Returns the canonical `config.toml` string representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FirstLaunch => "first_launch",
            Self::EveryBoot => "every_boot",
            Self::Silent => "silent",
        }
    }
}

/// Normalized animation channels for a single splash frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplashFrame {
    pub arc_progress: f32,
    pub sweep_progress: f32,
    pub opacity: f32,
}

/// Evaluates the Dual-Arc Awakening Splash choreography at `elapsed_ms`:
/// - `0..450 ms`: dual-arc emblem convergence (`arc_progress: 0 -> 1`)
/// - `450..850 ms`: light sweep + `DAIMON` wordmark reveal (`sweep_progress: 0 -> 1`)
/// - `850..1200 ms`: smooth fade-out (`opacity: 1 -> 0`)
pub fn splash_frame_state(elapsed_ms: u64) -> SplashFrame {
    if elapsed_ms >= SPLASH_DURATION_MS {
        return SplashFrame {
            arc_progress: 1.0,
            sweep_progress: 1.0,
            opacity: 0.0,
        };
    }

    if elapsed_ms < PHASE_ARC_END_MS {
        let arc_t = (elapsed_ms as f32) / (PHASE_ARC_END_MS as f32);
        let fade_in_t = ((elapsed_ms as f32) / 180.0).clamp(0.0, 1.0);
        SplashFrame {
            arc_progress: ease_out_cubic(arc_t),
            sweep_progress: 0.0,
            opacity: ease_out_cubic(fade_in_t),
        }
    } else if elapsed_ms < PHASE_SWEEP_END_MS {
        let sweep_t = ((elapsed_ms - PHASE_ARC_END_MS) as f32)
            / ((PHASE_SWEEP_END_MS - PHASE_ARC_END_MS) as f32);
        SplashFrame {
            arc_progress: 1.0,
            sweep_progress: ease_out_cubic(sweep_t),
            opacity: 1.0,
        }
    } else {
        let fade_out_t = ((elapsed_ms - PHASE_SWEEP_END_MS) as f32)
            / ((SPLASH_DURATION_MS - PHASE_SWEEP_END_MS) as f32);
        SplashFrame {
            arc_progress: 1.0,
            sweep_progress: 1.0,
            opacity: (1.0 - ease_out_cubic(fade_out_t)).clamp(0.0, 1.0),
        }
    }
}

/// Evaluates whether the splash should play given the configured mode, persisted
/// `splash_shown` state, and `--silent` CLI override.
pub fn should_play_splash(mode: SplashMode, already_shown: bool, silent_flag: bool) -> bool {
    if silent_flag {
        return false;
    }
    match mode {
        SplashMode::Silent => false,
        SplashMode::EveryBoot => true,
        SplashMode::FirstLaunch => !already_shown,
    }
}

fn ease_out_cubic(t: f32) -> f32 {
    let clamped = t.clamp(0.0, 1.0);
    1.0 - (1.0 - clamped).powi(3)
}

const fn color_rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (r as f32) / 255.0,
        g: (g as f32) / 255.0,
        b: (b as f32) / 255.0,
        a,
    }
}

const BG_COLOR: D2D1_COLOR_F = color_rgba(0x16, 0x18, 0x20, 1.0);
const BORDER_COLOR: D2D1_COLOR_F = color_rgba(0x46, 0x52, 0x6B, 0.92);
const ARC_PRIMARY_COLOR: D2D1_COLOR_F = color_rgba(0x78, 0xAE, 0xFF, 1.0);
const ARC_SECONDARY_COLOR: D2D1_COLOR_F = color_rgba(0xC9, 0xDA, 0xFC, 0.95);
const CORE_DOT_COLOR: D2D1_COLOR_F = color_rgba(0xA6, 0xC8, 0xFF, 1.0);
const WORDMARK_COLOR: D2D1_COLOR_F = color_rgba(0xEE, 0xF3, 0xFC, 1.0);
const SWEEP_COLOR: D2D1_COLOR_F = color_rgba(0xB8, 0xD6, 0xFF, 1.0);

fn compute_centered_position(work_area: RECT, win_w: i32, win_h: i32) -> (i32, i32) {
    let x = work_area.left + ((work_area.right - work_area.left) - win_w) / 2;
    let y = work_area.top + ((work_area.bottom - work_area.top) - win_h) / 2;
    (x, y)
}

fn primary_work_area() -> RECT {
    let monitor = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() } {
        info.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        }
    }
}

fn try_apply_dwm_chrome(hwnd: HWND) {
    let corner: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
    let dark: i32 = 1;
    let backdrop: DWM_SYSTEMBACKDROP_TYPE = DWMSBT_TRANSIENTWINDOW;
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

struct SplashResources {
    d2d_factory: ID2D1Factory,
    dwrite_factory: IDWriteFactory,
    wordmark_format: IDWriteTextFormat,
    round_stroke: Option<ID2D1StrokeStyle>,
    render_target: Option<ID2D1HwndRenderTarget>,
    dpi: f32,
}

impl SplashResources {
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

        let wordmark_format = unsafe {
            dwrite_factory
                .CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    13.5,
                    w!("en-us"),
                )
                .map_err(|e| format!("CreateTextFormat(wordmark) failed: {e}"))?
        };

        let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            ..Default::default()
        };
        let round_stroke = unsafe { d2d_factory.CreateStrokeStyle(&stroke_props, None).ok() };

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
            wordmark_format,
            round_stroke,
            render_target: None,
            dpi,
        })
    }

    fn ensure_target(
        &mut self,
        hwnd: HWND,
        width_px: u32,
        height_px: u32,
    ) -> Result<ID2D1HwndRenderTarget, ()> {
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

    fn create_layout(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        max_w: f32,
    ) -> Option<(IDWriteTextLayout, DWRITE_TEXT_METRICS)> {
        let wide: Vec<u16> = HSTRING::from(text).as_wide().to_vec();
        let layout = unsafe {
            self.dwrite_factory
                .CreateTextLayout(&wide, format, max_w, 32.0)
                .ok()?
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            layout.GetMetrics(&mut metrics).ok()?;
        }
        Some((layout, metrics))
    }

    fn draw_arc(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        cx: f32,
        cy: f32,
        radius: f32,
        start_rad: f32,
        end_rad: f32,
        stroke_width: f32,
    ) {
        let Ok(geo) = (unsafe { self.d2d_factory.CreatePathGeometry() }) else {
            return;
        };
        let Ok(sink) = (unsafe { geo.Open() }) else {
            return;
        };
        let start = D2D_POINT_2F {
            x: cx + radius * start_rad.cos(),
            y: cy + radius * start_rad.sin(),
        };
        let end = D2D_POINT_2F {
            x: cx + radius * end_rad.cos(),
            y: cy + radius * end_rad.sin(),
        };
        let seg = D2D1_ARC_SEGMENT {
            point: end,
            size: D2D_SIZE_F {
                width: radius,
                height: radius,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        };
        unsafe {
            sink.BeginFigure(start, D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddArc(&seg);
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            if sink.Close().is_ok() {
                if let Some(ref style) = self.round_stroke {
                    rt.DrawGeometry(&geo, brush, stroke_width, style);
                } else {
                    rt.DrawGeometry(&geo, brush, stroke_width, None);
                }
            }
        }
    }
}

struct SplashWindowState {
    resources: SplashResources,
    win_w_px: i32,
    win_h_px: i32,
    start_time: Instant,
}

impl SplashWindowState {
    fn tick(&mut self, hwnd: HWND) {
        let elapsed_ms = self.start_time.elapsed().as_millis() as u64;
        let frame = splash_frame_state(elapsed_ms);

        let alpha = (frame.opacity * MAX_LAYER_ALPHA).round().clamp(0.0, 255.0) as u8;
        unsafe {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
        }
        self.paint(hwnd, frame);

        if elapsed_ms >= SPLASH_DURATION_MS {
            unsafe {
                let _ = KillTimer(hwnd, TIMER_SPLASH_ID);
                let _ = DestroyWindow(hwnd);
            }
        }
    }

    fn paint(&mut self, hwnd: HWND, frame: SplashFrame) {
        let rt = match self.resources.ensure_target(
            hwnd,
            self.win_w_px.max(1) as u32,
            self.win_h_px.max(1) as u32,
        ) {
            Ok(rt) => rt,
            Err(_) => return,
        };

        let make_brush = |c: D2D1_COLOR_F| -> Option<ID2D1SolidColorBrush> {
            unsafe { rt.CreateSolidColorBrush(&c, None).ok() }
        };

        let wordmark_color = D2D1_COLOR_F {
            a: frame.sweep_progress.clamp(0.0, 1.0),
            ..WORDMARK_COLOR
        };
        let sweep_intensity = (frame.sweep_progress * PI).sin().clamp(0.0, 1.0);
        let sweep_color = D2D1_COLOR_F {
            a: 0.42 * sweep_intensity,
            ..SWEEP_COLOR
        };
        let dot_color = D2D1_COLOR_F {
            a: (0.35 + 0.65 * frame.arc_progress).clamp(0.0, 1.0),
            ..CORE_DOT_COLOR
        };

        let (
            Some(bg_brush),
            Some(border_brush),
            Some(arc_primary),
            Some(arc_secondary),
            Some(dot_brush),
            Some(wordmark_brush),
            Some(sweep_brush),
        ) = (
            make_brush(BG_COLOR),
            make_brush(BORDER_COLOR),
            make_brush(ARC_PRIMARY_COLOR),
            make_brush(ARC_SECONDARY_COLOR),
            make_brush(dot_color),
            make_brush(wordmark_color),
            make_brush(sweep_color),
        )
        else {
            return;
        };

        let dip_w = SPLASH_WIDTH_DIP;
        let dip_h = SPLASH_HEIGHT_DIP;
        let cx = dip_w * 0.5;
        let cy = 54.0f32;

        // Dual arcs converge symmetrically from +/-14 DIPs into a unified ring.
        let spread = (1.0 - frame.arc_progress) * 14.0;
        let radius = 21.0 + (1.0 - frame.arc_progress) * 4.0;
        let rot_offset = (1.0 - frame.arc_progress) * 0.55;

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&BG_COLOR));

            let card = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: 0.5,
                    top: 0.5,
                    right: dip_w - 0.5,
                    bottom: dip_h - 0.5,
                },
                radiusX: CORNER_RADIUS_DIP,
                radiusY: CORNER_RADIUS_DIP,
            };
            rt.FillRoundedRectangle(&card, &bg_brush);
            rt.DrawRoundedRectangle(&card, &border_brush, 1.0, None);

            // Upper-left guardian arc.
            self.resources.draw_arc(
                &rt,
                &arc_primary,
                cx - spread,
                cy - spread * 0.35,
                radius,
                PI * 0.88 - rot_offset,
                PI * 1.72 - rot_offset,
                3.2,
            );
            // Lower-right tactical arc.
            self.resources.draw_arc(
                &rt,
                &arc_secondary,
                cx + spread,
                cy + spread * 0.35,
                radius,
                -PI * 0.12 - rot_offset,
                PI * 0.72 - rot_offset,
                3.2,
            );

            // Inner convergence core point.
            let core_r = 2.6 * frame.arc_progress;
            if core_r > 0.2 {
                let dot = D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: core_r,
                    radiusY: core_r,
                };
                rt.FillEllipse(&dot, &dot_brush);
            }

            // Light sweep micro-accent across the emblem and wordmark boundary.
            if frame.sweep_progress > 0.0 && frame.sweep_progress < 1.0 {
                let sweep_w = 56.0f32;
                let left = 18.0 + (dip_w - 36.0 - sweep_w) * frame.sweep_progress;
                let beam = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left,
                        top: 85.0,
                        right: left + sweep_w,
                        bottom: 87.0,
                    },
                    radiusX: 1.0,
                    radiusY: 1.0,
                };
                rt.FillRoundedRectangle(&beam, &sweep_brush);
            }

            // Tracked DAIMON wordmark revealed alongside the light sweep.
            if frame.sweep_progress > 0.02 {
                if let Some((layout, metrics)) = self.resources.create_layout(
                    "D A I M O N",
                    &self.resources.wordmark_format,
                    dip_w - 24.0,
                ) {
                    let tx = (dip_w - metrics.widthIncludingTrailingWhitespace) * 0.5;
                    let ty = 95.0 + (1.0 - frame.sweep_progress) * 4.0;
                    rt.DrawTextLayout(
                        D2D_POINT_2F { x: tx, y: ty },
                        &layout,
                        &wordmark_brush,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
            }

            if rt.EndDraw(None, None).is_err() {
                self.resources.render_target = None;
            }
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
        WM_TIMER => {
            if wparam.0 == TIMER_SPLASH_ID {
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SplashWindowState;
                if !ptr.is_null() {
                    (*ptr).tick(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SplashWindowState;
            if !ptr.is_null() {
                let ws = &mut *ptr;
                let elapsed_ms = ws.start_time.elapsed().as_millis() as u64;
                ws.paint(hwnd, splash_frame_state(elapsed_ms));
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(hwnd, TIMER_SPLASH_ID);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Runs the Dual-Arc Awakening Splash (~1.2 s) in a centered, non-activating
/// native Direct2D window and destroys all resources before returning.
pub fn run_dual_arc_splash() -> Result<(), String> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let hinstance =
        unsafe { GetModuleHandleW(None) }.map_err(|e| format!("GetModuleHandleW failed: {e}"))?;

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

    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE
                | WS_EX_TOPMOST
                | WS_EX_TOOLWINDOW
                | WS_EX_TRANSPARENT
                | WS_EX_LAYERED,
            CLASS_NAME,
            w!("Daimon Splash"),
            WS_POPUP,
            0,
            0,
            SPLASH_WIDTH_DIP as i32,
            SPLASH_HEIGHT_DIP as i32,
            HWND::default(),
            None,
            hinstance,
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

    try_apply_dwm_chrome(hwnd);

    let resources = match SplashResources::new(hwnd) {
        Ok(r) => r,
        Err(e) => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return Err(e);
        }
    };

    let scale = (resources.dpi / 96.0).max(1.0);
    let win_w_px = (SPLASH_WIDTH_DIP * scale).ceil() as i32;
    let win_h_px = (SPLASH_HEIGHT_DIP * scale).ceil() as i32;
    let (x, y) = compute_centered_position(primary_work_area(), win_w_px, win_h_px);

    let mut state = Box::new(SplashWindowState {
        resources,
        win_w_px,
        win_h_px,
        start_time: Instant::now(),
    });

    unsafe {
        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            (&mut *state as *mut SplashWindowState) as isize,
        );
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA);
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            x,
            y,
            win_w_px,
            win_h_px,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }

    state.paint(hwnd, splash_frame_state(0));
    unsafe {
        let _ = SetTimer(hwnd, TIMER_SPLASH_ID, ANIM_TICK_MS, None);
    }

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, HWND::default(), 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    }
    drop(state);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splash_mode_parses_and_roundtrips() {
        assert_eq!(SplashMode::default(), SplashMode::FirstLaunch);
        assert_eq!(SplashMode::from_config_str("first_launch"), SplashMode::FirstLaunch);
        assert_eq!(SplashMode::from_config_str("every_boot"), SplashMode::EveryBoot);
        assert_eq!(SplashMode::from_config_str("EVERY_BOOT"), SplashMode::EveryBoot);
        assert_eq!(SplashMode::from_config_str("silent"), SplashMode::Silent);
        assert_eq!(SplashMode::from_config_str("unknown"), SplashMode::FirstLaunch);

        for mode in [SplashMode::FirstLaunch, SplashMode::EveryBoot, SplashMode::Silent] {
            assert_eq!(SplashMode::from_config_str(mode.as_str()), mode);
        }
    }

    #[test]
    fn should_play_splash_truth_table() {
        // Silent flag always suppresses splash regardless of mode or history.
        assert!(!should_play_splash(SplashMode::FirstLaunch, false, true));
        assert!(!should_play_splash(SplashMode::FirstLaunch, true, true));
        assert!(!should_play_splash(SplashMode::EveryBoot, false, true));
        assert!(!should_play_splash(SplashMode::EveryBoot, true, true));
        assert!(!should_play_splash(SplashMode::Silent, false, true));
        assert!(!should_play_splash(SplashMode::Silent, true, true));

        // Silent mode never plays.
        assert!(!should_play_splash(SplashMode::Silent, false, false));
        assert!(!should_play_splash(SplashMode::Silent, true, false));

        // FirstLaunch plays only when not yet shown.
        assert!(should_play_splash(SplashMode::FirstLaunch, false, false));
        assert!(!should_play_splash(SplashMode::FirstLaunch, true, false));

        // EveryBoot always plays when not --silent.
        assert!(should_play_splash(SplashMode::EveryBoot, false, false));
        assert!(should_play_splash(SplashMode::EveryBoot, true, false));
    }

    #[test]
    fn splash_frame_state_monotonicity_and_boundaries() {
        let f0 = splash_frame_state(0);
        assert_eq!(f0.arc_progress, 0.0);
        assert_eq!(f0.sweep_progress, 0.0);
        assert_eq!(f0.opacity, 0.0);

        // Phase 1: 0..=450 ms -> arc_progress monotonic increasing, sweep_progress stays 0.
        let mut prev_arc = 0.0f32;
        for ms in (0..=PHASE_ARC_END_MS).step_by(15) {
            let f = splash_frame_state(ms);
            assert!(f.arc_progress >= prev_arc - 1e-5);
            assert!((0.0..=1.0).contains(&f.arc_progress));
            assert_eq!(f.sweep_progress, 0.0);
            assert!((0.0..=1.0).contains(&f.opacity));
            prev_arc = f.arc_progress;
        }
        let f450 = splash_frame_state(PHASE_ARC_END_MS);
        assert_eq!(f450.arc_progress, 1.0);
        assert_eq!(f450.sweep_progress, 0.0);
        assert_eq!(f450.opacity, 1.0);

        // Phase 2: 450..=850 ms -> sweep_progress monotonic increasing, opacity stays 1.
        let mut prev_sweep = 0.0f32;
        for ms in (PHASE_ARC_END_MS..=PHASE_SWEEP_END_MS).step_by(16) {
            let f = splash_frame_state(ms);
            assert_eq!(f.arc_progress, 1.0);
            assert!(f.sweep_progress >= prev_sweep - 1e-5);
            assert!((0.0..=1.0).contains(&f.sweep_progress));
            assert_eq!(f.opacity, 1.0);
            prev_sweep = f.sweep_progress;
        }
        let f850 = splash_frame_state(PHASE_SWEEP_END_MS);
        assert_eq!(f850.arc_progress, 1.0);
        assert_eq!(f850.sweep_progress, 1.0);
        assert_eq!(f850.opacity, 1.0);

        // Phase 3: 850..=1200 ms -> opacity monotonic decreasing to 0.
        let mut prev_op = 1.0f32;
        for ms in (PHASE_SWEEP_END_MS..=SPLASH_DURATION_MS).step_by(14) {
            let f = splash_frame_state(ms);
            assert_eq!(f.arc_progress, 1.0);
            assert_eq!(f.sweep_progress, 1.0);
            assert!(f.opacity <= prev_op + 1e-5);
            assert!((0.0..=1.0).contains(&f.opacity));
            prev_op = f.opacity;
        }

        let f_end = splash_frame_state(SPLASH_DURATION_MS);
        assert_eq!(f_end.arc_progress, 1.0);
        assert_eq!(f_end.sweep_progress, 1.0);
        assert_eq!(f_end.opacity, 0.0);

        let f_after = splash_frame_state(SPLASH_DURATION_MS + 500);
        assert_eq!(f_after, f_end);
    }

    #[test]
    fn centered_position_places_window_in_middle_of_work_area() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let (x, y) = compute_centered_position(work, 240, 140);
        assert_eq!(x, (1920 - 240) / 2);
        assert_eq!(y, (1040 - 140) / 2);
    }
}
