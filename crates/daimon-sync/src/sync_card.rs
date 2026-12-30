// SPDX-License-Identifier: Apache-2.0
//! Transient native Direct2D + DirectWrite + DWM rounded bottom-right status card
//! for `daimon-sync.exe` per `docs/MOTION_SPEC.md`.
//!
//! Layout: `280x68` DIPs positioned inside the primary monitor work area above
//! the taskbar, created with `WS_POPUP` and
//! `WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT`.
//! Renders status text and a 2 px progress hairline, animates a subtle 12 px
//! slide-up on entry and fades out cleanly on exit so steady-state RAM is 0 MB.

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
    D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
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

const CLASS_NAME: PCWSTR = w!("DaimonImeSyncCard");

/// Card geometry in DIPs (96 DPI).
pub const CARD_WIDTH_DIP: f32 = 280.0;
pub const CARD_HEIGHT_DIP: f32 = 68.0;
const CARD_MARGIN_DIP: f32 = 16.0;
const SLIDE_OFFSET_DIP: f32 = 12.0;
const CORNER_RADIUS_DIP: f32 = 10.0;
const PAD_X_DIP: f32 = 14.0;
const TITLE_Y_DIP: f32 = 11.0;
const STATUS_Y_DIP: f32 = 34.0;
const PROGRESS_HEIGHT_DIP: f32 = 2.0;
const PROGRESS_MARGIN_X_DIP: f32 = 14.0;
const PROGRESS_BOTTOM_OFFSET_DIP: f32 = 10.0;

const ENTER_DURATION_MS: f32 = 160.0;
const EXIT_DURATION_MS: f32 = 180.0;
const TARGET_ALPHA: u8 = 238;

const fn color_rgb(r: u8, g: u8, b: u8) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (r as f32) / 255.0,
        g: (g as f32) / 255.0,
        b: (b as f32) / 255.0,
        a: 1.0,
    }
}

const BG_COLOR: D2D1_COLOR_F = color_rgb(0x1C, 0x1E, 0x26);
const BORDER_COLOR: D2D1_COLOR_F = color_rgb(0x3B, 0x42, 0x54);
const TITLE_COLOR: D2D1_COLOR_F = color_rgb(0xF2, 0xF5, 0xFA);
const STATUS_COLOR: D2D1_COLOR_F = color_rgb(0xA8, 0xB3, 0xC8);
const PERCENT_COLOR: D2D1_COLOR_F = color_rgb(0x8A, 0xB4, 0xF8);
const TRACK_COLOR: D2D1_COLOR_F = color_rgb(0x2D, 0x33, 0x43);
const PROGRESS_COLOR: D2D1_COLOR_F = color_rgb(0x6E, 0xA8, 0xFE);

