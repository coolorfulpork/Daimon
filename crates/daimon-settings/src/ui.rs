// SPDX-License-Identifier: Apache-2.0
//! Native Direct2D + DirectWrite + DWM Settings & Control Center for Daimon IME.
//!
//! Styled in the Daimon Obsidian Crimson & Sacred Gold palette with zero
//! WebView2 / Electron dependencies and zero networking DLLs (AI connectivity
//! tests are delegated to `daimon-daemon` over the session-scoped Named Pipe).
//! Releases all memory (0 MB) immediately when the window closes.

use crate::ai_presets::{find_preset, AI_PRESETS};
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
    D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
    ID2D1StrokeStyle, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_ROUND,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_FACTORY_OPTIONS,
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
    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, EndPaint, GetMonitorInfoW,
    InvalidateRect, MonitorFromPoint, SetBkColor, SetTextColor, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, FF_DONTCARE, FW_NORMAL, HBRUSH, HDC,
    HFONT, HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTOPRIMARY, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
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
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, LoadCursorW, PostMessageW,
    PostQuitMessage, RegisterClassExW, SendMessageW, SetWindowLongPtrW, SetWindowPos,
    SetWindowTextW, ShowWindow, TranslateMessage, CREATESTRUCTW, ES_AUTOHSCROLL, ES_PASSWORD,
    GWLP_USERDATA, HMENU, IDC_ARROW, MSG, SWP_NOZORDER, SW_HIDE, SW_SHOW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_APP, WM_CLOSE, WM_CREATE, WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_DESTROY,
    WM_ERASEBKGND, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_NCCREATE, WM_PAINT, WM_SETFONT, WM_SIZE,
    WNDCLASSEXW, WS_CAPTION, WS_CHILD, WS_MINIMIZEBOX, WS_SYSMENU, WS_TABSTOP,
};

const WINDOW_CLASS: PCWSTR = w!("DaimonImeSettingsHubV2");
const WINDOW_TITLE: PCWSTR = w!("Daimon IME 控制中心");

const WIN_W_DIP: f32 = 900.0;
const WIN_H_DIP: f32 = 620.0;
const SIDEBAR_W: f32 = 200.0;
const CONTENT_X: f32 = SIDEBAR_W + 24.0;
const CONTENT_W: f32 = WIN_W_DIP - SIDEBAR_W - 48.0;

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

// Daimon Obsidian Crimson & Sacred Gold palette.
const BG_ROOT: D2D1_COLOR_F = c_rgb(0x0E, 0x0D, 0x12);
const BG_SIDEBAR: D2D1_COLOR_F = c_rgb(0x13, 0x11, 0x18);
const BG_CARD: D2D1_COLOR_F = c_rgb(0x18, 0x15, 0x1E);
const BG_CARD_HOVER: D2D1_COLOR_F = c_rgb(0x21, 0x1C, 0x28);
const BG_INPUT: D2D1_COLOR_F = c_rgb(0x1E, 0x1A, 0x24);
const BORDER_SUBTLE: D2D1_COLOR_F = c_rgba(0x45, 0x2E, 0x38, 0.72);
const BORDER_ACCENT: D2D1_COLOR_F = c_rgba(0xE6, 0x3E, 0x56, 0.85);
const CRIMSON: D2D1_COLOR_F = c_rgb(0xE6, 0x3E, 0x56);
const CRIMSON_DARK: D2D1_COLOR_F = c_rgb(0x3D, 0x17, 0x23);
const GOLD: D2D1_COLOR_F = c_rgb(0xF0, 0xBD, 0x68);
const GREEN: D2D1_COLOR_F = c_rgb(0x46, 0xC9, 0x8A);
const GREEN_BG: D2D1_COLOR_F = c_rgb(0x14, 0x2E, 0x23);
const RED_BG: D2D1_COLOR_F = c_rgb(0x36, 0x16, 0x1E);
const TEXT_PRIMARY: D2D1_COLOR_F = c_rgb(0xF7, 0xF0, 0xF1);
const TEXT_SECONDARY: D2D1_COLOR_F = c_rgb(0xA9, 0x99, 0xA0);
const TEXT_MUTED: D2D1_COLOR_F = c_rgb(0x78, 0x6A, 0x72);
const SWITCH_OFF_BG: D2D1_COLOR_F = c_rgb(0x33, 0x2B, 0x35);

