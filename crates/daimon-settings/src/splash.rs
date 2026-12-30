// SPDX-License-Identifier: Apache-2.0
//! Native Direct2D + DirectWrite Ceremonial Awakening Splash ("Daimon Eclipse").
//!
//! Plays whenever the user opens the Daimon Control Center (or clicks Replay).
//! Renders a centered `520x320` DIP obsidian-crimson sanctuary card with radial
//! glow, double gold filigree borders, the 5-stratum twin-blade Daimon sigil
//! converging around its awakening prism eye, and classical serif wordmarks.

use crate::emblem::{self, SigilStyle};
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
    D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_TEXT_METRICS,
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

pub const SPLASH_WIDTH_DIP: f32 = 520.0;
pub const SPLASH_HEIGHT_DIP: f32 = 320.0;
const CORNER_RADIUS_DIP: f32 = 18.0;

pub const PHASE_ARC_END_MS: u64 = 820;
pub const PHASE_SWEEP_END_MS: u64 = 1160;
pub const SPLASH_DURATION_MS: u64 = 1450;

static SPLASH_RUNNING: AtomicBool = AtomicBool::new(false);

const fn color_rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (r as f32) / 255.0,
        g: (g as f32) / 255.0,
        b: (b as f32) / 255.0,
        a,
    }
}

