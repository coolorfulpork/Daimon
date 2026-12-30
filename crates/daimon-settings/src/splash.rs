// SPDX-License-Identifier: Apache-2.0
//! Native Direct2D + DirectWrite Dual-Arc Awakening Splash for `daimon-settings`.
//!
//! Plays whenever the user opens the Daimon Settings Dashboard (including the
//! automatic first launch right after installation). Renders a centered
//! `320x186` DIP obsidian card with crimson (daemon/shadow) and warm gold
//! (guardian/light) dual arcs converging around the `DAIMON` emblem.

use std::f32::consts::PI;
use std::ffi::c_void;
use std::mem::size_of;
use std::time::Instant;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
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
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_METRICS,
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
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, KillTimer, PostQuitMessage, RegisterClassExW, SetTimer, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, TranslateMessage, CREATESTRUCTW, GWLP_USERDATA, HWND_TOPMOST,
    MA_NOACTIVATE, MSG, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_SHOWNOACTIVATE, WM_DESTROY,
    WM_ERASEBKGND, WM_MOUSEACTIVATE, WM_NCCREATE, WM_PAINT, WM_TIMER, WNDCLASSEXW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const CLASS_NAME: PCWSTR = w!("DaimonSettingsAwakeningSplash");
const TIMER_SPLASH_ID: usize = 1;
const ANIM_TICK_MS: u32 = 16;

pub const SPLASH_WIDTH_DIP: f32 = 440.0;
pub const SPLASH_HEIGHT_DIP: f32 = 260.0;
const CORNER_RADIUS_DIP: f32 = 20.0;

pub const PHASE_ARC_END_MS: u64 = 420;
pub const PHASE_SWEEP_END_MS: u64 = 780;
pub const SPLASH_DURATION_MS: u64 = 1050;

const fn color_rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (r as f32) / 255.0,
        g: (g as f32) / 255.0,
        b: (b as f32) / 255.0,
        a,
    }
}

// Daimon Dual-Nature Obsidian Crimson & Sacred Gold palette.
const BG_COLOR: D2D1_COLOR_F = color_rgba(0x11, 0x10, 0x15, 1.0);
const BORDER_COLOR: D2D1_COLOR_F = color_rgba(0x68, 0x2A, 0x3C, 0.95);
const ARC_CRIMSON: D2D1_COLOR_F = color_rgba(0xE6, 0x3E, 0x56, 1.0);
const ARC_GOLD: D2D1_COLOR_F = color_rgba(0xF0, 0xBD, 0x68, 1.0);
const CORE_GLOW: D2D1_COLOR_F = color_rgba(0xFF, 0x66, 0x80, 0.25);
const CORE_DOT: D2D1_COLOR_F = color_rgba(0xF7, 0xDA, 0x9C, 1.0);
const WORDMARK_COLOR: D2D1_COLOR_F = color_rgba(0xFA, 0xF3, 0xF4, 1.0);
const SUBTITLE_COLOR: D2D1_COLOR_F = color_rgba(0xA6, 0x92, 0x99, 1.0);
const SWEEP_COLOR: D2D1_COLOR_F = color_rgba(0xF2, 0xC1, 0x66, 0.92);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplashFrame {
    pub arc_progress: f32,
    pub sweep_progress: f32,
    pub opacity: f32,
}

