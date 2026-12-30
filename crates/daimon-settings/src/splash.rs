// SPDX-License-Identifier: Apache-2.0
//! Native Direct2D + DirectWrite Opening Ident — Daimon v1.5 Logo-Native Motion.
//!
//! Renders the approved faceless horned-scythe-on-moon trademark from compact
//! RLE-encoded alpha layers (`assets_v15.rs`, zero external crates, zero fishing):
//! - Act I  (0..620 ms):  Tilted crescent moon carve + guiding 4-point star + rotating orbit ticks
//! - Act II (620..1580 ms): Lunar cradle recoil, 1px sinusoidal fluttering twin ribbons,
//!   scythe unsheathe & flourish sweep with unobstructed outer slash arc, blade-lock tip spark,
//!   fleeting 45° steel glint, and capped lunar resonance pulse ring
//! - Act III (1580..2500 ms): Minimalist platinum-rose hairline + diamond node + copperplate
//!   `Daimon` calligraphy while twin ribbons wave alive
//! - Act IV (2500..2850 ms): Smooth cinema fade-out into the frosted-glass Control Center

use crate::assets_v15;
use std::f32::consts::PI;
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_END_CLOSED, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
    D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1BitmapRenderTarget, ID2D1Factory, ID2D1HwndRenderTarget,
    ID2D1SolidColorBrush, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES,
    D2D1_CAP_STYLE_ROUND, D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_GAMMA_2_2, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_METRICS,
};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMSBT_TRANSIENTWINDOW,
    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DWM_SYSTEMBACKDROP_TYPE, DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
    PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, KillTimer, PostQuitMessage, RegisterClassExW, SetTimer, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, TranslateMessage, CREATESTRUCTW, GWLP_USERDATA, HWND_TOPMOST,
    MA_NOACTIVATE, MSG, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_SHOWNOACTIVATE, WM_DESTROY,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEACTIVATE, WM_NCCREATE, WM_PAINT, WM_TIMER,
    WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const CLASS_NAME: PCWSTR = w!("DaimonSettingsLogoMotionSplash");
const TIMER_SPLASH_ID: usize = 1;
const ANIM_TICK_MS: u32 = 16;

pub const SPLASH_WIDTH_DIP: f32 = 840.0;
pub const SPLASH_HEIGHT_DIP: f32 = 520.0;
const CORNER_RADIUS_DIP: f32 = 18.0;

pub const SPLASH_DURATION_MS: u64 = 2850;
const ACT1_END_MS: u64 = 620;
const ACT2_END_MS: u64 = 1580;
const ACT3_END_MS: u64 = 2500;

static SPLASH_RUNNING: AtomicBool = AtomicBool::new(false);

const fn color_rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (r as f32) / 255.0,
        g: (g as f32) / 255.0,
        b: (b as f32) / 255.0,
        a,
    }
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn ease_out_cubic(t: f32) -> f32 {
    let c = t.clamp(0.0, 1.0);
    1.0 - (1.0 - c).powi(3)
}

#[inline]
fn ease_in_out_cubic(t: f32) -> f32 {
    let c = t.clamp(0.0, 1.0);
    if c < 0.5 {
        4.0 * c * c * c
    } else {
        1.0 - (-2.0 * c + 2.0).powi(3) * 0.5
    }
}

#[inline]
fn ease_out_expo(t: f32) -> f32 {
    let c = t.clamp(0.0, 1.0);
    if c >= 1.0 {
        1.0
    } else {
        1.0 - 2.0_f32.powf(-10.0 * c)
    }
}

/// Deterministic frame state for tests and rendering.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplashFrame {
    pub moon_progress: f32,
    pub body_alpha: f32,
    pub scythe_progress: f32,
    pub sig_progress: f32,
    pub opacity: f32,
}

pub fn splash_frame_state(elapsed_ms: u64) -> SplashFrame {
    if elapsed_ms >= SPLASH_DURATION_MS {
        return SplashFrame {
            moon_progress: 1.0,
            body_alpha: 1.0,
            scythe_progress: 1.0,
            sig_progress: 1.0,
            opacity: 0.0,
        };
    }
    let f = elapsed_ms as f32;
    let moon_progress = ease_in_out_cubic(((f - 40.0) / 560.0).clamp(0.0, 1.0));
    let body_alpha = ease_out_cubic(((f - 620.0) / 220.0).clamp(0.0, 1.0));
    let scythe_progress = ease_in_out_cubic(((f - 820.0) / 520.0).clamp(0.0, 1.0));
    let sig_progress = ease_in_out_cubic(((f - 1580.0) / 520.0).clamp(0.0, 1.0));
    let opacity = if elapsed_ms < 180 {
        ease_out_cubic((f / 180.0).clamp(0.0, 1.0))
    } else if elapsed_ms >= ACT3_END_MS {
        (1.0 - ease_out_cubic(((f - ACT3_END_MS as f32) / 350.0).clamp(0.0, 1.0))).clamp(0.0, 1.0)
    } else {
        1.0
    };
    SplashFrame {
        moon_progress,
        body_alpha,
        scythe_progress,
        sig_progress,
        opacity,
    }
}

