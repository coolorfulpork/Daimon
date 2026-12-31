// SPDX-License-Identifier: Apache-2.0
//! Transient native Direct2D + DirectWrite glossy glass status card for
//! `daimon-sync.exe`, visually unified with Daimon IME's PanelUI glass skins.
//!
//! Layout: `308x82` DIPs positioned inside the primary monitor work area above
//! the taskbar with `SetWindowRgn(CreateRoundRectRgn)` for zero gray corner halos,
//! smooth eased progress bar with specular shimmer sweep, diagonal crystal sheen,
//! and 0 MB steady-state RAM (process exits when done).

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_END_CLOSED, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
    D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1LinearGradientBrush,
    ID2D1SolidColorBrush, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_OPTIONS,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_GAMMA_2_2,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_METRICS,
};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMNCRP_DISABLED, DWMWA_NCRENDERING_POLICY};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateRoundRectRgn, DeleteObject, EndPaint, GetMonitorInfoW, MonitorFromPoint,
    SetWindowRgn, MONITORINFO, MONITOR_DEFAULTTOPRIMARY, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, KillTimer, PostMessageW, PostQuitMessage, RegisterClassExW,
    SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    TranslateMessage, CREATESTRUCTW, GWLP_USERDATA, HWND_TOPMOST, LWA_ALPHA, MA_NOACTIVATE, MSG,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_SHOWNOACTIVATE, WM_APP, WM_DESTROY, WM_ERASEBKGND,
    WM_MOUSEACTIVATE, WM_NCCREATE, WM_PAINT, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

const WM_APP_UPDATE: u32 = WM_APP + 1;
const WM_APP_FADE_OUT: u32 = WM_APP + 2;
const WM_APP_QUIT: u32 = WM_APP + 3;
const TIMER_ANIM_ID: usize = 1;
const ANIM_TICK_MS: u32 = 16;

const CLASS_NAME: PCWSTR = w!("DaimonImeSyncCardV2");

/// Card geometry in DIPs (96 DPI).
pub const CARD_WIDTH_DIP: f32 = 308.0;
pub const CARD_HEIGHT_DIP: f32 = 82.0;
const CARD_MARGIN_DIP: f32 = 18.0;
const SLIDE_OFFSET_DIP: f32 = 14.0;
const CORNER_RADIUS_DIP: f32 = 14.0;
const PAD_X_DIP: f32 = 16.0;
const TITLE_Y_DIP: f32 = 14.0;
const STATUS_Y_DIP: f32 = 40.0;
const PROGRESS_HEIGHT_DIP: f32 = 4.0;
const PROGRESS_MARGIN_X_DIP: f32 = 16.0;
const PROGRESS_BOTTOM_OFFSET_DIP: f32 = 12.0;

const ENTER_DURATION_MS: f32 = 170.0;
const EXIT_DURATION_MS: f32 = 180.0;
const TARGET_ALPHA: u8 = 246;

const fn color_rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (r as f32) / 255.0,
        g: (g as f32) / 255.0,
        b: (b as f32) / 255.0,
        a,
    }
}

#[derive(Clone, Copy)]
struct CardPalette {
    night: bool,
    bg_top: D2D1_COLOR_F,
    bg_bot: D2D1_COLOR_F,
    border: D2D1_COLOR_F,
    top_hi: D2D1_COLOR_F,
    title: D2D1_COLOR_F,
    status: D2D1_COLOR_F,
    accent_a: D2D1_COLOR_F,
    accent_b: D2D1_COLOR_F,
    accent_ink: D2D1_COLOR_F,
    track: D2D1_COLOR_F,
}