const NAV_LABELS: &[&str] = &[
    "总览仪表盘",
    "外观与输入",
    "词库与习惯",
    "AI 助手",
    "游戏护盾",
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
    fmt_title: IDWriteTextFormat,
    fmt_heading: IDWriteTextFormat,
    fmt_body: IDWriteTextFormat,
    fmt_body_bold: IDWriteTextFormat,
    fmt_small: IDWriteTextFormat,
    fmt_kpi: IDWriteTextFormat,
    fmt_brand: IDWriteTextFormat,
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
        let mk = |font: PCWSTR, size: f32, bold: bool| -> Result<IDWriteTextFormat, String> {
            unsafe {
                dwrite
                    .CreateTextFormat(
                        font,
                        None,
                        if bold {
                            DWRITE_FONT_WEIGHT_SEMI_BOLD
                        } else {
                            DWRITE_FONT_WEIGHT_NORMAL
                        },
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
        let fmt_title = mk(w!("Microsoft YaHei UI"), 20.0, true)?;
        let fmt_heading = mk(w!("Microsoft YaHei UI"), 14.0, true)?;
        let fmt_body = mk(w!("Microsoft YaHei UI"), 13.0, false)?;
        let fmt_body_bold = mk(w!("Microsoft YaHei UI"), 13.0, true)?;
        let fmt_small = mk(w!("Microsoft YaHei UI"), 11.5, false)?;
        let fmt_kpi = mk(w!("Segoe UI"), 24.0, true)?;
        let fmt_brand = mk(w!("Segoe UI"), 16.0, true)?;
        Ok(Self {
            factory,
            dwrite,
            fmt_title,
            fmt_heading,
            fmt_body,
            fmt_body_bold,
            fmt_small,
            fmt_kpi,
            fmt_brand,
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
                rt.DrawTextLayout(
                    D2D_POINT_2F { x: r.x, y: r.y },
                    &l,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }
        }
    }

    fn draw_text_centered(&self, rt: &ID2D1HwndRenderTarget, text: &str, fmt: &IDWriteTextFormat, r: RectF, brush: &ID2D1SolidColorBrush) {
        if let Some((l, m)) = self.layout(text, fmt, r.w, r.h) {
            let x = r.x + (r.w - m.widthIncludingTrailingWhitespace) * 0.5;
            let y = r.y + (r.h - m.height) * 0.5 - 0.5;
            unsafe {
                rt.DrawTextLayout(
                    D2D_POINT_2F { x, y },
                    &l,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }
        }
    }

    fn draw_arc(&self, rt: &ID2D1HwndRenderTarget, center: D2D_POINT_2F, radius: f32, start_rad: f32, sweep_rad: f32, brush: &ID2D1SolidColorBrush, thickness: f32) {
        let end_rad = start_rad + sweep_rad;
        let sp = D2D_POINT_2F {
            x: center.x + radius * start_rad.cos(),
            y: center.y + radius * start_rad.sin(),
        };
        let ep = D2D_POINT_2F {
            x: center.x + radius * end_rad.cos(),
            y: center.y + radius * end_rad.sin(),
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
                arcSize: D2D1_ARC_SIZE_SMALL,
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
    active_tab: usize,
    hover_pt: (f32, f32),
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
        } else {
            let reloaded = send_reload_config(&self.pipe_name);
            if reloaded {
                self.status_text = format!("{msg}（已即时热生效）");
            } else {
                self.status_text = format!("{msg}（守护进程离线，下次启动生效）");
            }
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
    }

    fn populate_ai_edits(&self) {
        set_window_text(self.edt_endpoint, &self.config.ai_endpoint);
        set_window_text(self.edt_model, &self.config.ai_model);
    }

    fn collect_ai_fields_and_save(&mut self) -> Result<String, String> {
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
        Ok(self.config.api_key_dpapi_hex.clone())
    }

    fn trigger_sync(&mut self, hwnd: HWND) {
        if self.sync_running {
            return;
        }
        self.config.offline_only = false;
        let _ = self.config.save(&self.data_dir);
        let _ = send_reload_config(&self.pipe_name);
        self.sync_running = true;
        self.status_text = "正在后台下载并编译开源词库（雾凇拼音 rime-ice）...".to_owned();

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
        self.status_text = "正在通过守护进程发起 AI 连通性测试...".to_owned();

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
                if tab == 3 {
                    self.populate_ai_edits();
                }
                self.sync_edit_visibility();
            }
            Action::Refresh => {
                self.refresh_stats();
                self.status_text = "已刷新实时运行状态".to_owned();
            }
            Action::SyncDict => self.trigger_sync(hwnd),
            Action::SetTheme(theme) => {
                self.config.theme = theme.to_owned();
                self.save_and_reload("已切换候选框主题配色");
            }
            Action::SetScheme(scheme) => {
                self.config.scheme = scheme;
                self.save_and_reload("已切换输入方案");
            }
            Action::SetSmoothness(level) => {
                self.config.caret_smoothness = level.clamp(1, 3);
                self.save_and_reload("已调整光标丝滑度");
            }
            Action::ToggleMixedEnglish => {
                self.config.mixed_english = !self.config.mixed_english;
                self.save_and_reload(if self.config.mixed_english {
                    "已开启中英混输"
                } else {
                    "已关闭中英混输"
                });
            }
            Action::ToggleFuzzy => {
                self.config.fuzzy_pinyin = !self.config.fuzzy_pinyin;
                self.save_and_reload(if self.config.fuzzy_pinyin {
                    "已开启模糊音"
                } else {
                    "已关闭模糊音"
                });
            }
            Action::ToggleTypo => {
                self.config.enable_typo_correction = !self.config.enable_typo_correction;
                self.save_and_reload(if self.config.enable_typo_correction {
                    "已开启拼音纠错"
                } else {
                    "已关闭拼音纠错"
                });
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
                    "已启用仅离线模式（零联网）"
                } else {
                    "已允许用户触发联网（词库同步/BYOK AI）"
                });
            }
            Action::ToggleGameShield => {
                self.config.game_shield = !self.config.game_shield;
                self.save_and_reload(if self.config.game_shield {
                    "已启用游戏护盾"
                } else {
                    "已关闭游戏护盾"
                });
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
                self.status_text = format!("已选中预设：{} — 粘贴 Key 后点「测试连接」", p.display_name);
            }
            Action::SelectTargetLang(lang) => {
                self.config.translate_target_lang = lang.to_owned();
                self.save_and_reload("已切换默认翻译目标语种");
            }
            Action::TestAi => self.trigger_ai_test(hwnd),
            Action::SaveAi => {
                match self.collect_ai_fields_and_save() {
                    Ok(_) => self.status_text = "AI 配置与加密 Key 已保存并热生效".to_owned(),
                    Err(e) => self.status_text = e,
                }
            }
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
            Some(br_sidebar),
            Some(br_card),
            Some(br_card_hi),
            Some(br_input),
            Some(br_border),
            Some(br_border_acc),
            Some(br_crimson),
            Some(br_crimson_dark),
            Some(br_gold),
            Some(br_green),
            Some(br_green_bg),
            Some(br_red_bg),
            Some(br_text),
            Some(br_sec),
            Some(br_muted),
            Some(br_sw_off),
        ) = (
            mk(BG_SIDEBAR),
            mk(BG_CARD),
            mk(BG_CARD_HOVER),
            mk(BG_INPUT),
            mk(BORDER_SUBTLE),
            mk(BORDER_ACCENT),
            mk(CRIMSON),
            mk(CRIMSON_DARK),
            mk(GOLD),
            mk(GREEN),
            mk(GREEN_BG),
            mk(RED_BG),
            mk(TEXT_PRIMARY),
            mk(TEXT_SECONDARY),
            mk(TEXT_MUTED),
            mk(SWITCH_OFF_BG),
        )
        else {
            return;
        };

        self.hits.clear();
        let (hx, hy) = self.hover_pt;

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&BG_ROOT));

            // Sidebar surface + divider
            rt.FillRectangle(
                &D2D_RECT_F {
                    left: 0.0,
                    top: 0.0,
                    right: SIDEBAR_W,
                    bottom: WIN_H_DIP,
                },
                &br_sidebar,
            );
            rt.DrawLine(
                D2D_POINT_2F { x: SIDEBAR_W, y: 0.0 },
                D2D_POINT_2F { x: SIDEBAR_W, y: WIN_H_DIP },
                &br_border,
                1.0,
                None,
            );

            // Brand Dual-Arc Emblem in sidebar
            let logo_c = D2D_POINT_2F { x: 40.0, y: 40.0 };
            self.d2d.draw_arc(&rt, logo_c, 15.0, PI * 0.58, PI * 0.80, &br_crimson, 2.8);
            self.d2d.draw_arc(&rt, logo_c, 15.0, -PI * 0.42, PI * 0.80, &br_gold, 2.8);
            rt.FillEllipse(&D2D1_ELLIPSE { point: logo_c, radiusX: 2.4, radiusY: 2.4 }, &br_gold);
            self.d2d.draw_text(&rt, "DAIMON", &self.d2d.fmt_brand, RectF::new(66.0, 24.0, 120.0, 24.0), &br_text);
            self.d2d.draw_text(&rt, "双生灵 · 控制中心", &self.d2d.fmt_small, RectF::new(66.0, 44.0, 120.0, 18.0), &br_muted);

            // Nav buttons
            for (idx, label) in NAV_LABELS.iter().enumerate() {
                let r = RectF::new(14.0, 88.0 + idx as f32 * 44.0, SIDEBAR_W - 28.0, 36.0);
                let active = idx == self.active_tab;
                let hovered = r.contains(hx, hy);
                if active {
                    rt.FillRoundedRectangle(&r.rounded(9.0), &br_crimson_dark);
                    rt.DrawRoundedRectangle(&r.rounded(9.0), &br_border_acc, 1.0, None);
                    let bar = RectF::new(r.x + 2.0, r.y + 8.0, 3.0, r.h - 16.0);
                    rt.FillRoundedRectangle(&bar.rounded(1.5), &br_crimson);
                } else if hovered {
                    rt.FillRoundedRectangle(&r.rounded(9.0), &br_card_hi);
                }
                self.d2d.draw_text(
                    &rt,
                    label,
                    if active { &self.d2d.fmt_body_bold } else { &self.d2d.fmt_body },
                    RectF::new(r.x + 16.0, r.y + 9.0, r.w - 20.0, 20.0),
                    if active { &br_text } else { &br_sec },
                );
                self.hits.push(HitItem { rect: r, action: Action::Nav(idx) });
            }

            // Sidebar footer daemon status badge
            let online = self.stats.is_some();
            let badge_r = RectF::new(16.0, WIN_H_DIP - 62.0, SIDEBAR_W - 32.0, 42.0);
            rt.FillRoundedRectangle(&badge_r.rounded(9.0), &br_card);
            rt.DrawRoundedRectangle(&badge_r.rounded(9.0), &br_border, 1.0, None);
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: badge_r.x + 16.0, y: badge_r.y + 21.0 },
                    radiusX: 4.5,
                    radiusY: 4.5,
                },
                if online { &br_green } else { &br_crimson },
            );
            self.d2d.draw_text(
                &rt,
                if online { "守护进程在线" } else { "守护进程离线" },
                &self.d2d.fmt_body_bold,
                RectF::new(badge_r.x + 28.0, badge_r.y + 6.0, 128.0, 18.0),
                &br_text,
            );
            let sub_line = if let Some(ref s) = self.stats {
                format!("{:.1} MB · {} us", s.working_set_kb as f64 / 1024.0, s.avg_key_latency_us)
            } else {
                "请启动 Daimon 守护".to_owned()
            };
            self.d2d.draw_text(&rt, &sub_line, &self.d2d.fmt_small, RectF::new(badge_r.x + 28.0, badge_r.y + 22.0, 130.0, 16.0), &br_muted);

            // Render active page
            match self.active_tab {
                0 => self.paint_overview(&rt, &br_card, &br_card_hi, &br_border, &br_border_acc, &br_crimson, &br_crimson_dark, &br_gold, &br_green, &br_text, &br_sec, &br_muted, &br_sw_off),
                1 => self.paint_appearance(&rt, &br_card, &br_card_hi, &br_border, &br_border_acc, &br_crimson, &br_crimson_dark, &br_gold, &br_text, &br_sec, &br_muted, &br_sw_off),
                2 => self.paint_lexicon(&rt, &br_card, &br_card_hi, &br_border, &br_border_acc, &br_crimson, &br_crimson_dark, &br_gold, &br_green, &br_text, &br_sec, &br_muted),
                3 => self.paint_ai(&rt, &br_card, &br_card_hi, &br_input, &br_border, &br_border_acc, &br_crimson, &br_crimson_dark, &br_gold, &br_green, &br_green_bg, &br_red_bg, &br_text, &br_sec, &br_muted),
                _ => self.paint_game_shield(&rt, &br_card, &br_border, &br_crimson, &br_gold, &br_green, &br_text, &br_sec, &br_muted, &br_sw_off),
            }

            // Bottom status bar
            rt.DrawLine(
                D2D_POINT_2F { x: SIDEBAR_W, y: WIN_H_DIP - 36.0 },
                D2D_POINT_2F { x: WIN_W_DIP, y: WIN_H_DIP - 36.0 },
                &br_border,
                1.0,
                None,
            );
            self.d2d.draw_text(
                &rt,
                &self.status_text,
                &self.d2d.fmt_small,
                RectF::new(CONTENT_X, WIN_H_DIP - 26.0, CONTENT_W - 90.0, 18.0),
                &br_sec,
            );
            let ref_r = RectF::new(WIN_W_DIP - 102.0, WIN_H_DIP - 30.0, 78.0, 22.0);
            let ref_hov = ref_r.contains(hx, hy);
            rt.FillRoundedRectangle(&ref_r.rounded(6.0), if ref_hov { &br_card_hi } else { &br_card });
            rt.DrawRoundedRectangle(&ref_r.rounded(6.0), &br_border, 1.0, None);
            self.d2d.draw_text_centered(&rt, "刷新状态", &self.d2d.fmt_small, ref_r, &br_text);
            self.hits.push(HitItem { rect: ref_r, action: Action::Refresh });

            if rt.EndDraw(None, None).is_err() {
                self.d2d.rt = None;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_overview(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        br_card: &ID2D1SolidColorBrush,
        br_card_hi: &ID2D1SolidColorBrush,
        br_border: &ID2D1SolidColorBrush,
        br_border_acc: &ID2D1SolidColorBrush,
        br_crimson: &ID2D1SolidColorBrush,
        br_crimson_dark: &ID2D1SolidColorBrush,
        br_gold: &ID2D1SolidColorBrush,
        br_green: &ID2D1SolidColorBrush,
        br_text: &ID2D1SolidColorBrush,
        br_sec: &ID2D1SolidColorBrush,
        br_muted: &ID2D1SolidColorBrush,
        br_sw_off: &ID2D1SolidColorBrush,
    ) {
        let (hx, hy) = self.hover_pt;
        self.d2d.draw_text(rt, "总览仪表盘", &self.d2d.fmt_title, RectF::new(CONTENT_X, 24.0, 260.0, 30.0), br_text);
        self.d2d.draw_text(rt, "玄曜绯金原生控制中心 · 零 WebView2 · 关窗即释放至 0 MB", &self.d2d.fmt_small, RectF::new(CONTENT_X, 54.0, 480.0, 18.0), br_muted);

        let stats = self.stats.clone();
        let mem_str = stats.as_ref().map(|s| format!("{:.1} MB", s.working_set_kb as f64 / 1024.0)).unwrap_or_else(|| "--".to_owned());
        let lat_str = stats.as_ref().map(|s| format!("{} us", s.avg_key_latency_us)).unwrap_or_else(|| "--".to_owned());
        let dict_entries = stats.as_ref().map(|s| s.dict_entries).unwrap_or(0);
        let learned = stats.as_ref().map(|s| s.learned_words).unwrap_or(0);

        let kpis = [
            ("守护进程", if stats.is_some() { "在线" } else { "离线" }, if stats.is_some() { br_green } else { br_crimson }),
            ("常驻内存", &mem_str, br_gold),
            ("击键延迟", &lat_str, br_text),
            ("词库条目", &format!("{dict_entries}"), br_crimson),
        ];
        let gap = 12.0;
        let kw = (CONTENT_W - gap * 3.0) / 4.0;
        for (i, (label, val, vc)) in kpis.iter().enumerate() {
            let r = RectF::new(CONTENT_X + i as f32 * (kw + gap), 92.0, kw, 90.0);
            unsafe {
                rt.FillRoundedRectangle(&r.rounded(12.0), br_card);
                rt.DrawRoundedRectangle(&r.rounded(12.0), br_border, 1.0, None);
            }
            self.d2d.draw_text(rt, label, &self.d2d.fmt_small, RectF::new(r.x + 14.0, r.y + 14.0, r.w - 28.0, 18.0), br_muted);
            self.d2d.draw_text(rt, val, &self.d2d.fmt_kpi, RectF::new(r.x + 14.0, r.y + 38.0, r.w - 28.0, 36.0), vc);
        }

        // Dictionary callout banner when only starter lexicon is loaded
        let callout = RectF::new(CONTENT_X, 202.0, CONTENT_W, 92.0);
        let needs_dict = dict_entries < 5_000;
        unsafe {
            rt.FillRoundedRectangle(&callout.rounded(12.0), if needs_dict { br_crimson_dark } else { br_card });
            rt.DrawRoundedRectangle(&callout.rounded(12.0), if needs_dict { br_border_acc } else { br_border }, 1.1, None);
        }
        let title = if needs_dict {
            "尚未同步开源大词库（当前仅内置基础词表）"
        } else {
            "开源大词库已就绪（雾凇拼音 rime-ice 运行时编译快照）"
        };
        let desc = if needs_dict {
            "点击右侧按钮自动从 jsDelivr / GitHub 拉取雾凇拼音 8105 字表 + 基础词库 + 扩展词库并热加载"
        } else {
            "个人习惯词库会随打字实时记录，并在失焦或每 5 秒自动原子落盘"
        };
        self.d2d.draw_text(rt, title, &self.d2d.fmt_heading, RectF::new(callout.x + 18.0, callout.y + 18.0, callout.w - 190.0, 22.0), br_text);
        self.d2d.draw_text(rt, desc, &self.d2d.fmt_small, RectF::new(callout.x + 18.0, callout.y + 46.0, callout.w - 190.0, 32.0), br_sec);

        let sync_btn = RectF::new(callout.x + callout.w - 156.0, callout.y + 28.0, 138.0, 36.0);
        let sync_hov = sync_btn.contains(hx, hy);
        unsafe {
            rt.FillRoundedRectangle(&sync_btn.rounded(8.0), if sync_hov { br_gold } else { br_crimson });
        }
        self.d2d.draw_text_centered(
            rt,
            if self.sync_running { "正在同步..." } else { "一键同步大词库" },
            &self.d2d.fmt_body_bold,
            sync_btn,
            if sync_hov { br_card } else { br_text },
        );
        self.hits.push(HitItem { rect: sync_btn, action: Action::SyncDict });

        // Habit & offline card
        let info_r = RectF::new(CONTENT_X, 314.0, CONTENT_W, 96.0);
        unsafe {
            rt.FillRoundedRectangle(&info_r.rounded(12.0), br_card);
            rt.DrawRoundedRectangle(&info_r.rounded(12.0), br_border, 1.0, None);
        }
        self.d2d.draw_text(rt, "个人输入习惯与隐私开关", &self.d2d.fmt_heading, RectF::new(info_r.x + 18.0, info_r.y + 16.0, 260.0, 22.0), br_text);
        self.d2d.draw_text(
            rt,
            &format!("已学习个人词条：{learned} 条  |  内置游戏护盾规则：{} 款  |  数据目录：{}", self.game_profiles, self.data_dir.display()),
            &self.d2d.fmt_small,
            RectF::new(info_r.x + 18.0, info_r.y + 42.0, info_r.w - 36.0, 18.0),
            br_muted,
        );
        self.d2d.draw_text(rt, "仅离线模式 (offline_only)", &self.d2d.fmt_body, RectF::new(info_r.x + 18.0, info_r.y + 66.0, 220.0, 20.0), br_sec);
        let sw_r = RectF::new(info_r.x + info_r.w - 64.0, info_r.y + 64.0, 44.0, 22.0);
        draw_toggle(rt, sw_r, self.config.offline_only, br_crimson, br_sw_off, br_text);
        self.hits.push(HitItem { rect: sw_r, action: Action::ToggleOfflineOnly });

        // Quick action card
        let q_r = RectF::new(CONTENT_X, 430.0, CONTENT_W, 86.0);
        unsafe {
            rt.FillRoundedRectangle(&q_r.rounded(12.0), br_card);
            rt.DrawRoundedRectangle(&q_r.rounded(12.0), br_border, 1.0, None);
        }
        self.d2d.draw_text(rt, "快捷入口", &self.d2d.fmt_heading, RectF::new(q_r.x + 18.0, q_r.y + 14.0, 160.0, 22.0), br_text);
        let qbtns = [
            ("切换候选框配色", Action::Nav(1)),
            ("配置热门 AI 密钥", Action::Nav(3)),
            ("查看游戏护盾", Action::Nav(4)),
        ];
        for (i, (lbl, act)) in qbtns.into_iter().enumerate() {
            let br = RectF::new(q_r.x + 18.0 + i as f32 * 168.0, q_r.y + 44.0, 152.0, 30.0);
            let hov = br.contains(hx, hy);
            unsafe {
                rt.FillRoundedRectangle(&br.rounded(7.0), if hov { br_card_hi } else { br_crimson_dark });
                rt.DrawRoundedRectangle(&br.rounded(7.0), br_border, 1.0, None);
            }
            self.d2d.draw_text_centered(rt, lbl, &self.d2d.fmt_small, br, br_text);
            self.hits.push(HitItem { rect: br, action: act });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_appearance(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        br_card: &ID2D1SolidColorBrush,
        br_card_hi: &ID2D1SolidColorBrush,
        br_border: &ID2D1SolidColorBrush,
        br_border_acc: &ID2D1SolidColorBrush,
        br_crimson: &ID2D1SolidColorBrush,
        br_crimson_dark: &ID2D1SolidColorBrush,
        br_gold: &ID2D1SolidColorBrush,
        br_text: &ID2D1SolidColorBrush,
        br_sec: &ID2D1SolidColorBrush,
        br_muted: &ID2D1SolidColorBrush,
        br_sw_off: &ID2D1SolidColorBrush,
    ) {
        self.d2d.draw_text(rt, "外观与输入", &self.d2d.fmt_title, RectF::new(CONTENT_X, 24.0, 260.0, 30.0), br_text);
        self.d2d.draw_text(rt, "点击任意主题卡片即可实时热切换候选框配色，无需重启", &self.d2d.fmt_small, RectF::new(CONTENT_X, 54.0, 480.0, 18.0), br_muted);

        // 3 Theme preview cards
        let themes = [
            ("crimson_obsidian", "玄曜绯红", "默认 · 邪灵绯红 + 圣金序号", c_rgb(0x11, 0x10, 0x15), c_rgb(0xFF, 0x4D, 0x6A), c_rgb(0x3B, 0x17, 0x22), c_rgb(0xF2, 0xC1, 0x66)),
            ("aurelia_gold", "圣殿金曜", "琥珀圣金 + 暖曜象牙", c_rgb(0x12, 0x11, 0x0F), c_rgb(0xF0, 0xBD, 0x68), c_rgb(0x36, 0x2A, 0x16), c_rgb(0xF7, 0xD4, 0x8A)),
            ("lunar_frost", "冰魄极夜", "深曜夜蓝 + 冰月清光", c_rgb(0x11, 0x15, 0x1E), c_rgb(0x78, 0xB4, 0xFF), c_rgb(0x1C, 0x33, 0x54), c_rgb(0x9C, 0xC8, 0xFF)),
        ];
        let gap = 14.0;
        let tw = (CONTENT_W - gap * 2.0) / 3.0;
        for (i, (id, name, desc, bg, accent, pill_bg, idx_col)) in themes.iter().enumerate() {
            let r = RectF::new(CONTENT_X + i as f32 * (tw + gap), 90.0, tw, 126.0);
            let sel = self.config.theme == *id;
            unsafe {
                rt.FillRoundedRectangle(&r.rounded(12.0), if sel { br_card_hi } else { br_card });
                rt.DrawRoundedRectangle(&r.rounded(12.0), if sel { br_border_acc } else { br_border }, if sel { 1.6 } else { 1.0 }, None);

                // Mini candidate bar preview
                let preview = RectF::new(r.x + 14.0, r.y + 14.0, r.w - 28.0, 52.0);
                if let (Ok(pb), Ok(pa), Ok(pp), Ok(pi)) = (
                    rt.CreateSolidColorBrush(bg, None),
                    rt.CreateSolidColorBrush(accent, None),
                    rt.CreateSolidColorBrush(pill_bg, None),
                    rt.CreateSolidColorBrush(idx_col, None),
                ) {
                    rt.FillRoundedRectangle(&preview.rounded(8.0), &pb);
                    rt.DrawRoundedRectangle(&preview.rounded(8.0), &pa, 0.9, None);
                    let caretr = RectF::new(preview.x + 48.0, preview.y + 9.0, 2.0, 12.0);
                    rt.FillRoundedRectangle(&caretr.rounded(1.0), &pa);
                    self.d2d.draw_text(rt, "daimon", &self.d2d.fmt_small, RectF::new(preview.x + 10.0, preview.y + 6.0, 46.0, 16.0), br_text);
                    let mpill = RectF::new(preview.x + 8.0, preview.y + 26.0, 62.0, 19.0);
                    rt.FillRoundedRectangle(&mpill.rounded(5.0), &pp);
                    let mbar = RectF::new(mpill.x + 2.0, mpill.y + 4.0, 2.5, 11.0);
                    rt.FillRoundedRectangle(&mbar.rounded(1.0), &pa);
                    self.d2d.draw_text(rt, "1.双生", &self.d2d.fmt_small, RectF::new(mpill.x + 8.0, mpill.y + 2.0, 50.0, 16.0), &pi);
                    self.d2d.draw_text(rt, "2.绯曜", &self.d2d.fmt_small, RectF::new(mpill.x + 70.0, mpill.y + 2.0, 50.0, 16.0), br_sec);
                }
            }
            self.d2d.draw_text(rt, name, &self.d2d.fmt_body_bold, RectF::new(r.x + 14.0, r.y + 76.0, r.w - 28.0, 20.0), if sel { br_gold } else { br_text });
            self.d2d.draw_text(rt, desc, &self.d2d.fmt_small, RectF::new(r.x + 14.0, r.y + 96.0, r.w - 28.0, 18.0), br_muted);
            self.hits.push(HitItem { rect: r, action: Action::SetTheme(id) });
        }

        // Scheme & Caret Smoothness card
        let s_card = RectF::new(CONTENT_X, 234.0, CONTENT_W, 116.0);
        unsafe {
            rt.FillRoundedRectangle(&s_card.rounded(12.0), br_card);
            rt.DrawRoundedRectangle(&s_card.rounded(12.0), br_border, 1.0, None);
        }
        self.d2d.draw_text(rt, "拼音方案", &self.d2d.fmt_body_bold, RectF::new(s_card.x + 18.0, s_card.y + 18.0, 100.0, 22.0), br_text);
        let schemes = [
            (PinyinScheme::FullPinyin, "全拼"),
            (PinyinScheme::Xiaohe, "小鹤双拼"),
            (PinyinScheme::Ziranma, "自然码双拼"),
            (PinyinScheme::Microsoft, "微软双拼"),
        ];
        for (i, (sc, lbl)) in schemes.into_iter().enumerate() {
            let br = RectF::new(s_card.x + 116.0 + i as f32 * 124.0, s_card.y + 14.0, 114.0, 30.0);
            let sel = self.config.scheme == sc;
            unsafe {
                rt.FillRoundedRectangle(&br.rounded(7.0), if sel { br_crimson_dark } else { br_card_hi });
                rt.DrawRoundedRectangle(&br.rounded(7.0), if sel { br_border_acc } else { br_border }, 1.0, None);
            }
            self.d2d.draw_text_centered(rt, lbl, &self.d2d.fmt_small, br, if sel { br_gold } else { br_sec });
            self.hits.push(HitItem { rect: br, action: Action::SetScheme(sc) });
        }

        self.d2d.draw_text(rt, "常亮光标丝滑度", &self.d2d.fmt_body_bold, RectF::new(s_card.x + 18.0, s_card.y + 70.0, 100.0, 22.0), br_text);
        let speeds = [(1u8, "极速跟手"), (2u8, "标准丝滑"), (3u8, "柔和阻尼")];
        for (i, (lv, lbl)) in speeds.into_iter().enumerate() {
            let br = RectF::new(s_card.x + 116.0 + i as f32 * 124.0, s_card.y + 66.0, 114.0, 30.0);
            let sel = self.config.caret_smoothness == lv;
            unsafe {
                rt.FillRoundedRectangle(&br.rounded(7.0), if sel { br_crimson_dark } else { br_card_hi });
                rt.DrawRoundedRectangle(&br.rounded(7.0), if sel { br_border_acc } else { br_border }, 1.0, None);
            }
            self.d2d.draw_text_centered(rt, lbl, &self.d2d.fmt_small, br, if sel { br_gold } else { br_sec });
            self.hits.push(HitItem { rect: br, action: Action::SetSmoothness(lv) });
        }

        // Behavior toggles card
        let t_card = RectF::new(CONTENT_X, 368.0, CONTENT_W, 174.0);
        unsafe {
            rt.FillRoundedRectangle(&t_card.rounded(12.0), br_card);
            rt.DrawRoundedRectangle(&t_card.rounded(12.0), br_border, 1.0, None);
        }
        let toggles = [
            ("中英混输（防止 what 等英文被误切为拼音）", self.config.mixed_english, Action::ToggleMixedEnglish),
            ("模糊音（z/zh、c/ch、s/sh、l/n、in/ing 等）", self.config.fuzzy_pinyin, Action::ToggleFuzzy),
            ("智能拼音纠错（相邻换位、邻键容错、漏 g）", self.config.enable_typo_correction, Action::ToggleTypo),
            ("新窗口默认使用中文输入模式", self.config.default_mode == InputMode::Chinese, Action::ToggleDefaultChinese),
        ];
        for (i, (lbl, on, act)) in toggles.into_iter().enumerate() {
            let ry = t_card.y + 16.0 + i as f32 * 39.0;
            self.d2d.draw_text(rt, lbl, &self.d2d.fmt_body, RectF::new(t_card.x + 18.0, ry + 2.0, t_card.w - 100.0, 22.0), br_text);
            let sw = RectF::new(t_card.x + t_card.w - 64.0, ry, 44.0, 22.0);
            draw_toggle(rt, sw, on, br_crimson, br_sw_off, br_text);
            self.hits.push(HitItem { rect: sw, action: act });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_lexicon(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        br_card: &ID2D1SolidColorBrush,
        br_card_hi: &ID2D1SolidColorBrush,
        br_border: &ID2D1SolidColorBrush,
        br_border_acc: &ID2D1SolidColorBrush,
        br_crimson: &ID2D1SolidColorBrush,
        br_crimson_dark: &ID2D1SolidColorBrush,
        br_gold: &ID2D1SolidColorBrush,
        br_green: &ID2D1SolidColorBrush,
        br_text: &ID2D1SolidColorBrush,
        br_sec: &ID2D1SolidColorBrush,
        br_muted: &ID2D1SolidColorBrush,
    ) {
        let (hx, hy) = self.hover_pt;
        self.d2d.draw_text(rt, "词库与习惯", &self.d2d.fmt_title, RectF::new(CONTENT_X, 24.0, 260.0, 30.0), br_text);
        self.d2d.draw_text(rt, "Apache-2.0 纯净仓库 · 外部开源词库仅运行时按需下载编译", &self.d2d.fmt_small, RectF::new(CONTENT_X, 54.0, 480.0, 18.0), br_muted);

        let dict_card = RectF::new(CONTENT_X, 92.0, CONTENT_W, 218.0);
        unsafe {
            rt.FillRoundedRectangle(&dict_card.rounded(12.0), br_card);
            rt.DrawRoundedRectangle(&dict_card.rounded(12.0), br_border, 1.0, None);
        }
        self.d2d.draw_text(rt, "开源词库预设（雾凇拼音 rime-ice）", &self.d2d.fmt_heading, RectF::new(dict_card.x + 18.0, dict_card.y + 16.0, 360.0, 22.0), br_text);

        let rows = [
            ("8105.dict.yaml", "常用汉字全字表（约 8,100+ 单字）", "jsDelivr CDN + GitHub Raw 双镜像"),
            ("base.dict.yaml", "高频现代汉语基础词库（约 10 万+ 词条）", "jsDelivr CDN + GitHub Raw 双镜像"),
            ("ext.dict.yaml", "扩展网络流行语与专业词汇", "jsDelivr CDN + GitHub Raw 双镜像"),
        ];
        for (i, (name, desc, mirror)) in rows.iter().enumerate() {
            let rr = RectF::new(dict_card.x + 18.0, dict_card.y + 48.0 + i as f32 * 38.0, dict_card.w - 36.0, 32.0);
            unsafe {
                rt.FillRoundedRectangle(&rr.rounded(7.0), br_card_hi);
            }
            self.d2d.draw_text(rt, name, &self.d2d.fmt_body_bold, RectF::new(rr.x + 12.0, rr.y + 6.0, 130.0, 20.0), br_gold);
            self.d2d.draw_text(rt, desc, &self.d2d.fmt_small, RectF::new(rr.x + 146.0, rr.y + 8.0, 290.0, 18.0), br_text);
            self.d2d.draw_text(rt, mirror, &self.d2d.fmt_small, RectF::new(rr.x + rr.w - 196.0, rr.y + 8.0, 186.0, 18.0), br_muted);
        }

        let sync_btn = RectF::new(dict_card.x + 18.0, dict_card.y + 168.0, 210.0, 36.0);
        let hov = sync_btn.contains(hx, hy);
        unsafe {
            rt.FillRoundedRectangle(&sync_btn.rounded(8.0), if hov { br_gold } else { br_crimson });
        }
        self.d2d.draw_text_centered(
            rt,
            if self.sync_running { "正在下载并编译..." } else { "一键下载并同步开源大词库" },
            &self.d2d.fmt_body_bold,
            sync_btn,
            if hov { br_card } else { br_text },
        );
        self.hits.push(HitItem { rect: sync_btn, action: Action::SyncDict });

        let cur_entries = self.stats.as_ref().map(|s| s.dict_entries).unwrap_or(0);
        self.d2d.draw_text(
            rt,
            &format!("当前已加载词库条目：{cur_entries} 条"),
            &self.d2d.fmt_body,
            RectF::new(sync_btn.x + sync_btn.w + 18.0, sync_btn.y + 8.0, 300.0, 22.0),
            if cur_entries >= 5_000 { br_green } else { br_sec },
        );

        let h_card = RectF::new(CONTENT_X, 328.0, CONTENT_W, 134.0);
        unsafe {
            rt.FillRoundedRectangle(&h_card.rounded(12.0), br_card);
            rt.DrawRoundedRectangle(&h_card.rounded(12.0), br_border_acc, 1.0, None);
        }
        let learned = self.stats.as_ref().map(|s| s.learned_words).unwrap_or(0);
        self.d2d.draw_text(rt, "个人打字习惯学习（已启用一打即记）", &self.d2d.fmt_heading, RectF::new(h_card.x + 18.0, h_card.y + 16.0, 380.0, 22.0), br_text);
        self.d2d.draw_text(
            rt,
            &format!("• 2~8 字中文词条首次选词上屏即写入个人词库（当前 {learned} 条）\n• 连续单字/短词拼词即时学习，重复使用权重指数提升\n• 英文/混输词（如 GitHub、Daimon）同步记忆大小写偏好，每 5 秒及失焦自动落盘\n• 数据目录：{}", self.data_dir.display()),
            &self.d2d.fmt_small,
            RectF::new(h_card.x + 18.0, h_card.y + 46.0, h_card.w - 36.0, 74.0),
            br_sec,
        );
        let _ = br_crimson_dark;
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_ai(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        br_card: &ID2D1SolidColorBrush,
        br_card_hi: &ID2D1SolidColorBrush,
        br_input: &ID2D1SolidColorBrush,
        br_border: &ID2D1SolidColorBrush,
        br_border_acc: &ID2D1SolidColorBrush,
        br_crimson: &ID2D1SolidColorBrush,
        br_crimson_dark: &ID2D1SolidColorBrush,
        br_gold: &ID2D1SolidColorBrush,
        br_green: &ID2D1SolidColorBrush,
        br_green_bg: &ID2D1SolidColorBrush,
        br_red_bg: &ID2D1SolidColorBrush,
        br_text: &ID2D1SolidColorBrush,
        br_sec: &ID2D1SolidColorBrush,
        br_muted: &ID2D1SolidColorBrush,
    ) {
        let (hx, hy) = self.hover_pt;
        self.d2d.draw_text(rt, "AI 助手（BYOK 独立底行）", &self.d2d.fmt_title, RectF::new(CONTENT_X, 24.0, 380.0, 30.0), br_text);
        self.d2d.draw_text(rt, "选择热门 AI 预设后只需粘贴对应 Key，点击「测试连接」验证即可（DPAPI 本机加密）", &self.d2d.fmt_small, RectF::new(CONTENT_X, 54.0, 620.0, 18.0), br_muted);

        // Provider preset grid (4 cols x 3 rows)
        let cols = 4;
        let gap = 8.0;
        let pw = (CONTENT_W - gap * (cols as f32 - 1.0)) / cols as f32;
        for (i, preset) in AI_PRESETS.iter().enumerate() {
            let col = i % cols;
            let row = i / cols;
            let r = RectF::new(
                CONTENT_X + col as f32 * (pw + gap),
                86.0 + row as f32 * 38.0,
                pw,
                30.0,
            );
            let sel = self.config.ai_provider.eq_ignore_ascii_case(preset.id);
            let hov = r.contains(hx, hy);
            unsafe {
                rt.FillRoundedRectangle(
                    &r.rounded(7.0),
                    if sel {
                        br_crimson_dark
                    } else if hov {
                        br_card_hi
                    } else {
                        br_card
                    },
                );
                rt.DrawRoundedRectangle(&r.rounded(7.0), if sel { br_border_acc } else { br_border }, 1.0, None);
            }
            self.d2d.draw_text_centered(rt, preset.short_name, &self.d2d.fmt_small, r, if sel { br_gold } else { br_text });
            self.hits.push(HitItem { rect: r, action: Action::SelectAiPreset(preset.id) });
        }

        let active_preset = find_preset(&self.config.ai_provider);
        self.d2d.draw_text(
            rt,
            &format!("{} — {}", active_preset.display_name, active_preset.note),
            &self.d2d.fmt_small,
            RectF::new(CONTENT_X, 206.0, CONTENT_W, 18.0),
            br_gold,
        );

        // Form card surrounding native dark EDIT boxes
        let fc = RectF::new(CONTENT_X, 232.0, CONTENT_W, 212.0);
        unsafe {
            rt.FillRoundedRectangle(&fc.rounded(12.0), br_card);
            rt.DrawRoundedRectangle(&fc.rounded(12.0), br_border, 1.0, None);
        }

        // Endpoint row
        self.d2d.draw_text(rt, "Endpoint", &self.d2d.fmt_body_bold, RectF::new(fc.x + 18.0, fc.y + 20.0, 82.0, 22.0), br_sec);
        let ep_box = RectF::new(fc.x + 104.0, fc.y + 16.0, fc.w - 124.0, 30.0);
        unsafe {
            rt.FillRoundedRectangle(&ep_box.rounded(6.0), br_input);
            rt.DrawRoundedRectangle(&ep_box.rounded(6.0), br_border, 1.0, None);
        }

        // Model row
        self.d2d.draw_text(rt, "Model", &self.d2d.fmt_body_bold, RectF::new(fc.x + 18.0, fc.y + 62.0, 82.0, 22.0), br_sec);
        let md_box = RectF::new(fc.x + 104.0, fc.y + 58.0, fc.w - 124.0, 30.0);
        unsafe {
            rt.FillRoundedRectangle(&md_box.rounded(6.0), br_input);
            rt.DrawRoundedRectangle(&md_box.rounded(6.0), br_border, 1.0, None);
        }

        // API Key row
        self.d2d.draw_text(rt, "API Key", &self.d2d.fmt_body_bold, RectF::new(fc.x + 18.0, fc.y + 104.0, 82.0, 22.0), br_sec);
        let key_box = RectF::new(fc.x + 104.0, fc.y + 100.0, fc.w - 252.0, 30.0);
        unsafe {
            rt.FillRoundedRectangle(&key_box.rounded(6.0), br_input);
            rt.DrawRoundedRectangle(&key_box.rounded(6.0), br_border, 1.0, None);
        }
        let key_badge = if !active_preset.requires_key {
            "本地免 Key"
        } else if self.config.has_api_key() {
            "已加密保存"
        } else {
            "未配置"
        };
        self.d2d.draw_text(
            rt,
            key_badge,
            &self.d2d.fmt_small,
            RectF::new(key_box.x + key_box.w + 12.0, fc.y + 106.0, 110.0, 20.0),
            if self.config.has_api_key() || !active_preset.requires_key { br_green } else { br_muted },
        );

        // Action buttons: Test Connection / Save / Clear Key
        let btn_test = RectF::new(fc.x + 104.0, fc.y + 150.0, 128.0, 36.0);
        let test_hov = btn_test.contains(hx, hy);
        unsafe {
            rt.FillRoundedRectangle(&btn_test.rounded(8.0), if test_hov { br_gold } else { br_crimson });
        }
        self.d2d.draw_text_centered(
            rt,
            if matches!(self.ai_test_status, TestStatus::Testing) { "测试中..." } else { "测试连接" },
            &self.d2d.fmt_body_bold,
            btn_test,
            if test_hov { br_card } else { br_text },
        );
        self.hits.push(HitItem { rect: btn_test, action: Action::TestAi });

        let btn_save = RectF::new(btn_test.x + 140.0, fc.y + 150.0, 128.0, 36.0);
        let save_hov = btn_save.contains(hx, hy);
        unsafe {
            rt.FillRoundedRectangle(&btn_save.rounded(8.0), if save_hov { br_card_hi } else { br_crimson_dark });
            rt.DrawRoundedRectangle(&btn_save.rounded(8.0), br_border_acc, 1.0, None);
        }
        self.d2d.draw_text_centered(rt, "保存并热生效", &self.d2d.fmt_body, btn_save, br_text);
        self.hits.push(HitItem { rect: btn_save, action: Action::SaveAi });

        let btn_clear = RectF::new(btn_save.x + 140.0, fc.y + 150.0, 96.0, 36.0);
        let clr_hov = btn_clear.contains(hx, hy);
        unsafe {
            rt.FillRoundedRectangle(&btn_clear.rounded(8.0), if clr_hov { br_card_hi } else { br_input });
            rt.DrawRoundedRectangle(&btn_clear.rounded(8.0), br_border, 1.0, None);
        }
        self.d2d.draw_text_centered(rt, "清除 Key", &self.d2d.fmt_small, btn_clear, br_sec);
        self.hits.push(HitItem { rect: btn_clear, action: Action::ClearApiKey });

        // Live connectivity test result banner
        let res_r = RectF::new(CONTENT_X, 460.0, CONTENT_W, 42.0);
        match &self.ai_test_status {
            TestStatus::Ok(msg) => {
                unsafe {
                    rt.FillRoundedRectangle(&res_r.rounded(8.0), br_green_bg);
                    rt.DrawRoundedRectangle(&res_r.rounded(8.0), br_green, 1.0, None);
                }
                self.d2d.draw_text(rt, &format!("✓  {msg}"), &self.d2d.fmt_body, RectF::new(res_r.x + 14.0, res_r.y + 11.0, res_r.w - 28.0, 20.0), br_green);
            }
            TestStatus::Err(msg) => {
                unsafe {
                    rt.FillRoundedRectangle(&res_r.rounded(8.0), br_red_bg);
                    rt.DrawRoundedRectangle(&res_r.rounded(8.0), br_crimson, 1.0, None);
                }
                self.d2d.draw_text(rt, &format!("✕  {msg}"), &self.d2d.fmt_body, RectF::new(res_r.x + 14.0, res_r.y + 11.0, res_r.w - 28.0, 20.0), br_crimson);
            }
            TestStatus::Testing => {
                unsafe {
                    rt.FillRoundedRectangle(&res_r.rounded(8.0), br_card);
                    rt.DrawRoundedRectangle(&res_r.rounded(8.0), br_gold, 1.0, None);
                }
                self.d2d.draw_text(rt, "正在发送轻量 ping 测试请求...", &self.d2d.fmt_body, RectF::new(res_r.x + 14.0, res_r.y + 11.0, res_r.w - 28.0, 20.0), br_gold);
            }
            TestStatus::Idle => {
                unsafe {
                    rt.FillRoundedRectangle(&res_r.rounded(8.0), br_card);
                    rt.DrawRoundedRectangle(&res_r.rounded(8.0), br_border, 1.0, None);
                }
                self.d2d.draw_text(rt, "提示：打字时按 Tab 翻译选中词，再按 Tab 直接上屏；Shift+Tab 智能续写", &self.d2d.fmt_small, RectF::new(res_r.x + 14.0, res_r.y + 12.0, res_r.w - 28.0, 20.0), br_muted);
            }
        }

        // Target language quick chips
        self.d2d.draw_text(rt, "默认翻译目标语种", &self.d2d.fmt_body_bold, RectF::new(CONTENT_X, 522.0, 128.0, 20.0), br_sec);
        let langs = [("en", "English (en)"), ("ja", "日本語 (ja)"), ("ko", "한국어 (ko)"), ("zh", "中文 (zh)")];
        for (i, (code, lbl)) in langs.into_iter().enumerate() {
            let lr = RectF::new(CONTENT_X + 136.0 + i as f32 * 124.0, 518.0, 114.0, 28.0);
            let sel = self.config.translate_target_lang.eq_ignore_ascii_case(code);
            unsafe {
                rt.FillRoundedRectangle(&lr.rounded(7.0), if sel { br_crimson_dark } else { br_card });
                rt.DrawRoundedRectangle(&lr.rounded(7.0), if sel { br_border_acc } else { br_border }, 1.0, None);
            }
            self.d2d.draw_text_centered(rt, lbl, &self.d2d.fmt_small, lr, if sel { br_gold } else { br_sec });
            self.hits.push(HitItem { rect: lr, action: Action::SelectTargetLang(code) });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_game_shield(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        br_card: &ID2D1SolidColorBrush,
        br_border: &ID2D1SolidColorBrush,
        br_crimson: &ID2D1SolidColorBrush,
        br_gold: &ID2D1SolidColorBrush,
        br_green: &ID2D1SolidColorBrush,
        br_text: &ID2D1SolidColorBrush,
        br_sec: &ID2D1SolidColorBrush,
        br_muted: &ID2D1SolidColorBrush,
        br_sw_off: &ID2D1SolidColorBrush,
    ) {
        self.d2d.draw_text(rt, "游戏护盾与反作弊安全", &self.d2d.fmt_title, RectF::new(CONTENT_X, 24.0, 360.0, 30.0), br_text);
        self.d2d.draw_text(rt, "专为 CS2 及主流 DX/Vulkan 游戏优化 · 零注入、零钩子、零内核驱动", &self.d2d.fmt_small, RectF::new(CONTENT_X, 54.0, 560.0, 18.0), br_muted);

        let top = RectF::new(CONTENT_X, 92.0, CONTENT_W, 82.0);
        unsafe {
            rt.FillRoundedRectangle(&top.rounded(12.0), br_card);
            rt.DrawRoundedRectangle(&top.rounded(12.0), br_border, 1.0, None);
        }
        self.d2d.draw_text(rt, "启用游戏护盾（自动透传 WASD / 独占全屏与强反作弊自动回退系统默认输入法）", &self.d2d.fmt_body_bold, RectF::new(top.x + 18.0, top.y + 18.0, top.w - 100.0, 22.0), br_text);
        self.d2d.draw_text(rt, &format!("当前已内置 {} 款游戏护盾规则，支持 games.toml 自定义覆盖", self.game_profiles), &self.d2d.fmt_small, RectF::new(top.x + 18.0, top.y + 46.0, top.w - 100.0, 18.0), br_muted);
        let sw = RectF::new(top.x + top.w - 64.0, top.y + 29.0, 44.0, 22.0);
        draw_toggle(rt, sw, self.config.game_shield, br_crimson, br_sw_off, br_text);
        self.hits.push(HitItem { rect: sw, action: Action::ToggleGameShield });

        let pledge = RectF::new(CONTENT_X, 194.0, CONTENT_W, 188.0);
        unsafe {
            rt.FillRoundedRectangle(&pledge.rounded(12.0), br_card);
            rt.DrawRoundedRectangle(&pledge.rounded(12.0), br_border, 1.0, None);
        }
        self.d2d.draw_text(rt, "反作弊安全红线承诺", &self.d2d.fmt_heading, RectF::new(pledge.x + 18.0, pledge.y + 18.0, 260.0, 22.0), br_gold);
        let lines = [
            "✓  严格零 DLL 注入、零 DirectX/Vulkan 渲染钩子、零游戏内存读取",
            "✓  遇 Valorant / Vanguard、FACEIT、5E、完美平台等强反作弊立即自动退回系统默认输入法",
            "✓  CS2 / 无边框全屏自动英文透传防止 WASD 锁死，按聊天键打中文、回车/Esc 自动归还控制",
            "✓  ~ 控制台按键自动锁定英文状态，防止误触中文输入法打断操作",
        ];
        for (i, line) in lines.iter().enumerate() {
            self.d2d.draw_text(rt, line, &self.d2d.fmt_body, RectF::new(pledge.x + 18.0, pledge.y + 52.0 + i as f32 * 30.0, pledge.w - 36.0, 24.0), if i == 0 { br_green } else { br_sec });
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
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: kx, y: r.y + rad },
                radiusX: rad - 3.0,
                radiusY: rad - 3.0,
            },
            br_knob,
        );
    }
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
    let si = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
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
        Some(st) => Ok(format!("开源词库同步完成，当前词条总数：{} 条", st.dict_entries)),
        None => Ok("开源词库同步完成（守护进程未运行，启动后自动加载）".to_owned()),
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
            x,
            y,
            w,
            h,
            parent,
            HMENU(id as *mut c_void),
            GetModuleHandleW(None).unwrap_or_default(),
            None,
        )
        .unwrap_or_default()
    };
    if !hwnd.0.is_null() {
        unsafe {
            let _ = SendMessageW(hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
        }
    }
    hwnd
}

fn set_window_text(hwnd: HWND, text: &str) {
    let wide = HSTRING::from(text);
    unsafe {
        let _ = SetWindowTextW(hwnd, &wide);
    }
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
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const c_void,
            size_of::<i32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const c_void,
            size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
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
                let _ = SetTextColor(hdc, COLORREF(0x00F1F0F7));
                let _ = SetBkColor(hdc, COLORREF(0x00241A1E));
                return LRESULT((*ptr).edit_bg_brush.0 as isize);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_SIZE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
            if !ptr.is_null() {
                let w = (lparam.0 & 0xFFFF) as u32;
                let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
                (*ptr).win_w_px = w.max(1);
                (*ptr).win_h_px = h.max(1);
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
                st.hover_pt = (px, py);
                let _ = InvalidateRect(hwnd, None, false);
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
                        Err(err) => format!("词库同步失败：{err}"),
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

/// Runs the Direct2D Daimon Control Center window loop and exits cleanly on close.
pub fn run_window(data_dir: PathBuf, explicit_data_dir: bool, pipe_name: String) -> Result<(), String> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let hinstance = unsafe { GetModuleHandleW(None) }
        .map_err(|e| format!("GetModuleHandleW failed: {e}"))?;
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() };

    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance.into(),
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

    let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let ex_style = WINDOW_EX_STYLE(0);
    let monitor = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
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
            0,
            0,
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
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut rc, style, false, ex_style, dpi);
    }
    let outer_w = rc.right - rc.left;
    let outer_h = rc.bottom - rc.top;
    let pos_x = work.left + ((work.right - work.left) - outer_w) / 2;
    let pos_y = work.top + ((work.bottom - work.top) - outer_h) / 2;

    let d2d = D2dRes::new(hwnd)?;
    let edit_font = unsafe {
        CreateFontW(
            -((13.0 * scale).round() as i32),
            0, 0, 0, FW_NORMAL.0 as i32, 0, 0, 0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            w!("Microsoft YaHei UI"),
        )
    };
    let edit_bg_brush = unsafe { CreateSolidBrush(COLORREF(0x00241A1E)) };

    let sc = |v: f32| (v * scale).round() as i32;
    let fc_x = CONTENT_X;
    let fc_y = 232.0;
    let fc_w = CONTENT_W;
    let edt_endpoint = create_dark_edit(hwnd, sc(fc_x + 110.0), sc(fc_y + 22.0), sc(fc_w - 136.0), sc(20.0), ID_EDT_ENDPOINT, false, edit_font);
    let edt_model = create_dark_edit(hwnd, sc(fc_x + 110.0), sc(fc_y + 64.0), sc(fc_w - 136.0), sc(20.0), ID_EDT_MODEL, false, edit_font);
    let edt_api_key = create_dark_edit(hwnd, sc(fc_x + 110.0), sc(fc_y + 106.0), sc(fc_w - 264.0), sc(20.0), ID_EDT_API_KEY, true, edit_font);

    let config = SettingsConfig::load_or_default(&data_dir);
    let stats = fetch_daemon_stats(&pipe_name);
    let game_profiles = GameProfileRegistry::load_with_overrides(&data_dir).len();

    let mut state = Box::new(AppState {
        data_dir,
        explicit_data_dir,
        pipe_name,
        config,
        stats,
        game_profiles,
        active_tab: 0,
        hover_pt: (-1.0, -1.0),
        hits: Vec::new(),
        status_text: "就绪 · 玄曜绯金原生控制中心".to_owned(),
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
    Ok(())
}