// Approved copperplate "Daimon" strokes (exact closed-o geometry from v1.5).
const RAW_SIG: &[(&[(f32, f32)], f32, bool)] = &[
    (&[(432.0,480.0),(426.0,502.0),(418.0,524.0),(408.0,540.0),(402.0,546.0),(394.0,544.0),(396.0,537.0),(398.0,532.0),(406.0,532.0),(414.0,539.0)], 1.18, false),
    (&[(412.0,482.0),(426.0,470.0),(456.0,470.0),(468.0,486.0),(478.0,502.0),(472.0,526.0),(454.0,538.0),(438.0,548.0),(416.0,548.0),(404.0,540.0)], 1.18, false),
    (&[(496.0,520.0),(488.0,511.0),(474.0,515.0),(471.0,528.0),(468.0,540.0),(482.0,544.0),(492.0,532.0),(497.0,526.0),(500.0,516.0),(498.0,530.0),(497.0,539.0),(503.0,542.0),(511.0,534.0)], 1.0, false),
    (&[(511.0,534.0),(516.0,528.0),(520.0,519.0),(522.0,513.0),(520.0,522.0),(518.0,532.0),(521.0,539.0),(524.0,543.0),(531.0,540.0),(536.0,531.0)], 1.0, false),
    (&[(536.0,531.0),(540.0,522.0),(542.0,514.0),(544.0,520.0),(542.0,529.0),(540.0,537.0),(539.0,540.0),(542.0,527.0),(549.0,512.0),(558.0,514.0),(562.0,519.0),(560.0,530.0),(557.0,540.0),(560.0,527.0),(567.0,512.0),(576.0,514.0),(581.0,519.0),(578.0,532.0),(579.0,539.0),(581.0,543.0),(587.0,541.0),(593.0,531.0)], 1.0, false),
    (&[(618.0,518.0),(611.0,510.0),(597.0,514.0),(594.0,530.0),(592.0,544.0),(611.0,546.0),(618.0,534.0),(623.0,524.0),(621.0,515.0),(613.0,514.0)], 1.0, false),
    (&[(619.0,522.0),(622.0,524.0),(625.0,523.0),(628.0,520.0)], 0.88, false),
    (&[(628.0,520.0),(631.0,527.0),(629.0,536.0),(628.0,540.0),(632.0,526.0),(639.0,512.0),(648.0,514.0),(654.0,518.0),(651.0,530.0),(650.0,538.0),(652.0,545.0),(664.0,547.0),(678.0,547.0),(694.0,547.0),(710.0,546.0),(724.0,545.0)], 1.0, true),
];

struct SigSample {
    x: f32,
    y: f32,
    s: f32,
    nx: f32,
    ny: f32,
    hw: f32,
}

struct SigStroke {
    pts: Vec<SigSample>,
    s_start: f32,
}

fn build_signature_geometry(cx: f32, baseline_y: f32, scale: f32) -> (Vec<SigStroke>, f32, (f32, f32)) {
    let ox = cx - 536.0 * scale;
    let oy = baseline_y - 541.0 * scale;
    let mut strokes = Vec::with_capacity(RAW_SIG.len());
    let mut total_s = 0.0f32;

    for &(raw, weight, taper_tail) in RAW_SIG {
        let mut sampled = Vec::new();
        let mut i = 0usize;
        while i + 3 < raw.len() {
            let p0 = (raw[i].0 * scale + ox, raw[i].1 * scale + oy);
            let p1 = (raw[i + 1].0 * scale + ox, raw[i + 1].1 * scale + oy);
            let p2 = (raw[i + 2].0 * scale + ox, raw[i + 2].1 * scale + oy);
            let p3 = (raw[i + 3].0 * scale + ox, raw[i + 3].1 * scale + oy);
            let steps = 14;
            for step in 0..=steps {
                if i > 0 && step == 0 {
                    continue;
                }
                let t = step as f32 / steps as f32;
                let m = 1.0 - t;
                let x = m*m*m*p0.0 + 3.0*m*m*t*p1.0 + 3.0*m*t*t*p2.0 + t*t*t*p3.0;
                let y = m*m*m*p0.1 + 3.0*m*m*t*p1.1 + 3.0*m*t*t*p2.1 + t*t*t*p3.1;
                sampled.push((x, y));
            }
            i += 3;
        }
        let s_start = total_s;
        let mut ls = 0.0f32;
        let mut items: Vec<SigSample> = Vec::with_capacity(sampled.len());
        for (idx, &(x, y)) in sampled.iter().enumerate() {
            if idx > 0 {
                let d = (x - sampled[idx - 1].0).hypot(y - sampled[idx - 1].1);
                ls += d;
                total_s += d;
            }
            items.push(SigSample {
                x,
                y,
                s: total_s,
                nx: 0.0,
                ny: -1.0,
                hw: 1.0,
            });
        }
        let slen = ls.max(1.0);
        let mut cur_ls = 0.0f32;
        for idx in 0..items.len() {
            if idx > 0 {
                cur_ls += (items[idx].x - items[idx - 1].x).hypot(items[idx].y - items[idx - 1].y);
            }
            let a = &items[idx.saturating_sub(2)];
            let b = &items[(idx + 2).min(items.len() - 1)];
            let dx = b.x - a.x;
            let dy = b.y - a.y;
            let len = dx.hypot(dy).max(1e-3);
            let tx = dx / len;
            let ty = dy / len;
            items[idx].nx = -ty;
            items[idx].ny = tx;
            let u = cur_ls / slen;
            let start_tip = (cur_ls / 6.0).clamp(0.24, 1.0);
            let end_tip = if taper_tail {
                if u > 0.56 { lerp(1.0, 0.25, ((u - 0.56) / 0.44).clamp(0.0, 1.0)) } else { 1.0 }
            } else {
                ((slen - cur_ls) / 5.5).clamp(0.26, 1.0)
            };
            let down = ty.max(0.0);
            let mut hw = (0.48 + 1.50 * down.powf(0.85)) * weight * start_tip * end_tip * scale;
            if taper_tail && u > 0.62 {
                hw = hw.min(lerp(0.88, 0.32, (u - 0.62) / 0.38) * scale);
            }
            items[idx].hw = hw;
        }
        strokes.push(SigStroke { pts: items, s_start });
    }
    let idot = (523.0 * scale + ox, 502.0 * scale + oy);
    (strokes, total_s.max(1.0), idot)
}