fn palette_for(theme: &str, opacity_pct: u8) -> CardPalette {
    let smoke = (opacity_pct.clamp(55, 95) as f32) / 100.0;
    match theme.trim() {
        "amethyst_night" | "lunar_frost" => CardPalette {
            night: true,
            bg_top: color_rgba(0x1E, 0x16, 0x32, (smoke + 0.08).min(0.96)),
            bg_bot: color_rgba(0x0A, 0x07, 0x14, (smoke + 0.10).min(0.98)),
            border: color_rgba(0xC8, 0xB0, 0xFF, 0.34),
            top_hi: color_rgba(0xFF, 0xFA, 0xFF, 0.42),
            title: color_rgba(0xF6, 0xF1, 0xFF, 1.0),
            status: color_rgba(0xB8, 0xAE, 0xCE, 1.0),
            accent_a: color_rgba(0xC8, 0xAA, 0xFF, 1.0),
            accent_b: color_rgba(0x7E, 0x54, 0xE0, 1.0),
            accent_ink: color_rgba(0xE8, 0xDC, 0xFF, 1.0),
            track: color_rgba(0xE2, 0xD6, 0xFF, 0.16),
        },
        "ivory_gold" | "aurelia_gold" => CardPalette {
            night: false,
            bg_top: color_rgba(0xFF, 0xFD, 0xF8, (smoke + 0.12).min(0.98)),
            bg_bot: color_rgba(0xF2, 0xEA, 0xDC, (smoke + 0.14).min(0.98)),
            border: color_rgba(0xBA, 0x8E, 0x42, 0.48),
            top_hi: color_rgba(0xFF, 0xFF, 0xFF, 0.85),
            title: color_rgba(0x1E, 0x17, 0x1C, 1.0),
            status: color_rgba(0x5C, 0x52, 0x56, 1.0),
            accent_a: color_rgba(0xDC, 0x50, 0x6A, 1.0),
            accent_b: color_rgba(0xA4, 0x20, 0x3C, 1.0),
            accent_ink: color_rgba(0xA4, 0x20, 0x3C, 1.0),
            track: color_rgba(0x28, 0x1E, 0x1A, 0.14),
        },
        _ => CardPalette {
            night: true,
            bg_top: color_rgba(0x12, 0x08, 0x0C, (smoke + 0.10).min(0.97)),
            bg_bot: color_rgba(0x05, 0x03, 0x05, (smoke + 0.12).min(0.99)),
            border: color_rgba(0xD8, 0x24, 0x38, 0.44),
            top_hi: color_rgba(0xFF, 0xDC, 0xE2, 0.36),
            title: color_rgba(0xF8, 0xF1, 0xF2, 1.0),
            status: color_rgba(0xB8, 0xA6, 0xAA, 1.0),
            accent_a: color_rgba(0xE0, 0x1B, 0x32, 1.0),
            accent_b: color_rgba(0x82, 0x07, 0x15, 1.0),
            accent_ink: color_rgba(0xFF, 0xC8, 0xD2, 1.0),
            track: color_rgba(0xFF, 0xD8, 0xDE, 0.14),
        },
    }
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
        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F { x: 0.0, y: y0 },
            endPoint: D2D_POINT_2F { x: 0.0, y: y1 },
        };
        rt.CreateLinearGradientBrush(&props, None, &col).ok()
    }
}

fn make_hgrad(
    rt: &ID2D1HwndRenderTarget,
    x0: f32,
    x1: f32,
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
            startPoint: D2D_POINT_2F { x: x0, y: 0.0 },
            endPoint: D2D_POINT_2F { x: x1, y: 0.0 },
        };
        rt.CreateLinearGradientBrush(&props, None, &col).ok()
    }
}

#[derive(Debug, Clone)]
struct CardSnapshot {
    title: String,
    status: String,
    progress: f32,
    theme: String,
    glass_opacity: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnimPhase {
    Entering,
    Idle,
    Exiting,
}

/// Handle to the active bottom-right `SyncCard` UI thread.
pub struct SyncCard {
    hwnd_raw: isize,
    state: Arc<Mutex<CardSnapshot>>,
    thread: Option<JoinHandle<()>>,
}

impl SyncCard {
    /// Spawns the transient `308x82` DIP glass status card with default theme.
    #[allow(dead_code)]
    pub fn start(title: &str, status: &str, initial_progress: f32) -> Result<Self, String> {
        Self::start_themed(title, status, initial_progress, "crimson_obsidian", 82)
    }