#[derive(Debug, Clone)]
struct CardSnapshot {
    title: String,
    status: String,
    progress: f32,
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
    /// Spawns the transient `280x68` DIP status card on a dedicated UI thread.
    pub fn start(title: &str, status: &str, initial_progress: f32) -> Result<Self, String> {
        let state = Arc::new(Mutex::new(CardSnapshot {
            title: title.to_owned(),
            status: status.to_owned(),
            progress: clamp_progress(initial_progress),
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

    /// Updates status text and 2 px progress hairline fraction (`0.0..=1.0`).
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

/// Runs the standalone `--demo-card` showcase (~1.8 s total lifetime) and exits cleanly.
pub fn run_demo_card() -> Result<(), String> {
    let card = SyncCard::start("Daimon 词库同步", "正在连接本地同步通道...", 0.12)?;
    thread::sleep(Duration::from_millis(380));
    card.update("正在合并基础词库与增量语料...", 0.48);
    thread::sleep(Duration::from_millis(420));
    card.update("正在原子写入 active.ddict 快照...", 0.82);
    thread::sleep(Duration::from_millis(380));
    card.update("词库快照已热切换完成", 1.0);
    card.finish_and_close(Duration::from_millis(440));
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
                    11.5,
                    locale,
                )
                .map_err(|e| format!("CreateTextFormat(status) failed: {e}"))?
        };
        let percent_format = unsafe {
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
                    unsafe {
                        let _ = KillTimer(hwnd, TIMER_ANIM_ID);
                    }
                }
            }
            AnimPhase::Idle => unsafe {
                let _ = KillTimer(hwnd, TIMER_ANIM_ID);
            },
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
                }
            }
        }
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

        let make_brush = |c: D2D1_COLOR_F| -> Option<ID2D1SolidColorBrush> {
            unsafe { rt.CreateSolidColorBrush(&c, None).ok() }
        };

        let (
            Some(bg_brush),
            Some(border_brush),
            Some(title_brush),
            Some(status_brush),
            Some(percent_brush),
            Some(track_brush),
            Some(progress_brush),
        ) = (
            make_brush(BG_COLOR),
            make_brush(BORDER_COLOR),
            make_brush(TITLE_COLOR),
            make_brush(STATUS_COLOR),
            make_brush(PERCENT_COLOR),
            make_brush(TRACK_COLOR),
            make_brush(PROGRESS_COLOR),
        )
        else {
            return;
        };

        let dip_w = CARD_WIDTH_DIP;
        let dip_h = CARD_HEIGHT_DIP;
        let pct = (clamp_progress(snap.progress) * 100.0).round() as u32;
        let pct_label = format!("{pct}%");

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&BG_COLOR));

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
            rt.FillRoundedRectangle(&card_rect, &bg_brush);
            rt.DrawRoundedRectangle(&card_rect, &border_brush, 1.0, None);

            if let Some((layout, _)) = self.resources.create_layout(
                &snap.title,
                &self.resources.title_format,
                dip_w - PAD_X_DIP * 2.0 - 44.0,
            ) {
                rt.DrawTextLayout(
                    D2D_POINT_2F {
                        x: PAD_X_DIP,
                        y: TITLE_Y_DIP,
                    },
                    &layout,
                    &title_brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }

            if let Some((layout, metrics)) =
                self.resources
                    .create_layout(&pct_label, &self.resources.percent_format, 44.0)
            {
                let px = dip_w - PAD_X_DIP - metrics.widthIncludingTrailingWhitespace;
                rt.DrawTextLayout(
                    D2D_POINT_2F {
                        x: px,
                        y: TITLE_Y_DIP + 1.0,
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
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }

            // 2 px progress hairline along the bottom edge.
            let bar_left = PROGRESS_MARGIN_X_DIP;
            let bar_right = dip_w - PROGRESS_MARGIN_X_DIP;
            let bar_bottom = dip_h - PROGRESS_BOTTOM_OFFSET_DIP;
            let bar_top = bar_bottom - PROGRESS_HEIGHT_DIP;

            let track = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: bar_left,
                    top: bar_top,
                    right: bar_right,
                    bottom: bar_bottom,
                },
                radiusX: 1.0,
                radiusY: 1.0,
            };
            rt.FillRoundedRectangle(&track, &track_brush);

            let fill_w = (bar_right - bar_left) * clamp_progress(snap.progress);
            if fill_w > 0.5 {
                let fill = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: bar_left,
                        top: bar_top,
                        right: (bar_left + fill_w).min(bar_right),
                        bottom: bar_bottom,
                    },
                    radiusX: 1.0,
                    radiusY: 1.0,
                };
                rt.FillRoundedRectangle(&fill, &progress_brush);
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

fn try_apply_dwm_chrome(hwnd: HWND) {
    // Rounded corners + dark immersive frame + transient frosted backdrop (Windows 11).
    // Unsupported attributes are ignored gracefully on Windows 10.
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

    try_apply_dwm_chrome(hwnd);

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
    let margin_px = (CARD_MARGIN_DIP * scale).round() as i32;
    let slide_px = (SLIDE_OFFSET_DIP * scale).round() as i32;
    let work_area = primary_work_area();

    let mut state = Box::new(CardWindowState {
        snapshot,
        resources,
        work_area,
        win_w_px,
        win_h_px,
        margin_px,
        slide_px,
        phase: AnimPhase::Entering,
        phase_start: Instant::now(),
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

    // Clear userdata pointer before dropping boxed window state.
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
            bottom: 1032, // 48 px taskbar at bottom
        };
        let (x, y) = compute_bottom_right_position(work, 280, 68, 16, 0);
        assert_eq!(x, 1920 - 280 - 16);
        assert_eq!(y, 1032 - 68 - 16);
        assert!(y + 68 <= work.bottom);

        let (x_slide, y_slide) = compute_bottom_right_position(work, 280, 68, 16, 12);
        assert_eq!(x_slide, x);
        assert_eq!(y_slide, y + 12);
        assert!(y_slide + 68 <= work.bottom);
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