fn fill_star4(
    factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    x: f32,
    y: f32,
    r: f32,
    brush: &ID2D1SolidColorBrush,
) {
    if r <= 0.4 {
        return;
    }
    let pts = [
        D2D_POINT_2F { x, y: y - r },
        D2D_POINT_2F { x: x + r * 0.20, y: y - r * 0.20 },
        D2D_POINT_2F { x: x + r, y },
        D2D_POINT_2F { x: x + r * 0.20, y: y + r * 0.20 },
        D2D_POINT_2F { x, y: y + r },
        D2D_POINT_2F { x: x - r * 0.20, y: y + r * 0.20 },
        D2D_POINT_2F { x: x - r, y },
        D2D_POINT_2F { x: x - r * 0.20, y: y - r * 0.20 },
    ];
    unsafe {
        let Ok(geom) = factory.CreatePathGeometry() else { return; };
        let Ok(sink) = geom.Open() else { return; };
        sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLines(&pts[1..]);
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        let _ = sink.Close();
        rt.FillGeometry(&geom, brush, None);
    }
}

fn fill_sig_ribbon(
    factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    pts: &[SigSample],
    width_mult: f32,
    brush: &ID2D1SolidColorBrush,
) {
    if pts.len() < 2 {
        return;
    }
    let mut poly = Vec::with_capacity(pts.len() * 2);
    for p in pts {
        let w = p.hw * width_mult;
        poly.push(D2D_POINT_2F { x: p.x + p.nx * w, y: p.y + p.ny * w });
    }
    for p in pts.iter().rev() {
        let w = p.hw * width_mult;
        poly.push(D2D_POINT_2F { x: p.x - p.nx * w, y: p.y - p.ny * w });
    }
    unsafe {
        let Ok(geom) = factory.CreatePathGeometry() else { return; };
        let Ok(sink) = geom.Open() else { return; };
        sink.BeginFigure(poly[0], D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLines(&poly[1..]);
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        let _ = sink.Close();
        rt.FillGeometry(&geom, brush, None);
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
        RECT { left: 0, top: 0, right: 1920, bottom: 1040 }
    }
}

fn try_apply_dwm_chrome(hwnd: HWND) {
    let corner: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
    let dark: i32 = 1;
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
    phase_format: IDWriteTextFormat,
    round_stroke: Option<windows::Win32::Graphics::Direct2D::ID2D1StrokeStyle>,
    render_target: Option<ID2D1HwndRenderTarget>,
    sil_rt: Option<ID2D1BitmapRenderTarget>,
    rim_rt: Option<ID2D1BitmapRenderTarget>,
    moon_bmp: Option<ID2D1Bitmap>,
    body_bmp: Option<ID2D1Bitmap>,
    ribbons_bmp: Option<ID2D1Bitmap>,
    scythe_bmp: Option<ID2D1Bitmap>,
    moon_bgra: Vec<u8>,
    body_bgra: Vec<u8>,
    ribbons_bgra: Vec<u8>,
    scythe_bgra: Vec<u8>,
    sig_strokes: Vec<SigStroke>,
    sig_total_len: f32,
    sig_idot: (f32, f32),
    stars: Vec<(f32, f32, f32, f32, bool)>,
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
        let phase_format = unsafe {
            dwrite_factory
                .CreateTextFormat(
                    w!("Microsoft YaHei UI"),
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    11.5,
                    w!("zh-cn"),
                )
                .map_err(|e| format!("CreateTextFormat(phase) failed: {e}"))?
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

        let moon_a = assets_v15::decode_rle_alpha(assets_v15::MOON_RLE);
        let body_a = assets_v15::decode_rle_alpha(assets_v15::BODY_RLE);
        let rib_a = assets_v15::decode_rle_alpha(assets_v15::RIBBONS_RLE);
        let scythe_a = assets_v15::decode_rle_alpha(assets_v15::SCYTHE_RLE);

        let moon_bgra = assets_v15::moon_to_premul_bgra(&moon_a, 240, 206, 218);
        let body_bgra = assets_v15::alpha_to_premul_bgra(&body_a, 6, 5, 9);
        let ribbons_bgra = assets_v15::alpha_to_premul_bgra(&rib_a, 6, 5, 9);
        let scythe_bgra = assets_v15::alpha_to_premul_bgra(&scythe_a, 6, 5, 9);

        let (sig_strokes, sig_total_len, sig_idot) =
            build_signature_geometry(SPLASH_WIDTH_DIP * 0.5, 446.0, 0.86);

        // Deterministic micro-starfield (42 stars).
        let mut seed = 0x5EED_2026u32;
        let mut next_f = || -> f32 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            ((seed >> 8) & 0xFFFF) as f32 / 65535.0
        };
        let stars: Vec<(f32, f32, f32, f32, bool)> = (0..42)
            .map(|_| {
                let x = 24.0 + next_f() * (SPLASH_WIDTH_DIP - 48.0);
                let y = 24.0 + next_f() * (SPLASH_HEIGHT_DIP - 48.0);
                let r = 0.7 + next_f() * 1.4;
                let ph = next_f() * PI * 2.0;
                let is_diamond = next_f() < 0.25;
                (x, y, r, ph, is_diamond)
            })
            .collect();

        Ok(Self {
            d2d_factory,
            dwrite_factory,
            phase_format,
            round_stroke,
            render_target: None,
            sil_rt: None,
            rim_rt: None,
            moon_bmp: None,
            body_bmp: None,
            ribbons_bmp: None,
            scythe_bmp: None,
            moon_bgra,
            body_bgra,
            ribbons_bgra,
            scythe_bgra,
            sig_strokes,
            sig_total_len,
            sig_idot,
            stars,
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
        unsafe {
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        }

        let sz = assets_v15::LAYER_SIZE as u32;
        let bmp_props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let mk_bmp = |data: &[u8]| -> Option<ID2D1Bitmap> {
            unsafe {
                rt.CreateBitmap(
                    D2D_SIZE_U { width: sz, height: sz },
                    Some(data.as_ptr() as *const c_void),
                    sz * 4,
                    &bmp_props,
                )
                .ok()
            }
        };
        self.moon_bmp = mk_bmp(&self.moon_bgra);
        self.body_bmp = mk_bmp(&self.body_bgra);
        self.ribbons_bmp = mk_bmp(&self.ribbons_bgra);
        self.scythe_bmp = mk_bmp(&self.scythe_bgra);

        let compat_size = windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_F {
            width: sz as f32,
            height: sz as f32,
        };
        let compat_fmt = D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        };
        self.sil_rt = unsafe {
            rt.CreateCompatibleRenderTarget(
                Some(&compat_size),
                Some(&D2D_SIZE_U { width: sz, height: sz }),
                Some(&compat_fmt),
                D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
            )
            .ok()
        };
        self.rim_rt = unsafe {
            rt.CreateCompatibleRenderTarget(
                Some(&compat_size),
                Some(&D2D_SIZE_U { width: sz, height: sz }),
                Some(&compat_fmt),
                D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
            )
            .ok()
        };

        self.render_target = Some(rt.clone());
        Ok(rt)
    }

    fn create_layout(&self, text: &str, max_w: f32) -> Option<(IDWriteTextLayout, DWRITE_TEXT_METRICS)> {
        let wide: Vec<u16> = HSTRING::from(text).as_wide().to_vec();
        let layout = unsafe {
            self.dwrite_factory
                .CreateTextLayout(&wide, &self.phase_format, max_w, 32.0)
                .ok()?
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            layout.GetMetrics(&mut metrics).ok()?;
        }
        Some((layout, metrics))
    }
}

struct SplashState {
    res: SplashResources,
    start_at: Instant,
    width_px: u32,
    height_px: u32,
}

fn mat_mul(a: [f32; 6], b: [f32; 6]) -> [f32; 6] {
    [
        a[0] * b[0] + a[2] * b[1],
        a[1] * b[0] + a[3] * b[1],
        a[0] * b[2] + a[2] * b[3],
        a[1] * b[2] + a[3] * b[3],
        a[0] * b[4] + a[2] * b[5] + a[4],
        a[1] * b[4] + a[3] * b[5] + a[5],
    ]
}

fn mat_translate(tx: f32, ty: f32) -> [f32; 6] {
    [1.0, 0.0, 0.0, 1.0, tx, ty]
}

fn mat_rotate(rad: f32) -> [f32; 6] {
    let (s, c) = rad.sin_cos();
    [c, s, -s, c, 0.0, 0.0]
}

fn to_d2d_mat(m: [f32; 6]) -> windows::Foundation::Numerics::Matrix3x2 {
    windows::Foundation::Numerics::Matrix3x2 {
        M11: m[0],
        M12: m[1],
        M21: m[2],
        M22: m[3],
        M31: m[4],
        M32: m[5],
    }
}

fn paint_splash(hwnd: HWND, st: &mut SplashState) {
    let elapsed_ms = st.start_at.elapsed().as_millis() as u64;
    let t_s = elapsed_ms as f32 / 1000.0;
    let frame = splash_frame_state(elapsed_ms);

    let Ok(rt) = st.res.ensure_target(hwnd, st.width_px, st.height_px) else {
        return;
    };

    let w = SPLASH_WIDTH_DIP;
    let h = SPLASH_HEIGHT_DIP;
    let cx = w * 0.5;
    let opacity = frame.opacity;

    // Emblem draw box mapped cleanly above signature (zero overlap).
    let draw_sz = 336.0f32;
    let img_scale = draw_sz / assets_v15::LAYER_SIZE as f32;
    let local_moon_x = assets_v15::MOON_CX * img_scale;
    let local_moon_y = assets_v15::MOON_CY * img_scale;
    let moon_cx = cx - draw_sz * 0.5 - 2.0 + local_moon_x;
    let moon_cy = 34.0 + local_moon_y;
    let moon_r = assets_v15::MOON_OUTER_R * img_scale;

    // Shared lunar cradle motion
    let entry_tilt = lerp(-0.115, 0.0, ease_out_cubic(((t_s - 0.04) / 0.58).clamp(0.0, 1.0)));
    let dt_land = (t_s - 0.68).max(0.0);
    let recoil_env = if (0.68..=1.32).contains(&t_s) {
        (-dt_land * 6.5).exp() * (dt_land * 18.0).sin()
    } else {
        0.0
    };
    let cradle_dip_y = recoil_env * 3.8;
    let cradle_recoil_tilt = recoil_env * 0.022;
    let float_y = if t_s >= 0.85 {
        ((t_s - 0.85) * 2.52).sin() * 1.9 * ((t_s - 0.85) / 0.25).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let idle_tilt = if t_s >= 1.0 {
        ((t_s - 1.0) * 1.92).sin() * 0.012 * ((t_s - 1.0) / 0.30).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let total_tilt = entry_tilt + cradle_recoil_tilt + idle_tilt;
    let moon_piv_y = moon_cy + float_y + cradle_dip_y;

    // Scythe unsheathe + pivot sweep + overshoot
    let sc_t = ((t_s - 0.82) / 0.52).clamp(0.0, 1.0);
    let sc_ease = ease_in_out_cubic(sc_t);
    let sc_over = if sc_t > 0.72 && t_s <= 1.56 {
        (((t_s - 1.20) / 0.36) * PI).sin() * (-(t_s - 1.20) * 7.5).exp() * 0.042
    } else {
        0.0
    };
    let scythe_breath = if t_s >= 1.42 {
        ((t_s - 1.42) * 2.15 - 0.85).sin() * 0.011 * ((t_s - 1.42) / 0.25).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let scythe_alpha = ease_out_cubic(((t_s - 0.82) / 0.14).clamp(0.0, 1.0));
    let scythe_rot = lerp(-0.46, 0.0, sc_ease) + sc_over + scythe_breath;
    let scythe_slide_384 = lerp(-20.0, 0.0, sc_ease);

    let boy_rise_y = if t_s < 1.0 {
        lerp(8.5, 0.0, ease_out_cubic(((t_s - 0.62) / 0.36).clamp(0.0, 1.0)))
    } else {
        0.0
    };
    let unfurl = ease_out_cubic(((t_s - 0.66) / 0.28).clamp(0.0, 1.0));

    // Pre-composite animated pure-obsidian silhouette into `sil_rt` (384x384)
    let mut sil_bmp_opt = None;
    let mut rim_bmp_opt = None;
    if frame.body_alpha > 0.01 {
        if let (Some(sil_rt), Some(rim_rt), Some(body_bmp), Some(rib_bmp), Some(scythe_bmp)) = (
            st.res.sil_rt.as_ref(),
            st.res.rim_rt.as_ref(),
            st.res.body_bmp.as_ref(),
            st.res.ribbons_bmp.as_ref(),
            st.res.scythe_bmp.as_ref(),
        ) {
            let sz_f = assets_v15::LAYER_SIZE as f32;
            let clear = color_rgba(0, 0, 0, 0.0);
            unsafe {
                sil_rt.BeginDraw();
                sil_rt.Clear(Some(&clear));

                // Layer A: Scythe (rotate around grip, then slide along shaft axis)
                if scythe_alpha > 0.01 {
                    let m = mat_mul(
                        mat_mul(
                            mat_translate(assets_v15::GRIP_X, assets_v15::GRIP_Y + boy_rise_y / img_scale),
                            mat_rotate(scythe_rot),
                        ),
                        mat_translate(
                            assets_v15::SHAFT_DIR_X * scythe_slide_384 - assets_v15::GRIP_X,
                            assets_v15::SHAFT_DIR_Y * scythe_slide_384 - assets_v15::GRIP_Y,
                        ),
                    );
                    sil_rt.SetTransform(&to_d2d_mat(m));
                    let dst = D2D_RECT_F { left: 0.0, top: 0.0, right: sz_f, bottom: sz_f };
                    sil_rt.DrawBitmap(scythe_bmp, Some(&dst), scythe_alpha, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                    sil_rt.SetTransform(&to_d2d_mat([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]));
                }

                // Layer B: Live sinusoidal cloth-wave twin ribbons (1px strips anchored at ribbonKnot!)
                let x_start = 42usize;
                let x_end = (assets_v15::RIBBON_KNOT_X + 6.0).ceil() as usize;
                for lx in x_start..x_end {
                    let dist = ((assets_v15::RIBBON_KNOT_X - lx as f32) / 64.0).max(0.0);
                    let wave_y = 6.2 * dist.powf(1.32) * (t_s * 5.6 - dist * 4.8).sin() * unfurl;
                    let src = D2D_RECT_F { left: lx as f32, top: 0.0, right: lx as f32 + 1.0, bottom: sz_f };
                    let dst = D2D_RECT_F {
                        left: lx as f32,
                        top: boy_rise_y / img_scale + wave_y,
                        right: lx as f32 + 1.0,
                        bottom: boy_rise_y / img_scale + wave_y + sz_f,
                    };
                    sil_rt.DrawBitmap(rib_bmp, Some(&dst), frame.body_alpha, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, Some(&src));
                }

                // Layer C: Clean body on top of shaft & ribbon root
                let body_dst = D2D_RECT_F {
                    left: 0.0,
                    top: boy_rise_y / img_scale,
                    right: sz_f,
                    bottom: boy_rise_y / img_scale + sz_f,
                };
                sil_rt.DrawBitmap(body_bmp, Some(&body_dst), frame.body_alpha, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);

                let _ = sil_rt.EndDraw(None, None);
                if let Ok(sb) = sil_rt.GetBitmap() {
                    // Build crisp backlit silver-rose rim mask by stamping sil_bmp opacity mask
                    if let Ok(rim_brush) = rim_rt.CreateSolidColorBrush(&color_rgba(0xFA, 0xE0, 0xE8, 1.0), None) {
                        rim_rt.BeginDraw();
                        rim_rt.Clear(Some(&clear));
                        let full = D2D_RECT_F { left: 0.0, top: 0.0, right: sz_f, bottom: sz_f };
                        rim_rt.SetAntialiasMode(windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED);
                        rim_rt.FillOpacityMask(&sb, &rim_brush, windows::Win32::Graphics::Direct2D::D2D1_OPACITY_MASK_CONTENT_GRAPHICS, Some(&full), Some(&full));
                        rim_rt.SetAntialiasMode(windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                        let _ = rim_rt.EndDraw(None, None);
                        rim_bmp_opt = rim_rt.GetBitmap().ok();
                    }
                    sil_bmp_opt = Some(sb);
                }
            }
        }
    }

    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&color_rgba(0, 0, 0, 0.0)));

        let card_rect = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F { left: 0.5, top: 0.5, right: w - 0.5, bottom: h - 0.5 },
            radiusX: CORNER_RADIUS_DIP,
            radiusY: CORNER_RADIUS_DIP,
        };
        // Frosted velvety obsidian card backdrop
        let bg_stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: color_rgba(0x16, 0x0A, 0x12, 0.90 * opacity) },
            D2D1_GRADIENT_STOP { position: 0.58, color: color_rgba(0x07, 0x05, 0x0A, 0.94 * opacity) },
            D2D1_GRADIENT_STOP { position: 1.0, color: color_rgba(0x04, 0x03, 0x07, 0.96 * opacity) },
        ];
        if let Ok(col) = rt.CreateGradientStopCollection(&bg_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
            let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: D2D_POINT_2F { x: moon_cx, y: moon_piv_y },
                gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                radiusX: 360.0,
                radiusY: 300.0,
            };
            if let Ok(bg_br) = rt.CreateRadialGradientBrush(&props, None, &col) {
                rt.FillRoundedRectangle(&card_rect, &bg_br);
            }
        }

        // Blood-moon lock-in corona swell
        let lock_pulse = (-((t_s - 1.34) / 0.22).powi(2)).exp() * 0.22;
        let aura_stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: color_rgba(0xE8, 0x42, 0x62, (0.20 + lock_pulse) * frame.moon_progress * opacity) },
            D2D1_GRADIENT_STOP { position: 0.55, color: color_rgba(0x78, 0x14, 0x2C, (0.14 + lock_pulse * 0.5) * frame.moon_progress * opacity) },
            D2D1_GRADIENT_STOP { position: 1.0, color: color_rgba(0x0A, 0x05, 0x0C, 0.0) },
        ];
        if let Ok(col) = rt.CreateGradientStopCollection(&aura_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
            let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: D2D_POINT_2F { x: moon_cx, y: moon_piv_y },
                gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                radiusX: moon_r * 1.95,
                radiusY: moon_r * 1.95,
            };
            if let Ok(br) = rt.CreateRadialGradientBrush(&props, None, &col) {
                rt.FillEllipse(
                    &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: moon_cx, y: moon_piv_y },
                        radiusX: moon_r * 1.95,
                        radiusY: moon_r * 1.95,
                    },
                    &br,
                );
            }
        }

        // Subtle outer frosted glass rim
        if let Ok(b_br) = rt.CreateSolidColorBrush(&color_rgba(0xFF, 0xB8, 0xCA, 0.22 * opacity), None) {
            rt.DrawRoundedRectangle(&card_rect, &b_br, 1.0, None);
        }

        // Distant twinkling OLED micro-stars
        if let (Ok(star_w), Ok(star_r)) = (
            rt.CreateSolidColorBrush(&color_rgba(0xFF, 0xF4, 0xF8, 0.72 * opacity), None),
            rt.CreateSolidColorBrush(&color_rgba(0xFF, 0x9C, 0xB6, 0.62 * opacity), None),
        ) {
            for &(sx, sy, sr, ph, is_d) in &st.res.stars {
                let tw = 0.28 + 0.72 * (0.5 + 0.5 * (t_s * 2.8 + ph).sin());
                star_w.SetOpacity(tw * 0.85 * opacity);
                star_r.SetOpacity(tw * 0.75 * opacity);
                if is_d {
                    fill_star4(&st.res.d2d_factory, &rt, sx, sy, sr * 2.2, &star_r);
                } else {
                    rt.FillEllipse(
                        &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: sx, y: sy },
                            radiusX: sr,
                            radiusY: sr,
                        },
                        &star_w,
                    );
                }
            }
        }

        // Rotating watchmaker outer platinum orbit ring + ticks
        let tick_in = ((t_s - 0.16) / 0.42).clamp(0.0, 1.0) * opacity;
        if tick_in > 0.02 {
            let orbit_r = moon_r + 14.0;
            let orb_rot = t_s * 0.095 + entry_tilt * 0.45;
            if let Ok(tb) = rt.CreateSolidColorBrush(&color_rgba(0xFF, 0xD2, 0xDE, 0.34 * tick_in), None) {
                for deg in (0..360).step_by(10) {
                    let rad = (deg as f32).to_radians() + orb_rot;
                    let maj = deg % 30 == 0;
                    let r_i = orbit_r - if maj { 3.0 } else { 1.5 };
                    let r_o = orbit_r + if maj { 3.5 } else { 1.8 };
                    rt.DrawLine(
                        D2D_POINT_2F { x: moon_cx + rad.cos() * r_i, y: moon_piv_y + rad.sin() * r_i },
                        D2D_POINT_2F { x: moon_cx + rad.cos() * r_o, y: moon_piv_y + rad.sin() * r_o },
                        &tb,
                        if maj { 0.9 } else { 0.55 },
                        None,
                    );
                }
            }
        }

        // Blade-lock lunar resonance pulse ring (capped below phase header!)
        if (1.34..=2.02).contains(&t_s) {
            let pu = (t_s - 1.34) / 0.68;
            let p_rad = lerp(moon_r + 3.0, moon_r + 28.0, ease_out_cubic(pu));
            let p_alp = (pu * PI).sin() * 0.50 * opacity;
            if let Ok(pb) = rt.CreateSolidColorBrush(&color_rgba(0xFF, 0xD8, 0xE6, p_alp), None) {
                rt.DrawEllipse(
                    &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: moon_cx, y: moon_piv_y },
                        radiusX: p_rad,
                        radiusY: p_rad,
                    },
                    &pb,
                    lerp(1.1, 0.45, pu),
                    None,
                );
            }
        }

        // Shared lunar cradle transform
        let cradle_m = mat_mul(
            mat_translate(moon_cx, moon_piv_y),
            mat_rotate(total_tilt),
        );
        rt.SetTransform(&to_d2d_mat(cradle_m));

        // Act I: Crescent moon + guiding 4-point star
        if let Some(moon_bmp) = st.res.moon_bmp.as_ref() {
            if frame.moon_progress > 0.01 {
                let dst = D2D_RECT_F {
                    left: -local_moon_x,
                    top: -local_moon_y,
                    right: -local_moon_x + draw_sz,
                    bottom: -local_moon_y + draw_sz,
                };
                rt.DrawBitmap(
                    moon_bmp,
                    Some(&dst),
                    frame.moon_progress * opacity,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
                if t_s <= 0.78 {
                    let star_ang = lerp(-1.0423, -6.3303, frame.moon_progress);
                    let sx = star_ang.cos() * moon_r;
                    let sy = star_ang.sin() * moon_r;
                    let st_fade = if t_s > 0.62 { (1.0 - (t_s - 0.62) / 0.16).clamp(0.0, 1.0) } else { 1.0 };
                    if let Ok(sb) = rt.CreateSolidColorBrush(&color_rgba(0xFF, 0xFA, 0xFC, st_fade * opacity), None) {
                        fill_star4(&st.res.d2d_factory, &rt, sx, sy, 9.5, &sb);
                    }
                }
            }
        }

        // Act II: Unobstructed outer crimson-silver scythe slash arc (0.90s..1.32s)
        if (0.90..=1.32).contains(&t_s) {
            let wu = (t_s - 0.90) / 0.42;
            let w_env = (wu * PI).sin();
            let gx = assets_v15::GRIP_X * img_scale;
            let gy = assets_v15::GRIP_Y * img_scale;
            let tx = assets_v15::SCYTHE_TIP_X * img_scale;
            let ty = assets_v15::SCYTHE_TIP_Y * img_scale;
            let rest_ang = (ty - gy).atan2(tx - gx);
            let outer_r = (tx - gx).hypot(ty - gy) + 15.0;
            let slash_m = mat_mul(
                cradle_m,
                mat_mul(
                    mat_mul(mat_translate(gx - local_moon_x, gy - local_moon_y + boy_rise_y), mat_rotate(scythe_rot)),
                    mat_translate(assets_v15::SHAFT_DIR_X * scythe_slide_384 * img_scale, assets_v15::SHAFT_DIR_Y * scythe_slide_384 * img_scale),
                ),
            );
            rt.SetTransform(&to_d2d_mat(slash_m));
            let arc_end = rest_ang - 0.14;
            let trail_span = lerp(0.24, 0.56, w_env);
            let segs = 18;
            for i in 0..segs {
                let t0 = i as f32 / segs as f32;
                let t1 = (i + 1) as f32 / segs as f32;
                let a0 = lerp(arc_end - trail_span, arc_end, t0);
                let a1 = lerp(arc_end - trail_span, arc_end, t1);
                let taper = (t1 * PI * 0.88).sin();
                let sa = t1.powf(1.15) * taper * w_env * opacity;
                let r_seg = outer_r + (1.0 - t1) * 2.5;
                if let (Ok(rb), Ok(wb)) = (
                    rt.CreateSolidColorBrush(&color_rgba(0xFF, 0x44, 0x6C, 0.65 * sa), None),
                    rt.CreateSolidColorBrush(&color_rgba(0xFF, 0xF6, 0xFA, 0.90 * sa), None),
                ) {
                    rt.DrawLine(
                        D2D_POINT_2F { x: a0.cos() * r_seg, y: a0.sin() * r_seg },
                        D2D_POINT_2F { x: a1.cos() * r_seg, y: a1.sin() * r_seg },
                        &rb,
                        1.0 + 6.5 * taper,
                        st.res.round_stroke.as_ref(),
                    );
                    rt.DrawLine(
                        D2D_POINT_2F { x: a0.cos() * (r_seg - 0.6), y: a0.sin() * (r_seg - 0.6) },
                        D2D_POINT_2F { x: a1.cos() * (r_seg - 0.6), y: a1.sin() * (r_seg - 0.6) },
                        &wb,
                        0.45 + 1.8 * taper,
                        st.res.round_stroke.as_ref(),
                    );
                }
            }
            rt.SetTransform(&to_d2d_mat(cradle_m));
        }

        // Draw unified backlit platinum-rose rim, then pure obsidian animated silhouette
        if let (Some(rim_bmp), Some(sil_bmp)) = (rim_bmp_opt.as_ref(), sil_bmp_opt.as_ref()) {
            let off = 0.95f32;
            for &(ox, oy) in &[(-off, -off), (off, -off), (-off, off), (off, off)] {
                let dst = D2D_RECT_F {
                    left: -local_moon_x + ox,
                    top: -local_moon_y + oy,
                    right: -local_moon_x + ox + draw_sz,
                    bottom: -local_moon_y + oy + draw_sz,
                };
                rt.DrawBitmap(rim_bmp, Some(&dst), 0.85 * opacity, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            }
            let dst = D2D_RECT_F {
                left: -local_moon_x,
                top: -local_moon_y,
                right: -local_moon_x + draw_sz,
                bottom: -local_moon_y + draw_sz,
            };
            rt.DrawBitmap(sil_bmp, Some(&dst), opacity, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
        }

        // Blade-lock 4-point tip star spark (1.30s..1.62s)
        if (1.30..=1.62).contains(&t_s) {
            let su = (t_s - 1.30) / 0.32;
            let s_env = (su * PI).sin();
            let gx = assets_v15::GRIP_X * img_scale;
            let gy = assets_v15::GRIP_Y * img_scale;
            let rel_x = (assets_v15::SCYTHE_TIP_X - assets_v15::GRIP_X) * img_scale;
            let rel_y = (assets_v15::SCYTHE_TIP_Y - assets_v15::GRIP_Y) * img_scale;
            let (s_rot, c_rot) = scythe_rot.sin_cos();
            let tip_x = gx + rel_x * c_rot - rel_y * s_rot - local_moon_x;
            let tip_y = gy + rel_x * s_rot + rel_y * c_rot - local_moon_y;
            if let Ok(sb) = rt.CreateSolidColorBrush(&color_rgba(0xFF, 0xF8, 0xFA, s_env * opacity), None) {
                fill_star4(&st.res.d2d_factory, &rt, tip_x, tip_y, 13.0 * ease_out_expo(su) + 4.0 * s_env, &sb);
            }
        }

        rt.SetTransform(&to_d2d_mat([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]));

        // Minimalist platinum-rose hairline divider + diamond node
        if t_s >= 1.54 {
            let h_in = ease_out_cubic(((t_s - 1.54) / 0.28).clamp(0.0, 1.0)) * opacity;
            let half_w = 72.0 * h_in;
            let div_y = 374.0;
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: color_rgba(0xFF, 0xC4, 0xD4, 0.0) },
                D2D1_GRADIENT_STOP { position: 0.5, color: color_rgba(0xFF, 0xE6, 0xEE, 0.62 * h_in) },
                D2D1_GRADIENT_STOP { position: 1.0, color: color_rgba(0xFF, 0xC4, 0xD4, 0.0) },
            ];
            if let Ok(col) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: cx - half_w, y: div_y },
                    endPoint: D2D_POINT_2F { x: cx + half_w, y: div_y },
                };
                if let Ok(br) = rt.CreateLinearGradientBrush(&props, None, &col) {
                    rt.DrawLine(
                        D2D_POINT_2F { x: cx - half_w, y: div_y },
                        D2D_POINT_2F { x: cx + half_w, y: div_y },
                        &br,
                        0.8,
                        None,
                    );
                }
            }
            if let Ok(db) = rt.CreateSolidColorBrush(&color_rgba(0xFF, 0xF4, 0xF7, 0.90 * h_in), None) {
                fill_star4(&st.res.d2d_factory, &rt, cx, div_y, 3.8 * h_in, &db);
            }
        }

        // Act III: Centered variable-width copperplate "Daimon" calligraphy
        if frame.sig_progress > 0.005 {
            let target_s = st.res.sig_total_len * frame.sig_progress;
            let mut last_tip: Option<(f32, f32)> = None;
            if let (Ok(glow_br), Ok(core_br)) = (
                rt.CreateSolidColorBrush(&color_rgba(0xFF, 0x4A, 0x6E, 0.45 * opacity), None),
                rt.CreateSolidColorBrush(&color_rgba(0xFF, 0xF8, 0xFA, opacity), None),
            ) {
                for stroke in &st.res.sig_strokes {
                    if stroke.s_start > target_s {
                        break;
                    }
                    let end_idx = stroke.pts.iter().position(|p| p.s > target_s).unwrap_or(stroke.pts.len());
                    if end_idx >= 2 {
                        let slice = &stroke.pts[..end_idx];
                        fill_sig_ribbon(&st.res.d2d_factory, &rt, slice, 1.75, &glow_br);
                        fill_sig_ribbon(&st.res.d2d_factory, &rt, slice, 1.0, &core_br);
                        if let Some(p) = slice.last() {
                            last_tip = Some((p.x, p.y));
                        }
                    }
                }
                if frame.sig_progress >= 0.50 {
                    let dot_in = ((frame.sig_progress - 0.50) / 0.14).clamp(0.0, 1.0);
                    fill_star4(&st.res.d2d_factory, &rt, st.res.sig_idot.0, st.res.sig_idot.1, 7.6 * ease_out_expo(dot_in), &core_br);
                }
                if let Some((tx, ty)) = last_tip {
                    if frame.sig_progress < 0.99 {
                        fill_star4(&st.res.d2d_factory, &rt, tx, ty, 9.5, &core_br);
                    }
                }
            }
        }

        // Subtle act caption at top center
        let phase_txt = if elapsed_ms <= ACT1_END_MS {
            "序 · 蚀 月 降 临"
        } else if elapsed_ms <= ACT2_END_MS {
            "影 · 栖 月 掣 镰"
        } else {
            "印 · 灵 契 成 徽"
        };
        if let Some((layout, metrics)) = st.res.create_layout(phase_txt, 260.0) {
            if let Ok(pb) = rt.CreateSolidColorBrush(&color_rgba(0xE8, 0xD2, 0xD8, 0.72 * opacity), None) {
                rt.DrawTextLayout(
                    D2D_POINT_2F {
                        x: cx - metrics.widthIncludingTrailingWhitespace * 0.5,
                        y: 16.0,
                    },
                    &layout,
                    &pb,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
        }

        if rt.EndDraw(None, None).is_err() {
            st.res.render_target = None;
        }
    }
}

