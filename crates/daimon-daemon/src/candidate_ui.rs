// SPDX-License-Identifier: Apache-2.0
//! Native borderless candidate window rendered with Win32 + Direct2D + DirectWrite.
//!
//! Runs on a dedicated event-driven UI thread (`GetMessageW`) to maintain 0% CPU
//! when idle. Always created with `WS_POPUP` and
//! `WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW` so it never steals focus
//! from host applications or games.

use crate::aux_provider::AuxSlot;
use daimon_ipc::protocol::{CaretRect, CompositionState, InputMode};
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
    D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_FACTORY_OPTIONS,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_METRICS, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
    PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, PostMessageW,
    PostQuitMessage, RegisterClassExW, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    TranslateMessage, CREATESTRUCTW, GWLP_USERDATA, HWND_TOPMOST, MA_NOACTIVATE, MSG,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE, WM_APP, WM_DESTROY,
    WM_ERASEBKGND, WM_MOUSEACTIVATE, WM_NCCREATE, WM_PAINT, WNDCLASSEXW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

const WM_APP_UPDATE: u32 = WM_APP + 1;
const WM_APP_QUIT: u32 = WM_APP + 2;

const CLASS_NAME: PCWSTR = w!("DaimonImeCandidateWindow");

// Layout constants in DIPs (device-independent pixels at 96 DPI).
const PAD_X: f32 = 12.0;
const PAD_Y: f32 = 8.0;
const PREEDIT_HEIGHT: f32 = 22.0;
const DIVIDER_GAP: f32 = 6.0;
const CANDIDATE_ROW_HEIGHT: f32 = 30.0;
const AUX_DIVIDER_GAP: f32 = 6.0;
const AUX_ROW_HEIGHT: f32 = 24.0;
const AUX_LABEL_GAP: f32 = 8.0;
const CANDIDATE_GAP: f32 = 10.0;
const ITEM_PAD_X: f32 = 8.0;
const ITEM_PAD_Y: f32 = 3.0;
const CORNER_RADIUS: f32 = 10.0;
const ITEM_RADIUS: f32 = 6.0;
const MIN_WIDTH: f32 = 180.0;
const MAX_WIDTH: f32 = 760.0;
const MONITOR_MARGIN: i32 = 8;
const CARET_OFFSET_Y: i32 = 6;

const fn color_rgb(r: u8, g: u8, b: u8) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (r as f32) / 255.0,
        g: (g as f32) / 255.0,
        b: (b as f32) / 255.0,
        a: 1.0,
    }
}