    /// Spawns the transient `308x82` DIP glass status card matching the active Daimon skin.
    pub fn start_themed(
        title: &str,
        status: &str,
        initial_progress: f32,
        theme: &str,
        glass_opacity: u8,
    ) -> Result<Self, String> {
        let state = Arc::new(Mutex::new(CardSnapshot {
            title: title.to_owned(),
            status: status.to_owned(),
            progress: clamp_progress(initial_progress),
            theme: theme.to_owned(),
            glass_opacity: glass_opacity.clamp(55, 95),
        }));
        let state_thread = Arc::clone(&state);
        let (tx, rx) = mpsc::sync_channel::<Result<isize, String>>(1);

        let thread = thread::Builder::new()
            .name("daimon-sync-card".to_owned())
            .spawn(move || run_card_thread(state_thread, tx))
            .map_err(|e| format!("failed to spawn sync card thread: {e}"))?;

        let hwnd_raw = rx
            .recv()
            .map_err(|_| "sync card thread exited before initialization".to_owned())??;

        Ok(Self {
            hwnd_raw,
            state,
            thread: Some(thread),
        })
    }

    /// Updates status text and progress fraction (`0.0..=1.0`).
    pub fn update(&self, status: &str, progress: f32) {
        if let Ok(mut guard) = self.state.lock() {
            guard.status = status.to_owned();
            guard.progress = clamp_progress(progress);
        }
        let hwnd = HWND(self.hwnd_raw as *mut c_void);
        unsafe {
            let _ = PostMessageW(hwnd, WM_APP_UPDATE, WPARAM(0), LPARAM(0));
        }
    }