fn ease_out_cubic(t: f32) -> f32 {
    let clamped = t.clamp(0.0, 1.0);
    1.0 - (1.0 - clamped).powi(3)
}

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
        let fade_in = ((elapsed_ms as f32) / 140.0).clamp(0.0, 1.0);
        SplashFrame {
            arc_progress: ease_out_cubic(arc_t),
            sweep_progress: 0.0,
            opacity: ease_out_cubic(fade_in),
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
        let fade_out = ((elapsed_ms - PHASE_SWEEP_END_MS) as f32)
            / ((SPLASH_DURATION_MS - PHASE_SWEEP_END_MS) as f32);
        SplashFrame {
            arc_progress: 1.0,
            sweep_progress: 1.0,
            opacity: (1.0 - ease_out_cubic(fade_out)).clamp(0.0, 1.0),
        }
    }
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
    subtitle_format: IDWriteTextFormat,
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
                    28.0,
                    w!("en-us"),
                )
                .map_err(|e| format!("CreateTextFormat(wordmark) failed: {e}"))?
        };
        let subtitle_format = unsafe {
            dwrite_factory
                .CreateTextFormat(
                    w!("Microsoft YaHei UI"),
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    13.0,
                    w!("zh-cn"),
                )
                .map_err(|e| format!("CreateTextFormat(subtitle) failed: {e}"))?
        };

        let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            ..Default::default()
        };
        let round_stroke = unsafe { d2d_factory.CreateStrokeStyle(&stroke_props, None).ok() };

        let dpi = unsafe {
            let d = GetDpiForWindow(hwnd);
            if d == 0 { 96.0 } else { d as f32 }
        };

        Ok(Self {
            d2d_factory,
            dwrite_factory,
            wordmark_format,
            subtitle_format,
            round_stroke,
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
                .CreateTextLayout(&wide, format, max_w, 48.0)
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
        let start_pt = D2D_POINT_2F {
            x: center.x + radius * start_rad.cos(),
            y: center.y + radius * start_rad.sin(),
        };
        let end_pt = D2D_POINT_2F {
            x: center.x + radius * end_rad.cos(),
            y: center.y + radius * end_rad.sin(),
        };
        unsafe {
            let Ok(geom) = self.d2d_factory.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = geom.Open() else {
                return;
            };
            sink.BeginFigure(start_pt, D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: end_pt,
                size: D2D_SIZE_F {
                    width: radius,
                    height: radius,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: D2D1_ARC_SIZE_SMALL,
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            let _ = sink.Close();
            rt.DrawGeometry(&geom, brush, thickness, self.round_stroke.as_ref());
        }
    }
}

struct SplashState {
    started: Instant,
    resources: SplashResources,
    width_px: u32,
    height_px: u32,
}

impl SplashState {
    fn tick(&mut self, hwnd: HWND) {
        let elapsed_ms = self.started.elapsed().as_millis() as u64;
        if elapsed_ms >= SPLASH_DURATION_MS {
            unsafe {
                let _ = KillTimer(hwnd, TIMER_SPLASH_ID);
                let _ = DestroyWindow(hwnd);
            }
            return;
        }
        let frame = splash_frame_state(elapsed_ms);
        self.paint(hwnd, frame);
    }

    fn paint(&mut self, hwnd: HWND, frame: SplashFrame) {
        let Ok(rt) = self.resources.ensure_target(hwnd, self.width_px, self.height_px) else {
            return;
        };
        let scale_a = |c: D2D1_COLOR_F, f: f32| D2D1_COLOR_F {
            a: (c.a * f).clamp(0.0, 1.0),
            ..c
        };
        let alpha = frame.opacity.clamp(0.0, 1.0);
        unsafe {
            let (
                Ok(bg_brush),
                Ok(border_brush),
                Ok(crimson_brush),
                Ok(gold_brush),
                Ok(crimson_inner_brush),
                Ok(gold_inner_brush),
                Ok(glow_brush),
                Ok(core_brush),
                Ok(word_brush),
                Ok(sub_brush),
                Ok(sweep_brush),
            ) = (
                rt.CreateSolidColorBrush(&BG_COLOR, None),
                rt.CreateSolidColorBrush(&scale_a(BORDER_COLOR, alpha), None),
                rt.CreateSolidColorBrush(&scale_a(ARC_CRIMSON, alpha), None),
                rt.CreateSolidColorBrush(&scale_a(ARC_GOLD, alpha), None),
                rt.CreateSolidColorBrush(&scale_a(ARC_CRIMSON, 0.42 * alpha), None),
                rt.CreateSolidColorBrush(&scale_a(ARC_GOLD, 0.42 * alpha), None),
                rt.CreateSolidColorBrush(&scale_a(CORE_GLOW, frame.arc_progress * alpha), None),
                rt.CreateSolidColorBrush(&scale_a(CORE_DOT, alpha), None),
                rt.CreateSolidColorBrush(&scale_a(WORDMARK_COLOR, alpha * (0.25 + 0.75 * frame.sweep_progress)), None),
                rt.CreateSolidColorBrush(&scale_a(SUBTITLE_COLOR, alpha * frame.sweep_progress), None),
                rt.CreateSolidColorBrush(&scale_a(SWEEP_COLOR, alpha), None),
            )
            else {
                return;
            };

            rt.BeginDraw();
            rt.Clear(Some(&BG_COLOR));

            let card = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: 0.75,
                    top: 0.75,
                    right: SPLASH_WIDTH_DIP - 0.75,
                    bottom: SPLASH_HEIGHT_DIP - 0.75,
                },
                radiusX: CORNER_RADIUS_DIP,
                radiusY: CORNER_RADIUS_DIP,
            };
            rt.FillRoundedRectangle(&card, &bg_brush);
            rt.DrawRoundedRectangle(&card, &border_brush, 1.25, None);

            // Top thin crimson-gold accent bar.
            let accent_w = 180.0 * frame.sweep_progress;
            if accent_w > 2.0 {
                let cx = SPLASH_WIDTH_DIP * 0.5;
                let line_rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - accent_w * 0.5,
                        top: 2.0,
                        right: cx + accent_w * 0.5,
                        bottom: 4.5,
                    },
                    radiusX: 1.25,
                    radiusY: 1.25,
                };
                rt.FillRoundedRectangle(&line_rr, &sweep_brush);
            }

            // Dual-Arc Awakening emblem (shadow crimson + guardian gold converging).
            let center = D2D_POINT_2F {
                x: SPLASH_WIDTH_DIP * 0.5,
                y: 96.0,
            };
            let spread = (1.0 - frame.arc_progress) * 26.0;
            let sweep_angle = (0.35 + 0.65 * frame.arc_progress) * PI * 0.82;
            let rot = (1.0 - frame.arc_progress) * 0.55;

            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: center,
                    radiusX: 38.0 * frame.arc_progress,
                    radiusY: 38.0 * frame.arc_progress,
                },
                &glow_brush,
            );

            self.resources.draw_arc(
                &rt,
                D2D_POINT_2F {
                    x: center.x - spread,
                    y: center.y,
                },
                46.0,
                PI * 0.58 + rot,
                sweep_angle,
                &crimson_brush,
                5.2,
            );
            self.resources.draw_arc(
                &rt,
                D2D_POINT_2F {
                    x: center.x + spread,
                    y: center.y,
                },
                46.0,
                -PI * 0.42 - rot,
                sweep_angle,
                &gold_brush,
                5.2,
            );

            // Inner harmonic dual arcs for emblem depth.
            self.resources.draw_arc(
                &rt,
                D2D_POINT_2F {
                    x: center.x - spread * 0.55,
                    y: center.y,
                },
                31.0,
                PI * 0.65 + rot * 0.7,
                sweep_angle * 0.88,
                &crimson_inner_brush,
                1.8,
            );
            self.resources.draw_arc(
                &rt,
                D2D_POINT_2F {
                    x: center.x + spread * 0.55,
                    y: center.y,
                },
                31.0,
                -PI * 0.35 - rot * 0.7,
                sweep_angle * 0.88,
                &gold_inner_brush,
                1.8,
            );

            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: center,
                    radiusX: 5.5 * (0.4 + 0.6 * frame.arc_progress),
                    radiusY: 5.5 * (0.4 + 0.6 * frame.arc_progress),
                },
                &core_brush,
            );

            if let Some((layout, metrics)) = self.resources.create_layout(
                "D A I M O N",
                &self.resources.wordmark_format,
                SPLASH_WIDTH_DIP - 40.0,
            ) {
                let wx = (SPLASH_WIDTH_DIP - metrics.widthIncludingTrailingWhitespace) * 0.5;
                rt.DrawTextLayout(
                    D2D_POINT_2F { x: wx, y: 166.0 },
                    &layout,
                    &word_brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }

            if frame.sweep_progress > 0.05 {
                if let Some((layout, metrics)) = self.resources.create_layout(
                    "双生之灵 · 轻量游戏智能输入法",
                    &self.resources.subtitle_format,
                    SPLASH_WIDTH_DIP - 32.0,
                ) {
                    let sx = (SPLASH_WIDTH_DIP - metrics.widthIncludingTrailingWhitespace) * 0.5;
                    rt.DrawTextLayout(
                        D2D_POINT_2F { x: sx, y: 208.0 },
                        &layout,
                        &sub_brush,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
            }

            let _ = rt.EndDraw(None, None);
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
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SplashState;
                if !ptr.is_null() {
                    (*ptr).tick(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SplashState;
            if !ptr.is_null() {
                let elapsed = (*ptr).started.elapsed().as_millis() as u64;
                let frame = splash_frame_state(elapsed);
                (*ptr).paint(hwnd, frame);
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

/// Plays the crimson-gold Dual-Arc Awakening splash synchronously (~1.05 s)
/// and destroys the window cleanly before the settings dashboard opens.
pub fn run_dual_arc_splash() -> Result<(), String> {
    let hinstance = unsafe { GetModuleHandleW(None) }
        .map_err(|e| format!("GetModuleHandleW failed: {e}"))?;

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
            WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            CLASS_NAME,
            w!("Daimon"),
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

    let dpi = unsafe {
        let d = GetDpiForWindow(hwnd);
        if d == 0 { 96.0 } else { d as f32 }
    };
    let scale = dpi / 96.0;
    let width_px = (SPLASH_WIDTH_DIP * scale).ceil() as i32;
    let height_px = (SPLASH_HEIGHT_DIP * scale).ceil() as i32;
    let work = primary_work_area();
    let x = work.left + ((work.right - work.left) - width_px) / 2;
    let y = work.top + ((work.bottom - work.top) - height_px) / 2;

    let resources = SplashResources::new(hwnd)?;
    let mut state = Box::new(SplashState {
        started: Instant::now(),
        resources,
        width_px: width_px.max(1) as u32,
        height_px: height_px.max(1) as u32,
    });

    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&mut *state as *mut SplashState) as isize);
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            x,
            y,
            width_px,
            height_px,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetTimer(hwnd, TIMER_SPLASH_ID, ANIM_TICK_MS, None);
    }

    state.paint(hwnd, splash_frame_state(0));

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    }
    drop(state);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splash_frame_state_is_bounded_and_terminates() {
        let f0 = splash_frame_state(0);
        assert_eq!(f0.arc_progress, 0.0);
        assert_eq!(f0.sweep_progress, 0.0);

        let f_mid = splash_frame_state(600);
        assert_eq!(f_mid.arc_progress, 1.0);
        assert!(f_mid.sweep_progress > 0.0 && f_mid.sweep_progress < 1.0);
        assert_eq!(f_mid.opacity, 1.0);

        let f_end = splash_frame_state(SPLASH_DURATION_MS);
        assert_eq!(f_end.opacity, 0.0);
    }
}