unsafe extern "system" fn splash_wnd_proc(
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
        WM_LBUTTONDOWN | WM_KEYDOWN => {
            let _ = KillTimer(hwnd, TIMER_SPLASH_ID);
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_SPLASH_ID {
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SplashState;
                if !ptr.is_null() {
                    let st = &mut *ptr;
                    if st.start_at.elapsed().as_millis() as u64 >= SPLASH_DURATION_MS {
                        let _ = KillTimer(hwnd, TIMER_SPLASH_ID);
                        let _ = DestroyWindow(hwnd);
                    } else {
                        paint_splash(hwnd, st);
                    }
                } else {
                    let _ = KillTimer(hwnd, TIMER_SPLASH_ID);
                    let _ = DestroyWindow(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SplashState;
            if !ptr.is_null() {
                paint_splash(hwnd, &mut *ptr);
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

/// Runs the native v1.5 logo-native motion opening ident (~2.85s).
/// Click or press any key to skip immediately.
pub fn run_dual_arc_splash() -> Result<(), String> {
    if SPLASH_RUNNING.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    struct RunningGuard;
    impl Drop for RunningGuard {
        fn drop(&mut self) {
            SPLASH_RUNNING.store(false, Ordering::Release);
        }
    }
    let _guard = RunningGuard;

    let hinstance = unsafe { GetModuleHandleW(None) }
        .map_err(|e| format!("GetModuleHandleW failed: {e}"))?;

    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(splash_wnd_proc),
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
            w!("Daimon Awakening"),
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

    let res = match SplashResources::new(hwnd) {
        Ok(r) => r,
        Err(e) => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return Err(e);
        }
    };

    let scale = (res.dpi / 96.0).max(0.5);
    let win_w = (SPLASH_WIDTH_DIP * scale).ceil() as i32;
    let win_h = (SPLASH_HEIGHT_DIP * scale).ceil() as i32;
    let work = primary_work_area();
    let x = work.left + ((work.right - work.left) - win_w) / 2;
    let y = work.top + ((work.bottom - work.top) - win_h) / 2;

    let mut st = Box::new(SplashState {
        res,
        start_at: Instant::now(),
        width_px: win_w.max(1) as u32,
        height_px: win_h.max(1) as u32,
    });

    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&mut *st as *mut SplashState) as isize);
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, win_w, win_h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetTimer(hwnd, TIMER_SPLASH_ID, ANIM_TICK_MS, None);
    }

    paint_splash(hwnd, &mut st);

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    }
    drop(st);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splash_timeline_progresses_smoothly_across_four_acts() {
        let s0 = splash_frame_state(0);
        assert!(s0.moon_progress < 0.01);
        assert!(s0.opacity < 0.05);

        let s1 = splash_frame_state(ACT1_END_MS);
        assert!(s1.moon_progress > 0.98);
        assert!(s1.opacity > 0.98);

        let s2 = splash_frame_state(1200);
        assert!(s2.body_alpha > 0.95);
        assert!(s2.scythe_progress > 0.50);

        let s3 = splash_frame_state(2200);
        assert!(s3.sig_progress > 0.98);
        assert!(s3.opacity > 0.98);

        let s_end = splash_frame_state(SPLASH_DURATION_MS);
        assert_eq!(s_end.opacity, 0.0);
        assert_eq!(s_end.sig_progress, 1.0);
    }
}