    /// Holds the final state briefly, triggers fade-out, destroys the window, and joins.
    pub fn finish_and_close(mut self, hold: Duration) {
        if !hold.is_zero() {
            thread::sleep(hold);
        }
        let hwnd = HWND(self.hwnd_raw as *mut c_void);
        unsafe {
            let _ = PostMessageW(hwnd, WM_APP_FADE_OUT, WPARAM(0), LPARAM(0));
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }

    /// Immediately closes the card without fade-out hold.
    pub fn close_now(&mut self) {
        let hwnd = HWND(self.hwnd_raw as *mut c_void);
        unsafe {
            let _ = PostMessageW(hwnd, WM_APP_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for SyncCard {
    fn drop(&mut self) {
        if self.thread.is_some() {
            self.close_now();
        }
    }
}

/// Runs the standalone `--demo-card` showcase (~2.2 s total lifetime) and exits cleanly.
pub fn run_demo_card() -> Result<(), String> {
    let card = SyncCard::start_themed(
        "Daimon 词库同步",
        "正在连接本地同步通道...",
        0.14,
        "crimson_obsidian",
        84,
    )?;
    thread::sleep(Duration::from_millis(450));
    card.update("正在合并雾凇基础词库与扩展语料...", 0.52);
    thread::sleep(Duration::from_millis(550));
    card.update("正在原子写入版本化 .ddict 快照...", 0.84);
    thread::sleep(Duration::from_millis(520));
    card.update("词库快照已热切换完成", 1.0);
    card.finish_and_close(Duration::from_millis(650));
    Ok(())
}

/// Computes the bottom-right window origin inside `work_area` (above the taskbar)
/// with an optional vertical `slide_y_px` offset for entry animation.
pub fn compute_bottom_right_position(
    work_area: RECT,
    win_w: i32,
    win_h: i32,
    margin_px: i32,
    slide_y_px: i32,
) -> (i32, i32) {
    let x = (work_area.right - win_w - margin_px).max(work_area.left + margin_px);
    let base_y = (work_area.bottom - win_h - margin_px).max(work_area.top + margin_px);
    let y = (base_y + slide_y_px).min(work_area.bottom - win_h);
    (x, y)
}

fn clamp_progress(p: f32) -> f32 {
    if p.is_finite() {
        p.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn ease_out_cubic(t: f32) -> f32 {
    let clamped = t.clamp(0.0, 1.0);
    1.0 - (1.0 - clamped).powi(3)
}

struct CardResources {
    d2d_factory: ID2D1Factory,
    dwrite_factory: IDWriteFactory,
    title_format: IDWriteTextFormat,
    status_format: IDWriteTextFormat,
    percent_format: IDWriteTextFormat,
    render_target: Option<ID2D1HwndRenderTarget>,
    rt_size: (u32, u32),
    dpi: f32,
}

impl CardResources {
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
        let mono = w!("Consolas");

        let title_format = unsafe {
            dwrite_factory
                .CreateTextFormat(
                    font,
                    None,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    13.0,
                    locale,
                )
                .map_err(|e| format!("CreateTextFormat(title) failed: {e}"))?
        };
        let status_format = unsafe {
            dwrite_factory
                .CreateTextFormat(
                    font,
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    11.2,
                    locale,
                )
                .map_err(|e| format!("CreateTextFormat(status) failed: {e}"))?
        };
        let percent_format = unsafe {
            dwrite_factory
                .CreateTextFormat(
                    mono,
                    None,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    11.5,
                    locale,
                )
                .map_err(|e| format!("CreateTextFormat(percent) failed: {e}"))?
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
            title_format,
            status_format,
            percent_format,
            render_target: None,
            rt_size: (0, 0),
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
            if self.rt_size != (size.width, size.height) {
                unsafe {
                    let _ = rt.Resize(&size);
                }
                self.rt_size = (size.width, size.height);
            }
            unsafe {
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
                .CreateTextLayout(&wide, format, max_w, 28.0)
                .ok()?
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            layout.GetMetrics(&mut metrics).ok()?;
        }
        Some((layout, metrics))
    }
}

struct CardWindowState {
    snapshot: Arc<Mutex<CardSnapshot>>,
    resources: CardResources,
    work_area: RECT,
    win_w_px: i32,
    win_h_px: i32,
    margin_px: i32,
    slide_px: i32,
    phase: AnimPhase,
    phase_start: Instant,
    born_at: Instant,
    display_progress: f32,
    last_tick: Instant,
}

impl CardWindowState {
    fn apply_frame(&mut self, hwnd: HWND, slide_y_px: i32, alpha: u8) {
        let (x, y) = compute_bottom_right_position(
            self.work_area,
            self.win_w_px,
            self.win_h_px,
            self.margin_px,
            slide_y_px,
        );
        unsafe {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                x,
                y,
                self.win_w_px,
                self.win_h_px,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }

    fn tick_animation(&mut self, hwnd: HWND) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32().clamp(0.001, 0.08);
        self.last_tick = now;

        let target_p = self
            .snapshot
            .lock()
            .map(|g| clamp_progress(g.progress))
            .unwrap_or(self.display_progress);
        let k = 1.0 - (-9.5 * dt).exp();
        self.display_progress += (target_p - self.display_progress) * k;

        let elapsed_ms = self.phase_start.elapsed().as_secs_f32() * 1000.0;
        match self.phase {
            AnimPhase::Entering => {
                let t = (elapsed_ms / ENTER_DURATION_MS).clamp(0.0, 1.0);
                let eased = ease_out_cubic(t);
                let offset = ((1.0 - eased) * (self.slide_px as f32)).round() as i32;
                let alpha = (eased * (TARGET_ALPHA as f32)).round() as u8;
                self.apply_frame(hwnd, offset, alpha);
                if t >= 1.0 {
                    self.phase = AnimPhase::Idle;
                }
            }
            AnimPhase::Idle => {}
            AnimPhase::Exiting => {
                let t = (elapsed_ms / EXIT_DURATION_MS).clamp(0.0, 1.0);
                let eased = ease_out_cubic(t);
                let alpha = ((1.0 - eased) * (TARGET_ALPHA as f32)).round() as u8;
                let offset = (eased * ((self.slide_px / 2) as f32)).round() as i32;
                self.apply_frame(hwnd, offset, alpha);
                if t >= 1.0 {
                    unsafe {
                        let _ = KillTimer(hwnd, TIMER_ANIM_ID);
                        let _ = DestroyWindow(hwnd);
                    }
                    return;
                }
            }
        }
        self.paint(hwnd);
    }

    fn paint(&mut self, hwnd: HWND) {
        let snap = match self.snapshot.lock() {
            Ok(g) => g.clone(),
            Err(_) => return,
        };
        let rt = match self.resources.ensure_target(
            hwnd,
            self.win_w_px.max(1) as u32,
            self.win_h_px.max(1) as u32,
        ) {
            Ok(rt) => rt,
            Err(_) => return,
        };

        let pal = palette_for(&snap.theme, snap.glass_opacity);
        let t_s = self.born_at.elapsed().as_secs_f32();
        let dip_w = CARD_WIDTH_DIP;
        let dip_h = CARD_HEIGHT_DIP;
        let shown_p = clamp_progress(self.display_progress);
        let pct = (clamp_progress(snap.progress) * 100.0).round() as u32;
        let pct_label = format!("{pct}%");

        let make_brush = |c: D2D1_COLOR_F| -> Option<ID2D1SolidColorBrush> {
            unsafe { rt.CreateSolidColorBrush(&c, None).ok() }
        };

        let (
            Some(border_brush),
            Some(top_hi_brush),
            Some(title_brush),
            Some(status_brush),
            Some(percent_brush),
            Some(track_brush),
            Some(orb_brush),
            Some(orb_glow_brush),
            Some(sheen_brush),
            Some(shim_brush),
        ) = (
            make_brush(pal.border),
            make_brush(pal.top_hi),
            make_brush(pal.title),
            make_brush(pal.status),
            make_brush(pal.accent_ink),
            make_brush(pal.track),
            make_brush(pal.accent_a),
            make_brush(D2D1_COLOR_F { a: 0.34, ..pal.accent_a }),
            make_brush(color_rgba(0xFF, 0xFF, 0xFF, if pal.night { 0.055 } else { 0.24 })),
            make_brush(color_rgba(0xFF, 0xFA, 0xFC, 0.72)),
        )
        else {
            return;
        };

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&pal.bg_bot));

            let card_rect = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: 0.5,
                    top: 0.5,
                    right: dip_w - 0.5,
                    bottom: dip_h - 0.5,
                },
                radiusX: CORNER_RADIUS_DIP,
                radiusY: CORNER_RADIUS_DIP,
            };
            if let Some(bg_grad) = make_vgrad(&rt, 0.0, dip_h, pal.bg_top, pal.bg_bot) {
                rt.FillRoundedRectangle(&card_rect, &bg_grad);
            }

            // Diagonal glossy crystal sheen band
            if let Ok(geom) = self.resources.d2d_factory.CreatePathGeometry() {
                if let Ok(sink) = geom.Open() {
                    sink.BeginFigure(D2D_POINT_2F { x: dip_w * 0.06, y: 0.0 }, D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(D2D_POINT_2F { x: dip_w * 0.42, y: 0.0 });
                    sink.AddLine(D2D_POINT_2F { x: dip_w * 0.22, y: dip_h });
                    sink.AddLine(D2D_POINT_2F { x: dip_w * -0.06, y: dip_h });
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    let _ = sink.Close();
                    rt.FillGeometry(&geom, &sheen_brush, None);
                }
            }

            // Top specular highlight line + crisp glass rim
            if let Some(hi_grad) = make_hgrad(
                &rt,
                22.0,
                dip_w - 22.0,
                color_rgba(0xFF, 0xFF, 0xFF, 0.0),
                pal.top_hi,
            ) {
                rt.DrawLine(
                    D2D_POINT_2F { x: 22.0, y: 1.2 },
                    D2D_POINT_2F { x: dip_w - 22.0, y: 1.2 },
                    &hi_grad,
                    1.2,
                    None,
                );
            } else {
                rt.DrawLine(
                    D2D_POINT_2F { x: 20.0, y: 1.2 },
                    D2D_POINT_2F { x: dip_w - 20.0, y: 1.2 },
                    &top_hi_brush,
                    1.0,
                    None,
                );
            }
            rt.DrawRoundedRectangle(&card_rect, &border_brush, 1.0, None);

            // Breathing accent orb
            let pulse = 0.5 + 0.5 * (t_s * 4.2).sin();
            let orb_c = D2D_POINT_2F {
                x: PAD_X_DIP + 4.5,
                y: TITLE_Y_DIP + 9.0,
            };
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: orb_c,
                    radiusX: 5.5 + pulse * 3.0,
                    radiusY: 5.5 + pulse * 3.0,
                },
                &orb_glow_brush,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: orb_c,
                    radiusX: 3.6,
                    radiusY: 3.6,
                },
                &orb_brush,
            );

            if let Some((layout, _)) = self.resources.create_layout(
                &snap.title,
                &self.resources.title_format,
                dip_w - PAD_X_DIP * 2.0 - 62.0,
            ) {
                rt.DrawTextLayout(
                    D2D_POINT_2F {
                        x: PAD_X_DIP + 15.0,
                        y: TITLE_Y_DIP,
                    },
                    &layout,
                    &title_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }

            if let Some((layout, metrics)) =
                self.resources
                    .create_layout(&pct_label, &self.resources.percent_format, 48.0)
            {
                let px = dip_w - PAD_X_DIP - metrics.widthIncludingTrailingWhitespace;
                rt.DrawTextLayout(
                    D2D_POINT_2F {
                        x: px,
                        y: TITLE_Y_DIP + 1.5,
                    },
                    &layout,
                    &percent_brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }

            if let Some((layout, _)) = self.resources.create_layout(
                &snap.status,
                &self.resources.status_format,
                dip_w - PAD_X_DIP * 2.0,
            ) {
                rt.DrawTextLayout(
                    D2D_POINT_2F {
                        x: PAD_X_DIP,
                        y: STATUS_Y_DIP,
                    },
                    &layout,
                    &status_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }

            // Glass gradient progress bar + sweeping specular shimmer
            let bar_left = PROGRESS_MARGIN_X_DIP;
            let bar_right = dip_w - PROGRESS_MARGIN_X_DIP;
            let bar_bottom = dip_h - PROGRESS_BOTTOM_OFFSET_DIP;
            let bar_top = bar_bottom - PROGRESS_HEIGHT_DIP;
            let bar_r = PROGRESS_HEIGHT_DIP * 0.5;

            let track = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: bar_left,
                    top: bar_top,
                    right: bar_right,
                    bottom: bar_bottom,
                },
                radiusX: bar_r,
                radiusY: bar_r,
            };
            rt.FillRoundedRectangle(&track, &track_brush);

            let fill_w = (bar_right - bar_left) * shown_p;
            if fill_w > 1.0 {
                let fill_r = (bar_left + fill_w).min(bar_right);
                let fill = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: bar_left,
                        top: bar_top,
                        right: fill_r,
                        bottom: bar_bottom,
                    },
                    radiusX: bar_r,
                    radiusY: bar_r,
                };
                if let Some(pg) = make_hgrad(&rt, bar_left, fill_r, pal.accent_b, pal.accent_a) {
                    rt.FillRoundedRectangle(&fill, &pg);
                } else {
                    rt.FillRoundedRectangle(&fill, &orb_brush);
                }
                // Moving shimmer streak
                let sweep = ((t_s * 0.95) % 1.0) * (fill_w + 42.0) - 21.0;
                let s0 = (bar_left + sweep - 14.0).max(bar_left);
                let s1 = (bar_left + sweep + 14.0).min(fill_r);
                if s1 > s0 + 1.0 {
                    let sr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: s0,
                            top: bar_top,
                            right: s1,
                            bottom: bar_bottom,
                        },
                        radiusX: bar_r,
                        radiusY: bar_r,
                    };
                    rt.FillRoundedRectangle(&sr, &shim_brush);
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
        WM_APP_UPDATE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut CardWindowState;
            if !ptr.is_null() {
                (*ptr).paint(hwnd);
            }
            LRESULT(0)
        }
        WM_APP_FADE_OUT => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut CardWindowState;
            if !ptr.is_null() {
                let ws = &mut *ptr;
                ws.phase = AnimPhase::Exiting;
                ws.phase_start = Instant::now();
                let _ = SetTimer(hwnd, TIMER_ANIM_ID, ANIM_TICK_MS, None);
            } else {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_APP_QUIT => {
            let _ = KillTimer(hwnd, TIMER_ANIM_ID);
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_ANIM_ID {
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut CardWindowState;
                if !ptr.is_null() {
                    (*ptr).tick_animation(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut CardWindowState;
            if !ptr.is_null() {
                (*ptr).paint(hwnd);
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(hwnd, TIMER_ANIM_ID);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn disable_dwm_nc_rendering(hwnd: HWND) {
    let nc_policy = DWMNCRP_DISABLED;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            &nc_policy as *const _ as *const c_void,
            size_of::<i32>() as u32,
        );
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

fn run_card_thread(
    snapshot: Arc<Mutex<CardSnapshot>>,
    ready_tx: mpsc::SyncSender<Result<isize, String>>,
) {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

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

    let hwnd = match unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE
                | WS_EX_TOPMOST
                | WS_EX_TOOLWINDOW
                | WS_EX_TRANSPARENT
                | WS_EX_LAYERED,
            CLASS_NAME,
            w!("Daimon Sync"),
            WS_POPUP,
            0,
            0,
            CARD_WIDTH_DIP as i32,
            CARD_HEIGHT_DIP as i32,
            HWND::default(),
            None,
            hinstance,
            None,
        )
    } {
        Ok(h) => h,
        Err(e) => {
            let _ = ready_tx.send(Err(format!("CreateWindowExW failed: {e}")));
            return;
        }
    };

    disable_dwm_nc_rendering(hwnd);

    let resources = match CardResources::new(hwnd) {
        Ok(r) => r,
        Err(e) => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            let _ = ready_tx.send(Err(e));
            return;
        }
    };

    let scale = (resources.dpi / 96.0).max(1.0);
    let win_w_px = (CARD_WIDTH_DIP * scale).ceil() as i32;
    let win_h_px = (CARD_HEIGHT_DIP * scale).ceil() as i32;
    let rad_px = (CORNER_RADIUS_DIP * 2.0 * scale).round() as i32;
    let margin_px = (CARD_MARGIN_DIP * scale).round() as i32;
    let slide_px = (SLIDE_OFFSET_DIP * scale).round() as i32;
    let work_area = primary_work_area();

    unsafe {
        let rgn = CreateRoundRectRgn(0, 0, win_w_px + 1, win_h_px + 1, rad_px, rad_px);
        if !rgn.is_invalid() && SetWindowRgn(hwnd, rgn, false) == 0 {
            let _ = DeleteObject(rgn);
        }
    }

    let now = Instant::now();
    let init_p = snapshot.lock().map(|g| clamp_progress(g.progress)).unwrap_or(0.0);
    let mut state = Box::new(CardWindowState {
        snapshot,
        resources,
        work_area,
        win_w_px,
        win_h_px,
        margin_px,
        slide_px,
        phase: AnimPhase::Entering,
        phase_start: now,
        born_at: now,
        display_progress: init_p,
        last_tick: now,
    });

    unsafe {
        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            (&mut *state as *mut CardWindowState) as isize,
        );
    }

    state.apply_frame(hwnd, slide_px, 0);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    state.paint(hwnd);
    unsafe {
        let _ = SetTimer(hwnd, TIMER_ANIM_ID, ANIM_TICK_MS, None);
    }

    let _ = ready_tx.send(Ok(hwnd.0 as isize));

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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bottom_right_position_stays_inside_work_area_above_taskbar() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1032,
        };
        let (x, y) = compute_bottom_right_position(work, 308, 82, 18, 0);
        assert_eq!(x, 1920 - 308 - 18);
        assert_eq!(y, 1032 - 82 - 18);
        assert!(y + 82 <= work.bottom);

        let (x_slide, y_slide) = compute_bottom_right_position(work, 308, 82, 18, 14);
        assert_eq!(x_slide, x);
        assert_eq!(y_slide, y + 14);
        assert!(y_slide + 82 <= work.bottom);
    }

    #[test]
    fn progress_and_easing_are_bounded() {
        assert_eq!(clamp_progress(-0.5), 0.0);
        assert_eq!(clamp_progress(1.5), 1.0);
        assert_eq!(clamp_progress(f32::NAN), 0.0);
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert!(ease_out_cubic(0.5) > 0.5);
    }
}