const BG_COLOR: D2D1_COLOR_F = color_rgb(0x1E, 0x1E, 0x24);
const BORDER_COLOR: D2D1_COLOR_F = color_rgb(0x3A, 0x3A, 0x48);
const DIVIDER_COLOR: D2D1_COLOR_F = color_rgb(0x2E, 0x2E, 0x3A);
const PREEDIT_COLOR: D2D1_COLOR_F = color_rgb(0xC8, 0xD3, 0xF5);
const MODE_COLOR: D2D1_COLOR_F = color_rgb(0x7E, 0x86, 0x9C);
const INDEX_COLOR: D2D1_COLOR_F = color_rgb(0x8A, 0x90, 0xA2);
const INDEX_SEL_COLOR: D2D1_COLOR_F = color_rgb(0x8A, 0xB4, 0xF8);
const TEXT_COLOR: D2D1_COLOR_F = color_rgb(0xF2, 0xF4, 0xF8);
const TEXT_SEL_COLOR: D2D1_COLOR_F = color_rgb(0xFF, 0xFF, 0xFF);
const HIGHLIGHT_BG: D2D1_COLOR_F = color_rgb(0x2F, 0x4C, 0x7A);
const AUX_TEXT_COLOR: D2D1_COLOR_F = color_rgb(0xD4, 0xDC, 0xF0);
const AUX_SHIMMER_COLOR: D2D1_COLOR_F = color_rgb(0x6B, 0x9B, 0xF5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiSnapshot {
    pub composition: Option<CompositionState>,
    pub caret: CaretRect,
    pub mode: InputMode,
    pub uiless: bool,
    pub has_focus: bool,
    pub aux_slot: Option<AuxSlot>,
}

fn compute_window_dip_height(has_candidates: bool, has_aux_slot: bool) -> f32 {
    let base_h = if has_candidates {
        PAD_Y * 2.0 + PREEDIT_HEIGHT + DIVIDER_GAP + CANDIDATE_ROW_HEIGHT
    } else {
        PAD_Y * 2.0 + PREEDIT_HEIGHT
    };
    if has_aux_slot {
        base_h + AUX_DIVIDER_GAP + AUX_ROW_HEIGHT
    } else {
        base_h
    }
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

struct WindowState {
    snapshot: Arc<Mutex<UiSnapshot>>,
    resources: WindowResources,
    last_width_px: u32,
    last_height_px: u32,
    last_visible: bool,
    last_rendered: Option<RenderSnapshotKey>,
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
        return;
    }

    let comp = match snap.composition.as_ref() {
        Some(c) if is_snapshot_visible(&snap) => c,
        _ => {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            ws.last_visible = false;
            ws.last_rendered = None;
            return;
        }
    };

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
        row_w += item_w;
        if i + 1 < comp.candidates.len() {
            row_w += CANDIDATE_GAP;
        }
    }

    // Measure desired DIP width solely from preedit + top 1..7 candidates so
    // the dedicated bottom AuxSlot row never widens or shifts local candidates.
    let badge_reserve = 36.0;
    let dip_w = (PAD_X * 2.0 + (preedit_w + badge_reserve).max(row_w)).clamp(MIN_WIDTH, MAX_WIDTH);
    let dip_h = compute_window_dip_height(!comp.candidates.is_empty(), snap.aux_slot.is_some());

    let win_w = (dip_w * scale).ceil() as i32;
    let win_h = (dip_h * scale).ceil() as i32;
    ws.last_width_px = win_w.max(1) as u32;
    ws.last_height_px = win_h.max(1) as u32;

    let (x, y) = compute_clamped_position(snap.caret, win_w, win_h);

    unsafe {
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            x,
            y,
            win_w,
            win_h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    let painted = paint_window(hwnd, ws, &snap, comp, dip_w, dip_h);
    ws.last_visible = true;
    ws.last_rendered = if painted { Some(render_key) } else { None };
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

    let make_brush = |c: D2D1_COLOR_F| -> Option<ID2D1SolidColorBrush> {
        unsafe { rt.CreateSolidColorBrush(&c, None).ok() }
    };

    let (
        Some(bg_brush),
        Some(border_brush),
        Some(div_brush),
        Some(pre_brush),
        Some(mode_brush),
        Some(idx_brush),
        Some(idx_sel_brush),
        Some(txt_brush),
        Some(txt_sel_brush),
        Some(hi_brush),
        Some(aux_txt_brush),
        Some(aux_shimmer_brush),
    ) = (
        make_brush(BG_COLOR),
        make_brush(BORDER_COLOR),
        make_brush(DIVIDER_COLOR),
        make_brush(PREEDIT_COLOR),
        make_brush(MODE_COLOR),
        make_brush(INDEX_COLOR),
        make_brush(INDEX_SEL_COLOR),
        make_brush(TEXT_COLOR),
        make_brush(TEXT_SEL_COLOR),
        make_brush(HIGHLIGHT_BG),
        make_brush(AUX_TEXT_COLOR),
        make_brush(AUX_SHIMMER_COLOR),
    ) else {
        return false;
    };

    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&BG_COLOR));

        let outer = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: 0.5,
                top: 0.5,
                right: dip_w - 0.5,
                bottom: dip_h - 0.5,
            },
            radiusX: CORNER_RADIUS,
            radiusY: CORNER_RADIUS,
        };
        rt.FillRoundedRectangle(&outer, &bg_brush);
        rt.DrawRoundedRectangle(&outer, &border_brush, 1.0, None);

        // Preedit line.
        if let Some((layout, _)) =
            ws.resources
                .create_layout(&comp.preedit, &ws.resources.preedit_format, dip_w - PAD_X * 2.0 - 28.0)
        {
            rt.DrawTextLayout(
                D2D_POINT_2F { x: PAD_X, y: PAD_Y },
                &layout,
                &pre_brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }

        // Minimal mode tag on top-right.
        let mode_label = match snap.mode {
            InputMode::Chinese => "中",
            InputMode::English => "EN",
            InputMode::GamePassThrough => "G",
        };
        if let Some((layout, metrics)) =
            ws.resources
                .create_layout(mode_label, &ws.resources.mode_format, 40.0)
        {
            let mx = dip_w - PAD_X - metrics.widthIncludingTrailingWhitespace;
            rt.DrawTextLayout(
                D2D_POINT_2F { x: mx, y: PAD_Y + 2.0 },
                &layout,
                &mode_brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }

        // Divider + candidates.
        if !comp.candidates.is_empty() {
            let div_y = PAD_Y + PREEDIT_HEIGHT + 1.0;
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

            let row_top = PAD_Y + PREEDIT_HEIGHT + DIVIDER_GAP;
            let mut cursor_x = PAD_X;
            let selected = comp.selected as usize;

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

                if is_sel {
                    let pill = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cursor_x,
                            top: row_top + ITEM_PAD_Y - 1.0,
                            right: cursor_x + item_w,
                            bottom: row_top + CANDIDATE_ROW_HEIGHT - ITEM_PAD_Y + 1.0,
                        },
                        radiusX: ITEM_RADIUS,
                        radiusY: ITEM_RADIUS,
                    };
                    rt.FillRoundedRectangle(&pill, &hi_brush);
                }

                if let Some((l, _)) = idx_layout {
                    rt.DrawTextLayout(
                        D2D_POINT_2F {
                            x: cursor_x + ITEM_PAD_X,
                            y: row_top + 6.0,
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
                            y: row_top + 4.0,
                        },
                        &l,
                        if is_sel { &txt_sel_brush } else { &txt_brush },
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }

                cursor_x += item_w + CANDIDATE_GAP;
            }
        }

        // Dedicated bottom AuxSlot row (strictly below local candidates; never alters top row).
        if let Some(ref aux) = snap.aux_slot {
            let base_bottom = compute_window_dip_height(!comp.candidates.is_empty(), false) - PAD_Y;
            let aux_div_y = base_bottom + 2.0;
            rt.DrawLine(
                D2D_POINT_2F {
                    x: PAD_X,
                    y: aux_div_y,
                },
                D2D_POINT_2F {
                    x: dip_w - PAD_X,
                    y: aux_div_y,
                },
                if aux.loading {
                    &aux_shimmer_brush
                } else {
                    &div_brush
                },
                if aux.loading { 2.0 } else { 1.0 },
                None,
            );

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
                        &mode_brush
                    } else {
                        &idx_sel_brush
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
                        &mode_brush
                    } else {
                        &aux_txt_brush
                    },
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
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
            let ptr = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(hwnd, GWLP_USERDATA)
                as *mut WindowState;
            if !ptr.is_null() {
                measure_and_position(hwnd, &mut *ptr);
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let ptr = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(hwnd, GWLP_USERDATA)
                as *mut WindowState;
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
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn try_enable_dwm_rounded_corners(hwnd: HWND) {
    // Gracefully ignored on Windows 10 where this attribute is unsupported.
    let pref: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const c_void,
            size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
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

    try_enable_dwm_rounded_corners(hwnd);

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
        last_width_px: 240,
        last_height_px: 64,
        last_visible: false,
        last_rendered: None,
    });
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
    }
}