const BG_OUTER: D2D1_COLOR_F = color_rgba(0x07, 0x06, 0x09, 1.0);
const BG_CENTER: D2D1_COLOR_F = color_rgba(0x1A, 0x0C, 0x14, 1.0);
const BORDER_OUTER: D2D1_COLOR_F = color_rgba(0x8E, 0x30, 0x4A, 0.90);
const BORDER_INNER: D2D1_COLOR_F = color_rgba(0xF0, 0xBD, 0x68, 0.34);
const FILIGREE_GOLD: D2D1_COLOR_F = color_rgba(0xF0, 0xBD, 0x68, 0.65);
const WORDMARK_COLOR: D2D1_COLOR_F = color_rgba(0xFF, 0xF5, 0xE4, 1.0);
const CREST_COLOR: D2D1_COLOR_F = color_rgba(0xD9, 0xA7, 0x5A, 0.92);
const SUBTITLE_COLOR: D2D1_COLOR_F = color_rgba(0xB2, 0xA0, 0xA7, 0.95);
const DIVIDER_GOLD: D2D1_COLOR_F = color_rgba(0xF0, 0xBD, 0x68, 0.72);
const DIVIDER_CRIMSON: D2D1_COLOR_F = color_rgba(0xE6, 0x3E, 0x56, 0.85);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplashFrame {
    pub arc_progress: f32,
    pub sweep_progress: f32,
    pub opacity: f32,
    pub eye_open: f32,
    pub ring_scale: f32,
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
            eye_open: 1.0,
            ring_scale: 1.04,
        };
    }

    let eye_t = ((elapsed_ms as f32) / 380.0).clamp(0.0, 1.0);
    let eye_open = 0.08 + 0.92 * ease_out_cubic(eye_t);

    if elapsed_ms < PHASE_ARC_END_MS {
        let arc_t = (elapsed_ms as f32) / (PHASE_ARC_END_MS as f32);
        let arc_eased = ease_out_cubic(arc_t);
        let fade_in = ((elapsed_ms as f32) / 180.0).clamp(0.0, 1.0);
        SplashFrame {
            arc_progress: arc_eased,
            sweep_progress: 0.0,
            opacity: ease_out_cubic(fade_in),
            eye_open,
            ring_scale: 0.78 + 0.22 * arc_eased,
        }
    } else if elapsed_ms < PHASE_SWEEP_END_MS {
        let sweep_t = ((elapsed_ms - PHASE_ARC_END_MS) as f32)
            / ((PHASE_SWEEP_END_MS - PHASE_ARC_END_MS) as f32);
        SplashFrame {
            arc_progress: 1.0,
            sweep_progress: ease_out_cubic(sweep_t),
            opacity: 1.0,
            eye_open: 1.0,
            ring_scale: 1.0,
        }
    } else {
        let fade_t = ((elapsed_ms - PHASE_SWEEP_END_MS) as f32)
            / ((SPLASH_DURATION_MS - PHASE_SWEEP_END_MS) as f32);
        let fade_eased = ease_out_cubic(fade_t);
        SplashFrame {
            arc_progress: 1.0,
            sweep_progress: 1.0,
            opacity: (1.0 - fade_eased).clamp(0.0, 1.0),
            eye_open: 1.0,
            ring_scale: 1.0 + 0.04 * fade_eased,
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
    crest_format: IDWriteTextFormat,
    subtitle_format: IDWriteTextFormat,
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
                    w!("Georgia"),
                    None,
                    DWRITE_FONT_WEIGHT_BOLD,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    34.0,
                    w!("en-us"),
                )
                .map_err(|e| format!("CreateTextFormat(wordmark) failed: {e}"))?
        };
        let crest_format = unsafe {
            dwrite_factory
                .CreateTextFormat(
                    w!("Georgia"),
                    None,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    10.5,
                    w!("en-us"),
                )
                .map_err(|e| format!("CreateTextFormat(crest) failed: {e}"))?
        };
        let subtitle_format = unsafe {
            dwrite_factory
                .CreateTextFormat(
                    w!("Microsoft YaHei UI"),
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    12.5,
                    w!("zh-cn"),
                )
                .map_err(|e| format!("CreateTextFormat(subtitle) failed: {e}"))?
        };

        let dpi = unsafe {
            let d = GetDpiForWindow(hwnd);
            if d == 0 { 96.0 } else { d as f32 }
        };

        Ok(Self {
            d2d_factory,
            dwrite_factory,
            wordmark_format,
            crest_format,
            subtitle_format,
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

    fn create_layout(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        max_w: f32,
    ) -> Option<(IDWriteTextLayout, DWRITE_TEXT_METRICS)> {
        let wide: Vec<u16> = HSTRING::from(text).as_wide().to_vec();
        let layout = unsafe {
            self.dwrite_factory
                .CreateTextLayout(&wide, format, max_w, 56.0)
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
        let text_alpha = alpha * (0.20 + 0.80 * frame.sweep_progress);
        let sub_alpha = alpha * frame.sweep_progress;
        let center = D2D_POINT_2F {
            x: SPLASH_WIDTH_DIP * 0.5,
            y: 118.0,
        };

        unsafe {
            let (
                Ok(br_bg_outer),
                Ok(br_border_outer),
                Ok(br_border_inner),
                Ok(br_filigree),
                Ok(br_word),
                Ok(br_crest),
                Ok(br_sub),
                Ok(br_diamond),
            ) = (
                rt.CreateSolidColorBrush(&BG_OUTER, None),
                rt.CreateSolidColorBrush(&scale_a(BORDER_OUTER, alpha), None),
                rt.CreateSolidColorBrush(&scale_a(BORDER_INNER, alpha), None),
                rt.CreateSolidColorBrush(&scale_a(FILIGREE_GOLD, alpha), None),
                rt.CreateSolidColorBrush(&scale_a(WORDMARK_COLOR, text_alpha), None),
                rt.CreateSolidColorBrush(&scale_a(CREST_COLOR, sub_alpha), None),
                rt.CreateSolidColorBrush(&scale_a(SUBTITLE_COLOR, sub_alpha), None),
                rt.CreateSolidColorBrush(&scale_a(DIVIDER_GOLD, alpha), None),
            )
            else {
                return;
            };

            rt.BeginDraw();
            rt.Clear(Some(&BG_OUTER));

            let card_rect = D2D_RECT_F {
                left: 0.75,
                top: 0.75,
                right: SPLASH_WIDTH_DIP - 0.75,
                bottom: SPLASH_HEIGHT_DIP - 0.75,
            };
            let card = D2D1_ROUNDED_RECT {
                rect: card_rect,
                radiusX: CORNER_RADIUS_DIP,
                radiusY: CORNER_RADIUS_DIP,
            };

            // Deep obsidian-crimson radial gradient sanctuary card
            let bg_stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: BG_CENTER },
                D2D1_GRADIENT_STOP { position: 1.0, color: BG_OUTER },
            ];
            if let Some(rad_bg) = emblem::make_radial_aura(&rt, center, 310.0, &bg_stops) {
                rt.FillRoundedRectangle(&card, &rad_bg);
            } else {
                rt.FillRoundedRectangle(&card, &br_bg_outer);
            }

            // Double border + corner L-filigree
            rt.DrawRoundedRectangle(&card, &br_border_outer, 1.3, None);
            let inner_card = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: 6.0,
                    top: 6.0,
                    right: SPLASH_WIDTH_DIP - 6.0,
                    bottom: SPLASH_HEIGHT_DIP - 6.0,
                },
                radiusX: CORNER_RADIUS_DIP - 4.0,
                radiusY: CORNER_RADIUS_DIP - 4.0,
            };
            rt.DrawRoundedRectangle(&inner_card, &br_border_inner, 0.8, None);
            emblem::draw_corner_filigree(&rt, card_rect, 14.0, 12.0, &br_filigree, 1.2);

            // Top crown shimmer divider
            let crown_half = 80.0 + 130.0 * frame.arc_progress;
            emblem::draw_star_divider(
                &self.resources.d2d_factory,
                &rt,
                SPLASH_WIDTH_DIP * 0.5 - crown_half,
                SPLASH_WIDTH_DIP * 0.5 + crown_half,
                14.0,
                3.2 * frame.arc_progress,
                scale_a(DIVIDER_CRIMSON, alpha),
                &br_diamond,
            );

            // Centerpiece 5-stratum Daimon Eclipse Sigil
            emblem::draw_daimon_sigil(
                &self.resources.d2d_factory,
                &rt,
                center,
                &SigilStyle {
                    radius: 62.0,
                    alpha,
                    ring_rot_rad: (1.0 - frame.arc_progress) * 0.50,
                    blade_rot_rad: (1.0 - frame.arc_progress) * 0.42,
                    blade_spread: (1.0 - frame.arc_progress) * 34.0,
                    eye_open: frame.eye_open,
                    ring_scale: frame.ring_scale,
                    show_aura: true,
                },
            );

            // Classical serif wordmark rising smoothly into place
            let rise = (1.0 - frame.sweep_progress) * 6.0;
            if let Some((layout, metrics)) = self.resources.create_layout(
                "D A I M O N",
                &self.resources.wordmark_format,
                SPLASH_WIDTH_DIP - 48.0,
            ) {
                let wx = (SPLASH_WIDTH_DIP - metrics.widthIncludingTrailingWhitespace) * 0.5;
                rt.DrawTextLayout(
                    D2D_POINT_2F { x: wx, y: 204.0 + rise },
                    &layout,
                    &br_word,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }

            // Star divider beneath wordmark
            let div_half = 40.0 + 115.0 * frame.sweep_progress;
            emblem::draw_star_divider(
                &self.resources.d2d_factory,
                &rt,
                SPLASH_WIDTH_DIP * 0.5 - div_half,
                SPLASH_WIDTH_DIP * 0.5 + div_half,
                248.0,
                3.0 * frame.sweep_progress,
                scale_a(DIVIDER_GOLD, alpha * (0.3 + 0.7 * frame.sweep_progress)),
                &br_diamond,
            );

            if frame.sweep_progress > 0.04 {
                if let Some((layout, metrics)) = self.resources.create_layout(
                    "GUARDIAN  ◇  DAEMON",
                    &self.resources.crest_format,
                    SPLASH_WIDTH_DIP - 48.0,
                ) {
                    let cx = (SPLASH_WIDTH_DIP - metrics.widthIncludingTrailingWhitespace) * 0.5;
                    rt.DrawTextLayout(
                        D2D_POINT_2F { x: cx, y: 256.0 + rise * 0.5 },
                        &layout,
                        &br_crest,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }

                if let Some((layout, metrics)) = self.resources.create_layout(
                    "神魔双生 · 极致轻量游戏输入法",
                    &self.resources.subtitle_format,
                    SPLASH_WIDTH_DIP - 48.0,
                ) {
                    let sx = (SPLASH_WIDTH_DIP - metrics.widthIncludingTrailingWhitespace) * 0.5;
                    rt.DrawTextLayout(
                        D2D_POINT_2F { x: sx, y: 278.0 + rise * 0.5 },
                        &layout,
                        &br_sub,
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

struct SplashGuard;
impl Drop for SplashGuard {
    fn drop(&mut self) {
        SPLASH_RUNNING.store(false, Ordering::Release);
    }
}

/// Plays the Ceremonial Awakening Splash synchronously (~1.45 s) with a
/// re-entrancy guard so multiple splash windows never stack.
pub fn run_dual_arc_splash() -> Result<(), String> {
    if SPLASH_RUNNING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Ok(());
    }
    let _guard = SplashGuard;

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
        assert!(f0.eye_open >= 0.0 && f0.eye_open <= 1.0);

        let f_mid = splash_frame_state(990);
        assert_eq!(f_mid.arc_progress, 1.0);
        assert!(f_mid.sweep_progress > 0.0 && f_mid.sweep_progress < 1.0);
        assert_eq!(f_mid.opacity, 1.0);

        let f_end = splash_frame_state(SPLASH_DURATION_MS);
        assert_eq!(f_end.opacity, 0.0);
    }
}
