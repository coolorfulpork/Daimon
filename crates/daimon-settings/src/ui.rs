// SPDX-License-Identifier: Apache-2.0
//! Borderless D3D11 + DirectComposition + Direct2D 1.1 Glass Control Center for
//! Daimon IME, faithfully ported from PanelUI's architecture and visual craft.
//!
//! Features:
//! - Real desktop HostBackdrop Gaussian blur (`WindowBlur`) with HLSL fallback
//! - Integrated top crystal segmented pill navigation bar with sliding liquid-glass
//!   active indicator, diagonal light sweep, and quick theme crystal orb
//! - 3D cursor-proximity perspective tilt + silky sub-pixel SDF bevel (`TiltPipeline`)
//! - Circular iris radial wave skin reveal (`ThemeRevealPipeline`)
//! - Thinking-effort sliders with illuminated milestones, 512x512 film grain, cursor light
//! - Bilingual Chinese / English interface, developer mode confirmation modal
//! - All real Daimon IME features (Game Shield completely hidden from UI)

use crate::ai_presets::{find_preset, AI_PRESETS};
use crate::assets_v15;
use crate::ipc_client::{fetch_daemon_stats, send_reload_config, send_test_ai_connection};
use crate::panel_gfx::{apply_window_shape, PanelGfx};
use crate::panel_icons::{draw_icon, IconId};
use crate::panel_math::{
    approach, ease_rise, ease_spring, pixel_bounds, rubber_band, saturate, step_spring,
    AmbientMoteField, AstrolabeRig, LiquidTabSpring, PanelProjection, PreviewShowcase, RectF,
    RoundedBounds, SectionParallax, SliderTransition, Spring1D, WindowShape, DEFAULT_BLUR_RADIUS,
    DESIGN_HEIGHT, DESIGN_WIDTH, SECTION_COUNT,
};
use crate::panel_theme::{fade, with_alpha, PanelTheme, UiSkin};
use crate::panel_widgets::{
    draw_ambient_motes, draw_candidate_preview, draw_crystal_border, draw_glass_button,
    draw_glass_sheen, draw_glass_slider, draw_kbd, draw_liquid_glass_button,
    draw_memory_telemetry_panel, draw_pill_button, draw_ripple, draw_spring_switch, draw_text,
    draw_text_centered, fill_round_rect, fill_round_rect_vgrad, kbd_size,
    stroke_round_rect, top_inner_highlight, D2dField,
};
use crate::settings_store::{atomic_write, zeroize_string, SettingsConfig};
use crate::upgrade_modal::{open_https_release_url, UpdateNotice, UpgradeModalState};
use crate::window_blur::WindowBlur;
use daimon_engine::{PinyinScheme, SpecialFontStyle};
use daimon_ipc::protocol::{DaemonStats, InputMode};
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_CLASS_ALREADY_EXISTS, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, POINT, RECT,
    WPARAM,
};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
    D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1Bitmap1, ID2D1RenderTarget, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMNCRP_DISABLED, DWMWA_NCRENDERING_POLICY,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Foundation::DXGI_STATUS_OCCLUDED;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromRect, ScreenToClient, MONITORINFO,
    MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Threading::{
    CreateProcessW, WaitForSingleObject, CREATE_NO_WINDOW, INFINITE, PROCESS_INFORMATION,
    STARTUPINFOW,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, GetSystemMetricsForDpi, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, VK_CONTROL, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, GetClientRect,
    GetCursorPos, GetWindowLongPtrW, GetWindowRect, IsIconic, LoadCursorW, LoadImageW,
    MsgWaitForMultipleObjectsEx, PeekMessageW, PostMessageW, PostQuitMessage, RegisterClassExW,
    SetCursor, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    SystemParametersInfoW, TranslateMessage, CREATESTRUCTW, GWLP_USERDATA, HICON, HTBOTTOM,
    HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT,
    HTTOPRIGHT, IDC_ARROW, IDC_HAND, IMAGE_ICON, LR_DEFAULTCOLOR, MSG, MWMO_INPUTAVAILABLE,
    PM_REMOVE, QS_ALLINPUT, SM_CXICON, SM_CXSMICON, SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_NOZORDER,
    SW_MINIMIZE, SW_SHOW, WINDOW_EX_STYLE, WM_APP, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_DPICHANGED,
    WM_ENTERSIZEMOVE, WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_NCCREATE, WM_NCHITTEST, WM_SIZE, WM_SYSCOMMAND,
    WNDCLASSEXW, WS_CLIPCHILDREN, WS_EX_APPWINDOW, WS_EX_NOREDIRECTIONBITMAP, WS_MINIMIZEBOX,
    WS_POPUP, WS_THICKFRAME,
};

const WINDOW_CLASS: PCWSTR = w!("DaimonImePanelUIWindow");
const WINDOW_TITLE: PCWSTR = w!("Daimon IME");

const WM_APP_AI_TEST_DONE: u32 = WM_APP + 10;
const WM_APP_SYNC_DONE: u32 = WM_APP + 11;
const WM_APP_UPDATE_DONE: u32 = WM_APP + 12;
const CF_UNICODETEXT_ID: u32 = 13;
const SC_KEYMENU: usize = 0xF100;
const PANEL_PREFS_FILE: &str = "panel_ui.ini";
const WINDOW_PLACE_FILE: &str = "window.ini";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum UiLang {
    #[default]
    Zh,
    En,
}

impl UiLang {
    fn is_en(self) -> bool {
        matches!(self, Self::En)
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Zh => "zh",
            Self::En => "en",
        }
    }

    fn parse(s: &str) -> Self {
        if s.trim().eq_ignore_ascii_case("en") {
            Self::En
        } else {
            Self::Zh
        }
    }
}

#[inline]
fn tr(en: bool, zh: &'static str, en_txt: &'static str) -> &'static str {
    if en { en_txt } else { zh }
}

struct SectionMeta {
    title: &'static str,
    title_en: &'static str,
    sub: &'static str,
    sub_en: &'static str,
    label: &'static str,
    label_en: &'static str,
    icon: IconId,
}

const SECTIONS: [SectionMeta; SECTION_COUNT] = [
    SectionMeta {
        title: "Daimon",
        title_en: "Daimon",
        sub: "轻量游戏兼容智能输入法 · 实时状态与快捷入口",
        sub_en: "Lightweight game-compatible smart IME · Live telemetry & controls",
        label: "总览",
        label_en: "Overview",
        icon: IconId::Overview,
    },
    SectionMeta {
        title: "输入",
        title_en: "Input",
        sub: "输入方案 · 候选栏参数 · 行为开关即时生效",
        sub_en: "Schemes · Candidate bar tuning · Instant behavior toggles",
        label: "输入",
        label_en: "Input",
        icon: IconId::Input,
    },
    SectionMeta {
        title: "外观",
        title_en: "Appearance",
        sub: "主题皮肤 · 真实桌面模糊 · 玻璃质感细节",
        sub_en: "Themes · Live desktop blur · Crystal glass craft",
        label: "外观",
        label_en: "Look",
        icon: IconId::Look,
    },
    SectionMeta {
        title: "动效",
        title_en: "Motion",
        sub: "3D 倾斜感应 · 弹性曲线 · 过渡与缩放",
        sub_en: "3D tilt · Spring physics · Transitions & UI scale",
        label: "动效",
        label_en: "Motion",
        icon: IconId::Motion,
    },
    SectionMeta {
        title: "词库",
        title_en: "Lexicon",
        sub: "外部雾凇拼音按需拉取并 OS mmap 只读映射",
        sub_en: "On-demand rime-ice HTTPS sync mapped read-only via OS mmap",
        label: "词库",
        label_en: "Lexicon",
        icon: IconId::Lexicon,
    },
    SectionMeta {
        title: "AI 设置",
        title_en: "AI Settings",
        sub: "",
        sub_en: "",
        label: "AI 设置",
        label_en: "AI",
        icon: IconId::Ai,
    },
    SectionMeta {
        title: "快捷键",
        title_en: "Shortcuts",
        sub: "输入法与控制面板快捷操作一览",
        sub_en: "IME typing and control center keyboard shortcuts",
        label: "快捷键",
        label_en: "Keys",
        icon: IconId::Keys,
    },
];

#[derive(Clone, Debug)]
struct PanelPrefs {
    blur_enabled: bool,
    blur_radius: f32,
    tilt_enabled: bool,
    tilt_strength: f32,
    top_highlight: bool,
    film_grain: bool,
    panel_radius: f32,
    ui_scale: f32,
    transitions_on: bool,
    spring_on: bool,
    reduce_motion: bool,
    transition_ms: f32,
    remember_pos: bool,
    dev_mode: bool,
    ui_lang: UiLang,
}

impl Default for PanelPrefs {
    fn default() -> Self {
        Self {
            blur_enabled: true,
            blur_radius: DEFAULT_BLUR_RADIUS,
            tilt_enabled: true,
            tilt_strength: 45.0,
            top_highlight: true,
            film_grain: false,
            panel_radius: 22.0,
            ui_scale: 100.0,
            transitions_on: true,
            spring_on: true,
            reduce_motion: false,
            transition_ms: 260.0,
            remember_pos: true,
            dev_mode: false,
            ui_lang: UiLang::Zh,
        }
    }
}

impl PanelPrefs {
    fn load(data_dir: &Path) -> Self {
        let mut p = Self::default();
        let Ok(raw) = std::fs::read_to_string(data_dir.join(PANEL_PREFS_FILE)) else {
            return p;
        };
        let pb = |v: &str| matches!(v.trim(), "1" | "true" | "TRUE");
        for line in raw.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "blur_enabled" => p.blur_enabled = pb(v),
                "blur_radius" => if let Ok(f) = v.parse::<f32>() { p.blur_radius = f.clamp(0.0, 100.0); },
                "tilt_enabled" => p.tilt_enabled = pb(v),
                "tilt_strength" => if let Ok(f) = v.parse::<f32>() { p.tilt_strength = f.clamp(0.0, 100.0); },
                "top_highlight" => p.top_highlight = pb(v),
                "color_refract" => {}
                "film_grain" => p.film_grain = pb(v),
                "panel_radius" => if let Ok(f) = v.parse::<f32>() { p.panel_radius = f.clamp(0.0, 34.0); },
                "ui_scale" => if let Ok(f) = v.parse::<f32>() { p.ui_scale = f.clamp(80.0, 130.0); },
                "transitions_on" => p.transitions_on = pb(v),
                "spring_on" => p.spring_on = pb(v),
                "reduce_motion" => p.reduce_motion = pb(v),
                "transition_ms" => if let Ok(f) = v.parse::<f32>() { p.transition_ms = f.clamp(80.0, 800.0); },
                "remember_pos" => p.remember_pos = pb(v),
                "dev_mode" => p.dev_mode = pb(v),
                "ui_lang" => p.ui_lang = UiLang::parse(v),
                _ => {}
            }
        }
        p
    }

    fn save(&self, data_dir: &Path) {
        let content = format!(
            "blur_enabled={}\nblur_radius={:.1}\ntilt_enabled={}\ntilt_strength={:.1}\n\
             top_highlight={}\nfilm_grain={}\npanel_radius={:.1}\n\
             ui_scale={:.1}\ntransitions_on={}\nspring_on={}\nreduce_motion={}\n\
             transition_ms={:.0}\nremember_pos={}\ndev_mode={}\nui_lang={}\n",
            self.blur_enabled,
            self.blur_radius,
            self.tilt_enabled,
            self.tilt_strength,
            self.top_highlight,
            self.film_grain,
            self.panel_radius,
            self.ui_scale,
            self.transitions_on,
            self.spring_on,
            self.reduce_motion,
            self.transition_ms,
            self.remember_pos,
            self.dev_mode,
            self.ui_lang.as_str(),
        );
        let _ = atomic_write(&data_dir.join(PANEL_PREFS_FILE), content.as_bytes());
    }
}

fn shape_fingerprint(shape: &WindowShape) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mut push_u32 = |v: u32| {
        for b in v.to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    };
    let mut push_bounds = |b: &RoundedBounds| {
        push_u32(b.left as u32);
        push_u32(b.top as u32);
        push_u32(b.right as u32);
        push_u32(b.bottom as u32);
        push_u32(b.diameter as u32);
    };
    push_bounds(&shape.panel);
    push_bounds(&shape.rail);
    for hint in &shape.hints {
        push_bounds(hint);
    }
    push_u32(shape.projection.xx.to_bits());
    push_u32(shape.projection.xy.to_bits());
    push_u32(shape.projection.yy.to_bits());
    push_u32(shape.projection.depth_x.to_bits());
    push_u32(shape.projection.depth_y.to_bits());
    h
}

#[derive(Clone, Copy, Default)]
struct Ripple {
    pos: (f32, f32),
    host: RectF,
    start: f64,
    used: bool,
}

#[derive(Clone, Copy)]
struct ToggleAnim {
    anim: f32,
    vel: f32,
    press: f32,
    ripple_off: (f32, f32),
    ripple_time: f64,
}

impl Default for ToggleAnim {
    fn default() -> Self {
        Self {
            anim: 0.0,
            vel: 0.0,
            press: 0.0,
            ripple_off: (0.5, 0.5),
            ripple_time: -10.0,
        }
    }
}

#[derive(Clone, Copy)]
struct SliderAnim {
    val: Spring1D,
    press: Spring1D,
    stretch: f32,
    pop: f32,
}

impl Default for SliderAnim {
    fn default() -> Self {
        Self {
            val: Spring1D::new(0.0),
            press: Spring1D::new(0.0),
            stretch: 0.0,
            pop: 0.0,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct ButtonAnim {
    hover_x: Spring1D,
    hover_y: Spring1D,
    press: Spring1D,
    pull_x: Spring1D,
    pull_y: Spring1D,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ToggleKey {
    OfflineOnly,
    DefaultChinese,
    MixedEnglish,
    AutoCnEnSpace,
    FuzzyPinyin,
    TypoCorrection,
    ChinesePunctuation,
    FollowSystemTheme,
    ShowFloatingBar,
    BlurEnabled,
    TopHighlight,
    FilmGrain,
    TiltEnabled,
    TransitionsOn,
    SpringOn,
    ReduceMotion,
    RememberPos,
    AiContinuation,
    AiCache,
    DevMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SliderKey {
    PageSize,
    CandFontSize,
    CandRadius,
    BlurRadius,
    GlassOpacity,
    PanelRadius,
    TiltStrength,
    TransitionMs,
    UiScale,
    AiTimeoutSec,
}

impl ToggleKey {
    const ALL: [ToggleKey; 20] = [
        ToggleKey::OfflineOnly,
        ToggleKey::DefaultChinese,
        ToggleKey::MixedEnglish,
        ToggleKey::AutoCnEnSpace,
        ToggleKey::FuzzyPinyin,
        ToggleKey::TypoCorrection,
        ToggleKey::ChinesePunctuation,
        ToggleKey::FollowSystemTheme,
        ToggleKey::ShowFloatingBar,
        ToggleKey::BlurEnabled,
        ToggleKey::TopHighlight,
        ToggleKey::FilmGrain,
        ToggleKey::TiltEnabled,
        ToggleKey::TransitionsOn,
        ToggleKey::SpringOn,
        ToggleKey::ReduceMotion,
        ToggleKey::RememberPos,
        ToggleKey::AiContinuation,
        ToggleKey::AiCache,
        ToggleKey::DevMode,
    ];
}

impl SliderKey {
    const ALL: [SliderKey; 10] = [
        SliderKey::PageSize,
        SliderKey::CandFontSize,
        SliderKey::CandRadius,
        SliderKey::BlurRadius,
        SliderKey::GlassOpacity,
        SliderKey::PanelRadius,
        SliderKey::TiltStrength,
        SliderKey::TransitionMs,
        SliderKey::UiScale,
        SliderKey::AiTimeoutSec,
    ];
}

#[derive(Clone, Debug)]
struct DictSourceEntry {
    name: String,
    url: String,
    fallback_url: Option<String>,
    enabled: bool,
}

#[derive(Clone, Debug)]
enum HitAction {
    CycleSkin,
    Minimize,
    Close,
    SyncDict,
    ImportCustomDict,
    ToggleDictSource(usize),
    DeleteCustomDict(String),
    GoSection(usize),
    SetUiLang(UiLang),
    ConfirmDevMode,
    CancelDevConfirm,
    Toggle(ToggleKey),
    Slider(SliderKey, f32, f32, f32, f32, f32), // (key, vmin, vmax, step, x0, x1)
    SetScheme(PinyinScheme),
    SetSpecialFont(SpecialFontStyle),
    SetLayout(&'static str),
    SetSmoothness(u8),
    SetSkin(UiSkin),
    SelectAiPreset(&'static str),
    SelectTargetLang(&'static str),
    SetDebounce(u32),
    FocusField(usize),
    TestAi,
    SaveAi,
    ClearApiKey,
    OpenUpgradeModal,
    CheckUpdate,
    AstrolabePulse,
    LiquidBtn(u64, Box<HitAction>),
    ScrollThumb(f32, f32, f32), // (track_top, travel, limit)
}

#[derive(Clone, Debug)]
struct HitItem {
    rect: RectF,
    action: HitAction,
    hand: bool,
}

#[derive(Clone, Copy, Debug)]
struct ActiveDrag {
    key: SliderKey,
    vmin: f32,
    vmax: f32,
    step: f32,
    x0: f32,
    x1: f32,
}

#[derive(Clone, Copy, Debug)]
struct ScrollDrag {
    track_top: f32,
    travel: f32,
    limit: f32,
    grab_y: f32,
}

#[derive(Clone, Debug)]
enum TestStatus {
    Idle,
    Testing,
    Ok(String),
    Err(String),
}

struct PanelApp {
    hwnd: HWND,
    gfx: PanelGfx,
    window_blur: Option<WindowBlur>,

    data_dir: PathBuf,
    explicit_data_dir: bool,
    pipe_name: String,
    config: SettingsConfig,
    prefs: PanelPrefs,
    stats: Option<DaemonStats>,
    snapshot_size_mb: f64,
    vial_display_mb: f32,
    vial_start: Instant,
    mem_history: [f32; 48],
    mem_history_seeded: bool,
    last_stats_poll: Instant,

    skin: UiSkin,
    theme: PanelTheme,
    pending_skin: Option<UiSkin>,
    theme_origin: (f32, f32),
    theme_switch_req: bool,

    dpi: f32,
    scr_w: f32,
    scr_h: f32,
    start_instant: Instant,
    last_frame: Instant,
    section: usize,
    section_t: f64,
    displayed_scale: f32,

    tab_spring: LiquidTabSpring,
    motes: AmbientMoteField,
    astrolabe: AstrolabeRig,
    preview_showcase: PreviewShowcase,
    section_parallax: SectionParallax,
    prev_mouse: (f32, f32),
    mouse_vel: (f32, f32),

    dev_confirm_open: bool,
    dev_confirm_anim: f32,
    upgrade_modal: UpgradeModalState,

    light_pos: (f32, f32),
    light_alpha: f32,
    tilt: (f32, f32),
    scroll: [f32; SECTION_COUNT],
    scroll_target: [f32; SECTION_COUNT],

    toggle_anims: [ToggleAnim; 20],
    slider_anims: [SliderAnim; 10],
    btn_anims: HashMap<u64, ButtonAnim>,
    pressed_btn: Option<(u64, (f32, f32), HitAction, RectF)>,
    row_hover: [f32; 16],
    ripples: [Ripple; 8],
    dict_sources: Vec<DictSourceEntry>,
    custom_dicts: Vec<(String, u64)>,

    mouse_pos: (f32, f32),
    mouse_valid: bool,
    mouse_down: bool,
    active_drag: Option<ActiveDrag>,
    scroll_drag: Option<ScrollDrag>,
    hover_slider: Option<SliderKey>,
    hover_toggle: Option<ToggleKey>,
    hits: Vec<HitItem>,
    shape: WindowShape,
    last_applied_shape: Option<u64>,
    force_render: bool,
    header_bottom: f32,
    panel_visibility: f32,
    blur_tr: SliderTransition,

    mark_bmp: Option<(UiSkin, ID2D1Bitmap)>,
    fields: [D2dField; 3],
    active_field: Option<usize>,
    status_text: String,
    sync_running: bool,
    update_checking: bool,
    last_update_msg: String,
    ai_test_status: TestStatus,
    ai_test_result_shared: Arc<Mutex<Option<(bool, u32, String)>>>,
    sync_result_shared: Arc<Mutex<Option<Result<String, String>>>>,
    update_result_shared: Arc<Mutex<Option<(String, String, String, String)>>>,

    prefs_dirty: bool,
    config_dirty: bool,
    last_reload_sent: Instant,
    quit: bool,
    swap_occluded: bool,
    sizing: bool,
    rendering: bool,
}

fn toggle_idx(k: ToggleKey) -> usize {
    k as usize
}

fn slider_idx(k: SliderKey) -> usize {
    k as usize
}

impl PanelApp {
    fn now_secs(&self) -> f64 {
        self.start_instant.elapsed().as_secs_f64()
    }

    fn animations_enabled(&self) -> bool {
        self.prefs.transitions_on && !self.prefs.reduce_motion
    }

    fn visible_sections(&self) -> Vec<usize> {
        if self.prefs.dev_mode {
            vec![0, 1, 2, 3, 4, 5, 6]
        } else {
            vec![0, 1, 2, 4, 5, 6]
        }
    }

    fn get_toggle(&self, k: ToggleKey) -> bool {
        match k {
            ToggleKey::OfflineOnly => self.config.offline_only,
            ToggleKey::DefaultChinese => self.config.default_mode == InputMode::Chinese,
            ToggleKey::MixedEnglish => self.config.mixed_english,
            ToggleKey::AutoCnEnSpace => self.config.auto_cn_en_space,
            ToggleKey::FuzzyPinyin => self.config.fuzzy_pinyin,
            ToggleKey::TypoCorrection => self.config.enable_typo_correction,
            ToggleKey::ChinesePunctuation => self.config.chinese_punctuation,
            ToggleKey::FollowSystemTheme => self.config.follow_system_theme,
            ToggleKey::ShowFloatingBar => self.config.show_floating_bar,
            ToggleKey::BlurEnabled => self.prefs.blur_enabled,
            ToggleKey::TopHighlight => self.prefs.top_highlight,
            ToggleKey::FilmGrain => self.prefs.film_grain,
            ToggleKey::TiltEnabled => self.prefs.tilt_enabled,
            ToggleKey::TransitionsOn => self.prefs.transitions_on,
            ToggleKey::SpringOn => self.prefs.spring_on,
            ToggleKey::ReduceMotion => self.prefs.reduce_motion,
            ToggleKey::RememberPos => self.prefs.remember_pos,
            ToggleKey::AiContinuation => self.config.ai_continuation_enabled,
            ToggleKey::AiCache => self.config.ai_cache_enabled,
            ToggleKey::DevMode => self.prefs.dev_mode,
        }
    }

    fn set_toggle(&mut self, k: ToggleKey, val: bool) {
        let mut save_cfg = false;
        let mut save_prefs = false;
        match k {
            ToggleKey::OfflineOnly => { self.config.offline_only = val; save_cfg = true; }
            ToggleKey::DefaultChinese => {
                self.config.default_mode = if val { InputMode::Chinese } else { InputMode::English };
                save_cfg = true;
            }
            ToggleKey::MixedEnglish => { self.config.mixed_english = val; save_cfg = true; }
            ToggleKey::AutoCnEnSpace => { self.config.auto_cn_en_space = val; save_cfg = true; }
            ToggleKey::FuzzyPinyin => { self.config.fuzzy_pinyin = val; save_cfg = true; }
            ToggleKey::TypoCorrection => { self.config.enable_typo_correction = val; save_cfg = true; }
            ToggleKey::ChinesePunctuation => { self.config.chinese_punctuation = val; save_cfg = true; }
            ToggleKey::FollowSystemTheme => {
                self.config.follow_system_theme = val;
                let target_id = resolve_effective_theme(&self.config.theme, val);
                let target_skin = UiSkin::from_id(&target_id);
                if target_skin != self.skin {
                    self.skin = target_skin;
                    self.theme = PanelTheme::for_skin(target_skin);
                    self.mark_bmp = None;
                }
                save_cfg = true;
            }
            ToggleKey::ShowFloatingBar => {
                self.config.show_floating_bar = val;
                save_cfg = true;
            }
            ToggleKey::BlurEnabled => { self.prefs.blur_enabled = val; save_prefs = true; }
            ToggleKey::TopHighlight => { self.prefs.top_highlight = val; save_prefs = true; }
            ToggleKey::FilmGrain => { self.prefs.film_grain = val; save_prefs = true; }
            ToggleKey::TiltEnabled => { self.prefs.tilt_enabled = val; save_prefs = true; }
            ToggleKey::TransitionsOn => { self.prefs.transitions_on = val; save_prefs = true; }
            ToggleKey::SpringOn => { self.prefs.spring_on = val; save_prefs = true; }
            ToggleKey::ReduceMotion => { self.prefs.reduce_motion = val; save_prefs = true; }
            ToggleKey::RememberPos => { self.prefs.remember_pos = val; save_prefs = true; }
            ToggleKey::AiContinuation => { self.config.ai_continuation_enabled = val; save_cfg = true; }
            ToggleKey::AiCache => { self.config.ai_cache_enabled = val; save_cfg = true; }
            ToggleKey::DevMode => {
                self.prefs.dev_mode = val;
                if !val && self.section == 3 {
                    self.section = 0;
                    self.section_t = self.now_secs();
                }
                save_prefs = true;
            }
        }
        if save_cfg {
            self.save_config_and_reload("已更新设置");
        }
        if save_prefs {
            self.prefs_dirty = true;
        }
    }

    fn get_slider(&self, k: SliderKey) -> f32 {
        match k {
            SliderKey::PageSize => self.config.page_size as f32,
            SliderKey::CandFontSize => self.config.candidate_font_size as f32,
            SliderKey::CandRadius => self.config.candidate_radius as f32,
            SliderKey::BlurRadius => self.prefs.blur_radius,
            SliderKey::GlassOpacity => self.config.glass_opacity as f32,
            SliderKey::PanelRadius => self.prefs.panel_radius,
            SliderKey::TiltStrength => self.prefs.tilt_strength,
            SliderKey::TransitionMs => self.prefs.transition_ms,
            SliderKey::UiScale => self.prefs.ui_scale,
            SliderKey::AiTimeoutSec => (self.config.ai_timeout_ms / 1000) as f32,
        }
    }

    fn set_slider(&mut self, k: SliderKey, val: f32) {
        let mut save_cfg = false;
        let mut save_prefs = false;
        match k {
            SliderKey::PageSize => {
                let ps = val.round().clamp(5.0, 9.0) as u8;
                if self.config.page_size != ps {
                    self.config.page_size = ps;
                    save_cfg = true;
                }
            }
            SliderKey::CandFontSize => {
                let fs = val.round().clamp(14.0, 20.0) as u8;
                if self.config.candidate_font_size != fs {
                    self.config.candidate_font_size = fs;
                    save_cfg = true;
                }
            }
            SliderKey::CandRadius => {
                let rad = val.round().clamp(6.0, 20.0) as u8;
                if self.config.candidate_radius != rad {
                    self.config.candidate_radius = rad;
                    save_cfg = true;
                }
            }
            SliderKey::GlassOpacity => {
                let op = val.round().clamp(50.0, 95.0) as u8;
                if self.config.glass_opacity != op {
                    self.config.glass_opacity = op;
                    save_cfg = true;
                }
            }
            SliderKey::AiTimeoutSec => {
                let ms = (val.round().clamp(2.0, 15.0) as u32) * 1000;
                if self.config.ai_timeout_ms != ms {
                    self.config.ai_timeout_ms = ms;
                    save_cfg = true;
                }
            }
            SliderKey::BlurRadius => { self.prefs.blur_radius = val.clamp(0.0, 100.0); save_prefs = true; }
            SliderKey::PanelRadius => { self.prefs.panel_radius = val.clamp(0.0, 34.0); save_prefs = true; }
            SliderKey::TiltStrength => { self.prefs.tilt_strength = val.clamp(0.0, 100.0); save_prefs = true; }
            SliderKey::TransitionMs => { self.prefs.transition_ms = val.clamp(80.0, 800.0); save_prefs = true; }
            SliderKey::UiScale => { self.prefs.ui_scale = val.clamp(80.0, 130.0); save_prefs = true; }
        }
        if save_cfg {
            self.config_dirty = true;
        }
        if save_prefs {
            self.prefs_dirty = true;
        }
    }

    fn sync_toggle_targets(&mut self) {
        for (i, &key) in ToggleKey::ALL.iter().enumerate() {
            let on = self.get_toggle(key);
            self.toggle_anims[i].anim = if on { 1.0 } else { 0.0 };
        }
        for (i, &key) in SliderKey::ALL.iter().enumerate() {
            self.slider_anims[i].val.snap(self.get_slider(key));
            self.slider_anims[i].press.snap(0.0);
            self.slider_anims[i].stretch = 0.0;
        }
    }

    fn spawn_ripple(&mut self, pos: (f32, f32), host: RectF) {
        let now = self.now_secs();
        for rp in &mut self.ripples {
            if !rp.used || (now - rp.start) > 0.62 {
                *rp = Ripple {
                    pos,
                    host,
                    start: now,
                    used: true,
                };
                return;
            }
        }
        if let Some(oldest) = self
            .ripples
            .iter_mut()
            .min_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal))
        {
            *oldest = Ripple {
                pos,
                host,
                start: now,
                used: true,
            };
        }
    }

    fn request_skin_switch(&mut self, target: UiSkin, origin: (f32, f32)) {
        if self.config.follow_system_theme {
            self.config.follow_system_theme = false;
            self.config_dirty = true;
        }
        if target == self.skin || self.gfx.reveal.is_active() || self.theme_switch_req {
            return;
        }
        self.pending_skin = Some(target);
        self.theme_origin = origin;
        self.theme_switch_req = true;
    }

    fn save_config_and_reload(&mut self, msg: &str) {
        if let Err(e) = self.config.save(&self.data_dir) {
            self.status_text = format!("保存失败：{e}");
        } else if send_reload_config(&self.pipe_name) {
            self.status_text = format!("{msg} · 已即时生效");
        } else {
            self.status_text = format!("{msg} · 守护离线，下次启动生效");
        }
        self.config_dirty = false;
        self.last_reload_sent = Instant::now();
    }

    fn flush_deferred_saves(&mut self) {
        if self.config_dirty && self.last_reload_sent.elapsed().as_millis() >= 140 {
            self.save_config_and_reload("已即时应用参数");
        }
        if self.prefs_dirty && self.active_drag.is_none() {
            self.prefs.save(&self.data_dir);
            self.prefs_dirty = false;
        }
    }

    fn refresh_stats(&mut self) {
        self.stats = fetch_daemon_stats(&self.pipe_name);
        self.snapshot_size_mb = measure_active_dict_mb(&self.data_dir);
        if let Some(ref s) = self.stats {
            let target = s.working_set_kb as f32 / 1024.0;
            if self.vial_display_mb <= 0.01 {
                self.vial_display_mb = target;
            }
            if !self.mem_history_seeded {
                self.mem_history = [target; 48];
                self.mem_history_seeded = true;
            } else {
                self.mem_history.rotate_left(1);
                self.mem_history[47] = target;
            }
        }
        self.last_stats_poll = Instant::now();
    }

    fn select_section(&mut self, idx: usize) {
        if idx >= SECTION_COUNT || idx == self.section {
            return;
        }
        let dir = if idx > self.section { 1.0 } else { -1.0 };
        self.section_parallax.trigger(dir);
        if idx == 0 {
            self.astrolabe.trigger_ignition();
        }
        self.section = idx;
        self.row_hover = [0.0; 16];
        let now = self.now_secs();
        self.section_t = now;
        if idx != 5 {
            self.active_field = None;
        } else {
            self.fields[0].set_text(&self.config.ai_endpoint);
            self.fields[1].set_text(&self.config.ai_model);
        }
    }

    fn trigger_sync(&mut self) {
        self.trigger_sync_mode(false);
    }

    fn trigger_sync_mode(&mut self, local_only: bool) {
        if self.sync_running {
            return;
        }
        if !local_only {
            self.config.offline_only = false;
            let _ = self.config.save(&self.data_dir);
            let _ = send_reload_config(&self.pipe_name);
        }
        self.sync_running = true;
        self.status_text = if local_only {
            "正在重新编译本地与自定义词库...".to_owned()
        } else {
            "正在后台同步雾凇拼音词库并编译 mmap 快照...".to_owned()
        };

        let data_dir = self.data_dir.clone();
        let explicit = self.explicit_data_dir;
        let pipe = self.pipe_name.clone();
        let shared = Arc::clone(&self.sync_result_shared);
        let hwnd_raw = self.hwnd.0 as isize;
        thread::spawn(move || {
            let res = run_sync_worker(&data_dir, explicit, &pipe, local_only);
            if let Ok(mut g) = shared.lock() {
                *g = Some(res);
            }
            unsafe {
                let _ = PostMessageW(
                    HWND(hwnd_raw as *mut c_void),
                    WM_APP_SYNC_DONE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });
    }

    fn trigger_update_check(&mut self) {
        if self.update_checking {
            return;
        }
        let en = self.prefs.ui_lang.is_en();
        if self.config.offline_only {
            let msg = tr(
                en,
                "离线模式已开启，请先关闭后再检查更新",
                "Offline mode is active; disable it to check for updates",
            )
            .to_owned();
            self.last_update_msg = msg.clone();
            self.status_text = msg;
            return;
        }
        self.update_checking = true;
        let checking = tr(
            en,
            "正在依次检测 GitHub 与加速镜像源...",
            "Checking GitHub and CDN mirrors...",
        )
        .to_owned();
        self.last_update_msg = checking.clone();
        self.status_text = checking;

        let data_dir = self.data_dir.clone();
        let shared = Arc::clone(&self.update_result_shared);
        let hwnd_raw = self.hwnd.0 as isize;
        thread::spawn(move || {
            let outcome = run_update_check_worker(&data_dir);
            if let Ok(mut g) = shared.lock() {
                *g = Some(outcome);
            }
            unsafe {
                let _ = PostMessageW(
                    HWND(hwnd_raw as *mut c_void),
                    WM_APP_UPDATE_DONE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });
    }

    fn import_custom_dict(&mut self) {
        let Some(src) = open_dict_file_dialog(self.hwnd) else {
            return;
        };
        let Ok(meta) = std::fs::metadata(&src) else {
            self.status_text = "无法读取所选词库文件".to_owned();
            return;
        };
        if meta.len() == 0 || meta.len() > 32 * 1024 * 1024 {
            self.status_text = "自定义词库文件大小须在 1B ~ 32MB 之间".to_owned();
            return;
        }
        let dir = self.data_dir.join("custom_dicts");
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let raw_name = src
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("custom.txt");
        let safe_name: String = raw_name
            .chars()
            .map(|c| {
                if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                    '_'
                } else {
                    c
                }
            })
            .collect();
        let dst = dir.join(&safe_name);
        if std::fs::copy(&src, &dst).is_ok() {
            self.custom_dicts = scan_custom_dicts(&self.data_dir);
            self.trigger_sync_mode(true);
        } else {
            self.status_text = "复制自定义词库失败".to_owned();
        }
    }

    fn delete_custom_dict(&mut self, name: &str) {
        if name.contains('/') || name.contains('\\') || name.contains("..") {
            return;
        }
        let path = self.data_dir.join("custom_dicts").join(name);
        let _ = std::fs::remove_file(path);
        self.custom_dicts = scan_custom_dicts(&self.data_dir);
        self.trigger_sync_mode(true);
    }

    fn trigger_ai_test(&mut self) {
        let ep = self.fields[0].value.trim().to_owned();
        let model = self.fields[1].value.trim().to_owned();
        let key_hex = if !self.fields[2].value.trim().is_empty() {
            let mut raw = self.fields[2].value.clone();
            self.fields[2].set_text("");
            match self.config.set_api_key_and_zeroize(&mut raw) {
                Ok(()) => {
                    self.config.ai_endpoint = ep.clone();
                    self.config.ai_model = model.clone();
                    let _ = self.config.save(&self.data_dir);
                    let _ = send_reload_config(&self.pipe_name);
                    self.config.api_key_dpapi_hex.clone()
                }
                Err(e) => {
                    zeroize_string(&mut raw);
                    self.ai_test_status = TestStatus::Err(format!("Key 加密失败：{e}"));
                    return;
                }
            }
        } else {
            self.config.api_key_dpapi_hex.clone()
        };

        self.ai_test_status = TestStatus::Testing;
        self.status_text = "正在发起 AI 连通性测试...".to_owned();
        let pipe = self.pipe_name.clone();
        let shared = Arc::clone(&self.ai_test_result_shared);
        let hwnd_raw = self.hwnd.0 as isize;
        thread::spawn(move || {
            let res = send_test_ai_connection(&pipe, &ep, &model, &key_hex)
                .unwrap_or_else(|err| (false, 0, err));
            if let Ok(mut g) = shared.lock() {
                *g = Some(res);
            }
            unsafe {
                let _ = PostMessageW(
                    HWND(hwnd_raw as *mut c_void),
                    WM_APP_AI_TEST_DONE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });
    }

    fn save_ai_fields(&mut self) {
        self.config.ai_endpoint = self.fields[0].value.trim().to_owned();
        self.config.ai_model = self.fields[1].value.trim().to_owned();
        if !self.fields[2].value.trim().is_empty() {
            let mut raw = self.fields[2].value.clone();
            self.fields[2].set_text("");
            if let Err(e) = self.config.set_api_key_and_zeroize(&mut raw) {
                zeroize_string(&mut raw);
                self.status_text = format!("加密 API Key 失败：{e}");
                return;
            }
            zeroize_string(&mut raw);
        }
        self.save_config_and_reload("AI 配置与加密密钥已保存");
    }

    fn ensure_mark_bmp(&mut self) -> Option<ID2D1Bitmap> {
        if let Some((sk, ref bmp)) = self.mark_bmp {
            if sk == self.skin {
                return Some(bmp.clone());
            }
        }
        let (moon_rgb, _) = self.skin.mark_colors();
        // Crisp 96x96 area-averaged logo with pure crimson-red monochrome character silhouette.
        const MARK_PX: usize = 96;
        let bgra = assets_v15::build_crisp_mark_bgra(MARK_PX, moon_rgb, (0xF0, 0x22, 0x42));
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let bmp = unsafe {
            ID2D1RenderTarget::CreateBitmap(
                &self.gfx.d2d_ctx,
                D2D_SIZE_U {
                    width: MARK_PX as u32,
                    height: MARK_PX as u32,
                },
                Some(bgra.as_ptr() as *const c_void),
                (MARK_PX * 4) as u32,
                &props,
            )
            .ok()?
        };
        self.mark_bmp = Some((self.skin, bmp.clone()));
        Some(bmp)
    }

    fn hit_test_nc(&self, p: POINT) -> LRESULT {
        let mapped = if self.shape.tilted() {
            let pt = self.shape.map((p.x as f32, p.y as f32), true);
            POINT {
                x: pt.0.round() as i32,
                y: pt.1.round() as i32,
            }
        } else {
            p
        };
        let panel = self.shape.panel;
        if mapped.x < panel.left
            || mapped.x >= panel.right
            || mapped.y < panel.top
            || mapped.y >= panel.bottom
        {
            return LRESULT(HTCLIENT as isize);
        }
        let border = (7.0 * self.dpi).ceil() as i32;
        let corner = (panel.diameter as f32 * 0.5).ceil() as i32 + border;
        let left = mapped.x - panel.left;
        let right = panel.right - 1 - mapped.x;
        let top = mapped.y - panel.top;
        let bottom = panel.bottom - 1 - mapped.y;
        if (left < border || top < border) && left < corner && top < corner {
            return LRESULT(HTTOPLEFT as isize);
        }
        if (right < border || top < border) && right < corner && top < corner {
            return LRESULT(HTTOPRIGHT as isize);
        }
        if (left < border || bottom < border) && left < corner && bottom < corner {
            return LRESULT(HTBOTTOMLEFT as isize);
        }
        if (right < border || bottom < border) && right < corner && bottom < corner {
            return LRESULT(HTBOTTOMRIGHT as isize);
        }
        if left < border {
            return LRESULT(HTLEFT as isize);
        }
        if right < border {
            return LRESULT(HTRIGHT as isize);
        }
        if top < border {
            return LRESULT(HTTOP as isize);
        }
        if bottom < border {
            return LRESULT(HTBOTTOM as isize);
        }
        // Keep top-right window controls clickable
        let px = mapped.x as f32;
        let py = mapped.y as f32;
        if py < self.header_bottom && !self.hits.iter().any(|h| h.rect.contains(px, py)) {
            LRESULT(HTCAPTION as isize)
        } else {
            LRESULT(HTCLIENT as isize)
        }
    }

    fn reset_panel_prefs(&mut self) {
        self.prefs = PanelPrefs::default();
        self.config.glass_opacity = 82;
        self.prefs_dirty = true;
        self.config_dirty = true;
        self.scroll = [0.0; SECTION_COUNT];
        self.scroll_target = [0.0; SECTION_COUNT];
        self.sync_toggle_targets();
        self.status_text = "已恢复默认玻璃外观与布局".to_owned();
    }

    fn handle_key_down(&mut self, vk: u32) {
        let ctrl = unsafe { (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 };
        let shift = unsafe { (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 };

        if let Some(fi) = self.active_field {
            match vk {
                0x1B => self.active_field = None,
                0x08 => self.fields[fi].backspace(),
                0x2E => self.fields[fi].delete_fwd(),
                0x25 => {
                    self.fields[fi].select_all = false;
                    self.fields[fi].caret = self.fields[fi].caret.saturating_sub(1);
                }
                0x27 => {
                    self.fields[fi].select_all = false;
                    let len = self.fields[fi].value.chars().count();
                    if self.fields[fi].caret < len {
                        self.fields[fi].caret += 1;
                    }
                }
                0x24 => {
                    self.fields[fi].select_all = false;
                    self.fields[fi].caret = 0;
                }
                0x23 => {
                    self.fields[fi].select_all = false;
                    self.fields[fi].caret = self.fields[fi].value.chars().count();
                }
                0x09 => self.active_field = Some((fi + 1) % 3),
                0x41 if ctrl => self.fields[fi].select_all = true,
                0x56 if ctrl => {
                    if let Some(txt) = clipboard_get_text(self.hwnd) {
                        self.fields[fi].insert_str(&txt);
                    }
                }
                0x43 if ctrl && !self.fields[fi].password => {
                    clipboard_set_text(self.hwnd, &self.fields[fi].value);
                }
                0x58 if ctrl && !self.fields[fi].password => {
                    clipboard_set_text(self.hwnd, &self.fields[fi].value);
                    self.fields[fi].set_text("");
                }
                _ => {}
            }
            return;
        }

        if self.upgrade_modal.open {
            if vk == 0x1B {
                self.upgrade_modal.notice.dismiss(&self.data_dir);
                self.upgrade_modal.close();
            } else if vk == 0x0D {
                let url = self.upgrade_modal.notice.download_url.clone();
                let _ = open_https_release_url(&url);
            }
            return;
        }

        if self.dev_confirm_open {
            match vk {
                0x1B => {
                    self.dev_confirm_open = false;
                }
                0x0D => {
                    self.dev_confirm_open = false;
                    self.set_toggle(ToggleKey::DevMode, true);
                    self.toggle_anims[toggle_idx(ToggleKey::DevMode)].anim = 1.0;
                }
                _ => {}
            }
            return;
        }

        if ctrl && shift {
            match vk {
                0x54 => {
                    let next = self.skin.next();
                    self.request_skin_switch(next, (self.scr_w * 0.5, self.scr_h * 0.5));
                    return;
                }
                0x52 => {
                    self.reset_panel_prefs();
                    return;
                }
                _ => {}
            }
        }

        let vis = self.visible_sections();
        let cur_pos = vis.iter().position(|&v| v == self.section).unwrap_or(0);
        match vk {
            0x09 | 0x27 => self.select_section(vis[(cur_pos + 1) % vis.len()]),
            0x25 => self.select_section(vis[(cur_pos + vis.len() - 1) % vis.len()]),
            0x1B => self.quit = true,
            _ => {}
        }
    }

    fn handle_mouse_down(&mut self, x: f32, y: f32) {
        self.mouse_pos = (x, y);
        self.mouse_valid = true;
        self.mouse_down = true;

        // Check panel hits (inverse-projected space when tilted)
        let mapped = if self.shape.tilted() {
            self.shape.map((x, y), true)
        } else {
            (x, y)
        };
        if self.upgrade_modal.open {
            if self.upgrade_modal.hits.primary_btn.contains(mapped.0, mapped.1) {
                self.upgrade_modal.primary_pressed = true;
            } else if self.upgrade_modal.hits.mirror_btn.w > 1.0
                && self.upgrade_modal.hits.mirror_btn.contains(mapped.0, mapped.1)
            {
                let url = self.upgrade_modal.notice.mirror_url.clone();
                if !url.is_empty() {
                    let _ = open_https_release_url(&url);
                }
            } else if self.upgrade_modal.hits.secondary_btn.contains(mapped.0, mapped.1)
                || !self.upgrade_modal.hits.card.contains(mapped.0, mapped.1)
            {
                self.upgrade_modal.notice.dismiss(&self.data_dir);
                self.upgrade_modal.close();
            }
            return;
        }
        let panel_hit = self
            .hits
            .iter()
            .rev()
            .find(|h| h.rect.contains(mapped.0, mapped.1))
            .cloned();
        if let Some(hit) = panel_hit {
            if self.dev_confirm_open {
                match hit.action {
                    HitAction::ConfirmDevMode | HitAction::CancelDevConfirm => {
                        self.execute_action(hit.action, hit.rect, mapped);
                    }
                    _ => {}
                }
                return;
            }
            if let HitAction::LiquidBtn(id, inner) = hit.action {
                self.pressed_btn = Some((id, mapped, *inner, hit.rect));
                unsafe {
                    SetCapture(self.hwnd);
                }
                return;
            }
            self.execute_action(hit.action, hit.rect, mapped);
        } else if self.dev_confirm_open {
            self.dev_confirm_open = false;
        } else if self.active_field.is_some() {
            self.active_field = None;
        }
    }

    fn execute_action(&mut self, action: HitAction, rect: RectF, pt: (f32, f32)) {
        match action {
            HitAction::CycleSkin => {
                let next = self.skin.next();
                self.request_skin_switch(next, self.mouse_pos);
                self.spawn_ripple(self.mouse_pos, rect);
            }
            HitAction::Minimize => unsafe {
                let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
            },
            HitAction::Close => {
                self.quit = true;
            }
            HitAction::SyncDict => self.trigger_sync(),
            HitAction::ImportCustomDict => self.import_custom_dict(),
            HitAction::ToggleDictSource(idx) => {
                if let Some(entry) = self.dict_sources.get_mut(idx) {
                    entry.enabled = !entry.enabled;
                    save_dict_sources(&self.data_dir, &self.dict_sources);
                }
            }
            HitAction::DeleteCustomDict(name) => self.delete_custom_dict(&name),
            HitAction::GoSection(s) => {
                self.spawn_ripple(pt, rect);
                self.select_section(s);
            }
            HitAction::SetUiLang(lang) => {
                if self.prefs.ui_lang != lang {
                    self.prefs.ui_lang = lang;
                    self.prefs_dirty = true;
                    self.tab_spring.ready = false;
                    self.spawn_ripple(pt, rect);
                }
            }
            HitAction::ConfirmDevMode => {
                self.dev_confirm_open = false;
                self.set_toggle(ToggleKey::DevMode, true);
                let now = self.now_secs();
                self.toggle_anims[toggle_idx(ToggleKey::DevMode)].ripple_off = (0.5, 0.5);
                self.toggle_anims[toggle_idx(ToggleKey::DevMode)].ripple_time = now;
            }
            HitAction::CancelDevConfirm => {
                self.dev_confirm_open = false;
            }
            HitAction::Toggle(k) => {
                let cur = self.get_toggle(k);
                if k == ToggleKey::DevMode && !cur {
                    self.dev_confirm_open = true;
                    return;
                }
                self.set_toggle(k, !cur);
                let now = self.now_secs();
                let anim = &mut self.toggle_anims[toggle_idx(k)];
                if rect.w > 1.0 && rect.h > 1.0 {
                    anim.ripple_off = ((pt.0 - rect.x) / rect.w, (pt.1 - rect.y) / rect.h);
                    anim.ripple_time = now;
                }
            }
            HitAction::Slider(k, vmin, vmax, step, x0, x1) => {
                let drag = ActiveDrag {
                    key: k,
                    vmin,
                    vmax,
                    step,
                    x0,
                    x1,
                };
                self.active_drag = Some(drag);
                self.apply_slider_drag(drag, pt.0);
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            HitAction::ScrollThumb(track_top, travel, limit) => {
                let thumb_y = if limit > 0.0 {
                    track_top + travel * (self.scroll[self.section] / limit)
                } else {
                    track_top
                };
                let grab_y = (pt.1 - thumb_y).clamp(0.0, travel.max(1.0));
                self.scroll_drag = Some(ScrollDrag {
                    track_top,
                    travel,
                    limit,
                    grab_y,
                });
                self.apply_scroll_drag(pt.1);
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            HitAction::SetScheme(sc) => {
                self.config.scheme = sc;
                self.save_config_and_reload(&format!("已切换输入方案：{}", scheme_display_name(sc)));
            }
            HitAction::SetSpecialFont(sf) => {
                self.config.special_font = sf;
                self.save_config_and_reload(&format!("已切换特殊字体：{}", sf.display_name_for(false)));
            }
            HitAction::OpenUpgradeModal => {
                let notice = UpdateNotice::load_pending(&self.data_dir)
                    .unwrap_or_else(UpdateNotice::reserved_preview);
                self.upgrade_modal.open_with(notice);
            }
            HitAction::CheckUpdate => self.trigger_update_check(),
            HitAction::AstrolabePulse => {
                self.astrolabe.trigger_pulse();
                self.spawn_ripple(pt, rect);
            }
            HitAction::LiquidBtn(_, inner) => {
                self.execute_action(*inner, rect, pt);
            }
            HitAction::SetLayout(lay) => {
                self.config.candidate_layout = lay.to_owned();
                self.save_config_and_reload(if lay == "vertical" {
                    "已切换为竖向候选栏"
                } else {
                    "已切换为横向候选条"
                });
            }
            HitAction::SetSmoothness(lv) => {
                self.config.caret_smoothness = lv.clamp(1, 3);
                self.save_config_and_reload("已更新光标丝滑阻尼");
            }
            HitAction::SetSkin(target) => {
                self.request_skin_switch(target, self.mouse_pos);
            }
            HitAction::SelectAiPreset(id) => {
                let p = find_preset(id);
                self.config.ai_provider = p.id.to_owned();
                if p.id != "custom" {
                    self.config.ai_endpoint = p.endpoint.to_owned();
                    self.config.ai_model = p.default_model.to_owned();
                    self.fields[0].set_text(p.endpoint);
                    self.fields[1].set_text(p.default_model);
                }
                self.ai_test_status = TestStatus::Idle;
                self.status_text = format!("已选择 {}（粘贴 Key 后点击测试连接）", p.display_name);
            }
            HitAction::SelectTargetLang(code) => {
                self.config.translate_target_lang = code.to_owned();
                self.save_config_and_reload("已更新翻译目标语种");
            }
            HitAction::SetDebounce(ms) => {
                self.config.aux_auto_debounce_ms = ms;
                self.save_config_and_reload("已更新翻译触发方式");
            }
            HitAction::FocusField(idx) => {
                self.active_field = Some(idx.min(2));
            }
            HitAction::TestAi => self.trigger_ai_test(),
            HitAction::SaveAi => self.save_ai_fields(),
            HitAction::ClearApiKey => {
                self.config.clear_api_key();
                self.fields[2].set_text("");
                self.ai_test_status = TestStatus::Idle;
                self.save_config_and_reload("已清除加密 API Key");
            }
        }
    }

    fn apply_slider_drag(&mut self, d: ActiveDrag, mx: f32) {
        let mw = (d.x1 - d.x0).max(1.0);
        let p = saturate((mx - d.x0) / mw);
        let mut nv = d.vmin + p * (d.vmax - d.vmin);
        if d.step > 0.0 {
            nv = d.vmin + ((nv - d.vmin) / d.step + 0.5).floor() * d.step;
        }
        nv = nv.clamp(d.vmin, d.vmax);
        let old = self.get_slider(d.key);
        if (nv - old).abs() > 1e-4 {
            self.set_slider(d.key, nv);
            self.slider_anims[slider_idx(d.key)].pop = 1.0;
        }
    }

    fn apply_scroll_drag(&mut self, my: f32) {
        if let Some(sd) = self.scroll_drag {
            if sd.travel > 0.0 {
                let off = sd.limit * saturate((my - sd.track_top - sd.grab_y) / sd.travel);
                self.scroll[self.section] = off;
                self.scroll_target[self.section] = off;
            }
        }
    }

    fn handle_mouse_move(&mut self, x: f32, y: f32) {
        self.mouse_pos = (x, y);
        self.mouse_valid = true;
        if let Some(d) = self.active_drag {
            let mapped = if self.shape.tilted() {
                self.shape.map((x, y), true)
            } else {
                (x, y)
            };
            self.apply_slider_drag(d, mapped.0);
            return;
        }
        if self.scroll_drag.is_some() {
            let mapped = if self.shape.tilted() {
                self.shape.map((x, y), true)
            } else {
                (x, y)
            };
            self.apply_scroll_drag(mapped.1);
            return;
        }
        // Update hover cursor hint
        let mapped = if self.shape.tilted() {
            self.shape.map((x, y), true)
        } else {
            (x, y)
        };
        let on_panel = self
            .hits
            .iter()
            .any(|h| h.hand && h.rect.contains(mapped.0, mapped.1));
        unsafe {
            let cur = LoadCursorW(None, if on_panel { IDC_HAND } else { IDC_ARROW });
            if let Ok(c) = cur {
                SetCursor(c);
            }
        }
    }

    fn handle_mouse_up(&mut self) {
        self.mouse_down = false;
        if self.upgrade_modal.open && self.upgrade_modal.primary_pressed {
            self.upgrade_modal.primary_pressed = false;
            let mapped = if self.shape.tilted() {
                self.shape.map(self.mouse_pos, true)
            } else {
                self.mouse_pos
            };
            if self.upgrade_modal.hits.primary_btn.contains(mapped.0, mapped.1) {
                let url = self.upgrade_modal.notice.download_url.clone();
                let _ = open_https_release_url(&url);
            }
        }
        if let Some((_, _, action, rect)) = self.pressed_btn.take() {
            unsafe {
                let _ = ReleaseCapture();
            }
            let mapped = if self.shape.tilted() {
                self.shape.map(self.mouse_pos, true)
            } else {
                self.mouse_pos
            };
            let expand = 24.0;
            let hit_r = RectF::new(
                rect.x - expand,
                rect.y - expand,
                rect.w + expand * 2.0,
                rect.h + expand * 2.0,
            );
            if hit_r.contains(mapped.0, mapped.1) {
                self.execute_action(action, rect, mapped);
            }
            return;
        }
        if self.active_drag.is_some() || self.scroll_drag.is_some() {
            self.active_drag = None;
            self.scroll_drag = None;
            unsafe {
                let _ = ReleaseCapture();
            }
            self.flush_deferred_saves();
        }
    }

    fn handle_mouse_wheel(&mut self, delta: i16) {
        let notches = delta as f32 / 120.0;
        let step = 56.0 * (self.scr_h / DESIGN_HEIGHT).max(0.6);
        self.scroll_target[self.section] -= notches * step * 1.25;
    }

    fn render_frame(&mut self) {
        if self.rendering || self.quit {
            return;
        }
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let w_px = (rc.right - rc.left).max(0) as u32;
        let h_px = (rc.bottom - rc.top).max(0) as u32;
        if w_px < 4 || h_px < 4 {
            return;
        }

        self.rendering = true;
        if let Err(e) = self.gfx.ensure_size(w_px, h_px) {
            self.status_text = format!("渲染初始化失败：{e}");
            self.quit = true;
            self.rendering = false;
            return;
        }

        self.scr_w = w_px as f32;
        self.scr_h = h_px as f32;
        let now_inst = Instant::now();
        let dt = now_inst
            .duration_since(self.last_frame)
            .as_secs_f32()
            .clamp(1.0 / 240.0, 0.1);
        self.last_frame = now_inst;
        let now = self.now_secs();

        // Poll daemon stats once per second ONLY while panel is open.
        if self.last_stats_poll.elapsed().as_millis() >= 1000 {
            self.refresh_stats();
        }
        if let Some(ref s) = self.stats {
            let target_mb = s.working_set_kb as f32 / 1024.0;
            self.vial_display_mb = approach(self.vial_display_mb, target_mb, 6.0, dt);
        }
        self.flush_deferred_saves();

        let animate = self.animations_enabled();
        self.gfx.reveal.advance(now, animate);
        let blur_target = if self.prefs.blur_enabled {
            self.prefs.blur_radius
        } else {
            0.0
        };
        let blur_radius = self.blur_tr.sample(blur_target, now, animate);
        let low = (blur_radius / 10.0).clamp(0.0, 1.0);
        let blur_mix = if self.prefs.blur_enabled {
            low * low * (3.0 - 2.0 * low)
        } else {
            0.0
        };

        // Fallback HLSL backdrop only when native WindowBlur is unavailable (avoids redundant per-frame GPU blur)
        let has_host_blur = self.window_blur.is_some();
        let fallback_blur_bmp = if blur_mix > 0.0 && !has_host_blur {
            self.gfx.backdrop.render(
                &self.gfx.device,
                &self.gfx.d3d_ctx,
                &self.gfx.d2d_ctx,
                w_px,
                h_px,
                blur_radius,
                1.0,
            )
        } else {
            None
        };

        // Read cursor position in client pixels for proximity glow & 3D tilt
        let mut cursor_pt = POINT::default();
        let prox_cursor = if unsafe { GetCursorPos(&mut cursor_pt).is_ok() && ScreenToClient(self.hwnd, &mut cursor_pt).as_bool() } {
            Some((cursor_pt.x as f32, cursor_pt.y as f32))
        } else {
            None
        };

        // ---- Layout (Single unified crystal panel with integrated top segmented nav) ----
        let fit = (self.scr_w / DESIGN_WIDTH).min(self.scr_h / DESIGN_HEIGHT);
        self.displayed_scale = if animate {
            approach(self.displayed_scale, self.prefs.ui_scale, 34.0, dt)
        } else {
            self.prefs.ui_scale
        };
        if (self.displayed_scale - self.prefs.ui_scale).abs() < 0.01 {
            self.displayed_scale = self.prefs.ui_scale;
        }
        let zoom = self.displayed_scale / 100.0;
        let s = (fit * zoom).max(0.45);

        let margin = 18.0 * fit;
        let panel_w = (920.0 * fit * zoom).min((self.scr_w - margin * 2.0).max(320.0));
        let panel_h = (640.0 * fit * zoom).min((self.scr_h - margin * 2.0).max(260.0));

        let mut p_min = ((self.scr_w - panel_w) * 0.5, (self.scr_h - panel_h) * 0.5);
        let mut p_max = ((self.scr_w + panel_w) * 0.5, (self.scr_h + panel_h) * 0.5);

        let rise = if animate {
            ease_rise((now / 0.8) as f32)
        } else {
            1.0
        };
        let ga = rise;
        let dy = (1.0 - rise) * 18.0 * s;
        if dy > 0.01 {
            p_min.1 += dy;
            p_max.1 += dy;
        }
        self.panel_visibility = ga;

        let radius = self.prefs.panel_radius * s;
        let pad_x = 28.0 * s;
        let head_h = 72.0 * s;
        let nav_h = 44.0 * s;
        let foot_h = 34.0 * s;
        self.header_bottom = p_min.1 + head_h;

        // ---- Silky-Smooth Perspective Tilt ----
        let mut shape = WindowShape {
            panel: pixel_bounds(p_min, p_max, radius),
            rail: RoundedBounds::default(),
            projection: PanelProjection::default(),
            hints: [RoundedBounds::default(); 9],
        };
        let can_tilt = self.prefs.tilt_enabled
            && !self.prefs.reduce_motion
            && self.prefs.tilt_strength > 0.0
            && !self.dev_confirm_open
            && !self.upgrade_modal.open;
        let half_w = (shape.panel.right - shape.panel.left) as f32 * 0.5;
        let half_h = (shape.panel.bottom - shape.panel.top) as f32 * 0.5;
        if !can_tilt || half_w < 1.0 || half_h < 1.0 {
            self.tilt.0 = approach(self.tilt.0, 0.0, 10.5, dt);
            self.tilt.1 = approach(self.tilt.1, 0.0, 10.5, dt);
            if self.tilt.0.abs() < 0.0001 { self.tilt.0 = 0.0; }
            if self.tilt.1.abs() < 0.0001 { self.tilt.1 = 0.0; }
        } else {
            let mut target = (0.0f32, 0.0f32);
            if let Some(mouse) = prox_cursor {
                let c = shape.center();
                let dx = mouse.0 - c.0;
                let dy = mouse.1 - c.1;
                let dist = dx.hypot(dy);
                if dist > 0.0 {
                    let radial = saturate((dx.abs() / half_w).max(dy.abs() / half_h));
                    let outside = (dx.abs() - half_w).max(0.0).hypot((dy.abs() - half_h).max(0.0));
                    let proximity = saturate(1.0 - outside / (28.0 * s).max(1.0));
                    let max_angle = 11.5_f32.to_radians();
                    let strength = self.prefs.tilt_strength * 0.01;
                    let angle = max_angle * strength * proximity * radial * radial * (3.0 - 2.0 * radial);
                    target = (angle * dx / dist, angle * dy / dist);
                }
            }
            if !self.gfx.reveal.is_active() {
                let nx = approach(self.tilt.0, target.0, 10.5, dt);
                let ny = approach(self.tilt.1, target.1, 10.5, dt);
                self.tilt.0 = if (nx - target.0).abs() < 0.00006 { target.0 } else { nx };
                self.tilt.1 = if (ny - target.1).abs() < 0.00006 { target.1 } else { ny };
            }
        }
        let angle = self.tilt.0.hypot(self.tilt.1);
        if angle > 0.0002 {
            let (ux, uy) = (self.tilt.0 / angle, self.tilt.1 / angle);
            let shorten = angle.cos() - 1.0;
            let depth = angle.sin() / (3.0 * half_w.max(half_h));
            let mut plane = PanelProjection {
                xx: 1.0 + shorten * ux * ux,
                xy: shorten * ux * uy,
                yy: 1.0 + shorten * uy * uy,
                depth_x: depth * ux,
                depth_y: depth * uy,
            };
            let c = shape.center();
            let mut fit_k = 1.0f32;
            for x in [-half_w, half_w] {
                for y in [-half_h, half_h] {
                    let p = plane.forward((x, y));
                    if p.0 < 0.0 { fit_k = fit_k.min((3.0 - c.0) / p.0); }
                    if p.0 > 0.0 { fit_k = fit_k.min((self.scr_w - 3.0 - c.0) / p.0); }
                    if p.1 < 0.0 { fit_k = fit_k.min((3.0 - c.1) / p.1); }
                    if p.1 > 0.0 { fit_k = fit_k.min((self.scr_h - 3.0 - c.1) / p.1); }
                }
            }
            plane.xx *= fit_k;
            plane.xy *= fit_k;
            plane.yy *= fit_k;
            shape.projection = plane;
        }
        self.shape = shape.clone();

        // Update hover light tracking and damped cursor velocity
        let p_rect = RectF::from_min_max(p_min, p_max);
        let over_ui = self.mouse_valid && p_rect.contains(self.mouse_pos.0, self.mouse_pos.1);
        if dt > 0.0005 && self.mouse_valid && self.prev_mouse.0 > -500.0 {
            let rvx = (self.mouse_pos.0 - self.prev_mouse.0) / dt.max(0.004);
            let rvy = (self.mouse_pos.1 - self.prev_mouse.1) / dt.max(0.004);
            self.mouse_vel.0 = approach(self.mouse_vel.0, rvx.clamp(-2400.0, 2400.0), 18.0, dt);
            self.mouse_vel.1 = approach(self.mouse_vel.1, rvy.clamp(-2400.0, 2400.0), 18.0, dt);
        } else {
            self.mouse_vel.0 = approach(self.mouse_vel.0, 0.0, 12.0, dt);
            self.mouse_vel.1 = approach(self.mouse_vel.1, 0.0, 12.0, dt);
        }
        self.prev_mouse = self.mouse_pos;
        if over_ui {
            if !animate || self.light_alpha < 0.01 {
                self.light_pos = self.mouse_pos;
            } else {
                self.light_pos.0 = approach(self.light_pos.0, self.mouse_pos.0, 48.0, dt);
                self.light_pos.1 = approach(self.light_pos.1, self.mouse_pos.1, 48.0, dt);
            }
        }
        let target_la = if over_ui { 1.0 } else { 0.0 };
        self.light_alpha = if animate {
            approach(self.light_alpha, target_la, if over_ui { 30.0 } else { 18.0 }, dt)
        } else {
            target_la
        };

        // Update dev mode confirm modal spring animation
        let modal_target = if self.dev_confirm_open { 1.0 } else { 0.0 };
        self.dev_confirm_anim = if animate {
            approach(self.dev_confirm_anim, modal_target, 20.0, dt)
        } else {
            modal_target
        };

        let mapped_for_modal = if shape.tilted() {
            shape.map(self.mouse_pos, true)
        } else {
            self.mouse_pos
        };
        if self.upgrade_modal.is_visible() {
            self.upgrade_modal.update_hover(mapped_for_modal);
            self.upgrade_modal.step(dt, mapped_for_modal, animate);
        }

        let noise_bmp = if self.prefs.film_grain {
            self.gfx.noise_bitmap()
        } else {
            None
        };
        let hover_bmp = self.gfx.hover_light_bitmap();
        let mark_bmp = self.ensure_mark_bmp();

        // Ensure panel surface when tilted
        let is_tilted = shape.tilted() && self.gfx.ensure_panel_surface().is_ok();

        // Pick active frame target (reveal_next while radial wave is active, else backbuffer)
        let frame_bmp = if let Some(next) = self.gfx.reveal.next_target() {
            next.d2d_bmp.clone()
        } else if let Some(bb) = self.gfx.backbuffer.as_ref() {
            bb.d2d_bmp.clone()
        } else {
            self.rendering = false;
            return;
        };

        self.hits.clear();
        self.hover_slider = None;
        self.hover_toggle = None;

        // Clear/draw panel onto offscreen surface if tilted, or directly onto frame_bmp
        let panel_target_bmp = if is_tilted {
            self.gfx.panel_surface.as_ref().unwrap().d2d_bmp.clone()
        } else {
            frame_bmp.clone()
        };

        let clear_zero = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
        let mapped_mouse = if shape.tilted() {
            shape.map(self.mouse_pos, true)
        } else {
            self.mouse_pos
        };

        // ---- PASS 1: Unified Crystal Panel Surface ----
        unsafe {
            self.gfx.d2d_ctx.SetTarget(&panel_target_bmp);
            self.gfx.d2d_ctx.BeginDraw();
            self.gfx.d2d_ctx.Clear(Some(&clear_zero));
        }

        self.draw_panel_surface(
            p_rect,
            radius,
            pad_x,
            head_h,
            nav_h,
            foot_h,
            s,
            ga,
            dt,
            now,
            blur_mix,
            has_host_blur,
            fallback_blur_bmp.as_ref(),
            noise_bmp.as_ref(),
            hover_bmp.as_ref(),
            mark_bmp.as_ref(),
            mapped_mouse,
        );

        unsafe {
            let _ = self.gfx.d2d_ctx.EndDraw(None, None);
            self.gfx.d2d_ctx.SetTarget(None);
        }

        // ---- PASS 2: If Tilted, Project Panel with Sub-Pixel SDF AA + Soft Bevel ----
        if is_tilted {
            let (src_srv, dst_rtv) = {
                let src = self.gfx.panel_surface.as_ref().unwrap().srv.as_ref().unwrap().clone();
                let dst = if let Some(next) = self.gfx.reveal.next_target() {
                    next.rtv.clone()
                } else {
                    self.gfx.backbuffer.as_ref().unwrap().rtv.clone()
                };
                (src, dst)
            };
            self.gfx.tilt.project(&self.gfx.d3d_ctx, &src_srv, &dst_rtv, w_px, h_px, &shape);
        }

        self.shape = shape.clone();

        // ---- PASS 3: Composite Theme Reveal Wave ----
        if self.gfx.reveal.is_active() {
            let bb_rtv = self.gfx.backbuffer.as_ref().unwrap().rtv.clone();
            self.gfx.reveal.composite(&self.gfx.d3d_ctx, &bb_rtv);
        }

        // Handle pending theme switch (captures outgoing settled backbuffer first!)
        if self.theme_switch_req {
            self.theme_switch_req = false;
            if let Some(target_skin) = self.pending_skin.take() {
                if animate {
                    let bb_tex = self.gfx.backbuffer.as_ref().unwrap().tex.clone();
                    self.gfx.reveal.start(
                        &self.gfx.device,
                        &self.gfx.d3d_ctx,
                        &self.gfx.d2d_ctx,
                        &bb_tex,
                        &self.shape,
                        self.theme_origin,
                        (self.scr_w, self.scr_h),
                        now,
                        self.prefs.transition_ms * 0.001,
                    );
                }
                self.skin = target_skin;
                self.theme = PanelTheme::for_skin(target_skin);
                self.config.theme = target_skin.id().to_owned();
                let en = self.prefs.ui_lang.is_en();
                self.save_config_and_reload(&format!(
                    "{} {}",
                    tr(en, "已切换至", "Switched to"),
                    target_skin.display_name_for(en),
                ));
            }
        }

        // Update real desktop blur layer
        if let Some(ref mut wb) = self.window_blur {
            wb.update(&self.shape, blur_radius, blur_mix * self.panel_visibility);
        }

        // Apply exact rounded/projected HRGN only when geometry changed + Present
        let shape_key = shape_fingerprint(&self.shape);
        if self.last_applied_shape != Some(shape_key) {
            let _ = apply_window_shape(self.hwnd, &self.shape);
            self.last_applied_shape = Some(shape_key);
        }
        let hr = unsafe { self.gfx.swap.Present(1, Default::default()) };
        self.swap_occluded = hr == DXGI_STATUS_OCCLUDED;
        if hr.is_err() && !self.swap_occluded {
            self.quit = true;
        }
        self.rendering = false;
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_glass_rect(
        &self,
        r: RectF,
        radius: f32,
        ga: f32,
        blur_mix: f32,
        has_host_blur: bool,
        fallback_blur: Option<&ID2D1Bitmap1>,
    ) {
        let ctx = &self.gfx.d2d_ctx;
        let opacity = saturate(self.config.glass_opacity as f32 * 0.01) * ga;
        let textured = self.prefs.blur_enabled && fallback_blur.is_some();
        let tint_alpha = opacity
            * (1.0 - if textured {
                (if has_host_blur { 0.25 } else { blur_mix }) * (1.0 - self.theme.glass_top.a)
            } else {
                0.0
            });
        if let (true, Some(bmp)) = (textured && opacity > tint_alpha, fallback_blur) {
            let tex_alpha = ((opacity - tint_alpha) / (1.0 - tint_alpha).max(0.01)).clamp(0.0, 1.0);
            let bmp_sz = unsafe { bmp.GetSize() };
            let sx = bmp_sz.width / self.scr_w.max(1.0);
            let sy = bmp_sz.height / self.scr_h.max(1.0);
            let src = D2D_RECT_F {
                left: r.x * sx,
                top: r.y * sy,
                right: (r.x + r.w) * sx,
                bottom: (r.y + r.h) * sy,
            };
            if let Ok(clip) = unsafe { self.gfx.d2d_factory.CreateRoundedRectangleGeometry(&r.rounded(radius)) } {
                let mut lp = windows::Win32::Graphics::Direct2D::D2D1_LAYER_PARAMETERS {
                    contentBounds: r.to_d2d(),
                    geometricMask: std::mem::ManuallyDrop::new(windows::core::Interface::cast(&clip).ok()),
                    maskAntialiasMode: windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: windows::Foundation::Numerics::Matrix3x2::identity(),
                    opacity: tex_alpha,
                    opacityBrush: std::mem::ManuallyDrop::new(None),
                    layerOptions: windows::Win32::Graphics::Direct2D::D2D1_LAYER_OPTIONS_NONE,
                };
                if let Ok(layer) = unsafe { ctx.CreateLayer(None) } {
                    unsafe {
                        ID2D1RenderTarget::PushLayer(ctx, &lp, &layer);
                        ID2D1RenderTarget::DrawBitmap(
                            ctx,
                            bmp,
                            Some(&r.to_d2d()),
                            1.0,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            Some(&src),
                        );
                        ctx.PopLayer();
                    }
                }
                unsafe {
                    std::mem::ManuallyDrop::drop(&mut lp.geometricMask);
                    std::mem::ManuallyDrop::drop(&mut lp.opacityBrush);
                }
            }
        }
        fill_round_rect_vgrad(
            ctx,
            r,
            radius,
            with_alpha(self.theme.glass_top, tint_alpha),
            with_alpha(self.theme.glass_bot, tint_alpha),
        );
    }

    fn paint_hover_light(
        &self,
        r: RectF,
        radius: f32,
        reach: f32,
        opacity: f32,
        ga: f32,
        hover_bmp: Option<&ID2D1Bitmap1>,
        light_pos: (f32, f32),
    ) {
        let Some(bmp) = hover_bmp else { return; };
        if self.light_alpha < 0.005 {
            return;
        }
        let lo = (light_pos.0 - reach, light_pos.1 - reach);
        let hi = (light_pos.0 + reach, light_pos.1 + reach);
        if lo.0 >= r.x + r.w || lo.1 >= r.y + r.h || hi.0 <= r.x || hi.1 <= r.y {
            return;
        }
        let alpha = opacity * self.light_alpha * ga;
        let ctx = &self.gfx.d2d_ctx;
        if let Ok(clip) = unsafe { self.gfx.d2d_factory.CreateRoundedRectangleGeometry(&r.rounded(radius)) } {
            let mut lp = windows::Win32::Graphics::Direct2D::D2D1_LAYER_PARAMETERS {
                contentBounds: r.to_d2d(),
                geometricMask: std::mem::ManuallyDrop::new(windows::core::Interface::cast(&clip).ok()),
                maskAntialiasMode: windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: windows::Foundation::Numerics::Matrix3x2::identity(),
                opacity: alpha,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: windows::Win32::Graphics::Direct2D::D2D1_LAYER_OPTIONS_NONE,
            };
            if let Ok(layer) = unsafe { ctx.CreateLayer(None) } {
                unsafe {
                    ID2D1RenderTarget::PushLayer(ctx, &lp, &layer);
                    ID2D1RenderTarget::DrawBitmap(
                        ctx,
                        bmp,
                        Some(&D2D_RECT_F {
                            left: lo.0,
                            top: lo.1,
                            right: hi.0,
                            bottom: hi.1,
                        }),
                        1.0,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    );
                    let _ = self.theme.hover_light_tint;
                    ctx.PopLayer();
                }
            }
            unsafe {
                std::mem::ManuallyDrop::drop(&mut lp.geometricMask);
                std::mem::ManuallyDrop::drop(&mut lp.opacityBrush);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_panel_surface(
        &mut self,
        p_rect: RectF,
        radius: f32,
        pad_x: f32,
        head_h: f32,
        nav_h: f32,
        foot_h: f32,
        s: f32,
        ga: f32,
        dt: f32,
        now: f64,
        blur_mix: f32,
        has_host_blur: bool,
        fallback_blur: Option<&ID2D1Bitmap1>,
        noise_bmp: Option<&ID2D1Bitmap1>,
        hover_bmp: Option<&ID2D1Bitmap1>,
        mark_bmp: Option<&ID2D1Bitmap>,
        mapped_mouse: (f32, f32),
    ) {
        self.draw_glass_rect(p_rect, radius, ga, blur_mix, has_host_blur, fallback_blur);

        // Fine grain noise overlay
        if let (true, Some(nb)) = (self.prefs.film_grain, noise_bmp) {
            let alpha = if self.theme.night { 0.038 * ga } else { 0.03 * ga };
            unsafe {
                self.gfx.d2d_ctx.PushAxisAlignedClip(
                    &p_rect.to_d2d(),
                    windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );
                ID2D1RenderTarget::DrawBitmap(
                    &self.gfx.d2d_ctx,
                    nb,
                    Some(&p_rect.to_d2d()),
                    alpha,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
                self.gfx.d2d_ctx.PopAxisAlignedClip();
            }
        }

        // Hover light inside panel (use inverse-projected light position when tilted)
        let local_lp = if self.shape.tilted() {
            self.shape.map(self.light_pos, true)
        } else {
            self.light_pos
        };
        self.paint_hover_light(
            p_rect,
            radius,
            92.0 * s,
            if self.theme.night { 0.09 } else { 0.24 },
            ga,
            hover_bmp,
            local_lp,
        );

        // Glossy crystal glass sheen
        draw_glass_sheen(&self.gfx.d2d_factory, &self.gfx.d2d_ctx, p_rect, radius, self.theme.night, ga);

        // Subtle ambient dual-tone radial bloom behind header & hero cards
        {
            let ctx = &self.gfx.d2d_ctx;
            let bloom_a = if self.theme.night { 0.12 * ga } else { 0.08 * ga };
            let bloom_b = if self.theme.night { 0.09 * ga } else { 0.06 * ga };
            crate::panel_widgets::soft_blob(
                ctx,
                (p_rect.x + p_rect.w * 0.22, p_rect.y + head_h + 72.0 * s),
                p_rect.w * 0.34,
                fade(self.theme.accent_a, bloom_a),
                10,
            );
            crate::panel_widgets::soft_blob(
                ctx,
                (p_rect.x + p_rect.w * 0.78, p_rect.y + head_h + 110.0 * s),
                p_rect.w * 0.30,
                fade(self.theme.gold, bloom_b),
                10,
            );
        }

        // Crisp dual-bevel crystal-cut outer border + optional top specular highlight arc
        draw_crystal_border(
            &self.gfx.d2d_factory,
            &self.gfx.d2d_ctx,
            p_rect,
            radius,
            &self.theme,
            self.prefs.top_highlight,
            mapped_mouse,
            ga,
        );
        if self.prefs.top_highlight {
            top_inner_highlight(
                &self.gfx.d2d_factory,
                &self.gfx.d2d_ctx,
                p_rect,
                radius,
                D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: if self.theme.night { 0.34 } else { 0.88 } * ga,
                },
            );
        }

        // Header
        self.draw_header(p_rect, pad_x, head_h, s, ga, now, mark_bmp, mapped_mouse);

        // Integrated Top Crystal Segmented Pill Navigation Bar
        let nav_top = p_rect.y + head_h;
        self.draw_top_nav_bar(RectF::new(p_rect.x + pad_x, nav_top + 6.0 * s, p_rect.w - pad_x * 2.0, nav_h - 10.0 * s), s, ga, dt, mapped_mouse);

        // Subtle divider hairline under nav bar
        if let Ok(hbr) = unsafe { self.gfx.d2d_ctx.CreateSolidColorBrush(&fade(self.theme.hair, ga), None) } {
            unsafe {
                self.gfx.d2d_ctx.DrawLine(
                    D2D_POINT_2F { x: p_rect.x, y: nav_top + nav_h },
                    D2D_POINT_2F { x: p_rect.x + p_rect.w, y: nav_top + nav_h },
                    &hbr,
                    1.0,
                    None,
                );
            }
        }

        // Click ripples (clipped inside panel)
        for rp in &mut self.ripples {
            if !rp.used {
                continue;
            }
            let t = ((now - rp.start) / 0.56) as f32;
            if !(0.0..=1.0).contains(&t) {
                rp.used = false;
                continue;
            }
            unsafe {
                self.gfx.d2d_ctx.PushAxisAlignedClip(
                    &rp.host.to_d2d(),
                    windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );
            }
            draw_ripple(&self.gfx.d2d_ctx, rp.pos, rp.host, t, &self.theme);
            unsafe {
                self.gfx.d2d_ctx.PopAxisAlignedClip();
            }
        }

        // Body (scrollable)
        let body_top = nav_top + nav_h;
        let body_bot = p_rect.y + p_rect.h - foot_h;
        let body_rect = RectF::new(p_rect.x, body_top, p_rect.w, (body_bot - body_top).max(20.0));
        self.draw_body(body_rect, pad_x, s, ga, dt, now, mapped_mouse);

        // Footer
        self.draw_footer(p_rect, pad_x, foot_h, radius, s, ga);

        // Developer Mode confirmation modal overlay
        if self.dev_confirm_anim > 0.01 {
            self.draw_dev_confirm_modal(p_rect, radius, s, ga * self.dev_confirm_anim, mapped_mouse);
        }

        // Reserved Daimon-styled crystal-badge upgrade modal overlay
        if self.upgrade_modal.is_visible() {
            if let (Some(fmt_ut), Some(fmt_ub), Some(fmt_ubtn)) = (
                self.gfx.font(0, 18.5 * s, true, false),
                self.gfx.font(0, 12.2 * s, false, false),
                self.gfx.font(0, 12.0 * s, true, false),
            ) {
                self.upgrade_modal.draw(
                    &self.gfx.d2d_factory,
                    &self.gfx.d2d_ctx,
                    &self.gfx.dwrite,
                    &fmt_ut,
                    &fmt_ub,
                    &fmt_ubtn,
                    p_rect,
                    radius,
                    s,
                    ga,
                    self.skin,
                    &self.theme,
                    mark_bmp,
                    self.prefs.ui_lang.is_en(),
                    mapped_mouse,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_liquid_button(
        &mut self,
        id: u64,
        r: RectF,
        label: &str,
        primary: bool,
        action: HitAction,
        s: f32,
        ga: f32,
        dt: f32,
        mouse: (f32, f32),
    ) {
        let fmt_sm = self.gfx.font(0, 11.2 * s, primary, false).unwrap();
        let animate = self.animations_enabled();
        let hovered = r.contains(mouse.0, mouse.1);
        let pressed_info = self
            .pressed_btn
            .as_ref()
            .filter(|(pid, _, _, _)| *pid == id)
            .map(|(_, start, _, _)| *start);
        let pressed = pressed_info.is_some();

        let (target_px, target_py) = if let Some(start) = pressed_info {
            (
                rubber_band(mouse.0 - start.0, 6.0 * s),
                rubber_band(mouse.1 - start.1, 6.0 * s),
            )
        } else {
            (0.0, 0.0)
        };
        let target_hx = if pressed { 1.04 } else if hovered { 1.032 } else { 1.0 };
        let target_hy = if pressed { 0.96 } else if hovered { 1.038 } else { 1.0 };
        let target_p = if pressed { 1.0 } else { 0.0 };

        let anim = self.btn_anims.entry(id).or_insert(ButtonAnim {
            hover_x: Spring1D::new(1.0),
            hover_y: Spring1D::new(1.0),
            press: Spring1D::new(0.0),
            pull_x: Spring1D::new(0.0),
            pull_y: Spring1D::new(0.0),
        });
        if animate {
            step_spring(&mut anim.hover_x, target_hx, 17.0, 0.42, dt);
            step_spring(&mut anim.hover_y, target_hy, 12.0, 0.34, dt);
            step_spring(&mut anim.press, target_p, 16.0, 0.60, dt);
            step_spring(&mut anim.pull_x, target_px, 28.0, 0.68, dt);
            step_spring(&mut anim.pull_y, target_py, 28.0, 0.68, dt);
        } else {
            anim.hover_x.snap(target_hx);
            anim.hover_y.snap(target_hy);
            anim.press.snap(target_p);
            anim.pull_x.snap(target_px);
            anim.pull_y.snap(target_py);
        }

        let pull_stretch_x = (anim.pull_x.x.abs() / (r.w.max(24.0))) * 0.24;
        let pull_stretch_y = (anim.pull_y.x.abs() / (r.h.max(18.0))) * 0.20;
        let sx = anim.hover_x.x + pull_stretch_x - pull_stretch_y * 0.35;
        let sy = anim.hover_y.x + pull_stretch_y - pull_stretch_x * 0.35;
        let pull_xy = (anim.pull_x.x, anim.pull_y.x);

        draw_liquid_glass_button(
            &self.gfx.d2d_factory,
            &self.gfx.d2d_ctx,
            &self.gfx.dwrite,
            &fmt_sm,
            r,
            label,
            primary,
            hovered,
            pressed,
            (sx, sy),
            pull_xy,
            mouse,
            &self.theme,
            ga,
        );
        self.hits.push(HitItem {
            rect: r,
            action: HitAction::LiquidBtn(id, Box::new(action)),
            hand: true,
        });
    }

    fn draw_top_nav_bar(&mut self, bar: RectF, s: f32, ga: f32, dt: f32, mouse: (f32, f32)) {
        let fmt_tab = self.gfx.font(0, 11.4 * s, true, false).unwrap();
        let fmt_tab_n = self.gfx.font(0, 11.2 * s, false, false).unwrap();
        let en = self.prefs.ui_lang.is_en();
        let vis = self.visible_sections();
        let n = vis.len().max(1);
        let rad = bar.h * 0.5;
        let pad = 3.0 * s;
        let slot_w = (bar.w - pad * 2.0) / n as f32;
        let active_idx = vis.iter().position(|&v| v == self.section).unwrap_or(0);
        let target_x = bar.x + pad + active_idx as f32 * slot_w;
        let target_w = slot_w;

        let (pill_x, pill_w, trail_x, trail_alpha, _tab_moving) =
            self.tab_spring.step(target_x, target_w, dt, self.animations_enabled());

        let ctx = &self.gfx.d2d_ctx;

        // Recessed crystal capsule track
        fill_round_rect_vgrad(
            ctx,
            bar,
            rad,
            fade(self.theme.foot_bg, ga * 0.92),
            fade(self.theme.chip_bg, ga * 0.65),
        );
        stroke_round_rect(ctx, bar, rad, fade(self.theme.glass_line, ga * 0.55), 1.0);

        // 2-layer soft feathered specular comet trail behind fast-moving liquid tab droplet
        if trail_alpha > 0.02 {
            let mid_x = (trail_x + pill_x) * 0.5;
            let trail_outer = RectF::new(trail_x, bar.y + pad, target_w, bar.h - pad * 2.0);
            let trail_inner = RectF::new(mid_x, bar.y + pad + 0.5 * s, target_w, (bar.h - pad * 2.0 - s).max(4.0));
            fill_round_rect(
                ctx,
                trail_outer,
                trail_outer.h * 0.5,
                fade(self.theme.accent_a, 0.11 * trail_alpha * ga),
            );
            fill_round_rect(
                ctx,
                trail_inner,
                trail_inner.h * 0.5,
                fade(self.theme.accent_a, 0.18 * trail_alpha * ga),
            );
        }

        // Velocity-stretched liquid-glass active capsule indicator
        let pill_r = RectF::new(pill_x, bar.y + pad, pill_w, bar.h - pad * 2.0);
        let pr = pill_r.h * 0.5;
        crate::panel_widgets::soft_blob(
            ctx,
            (pill_r.x + pill_r.w * 0.5, pill_r.y + pill_r.h * 0.5),
            pill_r.h * 1.15,
            fade(self.theme.accent, 0.24 * ga),
            8,
        );
        fill_round_rect_vgrad(
            ctx,
            pill_r,
            pr,
            fade(self.theme.accent_soft, ga * 1.45),
            fade(self.theme.card_bot, ga * 0.85),
        );
        stroke_round_rect(ctx, pill_r, pr, fade(self.theme.accent_rim, ga * 0.9), 1.15);
        top_inner_highlight(
            &self.gfx.d2d_factory,
            ctx,
            pill_r,
            pr,
            D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: if self.theme.night { 0.34 } else { 0.72 } * ga },
        );
        // Bottom glowing accent underline inside active pill
        let bar_w = (pill_r.w * 0.36).clamp(16.0 * s, 40.0 * s);
        fill_round_rect(
            ctx,
            RectF::new(pill_r.x + (pill_r.w - bar_w) * 0.5, pill_r.y + pill_r.h - 2.6 * s, bar_w, 2.0 * s),
            1.0 * s,
            fade(self.theme.accent_a, ga),
        );

        for (i, sec_id) in vis.iter().enumerate() {
            let sr = RectF::new(bar.x + pad + i as f32 * slot_w, bar.y + pad, slot_w, bar.h - pad * 2.0);
            let active = *sec_id == self.section;
            let hov = sr.contains(mouse.0, mouse.1);
            if hov && !active {
                fill_round_rect(ctx, sr, pr, fade(self.theme.rail_hover, ga * 0.9));
            }
            let meta = &SECTIONS[*sec_id];
            let lbl = if en { meta.label_en } else { meta.label };
            let fmt = if active { &fmt_tab } else { &fmt_tab_n };
            let (tw, _) = self.gfx.measure_text(fmt, lbl);
            let ico_sz = 14.0 * s;
            let total_w = ico_sz + 6.0 * s + tw;
            let start_x = sr.x + (sr.w - total_w) * 0.5;
            let cy = sr.y + sr.h * 0.5;
            let fg = if active {
                fade(self.theme.ink, ga)
            } else if hov {
                fade(self.theme.ink, ga * 0.9)
            } else {
                fade(self.theme.ink2, ga * 0.85)
            };
            draw_icon(
                &self.gfx.d2d_factory,
                ctx,
                self.gfx.round_stroke.as_ref(),
                meta.icon,
                (start_x + ico_sz * 0.5, cy),
                ico_sz,
                if active { fade(self.theme.accent_a, ga) } else { fg },
            );
            draw_text(
                ctx,
                &self.gfx.dwrite,
                fmt,
                lbl,
                (start_x + ico_sz + 6.0 * s, cy - 8.0 * s),
                tw + 12.0,
                18.0 * s,
                fg,
            );
            self.hits.push(HitItem {
                rect: sr,
                action: HitAction::GoSection(*sec_id),
                hand: true,
            });
        }
    }

    fn draw_dev_confirm_modal(&mut self, p_rect: RectF, radius: f32, s: f32, ma: f32, mouse: (f32, f32)) {
        let fmt_t = self.gfx.font(0, 15.5 * s, true, false).unwrap();
        let fmt_b = self.gfx.font(0, 11.8 * s, false, false).unwrap();
        let ctx = &self.gfx.d2d_ctx;
        let en = self.prefs.ui_lang.is_en();
        // Translucent backdrop veil
        fill_round_rect(ctx, p_rect, radius, D2D1_COLOR_F { r: 0.02, g: 0.01, b: 0.04, a: 0.56 * ma });

        let scale = 0.92 + 0.08 * ease_spring(ma);
        let cw = 376.0 * s * scale;
        let ch = 164.0 * s * scale;
        let card = RectF::new(p_rect.x + (p_rect.w - cw) * 0.5, p_rect.y + (p_rect.h - ch) * 0.5, cw, ch);
        let cr = 18.0 * s;

        crate::panel_widgets::soft_blob(
            ctx,
            (card.x + card.w * 0.5, card.y + card.h * 0.5 + 8.0 * s),
            card.w * 0.48,
            D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.46 * ma },
            12,
        );
        fill_round_rect_vgrad(ctx, card, cr, fade(self.theme.card_top, ma.max(0.92 * ma)), fade(self.theme.card_bot, ma.max(0.95 * ma)));
        draw_glass_sheen(&self.gfx.d2d_factory, ctx, card, cr, self.theme.night, ma);
        stroke_round_rect(ctx, card, cr, fade(self.theme.accent_rim, ma * 0.85), 1.35);
        top_inner_highlight(&self.gfx.d2d_factory, ctx, card, cr, D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.36 * ma });

        draw_text_centered(
            ctx,
            &self.gfx.dwrite,
            &fmt_t,
            tr(en, "你确定要开启开发者选项吗？", "Enable Developer Mode?"),
            RectF::new(card.x + 20.0 * s, card.y + 34.0 * s, card.w - 40.0 * s, 32.0 * s),
            fade(self.theme.ink, ma),
        );

        let bw = 112.0 * s;
        let bh = 34.0 * s;
        let gap = 16.0 * s;
        let bx0 = card.x + (card.w - bw * 2.0 - gap) * 0.5;
        let by = card.y + card.h - bh - 26.0 * s;
        let cancel_r = RectF::new(bx0, by, bw, bh);
        let ok_r = RectF::new(bx0 + bw + gap, by, bw, bh);
        draw_glass_button(
            &self.gfx.d2d_factory,
            ctx,
            &self.gfx.dwrite,
            &fmt_b,
            cancel_r,
            tr(en, "取消", "Cancel"),
            false,
            cancel_r.contains(mouse.0, mouse.1),
            &self.theme,
            ma,
        );
        draw_glass_button(
            &self.gfx.d2d_factory,
            ctx,
            &self.gfx.dwrite,
            &fmt_b,
            ok_r,
            tr(en, "确定开启", "Confirm"),
            true,
            ok_r.contains(mouse.0, mouse.1),
            &self.theme,
            ma,
        );
        self.hits.push(HitItem { rect: cancel_r, action: HitAction::CancelDevConfirm, hand: true });
        self.hits.push(HitItem { rect: ok_r, action: HitAction::ConfirmDevMode, hand: true });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_header(
        &mut self,
        p_rect: RectF,
        pad_x: f32,
        head_h: f32,
        s: f32,
        ga: f32,
        now: f64,
        mark_bmp: Option<&ID2D1Bitmap>,
        mapped_mouse: (f32, f32),
    ) {
        let sec = &SECTIONS[self.section];
        let en = self.prefs.ui_lang.is_en();
        let sec_title = if en { sec.title_en } else { sec.title };
        let sec_sub = if en { sec.sub_en } else { sec.sub };
        let fmt_title = self.gfx.font(0, 21.0 * s, true, false).unwrap();
        let fmt_wordmark = self.gfx.font(1, 24.0 * s, true, true).unwrap();
        let fmt_sub = self.gfx.font(0, 11.2 * s, false, false).unwrap();
        let fmt_mono_sm = self.gfx.font(2, 11.0 * s, false, false).unwrap();
        let ctx = &self.gfx.d2d_ctx;
        let mut left = p_rect.x + pad_x;

        // Compact high-contrast crisp Daimon emblem medallion on left of header
        let med_sz = 42.0 * s;
        let med = RectF::new(left, p_rect.y + (head_h - med_sz) * 0.5, med_sz, med_sz);
        fill_round_rect(ctx, med, 12.0 * s, D2D1_COLOR_F { r: 0.03, g: 0.02, b: 0.05, a: 0.94 * ga });
        stroke_round_rect(ctx, med, 12.0 * s, fade(self.theme.accent_rim, ga), 1.15);
        if let Some(bmp) = mark_bmp {
            unsafe {
                ID2D1RenderTarget::DrawBitmap(
                    ctx,
                    bmp,
                    Some(&D2D_RECT_F {
                        left: med.x + 1.5 * s,
                        top: med.y + 1.5 * s,
                        right: med.x + med.w - 1.5 * s,
                        bottom: med.y + med.h - 1.5 * s,
                    }),
                    ga,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
        }
        left += med_sz + 14.0 * s;

        if self.section == 0 {
            if let Some((layout, _)) = self.gfx.make_layout(&fmt_wordmark, "D A I M O N", 300.0 * s, 34.0 * s) {
                if let Some(wg) = crate::panel_widgets::make_vgrad(
                    ctx,
                    p_rect.y + 13.0 * s,
                    p_rect.y + 42.0 * s,
                    fade(self.theme.wordmark_top, ga),
                    fade(self.theme.wordmark_bot, ga),
                ) {
                    unsafe {
                        ctx.DrawTextLayout(
                            D2D_POINT_2F { x: left, y: p_rect.y + 13.0 * s },
                            &layout,
                            &wg,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        );
                    }
                }
            }
        } else {
            let title_y = if sec_sub.is_empty() {
                p_rect.y + (head_h - 26.0 * s) * 0.5
            } else {
                p_rect.y + 14.0 * s
            };
            draw_text(
                ctx,
                &self.gfx.dwrite,
                &fmt_title,
                sec_title,
                (left, title_y),
                320.0 * s,
                30.0 * s,
                fade(self.theme.ink, ga),
            );
        }
        if !sec_sub.is_empty() {
            draw_text(
                ctx,
                &self.gfx.dwrite,
                &fmt_sub,
                sec_sub,
                (left, p_rect.y + 44.0 * s),
                470.0 * s,
                18.0 * s,
                fade(self.theme.ink2, ga),
            );
        }

        // ---- Right Header Chips (from right to left: close, min, theme orb, dot, idx, clock, ver) ----
        let mut right = p_rect.x + p_rect.w - pad_x;
        let meta_cy = p_rect.y + head_h * 0.5;

        let btn_sz = 24.0 * s;
        let cls_r = RectF::new(right - btn_sz, meta_cy - btn_sz * 0.5, btn_sz, btn_sz);
        let cls_hov = cls_r.contains(mapped_mouse.0, mapped_mouse.1);
        fill_round_rect(
            ctx,
            cls_r,
            btn_sz * 0.5,
            if cls_hov { fade(self.theme.danger_bg, ga) } else { fade(self.theme.chip_bg, ga) },
        );
        stroke_round_rect(ctx, cls_r, btn_sz * 0.5, fade(self.theme.hair, ga), 1.0);
        if let Ok(cbr) = unsafe { ctx.CreateSolidColorBrush(&fade(if cls_hov { self.theme.danger } else { self.theme.ink2 }, ga), None) } {
            unsafe {
                ctx.DrawLine(D2D_POINT_2F { x: cls_r.x + 7.5 * s, y: cls_r.y + 7.5 * s }, D2D_POINT_2F { x: cls_r.x + btn_sz - 7.5 * s, y: cls_r.y + btn_sz - 7.5 * s }, &cbr, 1.3 * s, None);
                ctx.DrawLine(D2D_POINT_2F { x: cls_r.x + btn_sz - 7.5 * s, y: cls_r.y + 7.5 * s }, D2D_POINT_2F { x: cls_r.x + 7.5 * s, y: cls_r.y + btn_sz - 7.5 * s }, &cbr, 1.3 * s, None);
            }
        }
        self.hits.push(HitItem { rect: cls_r, action: HitAction::Close, hand: true });
        right -= btn_sz + 7.0 * s;

        let min_r = RectF::new(right - btn_sz, meta_cy - btn_sz * 0.5, btn_sz, btn_sz);
        let min_hov = min_r.contains(mapped_mouse.0, mapped_mouse.1);
        fill_round_rect(
            ctx,
            min_r,
            btn_sz * 0.5,
            if min_hov { fade(self.theme.rail_hover, ga) } else { fade(self.theme.chip_bg, ga) },
        );
        stroke_round_rect(ctx, min_r, btn_sz * 0.5, fade(self.theme.hair, ga), 1.0);
        if let Ok(mbr) = unsafe { ctx.CreateSolidColorBrush(&fade(self.theme.ink2, ga), None) } {
            unsafe {
                ctx.DrawLine(D2D_POINT_2F { x: min_r.x + 7.0 * s, y: min_r.y + btn_sz * 0.5 }, D2D_POINT_2F { x: min_r.x + btn_sz - 7.0 * s, y: min_r.y + btn_sz * 0.5 }, &mbr, 1.3 * s, None);
            }
        }
        self.hits.push(HitItem { rect: min_r, action: HitAction::Minimize, hand: true });
        right -= btn_sz + 7.0 * s;

        // Quick-switch Theme Crystal Orb (cycles 3 skins with radial iris wave!)
        let sk_r = RectF::new(right - btn_sz, meta_cy - btn_sz * 0.5, btn_sz, btn_sz);
        let sk_hov = sk_r.contains(mapped_mouse.0, mapped_mouse.1);
        fill_round_rect(
            ctx,
            sk_r,
            btn_sz * 0.5,
            if sk_hov { fade(self.theme.accent_soft, ga) } else { fade(self.theme.chip_bg, ga) },
        );
        stroke_round_rect(
            ctx,
            sk_r,
            btn_sz * 0.5,
            fade(if sk_hov { self.theme.accent_rim } else { self.theme.hair }, ga),
            1.0,
        );
        draw_icon(
            &self.gfx.d2d_factory,
            ctx,
            self.gfx.round_stroke.as_ref(),
            if self.theme.night { IconId::Sun } else { IconId::Moon },
            (sk_r.x + sk_r.w * 0.5, sk_r.y + sk_r.h * 0.5),
            13.0 * s,
            fade(if sk_hov { self.theme.gold } else { self.theme.ink2 }, ga),
        );
        self.hits.push(HitItem { rect: sk_r, action: HitAction::CycleSkin, hand: true });
        right -= btn_sz + 11.0 * s;

        // Breathing status dot
        let ph = (now % 3.0) as f32 / 3.0;
        let pulse = 0.5 - 0.5 * (ph * std::f32::consts::TAU).cos();
        let dot_c = (right - 3.5 * s, meta_cy);
        let online = self.stats.is_some();
        let dot_col = if online { self.theme.success } else { self.theme.danger };
        crate::panel_widgets::soft_blob(ctx, dot_c, (7.0 + 5.0 * pulse) * s, fade(dot_col, 0.45 * ga), 10);
        unsafe {
            if let Ok(br) = ctx.CreateSolidColorBrush(&fade(dot_col, ga), None) {
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: dot_c.0, y: dot_c.1 },
                        radiusX: 3.5 * s,
                        radiusY: 3.5 * s,
                    },
                    &br,
                );
            }
        }
        right -= 16.0 * s;

        // Section index chip
        let vis = self.visible_sections();
        let vis_pos = vis.iter().position(|&v| v == self.section).unwrap_or(0);
        let idx_txt = format!("{:02} / {:02}", vis_pos + 1, vis.len());
        let (iw, ih) = self.gfx.measure_text(&fmt_mono_sm, &idx_txt);
        let cw = iw + 16.0 * s;
        let ch = ih + 8.0 * s;
        let cr = RectF::new(right - cw, meta_cy - ch * 0.5, cw, ch);
        fill_round_rect(ctx, cr, 7.0 * s, fade(self.theme.chip_bg, ga));
        stroke_round_rect(ctx, cr, 7.0 * s, fade(self.theme.hair, ga), 1.0);
        draw_text_centered(ctx, &self.gfx.dwrite, &fmt_mono_sm, &idx_txt, cr, fade(self.theme.ink2, ga));
        right -= cw + 8.0 * s;

        // Clock chip
        let clock = local_clock_hms();
        let (tw, th) = self.gfx.measure_text(&fmt_mono_sm, &clock);
        let cw = tw + 18.0 * s;
        let ch = th + 8.0 * s;
        let cr = RectF::new(right - cw, meta_cy - ch * 0.5, cw, ch);
        fill_round_rect(ctx, cr, 7.0 * s, fade(self.theme.chip_bg, ga));
        stroke_round_rect(ctx, cr, 7.0 * s, fade(self.theme.hair, ga), 1.0);
        draw_text_centered(ctx, &self.gfx.dwrite, &fmt_mono_sm, &clock, cr, fade(self.theme.ink, ga));
        right -= cw + 8.0 * s;

        // Version chip (clickable -> opens reserved Leibox glass-badge upgrade modal)
        let ver = concat!("v", env!("CARGO_PKG_VERSION"));
        let (vw, vh) = self.gfx.measure_text(&fmt_mono_sm, ver);
        let cw = vw + 16.0 * s;
        let ch = vh + 8.0 * s;
        let cr = RectF::new(right - cw, meta_cy - ch * 0.5, cw, ch);
        let ver_hov = cr.contains(mapped_mouse.0, mapped_mouse.1);
        fill_round_rect(
            ctx,
            cr,
            7.0 * s,
            fade(if ver_hov { self.theme.accent_soft } else { self.theme.chip_bg }, ga),
        );
        stroke_round_rect(
            ctx,
            cr,
            7.0 * s,
            fade(if ver_hov { self.theme.accent_rim } else { self.theme.hair }, ga),
            1.0,
        );
        draw_text_centered(
            ctx,
            &self.gfx.dwrite,
            &fmt_mono_sm,
            ver,
            cr,
            fade(if ver_hov { self.theme.accent_ink } else { self.theme.ink2 }, ga),
        );
        self.hits.push(HitItem {
            rect: cr,
            action: HitAction::OpenUpgradeModal,
            hand: true,
        });

        // Divider hairline omitted here; drawn neatly beneath integrated top nav bar.
        let _ = right;
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_body(
        &mut self,
        body: RectF,
        pad_x: f32,
        s: f32,
        ga: f32,
        dt: f32,
        now: f64,
        mouse: (f32, f32),
    ) {
        let content_h = self.measure_section_height(s);
        let limit = ((content_h - body.h) / s).max(0.0);
        self.scroll_target[self.section] = self.scroll_target[self.section].clamp(0.0, limit);
        self.scroll[self.section] = if self.prefs.reduce_motion {
            self.scroll_target[self.section]
        } else {
            approach(self.scroll[self.section], self.scroll_target[self.section], 22.0, dt)
        };
        if (self.scroll[self.section] - self.scroll_target[self.section]).abs() < 0.05 {
            self.scroll[self.section] = self.scroll_target[self.section];
        }
        let scroll_px = self.scroll[self.section] * s;

        unsafe {
            self.gfx.d2d_ctx.PushAxisAlignedClip(
                &body.to_d2d(),
                windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );
        }

        let (parallax_px, _para_moving) = self.section_parallax.step(dt, self.animations_enabled());
        let start_y = body.y + 8.0 * s - scroll_px;
        let inner_x = body.x + pad_x + parallax_px * s;
        let inner_w = body.w - pad_x * 2.0 - if limit > 0.0 { 10.0 * s } else { 0.0 };

        match self.section {
            0 => self.paint_overview(inner_x, start_y, inner_w, s, ga, dt, now, mouse),
            1 => self.paint_input(inner_x, start_y, inner_w, s, ga, dt, now, mouse),
            2 => self.paint_look(inner_x, start_y, inner_w, s, ga, dt, now, mouse),
            3 => self.paint_motion(inner_x, start_y, inner_w, s, ga, dt, now, mouse),
            4 => self.paint_lexicon(inner_x, start_y, inner_w, s, ga, dt, now, mouse),
            5 => self.paint_ai(inner_x, start_y, inner_w, s, ga, dt, now, mouse),
            _ => self.paint_keys(inner_x, start_y, inner_w, s, ga, dt, now, mouse),
        }

        unsafe {
            self.gfx.d2d_ctx.PopAxisAlignedClip();
        }

        // Slim draggable glass scrollbar
        if limit > 0.0 && body.h > 24.0 * s {
            let track_top = body.y + 6.0 * s;
            let track_h = body.h - 12.0 * s;
            let thumb_h = (track_h * body.h / content_h).max(22.0 * s).min(track_h);
            let travel = track_h - thumb_h;
            let x = body.x + body.w - 8.0 * s;
            let y = track_top + travel * (self.scroll[self.section] / limit);
            let thumb = RectF::new(x - 1.5 * s, y, 3.0 * s, thumb_h);
            let hit_r = RectF::new(x - 7.0 * s, track_top, 14.0 * s, track_h);
            let hov = hit_r.contains(mouse.0, mouse.1) || self.scroll_drag.is_some();
            fill_round_rect(
                &self.gfx.d2d_ctx,
                thumb,
                1.5 * s,
                fade(self.theme.ink3, if hov { 0.85 } else { 0.45 } * ga),
            );
            self.hits.push(HitItem {
                rect: hit_r,
                action: HitAction::ScrollThumb(track_top, travel, limit),
                hand: true,
            });
        }
    }

    fn measure_section_height(&self, s: f32) -> f32 {
        let row_h = 56.0 * s;
        match self.section {
            0 => 214.0 * s + 5.0 * (46.0 * s) + 12.0 * s,
            1 => 14.0 * row_h + 44.0 * s,
            2 => 126.0 * s + 9.0 * row_h + 28.0 * s,
            3 => 8.0 * row_h + 24.0 * s,
            4 => {
                let src_h = self.dict_sources.len().max(1) as f32 * 56.0 * s;
                let cust_h = (self.custom_dicts.len().max(1) as f32) * 42.0 * s + 34.0 * s;
                108.0 * s + 52.0 * s + src_h + cust_h + 44.0 * s
            }
            5 => 590.0 * s,
            _ => 9.0 * row_h + 28.0 * s,
        }
    }

    fn row_alpha(&self, ri: usize, now: f64) -> f32 {
        if !self.animations_enabled() {
            return 1.0;
        }
        let t = ((now - self.section_t) - (0.02 + 0.035 * ri as f64)) / 0.46;
        ease_rise(t as f32)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_row_shell(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        ri: usize,
        name: &str,
        desc: &str,
        s: f32,
        ga: f32,
        dt: f32,
        now: f64,
        mouse: (f32, f32),
    ) -> (RectF, f32) {
        let ra = self.row_alpha(ri, now);
        let dy = (1.0 - ra) * 8.0 * s;
        let r = RectF::new(x - 10.0 * s, y + dy, w + 20.0 * s, h);
        let slot = ri.min(self.row_hover.len() - 1);
        let hovered = r.contains(mouse.0, mouse.1);
        self.row_hover[slot] = approach(self.row_hover[slot], if hovered { 1.0 } else { 0.0 }, 14.0, dt);
        if self.row_hover[slot] > 0.01 {
            fill_round_rect(
                &self.gfx.d2d_ctx,
                r,
                10.0 * s,
                fade(self.theme.row_hover, self.row_hover[slot] * ga),
            );
        }
        if ri > 0 {
            if let Ok(hbr) = unsafe { self.gfx.d2d_ctx.CreateSolidColorBrush(&fade(self.theme.hair, ga), None) } {
                unsafe {
                    self.gfx.d2d_ctx.DrawLine(
                        D2D_POINT_2F { x, y },
                        D2D_POINT_2F { x: x + w, y },
                        &hbr,
                        1.0,
                        None,
                    );
                }
            }
        }
        let fmt_name = self.gfx.font(0, 14.0 * s, false, false).unwrap();
        let fmt_desc = self.gfx.font(0, 11.2 * s, false, false).unwrap();
        let cy = r.y + h * 0.5;
        if desc.is_empty() {
            draw_text(
                &self.gfx.d2d_ctx,
                &self.gfx.dwrite,
                &fmt_name,
                name,
                (x, cy - 9.5 * s),
                w * 0.52,
                22.0 * s,
                fade(self.theme.ink, ga * ra),
            );
        } else {
            draw_text(
                &self.gfx.d2d_ctx,
                &self.gfx.dwrite,
                &fmt_name,
                name,
                (x, cy - 17.5 * s),
                w * 0.52,
                20.0 * s,
                fade(self.theme.ink, ga * ra),
            );
            draw_text(
                &self.gfx.d2d_ctx,
                &self.gfx.dwrite,
                &fmt_desc,
                desc,
                (x, cy + 3.0 * s),
                w * 0.52,
                16.0 * s,
                fade(self.theme.ink3, ga * ra),
            );
        }
        (r, ra)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_toggle_row(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        ri: usize,
        name: &str,
        desc: &str,
        key: ToggleKey,
        s: f32,
        ga: f32,
        dt: f32,
        now: f64,
        mouse: (f32, f32),
    ) {
        let (r, ra) = self.draw_row_shell(x, y, w, h, ri, name, desc, s, ga, dt, now, mouse);
        let sw = 50.0 * s;
        let sh = 27.0 * s;
        let sw_r = RectF::new(x + w - sw, r.y + (h - sh) * 0.5, sw, sh);
        let on = self.get_toggle(key);
        let hv = sw_r.contains(mouse.0, mouse.1);
        if hv {
            self.hover_toggle = Some(key);
        }
        let spring = self.prefs.spring_on && !self.prefs.reduce_motion;
        let anim = &mut self.toggle_anims[toggle_idx(key)];
        anim.press = approach(anim.press, if hv && self.mouse_down { 1.0 } else { 0.0 }, 26.0, dt);
        draw_spring_switch(
            &self.gfx.d2d_ctx,
            sw_r,
            s,
            on,
            &mut anim.anim,
            &mut anim.vel,
            anim.press,
            &self.theme,
            hv,
            spring,
            dt,
            ga * ra,
        );
        let phase = ((now - anim.ripple_time) / 0.62) as f32;
        if (0.0..1.0).contains(&phase) {
            unsafe {
                self.gfx.d2d_ctx.PushAxisAlignedClip(
                    &sw_r.to_d2d(),
                    windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );
            }
            draw_ripple(
                &self.gfx.d2d_ctx,
                (sw_r.x + anim.ripple_off.0 * sw, sw_r.y + anim.ripple_off.1 * sh),
                sw_r,
                phase,
                &self.theme,
            );
            unsafe {
                self.gfx.d2d_ctx.PopAxisAlignedClip();
            }
        }
        self.hits.push(HitItem {
            rect: sw_r,
            action: HitAction::Toggle(key),
            hand: true,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_slider_row(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        ri: usize,
        name: &str,
        desc: &str,
        key: SliderKey,
        vmin: f32,
        vmax: f32,
        step: f32,
        label: &str,
        s: f32,
        ga: f32,
        dt: f32,
        now: f64,
        mouse: (f32, f32),
    ) {
        let (r, ra) = self.draw_row_shell(x, y, w, h, ri, name, desc, s, ga, dt, now, mouse);
        let ctrl_w = (300.0 * s).min((w - 190.0 * s).max(150.0 * s));
        let ctrl_r = RectF::new(x + w - ctrl_w, r.y + (h - 32.0 * s) * 0.5, ctrl_w, 32.0 * s);
        let val = self.get_slider(key);
        let animate = self.animations_enabled();
        let act = self.active_drag.map(|d| d.key == key).unwrap_or(false);
        let sa = &mut self.slider_anims[slider_idx(key)];
        if sa.pop > 0.0 {
            sa.pop = (sa.pop - dt / 0.38).max(0.0);
        }
        let range = (vmax - vmin).max(1e-5);
        if animate {
            step_spring(&mut sa.val, val, 30.0, 1.0, dt);
            let target_st = ((sa.val.v / range) * 0.022).clamp(-0.06, 0.06);
            sa.stretch += (target_st - sa.stretch) * (1.0 - (-18.0 * dt).exp());
            step_spring(&mut sa.press, if act { 1.0 } else { 0.0 }, 16.0, 0.60, dt);
        } else {
            sa.val.snap(val);
            sa.press.snap(if act { 1.0 } else { 0.0 });
            sa.stretch = 0.0;
        }
        let shown = sa.val.x;
        let hv = ctrl_r.contains(mouse.0, mouse.1);
        if hv {
            self.hover_slider = Some(key);
        }
        let fmt_mono = self.gfx.font(2, 11.2 * s, false, false).unwrap();
        draw_glass_slider(
            &self.gfx.d2d_factory,
            &self.gfx.d2d_ctx,
            &self.gfx.dwrite,
            &fmt_mono,
            ctrl_r,
            s,
            &self.theme,
            vmin,
            vmax,
            shown,
            sa.press.x,
            sa.stretch,
            label,
            sa.pop,
            hv,
            act,
            ga * ra,
        );
        let x0 = ctrl_r.x;
        let x1 = (ctrl_r.x + ctrl_r.w - 68.0 * s - 14.0 * s).max(x0 + 48.0 * s);
        self.hits.push(HitItem {
            rect: ctrl_r,
            action: HitAction::Slider(key, vmin, vmax, step, x0, x1),
            hand: true,
        });
    }

    // ------------------------------------------------------------------ 0 总览 / Overview
    #[allow(clippy::too_many_arguments)]
    fn paint_overview(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        s: f32,
        ga: f32,
        dt: f32,
        now: f64,
        mouse: (f32, f32),
    ) {
        let en = self.prefs.ui_lang.is_en();
        let gap = 14.0 * s;
        let hero_h = 204.0 * s;
        let hero_band = RectF::new(x, y, w, hero_h);
        if !self.prefs.reduce_motion {
            self.motes.step(dt, hero_band, mouse, self.mouse_vel);
            draw_ambient_motes(
                &self.gfx.d2d_factory,
                &self.gfx.d2d_ctx,
                &self.motes,
                hero_band,
                &self.theme,
                ga,
                s,
            );
        }
        let lw = ((w - gap) * 0.61).round();
        let rw = w - gap - lw;
        let fmt_sec = self.gfx.font(0, 12.0 * s, true, false).unwrap();
        let fmt_hero = self.gfx.font(1, 32.0 * s, true, false).unwrap();
        let fmt_sm = self.gfx.font(0, 11.2 * s, false, false).unwrap();
        let fmt_xs = self.gfx.font(0, 10.2 * s, false, false).unwrap();
        let ctx = &self.gfx.d2d_ctx;

        // Left: Celestial Armillary (3D astrolabe) & live daemon memory telemetry
        let hero_l = RectF::new(x, y, lw, hero_h);
        fill_round_rect_vgrad(ctx, hero_l, 16.0 * s, fade(self.theme.card_top, ga), fade(self.theme.card_bot, ga));
        draw_glass_sheen(&self.gfx.d2d_factory, ctx, hero_l, 16.0 * s, self.theme.night, ga * 0.90);
        draw_crystal_border(&self.gfx.d2d_factory, ctx, hero_l, 16.0 * s, &self.theme, self.prefs.top_highlight, mouse, ga);
        if self.prefs.top_highlight {
            top_inner_highlight(&self.gfx.d2d_factory, ctx, hero_l, 16.0 * s, fade(self.theme.glass_line, 0.95 * ga));
        }

        let dial_w = 178.0 * s;
        let dial_cx = hero_l.x + 14.0 * s + dial_w * 0.5;
        let dial_cy = hero_l.y + hero_l.h * 0.5;
        self.astrolabe.step(
            dt,
            (dial_cx, dial_cy),
            66.0 * s,
            mouse,
            self.mouse_valid,
            self.animations_enabled(),
        );
        self.hits.push(HitItem {
            rect: RectF::new(hero_l.x + 6.0 * s, hero_l.y + 6.0 * s, dial_w + 16.0 * s, hero_l.h - 12.0 * s),
            action: HitAction::AstrolabePulse,
            hand: true,
        });

        let online = self.stats.is_some();
        let lat_us = self.stats.as_ref().map(|st| st.avg_key_latency_us).unwrap_or(0);
        draw_memory_telemetry_panel(
            &self.gfx.d2d_factory,
            ctx,
            &self.gfx.dwrite,
            &fmt_sec,
            &fmt_hero,
            &fmt_sm,
            &fmt_xs,
            hero_l,
            16.0 * s,
            &self.astrolabe,
            self.vial_display_mb,
            &self.mem_history,
            lat_us,
            online,
            en,
            self.vial_start.elapsed().as_secs_f32(),
            &self.theme,
            ga,
            s,
        );

        // Right: Live candidate preview card (ni'hao -> 你好)
        let hero_r = RectF::new(x + lw + gap, y, rw, hero_h);
        fill_round_rect_vgrad(ctx, hero_r, 16.0 * s, fade(self.theme.card_top, ga), fade(self.theme.card_bot, ga));
        draw_glass_sheen(&self.gfx.d2d_factory, ctx, hero_r, 16.0 * s, self.theme.night, ga * 0.90);
        draw_crystal_border(&self.gfx.d2d_factory, ctx, hero_r, 16.0 * s, &self.theme, self.prefs.top_highlight, mouse, ga);
        if self.prefs.top_highlight {
            top_inner_highlight(&self.gfx.d2d_factory, ctx, hero_r, 16.0 * s, fade(self.theme.glass_line, 0.95 * ga));
        }
        draw_text(ctx, &self.gfx.dwrite, &fmt_sec, tr(en, "预览", "Preview"), (hero_r.x + 18.0 * s, hero_r.y + 18.0 * s), 120.0 * s, 18.0 * s, fade(self.theme.ink2, ga));
        let is_vert = self.config.candidate_layout == "vertical";
        let pv = RectF::new(
            hero_r.x + 18.0 * s,
            hero_r.y + if is_vert { 44.0 } else { 58.0 } * s,
            hero_r.w - 36.0 * s,
            if is_vert { 104.0 } else { 70.0 } * s,
        );
        let hovered_cand = if pv.contains(mouse.0, mouse.1) {
            if is_vert {
                let rel_y = mouse.1 - (pv.y + 30.0 * s);
                if rel_y >= 0.0 {
                    Some(((rel_y / (24.0 * s)) as usize).min(2))
                } else {
                    None
                }
            } else {
                let frac = ((mouse.0 - pv.x) / pv.w.max(1.0)).clamp(0.0, 0.999);
                Some((frac * 4.0) as usize)
            }
        } else {
            None
        };
        self.preview_showcase.step(dt, hovered_cand, self.animations_enabled());
        draw_candidate_preview(
            &self.gfx.d2d_factory,
            ctx,
            &self.gfx.dwrite,
            &fmt_sm,
            &fmt_xs,
            pv,
            self.skin,
            self.config.glass_opacity,
            self.config.candidate_radius,
            is_vert,
            false,
            ga,
            self.preview_showcase.active_pos.x,
            self.preview_showcase.caret_phase,
            self.preview_showcase.star_angle,
        );
        let meta_y = hero_r.y + 168.0 * s;
        draw_text(
            ctx,
            &self.gfx.dwrite,
            &fmt_xs,
            &format!(
                "{}  ·  {}  ·  {}",
                self.skin.display_name_for(en),
                if is_vert { tr(en, "竖向", "Vertical") } else { tr(en, "横向", "Horizontal") },
                scheme_short_name_for(self.config.scheme, en),
            ),
            (hero_r.x + 18.0 * s, meta_y),
            hero_r.w - 36.0 * s,
            18.0 * s,
            fade(self.theme.ink2, ga),
        );

        let mut ry = y + hero_h + 10.0 * s;
        let row_h = 46.0 * s;
        let dict_n = self.stats.as_ref().map(|st| st.dict_entries).unwrap_or(0);
        let learned_n = self.stats.as_ref().map(|st| st.learned_words).unwrap_or(0);
        let dict_lbl = if en {
            if dict_n >= 10_000 {
                format!("{:.1}K entries · Snapshot {:.1} MB · {learned_n} habits", dict_n as f64 / 1_000.0, self.snapshot_size_mb)
            } else {
                format!("{dict_n} entries · Snapshot {:.1} MB · {learned_n} habits", self.snapshot_size_mb)
            }
        } else if dict_n >= 10_000 {
            format!("{:.1}W 词条 · 快照 {:.1} MB · 习惯 {learned_n} 条", dict_n as f64 / 10_000.0, self.snapshot_size_mb)
        } else {
            format!("{dict_n} 词条 · 快照 {:.1} MB · 习惯 {learned_n} 条", self.snapshot_size_mb)
        };
        let (r0, ra0) = self.draw_row_shell(
            x,
            ry,
            w,
            row_h,
            0,
            tr(en, "词库与习惯", "Lexicon & Habits"),
            &dict_lbl,
            s,
            ga,
            dt,
            now,
            mouse,
        );
        let sb = RectF::new(x + w - 114.0 * s, r0.y + (row_h - 30.0 * s) * 0.5, 114.0 * s, 30.0 * s);
        self.paint_liquid_button(
            101,
            sb,
            if self.sync_running {
                tr(en, "同步中...", "Syncing...")
            } else {
                tr(en, "同步词库", "Sync Now")
            },
            false,
            HitAction::SyncDict,
            s,
            ga * ra0,
            dt,
            mouse,
        );
        ry += row_h;

        let preset = find_preset(&self.config.ai_provider);
        let ai_ok = !preset.requires_key || self.config.has_api_key();
        let ai_name = if ai_ok { preset.display_name } else { tr(en, "未接入", "Not Configured") };
        let (r1, ra1) = self.draw_row_shell(
            x,
            ry,
            w,
            row_h,
            1,
            tr(en, "已接入 AI", "Active AI"),
            tr(en, "点击进入配置预设与密钥", "Open AI Settings to manage presets & key"),
            s,
            ga,
            dt,
            now,
            mouse,
        );
        let fmt_ai = self.gfx.font(0, 13.0 * s, true, false).unwrap();
        let (ai_w, _) = self.gfx.measure_text(&fmt_ai, ai_name);
        draw_text(
            &self.gfx.d2d_ctx,
            &self.gfx.dwrite,
            &fmt_ai,
            ai_name,
            (x + w - ai_w, r1.y + (row_h - 18.0 * s) * 0.5),
            ai_w + 8.0,
            20.0 * s,
            fade(if ai_ok { self.theme.gold } else { self.theme.ink3 }, ga * ra1),
        );
        self.hits.push(HitItem { rect: r1, action: HitAction::GoSection(5), hand: true });
        ry += row_h;

        self.draw_toggle_row(
            x,
            ry,
            w,
            row_h,
            2,
            tr(en, "离线模式", "Offline Mode"),
            tr(en, "禁止任何后台联网请求", "Block all background network requests"),
            ToggleKey::OfflineOnly,
            s,
            ga,
            dt,
            now,
            mouse,
        );
        ry += row_h;

        // Interface language switcher (replaces Default Chinese row on Overview)
        let (r3, ra3) = self.draw_row_shell(
            x,
            ry,
            w,
            row_h,
            3,
            tr(en, "修改语言", "Language"),
            tr(en, "切换控制中心显示语言（中文 / English）", "Switch Control Center interface language"),
            s,
            ga,
            dt,
            now,
            mouse,
        );
        for (i, (lang, lbl)) in [(UiLang::Zh, "中文"), (UiLang::En, "English")].into_iter().enumerate() {
            let pr = RectF::new(
                x + w - 168.0 * s + i as f32 * 86.0 * s,
                r3.y + (row_h - 28.0 * s) * 0.5,
                82.0 * s,
                28.0 * s,
            );
            draw_pill_button(
                &self.gfx.d2d_ctx,
                &self.gfx.dwrite,
                &fmt_sm,
                pr,
                lbl,
                self.prefs.ui_lang == lang,
                pr.contains(mouse.0, mouse.1),
                &self.theme,
                ga * ra3,
            );
            self.hits.push(HitItem { rect: pr, action: HitAction::SetUiLang(lang), hand: true });
        }
        ry += row_h;

        let upd_sub = if !self.last_update_msg.is_empty() {
            self.last_update_msg.clone()
        } else {
            tr(
                en,
                concat!("当前 v", env!("CARGO_PKG_VERSION"), " · 支持 GitHub 与 CDN 镜像自动切换"),
                concat!("Current v", env!("CARGO_PKG_VERSION"), " · GitHub + CDN mirror fallback"),
            )
            .to_owned()
        };
        let (r4, ra4) = self.draw_row_shell(
            x,
            ry,
            w,
            row_h,
            4,
            tr(en, "检查更新", "Software Updates"),
            &upd_sub,
            s,
            ga,
            dt,
            now,
            mouse,
        );
        let ub = RectF::new(x + w - 114.0 * s, r4.y + (row_h - 30.0 * s) * 0.5, 114.0 * s, 30.0 * s);
        self.paint_liquid_button(
            102,
            ub,
            if self.update_checking {
                tr(en, "检查中...", "Checking...")
            } else {
                tr(en, "检查更新", "Check Updates")
            },
            false,
            HitAction::CheckUpdate,
            s,
            ga * ra4,
            dt,
            mouse,
        );
    }

    // ------------------------------------------------------------------ 1 输入 / Input
    #[allow(clippy::too_many_arguments)]
    fn paint_input(
        &mut self,
        x: f32,
        mut y: f32,
        w: f32,
        s: f32,
        ga: f32,
        dt: f32,
        now: f64,
        mouse: (f32, f32),
    ) {
        let en = self.prefs.ui_lang.is_en();
        let row_h = 56.0 * s;
        let fmt_sm = self.gfx.font(0, 11.2 * s, false, false).unwrap();

        // Scheme selector pills
        let (r0, ra0) = self.draw_row_shell(
            x,
            y,
            w,
            row_h * 1.45,
            0,
            tr(en, "输入方案", "Input Scheme"),
            tr(en, "支持全拼、双拼、五笔 86 与日韩直输", "Full Pinyin, Shuangpin, Wubi 86, Japanese & Korean"),
            s,
            ga,
            dt,
            now,
            mouse,
        );
        let schemes = [
            (PinyinScheme::FullPinyin, tr(en, "全拼", "Pinyin")),
            (PinyinScheme::Xiaohe, tr(en, "小鹤", "Xiaohe")),
            (PinyinScheme::Ziranma, tr(en, "自然码", "Ziranma")),
            (PinyinScheme::Microsoft, tr(en, "微软", "MS SP")),
            (PinyinScheme::Wubi86, tr(en, "五笔86", "Wubi 86")),
            (PinyinScheme::JapaneseRomaji, tr(en, "日语", "Japanese")),
            (PinyinScheme::Korean2Set, tr(en, "韩语", "Korean")),
        ];
        let px0 = x + w - 4.0 * 74.0 * s - 3.0 * 6.0 * s;
        for (i, (sc, lbl)) in schemes.into_iter().enumerate() {
            let row = i / 4;
            let col = i % 4;
            let pr = RectF::new(px0 + col as f32 * 80.0 * s, r0.y + 12.0 * s + row as f32 * 30.0 * s, 74.0 * s, 25.0 * s);
            draw_pill_button(&self.gfx.d2d_ctx, &self.gfx.dwrite, &fmt_sm, pr, lbl, self.config.scheme == sc, pr.contains(mouse.0, mouse.1), &self.theme, ga * ra0);
            self.hits.push(HitItem { rect: pr, action: HitAction::SetScheme(sc), hand: true });
        }
        y += row_h * 1.45;

        // Candidate layout
        let (r1, ra1) = self.draw_row_shell(
            x,
            y,
            w,
            row_h,
            1,
            tr(en, "候选排布", "Candidate Layout"),
            tr(en, "横向候选条或竖向列表", "Horizontal bar or vertical list"),
            s,
            ga,
            dt,
            now,
            mouse,
        );
        for (i, (id, lbl)) in [("horizontal", tr(en, "横向", "Horizontal")), ("vertical", tr(en, "竖向", "Vertical"))].into_iter().enumerate() {
            let pr = RectF::new(x + w - 186.0 * s + i as f32 * 96.0 * s, r1.y + (row_h - 27.0 * s) * 0.5, 90.0 * s, 27.0 * s);
            draw_pill_button(&self.gfx.d2d_ctx, &self.gfx.dwrite, &fmt_sm, pr, lbl, self.config.candidate_layout == id, pr.contains(mouse.0, mouse.1), &self.theme, ga * ra1);
            self.hits.push(HitItem { rect: pr, action: HitAction::SetLayout(id), hand: true });
        }
        y += row_h;

        let ps_lbl = if en { format!("{}", self.config.page_size) } else { format!("{} 项", self.config.page_size) };
        self.draw_slider_row(x, y, w, row_h, 2, tr(en, "每页候选数", "Candidates / Page"), tr(en, "候选栏每页显示条目数", "Items shown per candidate page"), SliderKey::PageSize, 5.0, 9.0, 1.0, &ps_lbl, s, ga, dt, now, mouse);
        y += row_h;

        let fs_lbl = format!("{} px", self.config.candidate_font_size);
        self.draw_slider_row(x, y, w, row_h, 3, tr(en, "候选字号", "Candidate Font Size"), tr(en, "调整候选文字大小", "Adjust candidate text size"), SliderKey::CandFontSize, 14.0, 20.0, 1.0, &fs_lbl, s, ga, dt, now, mouse);
        y += row_h;

        let rad_lbl = format!("{} px", self.config.candidate_radius);
        self.draw_slider_row(x, y, w, row_h, 4, tr(en, "候选圆角", "Candidate Corner Radius"), tr(en, "调节候选栏圆角弧度", "Adjust candidate window roundness"), SliderKey::CandRadius, 6.0, 20.0, 1.0, &rad_lbl, s, ga, dt, now, mouse);
        y += row_h;

        let (r5, ra5) = self.draw_row_shell(x, y, w, row_h, 5, tr(en, "光标阻尼", "Caret Glide"), tr(en, "输入光标滑动手感", "Preedit caret motion feel"), s, ga, dt, now, mouse);
        for (i, (lv, lbl)) in [(1u8, tr(en, "极速", "Snappy")), (2, tr(en, "标准", "Balanced")), (3, tr(en, "柔和", "Silky"))].into_iter().enumerate() {
            let pr = RectF::new(x + w - 234.0 * s + i as f32 * 80.0 * s, r5.y + (row_h - 27.0 * s) * 0.5, 74.0 * s, 27.0 * s);
            draw_pill_button(&self.gfx.d2d_ctx, &self.gfx.dwrite, &fmt_sm, pr, lbl, self.config.caret_smoothness == lv, pr.contains(mouse.0, mouse.1), &self.theme, ga * ra5);
            self.hits.push(HitItem { rect: pr, action: HitAction::SetSmoothness(lv), hand: true });
        }
        y += row_h;

        self.draw_toggle_row(x, y, w, row_h, 6, tr(en, "默认中文", "Default Chinese Mode"), tr(en, "新窗口初始使用中文输入", "Start new windows in Chinese mode"), ToggleKey::DefaultChinese, s, ga, dt, now, mouse);
        y += row_h;
        self.draw_toggle_row(x, y, w, row_h, 7, tr(en, "中英混输", "Mixed English"), tr(en, "防止 what / GitHub 被误拆", "Keep English words like what / GitHub intact"), ToggleKey::MixedEnglish, s, ga, dt, now, mouse);
        y += row_h;
        self.draw_toggle_row(x, y, w, row_h, 8, tr(en, "中英自动空格", "Auto CN/EN Space"), tr(en, "中文与英文连续上屏时自动插入空格", "Insert a space when switching between CN and EN commits"), ToggleKey::AutoCnEnSpace, s, ga, dt, now, mouse);
        y += row_h;
        self.draw_toggle_row(x, y, w, row_h, 9, tr(en, "模糊音", "Fuzzy Pinyin"), "z/zh · c/ch · s/sh · l/n", ToggleKey::FuzzyPinyin, s, ga, dt, now, mouse);
        y += row_h;
        self.draw_toggle_row(x, y, w, row_h, 10, tr(en, "拼音纠错", "Typo Correction"), tr(en, "邻键容错 · 换位 · 漏 g", "Adjacent-key tolerance · swap · missing g"), ToggleKey::TypoCorrection, s, ga, dt, now, mouse);
        y += row_h;
        self.draw_toggle_row(
            x,
            y,
            w,
            row_h,
            11,
            tr(en, "中文标点", "Chinese Punctuation"),
            tr(en, "中文模式下输出全角标点 · Ctrl+. 快捷切换 · /bd 符号", "Full-width CN punctuation · Ctrl+. toggle · /bd symbols"),
            ToggleKey::ChinesePunctuation,
            s,
            ga,
            dt,
            now,
            mouse,
        );
        y += row_h;

        let (rsf, rasf) = self.draw_row_shell(
            x,
            y,
            w,
            row_h * 1.48,
            12,
            tr(en, "特殊字体", "Special Font Style"),
            tr(en, "切换英文输出字体风格 · /f+词 临时输入花体", "Transform ASCII output style · /f<text> inline picker"),
            s,
            ga,
            dt,
            now,
            mouse,
        );
        let f_cols = 5usize;
        let f_pw = 72.0 * s;
        let f_gap = 6.0 * s;
        let fx0 = x + w - f_cols as f32 * f_pw - (f_cols - 1) as f32 * f_gap;
        for (i, st) in SpecialFontStyle::ALL.into_iter().enumerate() {
            let row = i / f_cols;
            let col = i % f_cols;
            let pr = RectF::new(
                fx0 + col as f32 * (f_pw + f_gap),
                rsf.y + 12.0 * s + row as f32 * 30.0 * s,
                f_pw,
                25.0 * s,
            );
            let lbl = if st == SpecialFontStyle::Normal {
                st.display_name_for(en).to_owned()
            } else {
                format!("{} {}", st.display_name_for(en), st.sample_glyph())
            };
            draw_pill_button(
                &self.gfx.d2d_ctx,
                &self.gfx.dwrite,
                &fmt_sm,
                pr,
                &lbl,
                self.config.special_font == st,
                pr.contains(mouse.0, mouse.1),
                &self.theme,
                ga * rasf,
            );
            self.hits.push(HitItem {
                rect: pr,
                action: HitAction::SetSpecialFont(st),
                hand: true,
            });
        }
    }

    // ------------------------------------------------------------------ 2 外观 / Appearance
    #[allow(clippy::too_many_arguments)]
    fn paint_look(
        &mut self,
        x: f32,
        mut y: f32,
        w: f32,
        s: f32,
        ga: f32,
        dt: f32,
        now: f64,
        mouse: (f32, f32),
    ) {
        let en = self.prefs.ui_lang.is_en();
        let fmt_sm = self.gfx.font(0, 11.2 * s, false, false).unwrap();
        let fmt_xs = self.gfx.font(0, 10.0 * s, false, false).unwrap();

        // 3 Daimon skin preview cards
        let card_h = 112.0 * s;
        let gap = 12.0 * s;
        let tw = (w - gap * 2.0) / 3.0;
        let skins = [
            (UiSkin::CrimsonObsidian, tr(en, "绯黑 · 血月", "Crimson Moon")),
            (UiSkin::AmethystNight, tr(en, "紫黑 · 幽月", "Amethyst Night")),
            (UiSkin::IvoryGold, tr(en, "白金 · 圣月", "Ivory Gold")),
        ];
        for (i, (sk, name)) in skins.into_iter().enumerate() {
            let tr_r = RectF::new(x + i as f32 * (tw + gap), y, tw, card_h);
            let sel = self.skin == sk;
            fill_round_rect(
                &self.gfx.d2d_ctx,
                tr_r,
                14.0 * s,
                if sel { fade(self.theme.accent_soft, ga) } else { fade(self.theme.chip_bg, ga) },
            );
            draw_crystal_border(&self.gfx.d2d_factory, &self.gfx.d2d_ctx, tr_r, 14.0 * s, &self.theme, self.prefs.top_highlight, mouse, ga);
            if sel {
                stroke_round_rect(&self.gfx.d2d_ctx, tr_r, 14.0 * s, fade(self.theme.accent_rim, ga), 1.5);
            }
            draw_candidate_preview(
                &self.gfx.d2d_factory,
                &self.gfx.d2d_ctx,
                &self.gfx.dwrite,
                &fmt_sm,
                &fmt_xs,
                RectF::new(tr_r.x + 8.0 * s, tr_r.y + 8.0 * s, tr_r.w - 16.0 * s, 68.0 * s),
                sk,
                self.config.glass_opacity,
                self.config.candidate_radius,
                false,
                true,
                ga,
                0.0,
                0.0,
                0.0,
            );
            draw_text_centered(
                &self.gfx.d2d_ctx,
                &self.gfx.dwrite,
                &fmt_sm,
                name,
                RectF::new(tr_r.x, tr_r.y + 82.0 * s, tr_r.w, 22.0 * s),
                fade(if sel { self.theme.gold } else { self.theme.ink }, ga),
            );
            self.hits.push(HitItem { rect: tr_r, action: HitAction::SetSkin(sk), hand: true });
        }
        y += card_h + 14.0 * s;

        let row_h = 56.0 * s;
        self.draw_toggle_row(x, y, w, row_h, 0, tr(en, "高斯模糊", "Gaussian Blur"), tr(en, "实时柔化面板背后的桌面内容", "Soften desktop backdrop behind glass panel"), ToggleKey::BlurEnabled, s, ga, dt, now, mouse);
        y += row_h;

        let bl_lbl = format!("{:.0} px", self.prefs.blur_radius);
        self.draw_slider_row(x, y, w, row_h, 1, tr(en, "模糊半径", "Blur Radius"), tr(en, "实时调整桌面背景虚化强度", "Adjust live desktop backdrop blur radius"), SliderKey::BlurRadius, 0.0, 100.0, 1.0, &bl_lbl, s, ga, dt, now, mouse);
        y += row_h;

        let op_lbl = format!("{}%", self.config.glass_opacity);
        self.draw_slider_row(x, y, w, row_h, 2, tr(en, "面板不透明度", "Glass Opacity"), tr(en, "同步控制控制中心与候选栏烟色", "Sync tint density across panel & candidate bar"), SliderKey::GlassOpacity, 50.0, 95.0, 1.0, &op_lbl, s, ga, dt, now, mouse);
        y += row_h;

        self.draw_toggle_row(x, y, w, row_h, 3, tr(en, "高光描边", "Specular Rim"), tr(en, "顶边及圆角一像素细腻高光", "Crisp inner crystal edge highlight along top"), ToggleKey::TopHighlight, s, ga, dt, now, mouse);
        y += row_h;
        self.draw_toggle_row(x, y, w, row_h, 4, tr(en, "细颗粒噪点", "Film Grain"), tr(en, "叠加 512px 胶片颗粒质感", "Subtle 512px frosted surface micro-grain"), ToggleKey::FilmGrain, s, ga, dt, now, mouse);
        y += row_h;

        let rad_lbl = format!("{:.0} px", self.prefs.panel_radius);
        self.draw_slider_row(x, y, w, row_h, 5, tr(en, "面板圆角", "Panel Radius"), tr(en, "同步更新窗口裁切与模糊蒙版", "Sync window clipping & blur mask roundness"), SliderKey::PanelRadius, 0.0, 34.0, 1.0, &rad_lbl, s, ga, dt, now, mouse);
        y += row_h;
        self.draw_toggle_row(x, y, w, row_h, 6, tr(en, "跟随系统深浅色", "Follow System Theme"), tr(en, "随 Windows 深色/浅色模式自动切换皮肤", "Automatically switch skin with Windows Light/Dark mode"), ToggleKey::FollowSystemTheme, s, ga, dt, now, mouse);
        y += row_h;
        self.draw_toggle_row(x, y, w, row_h, 7, tr(en, "桌面浮窗", "Floating Bar"), tr(en, "显示悬浮状态条并隐藏右下角托盘图标", "Show floating pill and hide system tray icon"), ToggleKey::ShowFloatingBar, s, ga, dt, now, mouse);
        y += row_h;
        // Developer Mode subtitle intentionally hidden; enabling opens confirmation modal.
        self.draw_toggle_row(x, y, w, row_h, 8, tr(en, "开发者选项", "Developer Mode"), "", ToggleKey::DevMode, s, ga, dt, now, mouse);
    }

    // ------------------------------------------------------------------ 3 动效 / Motion
    #[allow(clippy::too_many_arguments)]
    fn paint_motion(
        &mut self,
        x: f32,
        mut y: f32,
        w: f32,
        s: f32,
        ga: f32,
        dt: f32,
        now: f64,
        mouse: (f32, f32),
    ) {
        let en = self.prefs.ui_lang.is_en();
        let row_h = 56.0 * s;
        self.draw_toggle_row(x, y, w, row_h, 0, tr(en, "倾斜感应", "3D Perspective Tilt"), tr(en, "面板随光标产生丝滑 3D 透视与柔光倒角", "Smooth cursor-proximity 3D tilt & soft bevel"), ToggleKey::TiltEnabled, s, ga, dt, now, mouse);
        y += row_h;
        let ts_lbl = format!("{:.0}%", self.prefs.tilt_strength);
        self.draw_slider_row(x, y, w, row_h, 1, tr(en, "倾斜程度", "Tilt Intensity"), tr(en, "靠近边框时的透视倾斜幅度", "Perspective tilt amplitude near edges"), SliderKey::TiltStrength, 0.0, 100.0, 1.0, &ts_lbl, s, ga, dt, now, mouse);
        y += row_h;
        self.draw_toggle_row(x, y, w, row_h, 2, tr(en, "过渡动画", "Transitions"), tr(en, "切换分组光掠与主题扩散波纹", "Tab light sweep & theme iris wave"), ToggleKey::TransitionsOn, s, ga, dt, now, mouse);
        y += row_h;
        self.draw_toggle_row(x, y, w, row_h, 3, tr(en, "弹性曲线", "Spring Physics"), tr(en, "开关与切换带自然回弹", "Harmonic overshoot on switches & indicators"), ToggleKey::SpringOn, s, ga, dt, now, mouse);
        y += row_h;
        let tm_lbl = format!("{:.0} ms", self.prefs.transition_ms);
        self.draw_slider_row(x, y, w, row_h, 4, tr(en, "过渡时长", "Reveal Duration"), tr(en, "主题扩散波纹持续时间", "Iris wave skin reveal duration"), SliderKey::TransitionMs, 80.0, 800.0, 10.0, &tm_lbl, s, ga, dt, now, mouse);
        y += row_h;
        self.draw_toggle_row(x, y, w, row_h, 5, tr(en, "减弱动态效果", "Reduce Motion"), tr(en, "暂停倾斜与过渡动画", "Pause 3D tilt and transition animations"), ToggleKey::ReduceMotion, s, ga, dt, now, mouse);
        y += row_h;
        let sc_lbl = format!("{:.0}%", self.prefs.ui_scale);
        self.draw_slider_row(x, y, w, row_h, 6, tr(en, "界面缩放", "UI Scale"), tr(en, "整体等比缩放面板", "Scale control center proportionally"), SliderKey::UiScale, 80.0, 130.0, 1.0, &sc_lbl, s, ga, dt, now, mouse);
        y += row_h;
        self.draw_toggle_row(x, y, w, row_h, 7, tr(en, "记住窗口位置", "Remember Position"), tr(en, "下次打开恢复至上次屏幕坐标", "Restore previous window position on launch"), ToggleKey::RememberPos, s, ga, dt, now, mouse);
    }

    // ------------------------------------------------------------------ 4 词库 / Lexicon
    #[allow(clippy::too_many_arguments)]
    fn paint_lexicon(&mut self, x: f32, mut y: f32, w: f32, s: f32, ga: f32, dt: f32, now: f64, mouse: (f32, f32)) {
        let en = self.prefs.ui_lang.is_en();
        let dict_n = self.stats.as_ref().map(|st| st.dict_entries).unwrap_or(0);
        let learned_n = self.stats.as_ref().map(|st| st.learned_words).unwrap_or(0);

        let bar = RectF::new(x, y, w, 92.0 * s);
        fill_round_rect_vgrad(&self.gfx.d2d_ctx, bar, 16.0 * s, fade(self.theme.card_top, ga), fade(self.theme.card_bot, ga));
        draw_glass_sheen(&self.gfx.d2d_factory, &self.gfx.d2d_ctx, bar, 16.0 * s, self.theme.night, ga * 0.85);
        draw_crystal_border(&self.gfx.d2d_factory, &self.gfx.d2d_ctx, bar, 16.0 * s, &self.theme, self.prefs.top_highlight, mouse, ga);
        let Some(fmt_xs) = self.gfx.font(0, 10.2 * s, false, false) else { return; };
        let Some(fmt_kpi) = self.gfx.font(1, 20.0 * s, true, false) else { return; };
        let Some(fmt_sm) = self.gfx.font(0, 11.2 * s, false, false) else { return; };
        let seg_w = w / 4.0;
        let kpis = [
            (tr(en, "总词条", "Entries"), format!("{dict_n}"), tr(en, "≤6 音节精简索引", "≤6-syllable compact index")),
            (tr(en, "快照体积", "Snapshot"), format!("{:.1} MB", self.snapshot_size_mb), tr(en, "OS 共享只读页", "Shared read-only pages")),
            (tr(en, "个人习惯", "Habits"), if en { format!("{learned_n}") } else { format!("{learned_n} 条") }, tr(en, "实时记录 · 防压制", "Auto-learned & balanced")),
            (tr(en, "加载方式", "Loader"), "OS mmap".to_owned(), tr(en, "低常驻 · 零拷贝", "Zero-copy low RAM")),
        ];
        for (i, (k, v, sub)) in kpis.iter().enumerate() {
            let sx = bar.x + i as f32 * seg_w;
            if i > 0 {
                if let Ok(hbr) = unsafe { self.gfx.d2d_ctx.CreateSolidColorBrush(&fade(self.theme.hair, ga), None) } {
                    unsafe {
                        self.gfx.d2d_ctx.DrawLine(D2D_POINT_2F { x: sx, y: bar.y + 18.0 * s }, D2D_POINT_2F { x: sx, y: bar.y + bar.h - 18.0 * s }, &hbr, 1.0, None);
                    }
                }
            }
            draw_text(&self.gfx.d2d_ctx, &self.gfx.dwrite, &fmt_xs, k, (sx + 18.0 * s, bar.y + 14.0 * s), seg_w - 24.0 * s, 16.0 * s, fade(self.theme.ink3, ga));
            draw_text(&self.gfx.d2d_ctx, &self.gfx.dwrite, &fmt_kpi, v, (sx + 18.0 * s, bar.y + 34.0 * s), seg_w - 24.0 * s, 28.0 * s, fade(self.theme.ink, ga));
            draw_text(&self.gfx.d2d_ctx, &self.gfx.dwrite, &fmt_xs, sub, (sx + 18.0 * s, bar.y + 66.0 * s), seg_w - 24.0 * s, 16.0 * s, fade(self.theme.gold, ga));
        }
        y += 108.0 * s;

        let sb = RectF::new(x, y, 168.0 * s, 34.0 * s);
        let ib = RectF::new(x + 180.0 * s, y, 160.0 * s, 34.0 * s);
        self.paint_liquid_button(
            201,
            sb,
            if self.sync_running {
                tr(en, "正在同步...", "Syncing...")
            } else {
                tr(en, "立即同步大词库", "Sync Preset Dicts")
            },
            true,
            HitAction::SyncDict,
            s,
            ga,
            dt,
            mouse,
        );
        self.paint_liquid_button(
            202,
            ib,
            tr(en, "导入自定义词库", "Import Custom Dict"),
            false,
            HitAction::ImportCustomDict,
            s,
            ga,
            dt,
            mouse,
        );

        if self.sync_running {
            let track = RectF::new(ib.x + ib.w + 16.0 * s, y + 14.0 * s, (w - (ib.x + ib.w - x) - 16.0 * s).max(48.0 * s), 6.0 * s);
            fill_round_rect(&self.gfx.d2d_ctx, track, 3.0 * s, fade(self.theme.track, ga));
            let seg_w = track.w * 0.36;
            let sweep = (((now * 1.15) % 1.0) as f32) * (track.w + seg_w) - seg_w;
            let x0 = (track.x + sweep).max(track.x);
            let x1 = (track.x + sweep + seg_w).min(track.x + track.w);
            if x1 > x0 + 2.0 {
                fill_round_rect_vgrad(
                    &self.gfx.d2d_ctx,
                    RectF::new(x0, track.y, x1 - x0, track.h),
                    3.0 * s,
                    fade(self.theme.accent_a, ga),
                    fade(self.theme.accent_b, ga),
                );
            }
        } else {
            draw_text(
                &self.gfx.d2d_ctx,
                &self.gfx.dwrite,
                &fmt_xs,
                tr(en, "支持 Rime / 搜狗 txt / csv / 纯词表", "Supports Rime / Sougou txt / csv / wordlist"),
                (ib.x + ib.w + 14.0 * s, y + 10.0 * s),
                (w - (ib.x + ib.w - x) - 16.0 * s).max(40.0),
                18.0 * s,
                fade(self.theme.ink3, ga),
            );
        }
        y += 50.0 * s;

        let sources_snapshot = self.dict_sources.clone();
        for (i, src) in sources_snapshot.iter().enumerate() {
            let (title, desc) = dict_source_meta_for(&src.name, en);
            let (r, ra) = self.draw_row_shell(x, y, w, 56.0 * s, i, title, desc, s, ga, dt, now, mouse);
            let sw = 46.0 * s;
            let sh = 24.0 * s;
            let sw_r = RectF::new(x + w - sw, r.y + (56.0 * s - sh) * 0.5, sw, sh);
            let track_col = if src.enabled { self.theme.accent } else { self.theme.track };
            fill_round_rect(&self.gfx.d2d_ctx, sw_r, sh * 0.5, fade(track_col, ga * ra));
            let kx = if src.enabled { sw_r.x + sw_r.w - sh + 3.0 * s } else { sw_r.x + 3.0 * s };
            fill_round_rect(&self.gfx.d2d_ctx, RectF::new(kx, sw_r.y + 3.0 * s, sh - 6.0 * s, sh - 6.0 * s), (sh - 6.0 * s) * 0.5, fade(self.theme.knob_on, ga * ra));
            self.hits.push(HitItem { rect: sw_r, action: HitAction::ToggleDictSource(i), hand: true });
            y += 56.0 * s;
        }

        y += 10.0 * s;
        draw_text(&self.gfx.d2d_ctx, &self.gfx.dwrite, &fmt_sm, tr(en, "已导入自定义词库", "Imported Custom Dictionaries"), (x, y), 260.0 * s, 18.0 * s, fade(self.theme.ink2, ga));
        y += 24.0 * s;
        if self.custom_dicts.is_empty() {
            let empty_r = RectF::new(x, y, w, 38.0 * s);
            fill_round_rect(&self.gfx.d2d_ctx, empty_r, 9.0 * s, fade(self.theme.chip_bg, ga));
            draw_text(
                &self.gfx.d2d_ctx,
                &self.gfx.dwrite,
                &fmt_xs,
                tr(en, "暂无自定义词库 · 点击上方「导入自定义词库」添加本地词表", "No custom dictionaries · Click Import Custom Dict above"),
                (empty_r.x + 12.0 * s, empty_r.y + 12.0 * s),
                w - 24.0 * s,
                16.0 * s,
                fade(self.theme.ink3, ga),
            );
        } else {
            let custom_list = self.custom_dicts.clone();
            for (name, bytes) in custom_list {
                let cr = RectF::new(x, y, w, 36.0 * s);
                fill_round_rect(&self.gfx.d2d_ctx, cr, 9.0 * s, fade(self.theme.chip_bg, ga));
                stroke_round_rect(&self.gfx.d2d_ctx, cr, 9.0 * s, fade(self.theme.hair, ga), 1.0);
                let sz_lbl = if bytes >= 1024 * 1024 {
                    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
                } else {
                    format!("{} KB", (bytes / 1024).max(1))
                };
                draw_text(&self.gfx.d2d_ctx, &self.gfx.dwrite, &fmt_sm, &name, (cr.x + 12.0 * s, cr.y + 10.0 * s), w - 130.0 * s, 18.0 * s, fade(self.theme.ink, ga));
                draw_text(&self.gfx.d2d_ctx, &self.gfx.dwrite, &fmt_xs, &sz_lbl, (cr.x + w - 98.0 * s, cr.y + 11.0 * s), 58.0 * s, 16.0 * s, fade(self.theme.ink3, ga));
                let del_r = RectF::new(cr.x + w - 34.0 * s, cr.y + 7.0 * s, 22.0 * s, 22.0 * s);
                fill_round_rect(&self.gfx.d2d_ctx, del_r, 11.0 * s, if del_r.contains(mouse.0, mouse.1) { fade(self.theme.danger_bg, ga) } else { fade(self.theme.row_hover, ga) });
                draw_text_centered(&self.gfx.d2d_ctx, &self.gfx.dwrite, &fmt_sm, "×", del_r, fade(if del_r.contains(mouse.0, mouse.1) { self.theme.danger } else { self.theme.ink2 }, ga));
                self.hits.push(HitItem { rect: del_r, action: HitAction::DeleteCustomDict(name), hand: true });
                y += 42.0 * s;
            }
        }
    }

    // ------------------------------------------------------------------ 5 AI
    #[allow(clippy::too_many_arguments)]
    fn paint_ai(
        &mut self,
        x: f32,
        mut y: f32,
        w: f32,
        s: f32,
        ga: f32,
        dt: f32,
        now: f64,
        mouse: (f32, f32),
    ) {
        let en = self.prefs.ui_lang.is_en();
        let fmt_sm = self.gfx.font(0, 11.2 * s, false, false).unwrap();
        let fmt_xs = self.gfx.font(0, 10.2 * s, false, false).unwrap();
        let fmt_in = self.gfx.font(0, 12.0 * s, false, false).unwrap();
        let ctx_owned = self.gfx.d2d_ctx.clone();
        let ctx = &ctx_owned;

        let cols = 6usize;
        let gap = 7.0 * s;
        let pw = (w - gap * (cols as f32 - 1.0)) / cols as f32;
        for (i, p) in AI_PRESETS.iter().enumerate() {
            let row = i / cols;
            let col = i % cols;
            let pr = RectF::new(x + col as f32 * (pw + gap), y + row as f32 * 34.0 * s, pw, 28.0 * s);
            let sel = self.config.ai_provider.eq_ignore_ascii_case(p.id);
            let lbl = if !p.requires_key { format!("{}*", p.short_name) } else { p.short_name.to_owned() };
            draw_pill_button(ctx, &self.gfx.dwrite, &fmt_xs, pr, &lbl, sel, pr.contains(mouse.0, mouse.1), &self.theme, ga);
            self.hits.push(HitItem { rect: pr, action: HitAction::SelectAiPreset(p.id), hand: true });
        }
        y += 80.0 * s;

        let preset = find_preset(&self.config.ai_provider);
        draw_text(ctx, &self.gfx.dwrite, &fmt_sm, preset.note_for(en), (x, y + 8.0 * s), w - 236.0 * s, 18.0 * s, fade(self.theme.ink2, ga));
        let btn_t = RectF::new(x + w - 222.0 * s, y, 102.0 * s, 32.0 * s);
        let btn_s = RectF::new(x + w - 112.0 * s, y, 112.0 * s, 32.0 * s);
        self.paint_liquid_button(
            301,
            btn_t,
            if matches!(self.ai_test_status, TestStatus::Testing) {
                tr(en, "测试中...", "Testing...")
            } else {
                tr(en, "测试连接", "Test API")
            },
            false,
            HitAction::TestAi,
            s,
            ga,
            dt,
            mouse,
        );
        self.paint_liquid_button(
            302,
            btn_s,
            tr(en, "保存并生效", "Save & Apply"),
            true,
            HitAction::SaveAi,
            s,
            ga,
            dt,
            mouse,
        );
        y += 46.0 * s;

        let field_specs = [
            (0usize, tr(en, "Endpoint 接口地址", "Endpoint URL"), RectF::new(x, y + 18.0 * s, w, 34.0 * s)),
            (1usize, tr(en, "Model 模型名称", "Model Name"), RectF::new(x, y + 78.0 * s, w, 34.0 * s)),
            (2usize, tr(en, "API Key（DPAPI 本机加密 · 不回显明文）", "API Key (DPAPI encrypted · never echoed)"), RectF::new(x, y + 138.0 * s, w - 102.0 * s, 34.0 * s)),
        ];
        for (idx, lbl, r) in field_specs {
            draw_text(ctx, &self.gfx.dwrite, &fmt_xs, lbl, (r.x, r.y - 17.0 * s), 380.0 * s, 16.0 * s, fade(self.theme.ink2, ga));
            let focused = self.active_field == Some(idx);
            fill_round_rect(ctx, r, 9.0 * s, fade(self.theme.input_bg, ga));
            stroke_round_rect(
                ctx,
                r,
                9.0 * s,
                fade(if focused { self.theme.accent_rim } else { self.theme.glass_line }, ga),
                if focused { 1.3 } else { 1.0 },
            );
            let f = &self.fields[idx];
            let shown = f.display_text();
            let tx = r.x + 11.0 * s;
            let ty = r.y + 8.0 * s;
            let tw = r.w - 22.0 * s;
            if shown.is_empty() {
                let ph = if idx == 2 && en {
                    "Ctrl+V to paste API Key (blank keeps saved)"
                } else {
                    f.placeholder
                };
                draw_text(ctx, &self.gfx.dwrite, &fmt_in, ph, (tx, ty), tw, 20.0 * s, fade(self.theme.ink3, ga));
            } else {
                if focused && f.select_all {
                    let (mw, _) = self.gfx.measure_text(&fmt_in, &shown);
                    fill_round_rect(
                        ctx,
                        RectF::new(tx - 2.0, ty - 1.0, mw.min(tw) + 4.0, 18.0 * s),
                        4.0 * s,
                        fade(self.theme.accent_soft, ga),
                    );
                }
                draw_text(ctx, &self.gfx.dwrite, &fmt_in, &shown, (tx, ty), tw, 20.0 * s, fade(self.theme.ink, ga));
            }
            if focused {
                let prefix: String = shown.chars().take(f.caret).collect();
                let (pw, _) = self.gfx.measure_text(&fmt_in, &prefix);
                let cx = tx + pw.min(tw);
                fill_round_rect(ctx, RectF::new(cx, r.y + 8.0 * s, 1.5, 18.0 * s), 0.75, fade(self.theme.accent, ga));
            }
            self.hits.push(HitItem { rect: r, action: HitAction::FocusField(idx), hand: false });
        }
        let clr = RectF::new(x + w - 92.0 * s, y + 138.0 * s, 92.0 * s, 34.0 * s);
        self.paint_liquid_button(
            303,
            clr,
            tr(en, "清除 Key", "Clear Key"),
            false,
            HitAction::ClearApiKey,
            s,
            ga,
            dt,
            mouse,
        );
        y += 182.0 * s;

        let res_r = RectF::new(x, y, w, 32.0 * s);
        match &self.ai_test_status {
            TestStatus::Ok(msg) => {
                fill_round_rect(ctx, res_r, 9.0 * s, fade(self.theme.success_bg, ga));
                stroke_round_rect(ctx, res_r, 9.0 * s, fade(self.theme.success, ga), 1.0);
                draw_text(ctx, &self.gfx.dwrite, &fmt_xs, &format!("✓  {msg}"), (res_r.x + 12.0 * s, res_r.y + 9.0 * s), res_r.w - 24.0 * s, 16.0 * s, fade(self.theme.success, ga));
            }
            TestStatus::Err(msg) => {
                fill_round_rect(ctx, res_r, 9.0 * s, fade(self.theme.danger_bg, ga));
                stroke_round_rect(ctx, res_r, 9.0 * s, fade(self.theme.danger, ga), 1.0);
                draw_text(ctx, &self.gfx.dwrite, &fmt_xs, &format!("✕  {msg}"), (res_r.x + 12.0 * s, res_r.y + 9.0 * s), res_r.w - 24.0 * s, 16.0 * s, fade(self.theme.danger, ga));
            }
            TestStatus::Testing => {
                fill_round_rect(ctx, res_r, 9.0 * s, fade(self.theme.chip_bg, ga));
                stroke_round_rect(ctx, res_r, 9.0 * s, fade(self.theme.gold, ga), 1.0);
                draw_text(ctx, &self.gfx.dwrite, &fmt_xs, tr(en, "正在发送连通性测试请求...", "Sending connectivity test request..."), (res_r.x + 12.0 * s, res_r.y + 9.0 * s), res_r.w - 24.0 * s, 16.0 * s, fade(self.theme.gold, ga));
            }
            TestStatus::Idle => {
                fill_round_rect(ctx, res_r, 9.0 * s, fade(self.theme.chip_bg, ga));
                let tip = if !preset.requires_key {
                    tr(en, "本地 Ollama 免 Key · 打字按 Tab 翻译，Shift+Tab 续写", "Local Ollama needs no key · Tab translate, Shift+Tab continue")
                } else if self.config.has_api_key() {
                    tr(en, "✓ API Key 已加密存储（留空保存保留原密钥）· Tab 翻译 · Shift+Tab 续写", "✓ API Key encrypted (blank preserves) · Tab translate · Shift+Tab continue")
                } else {
                    tr(en, "点击 API Key 框后 Ctrl+V 粘贴 · Tab 翻译 · Shift+Tab 续写", "Click API Key & Ctrl+V · Tab translate · Shift+Tab continue")
                };
                draw_text(ctx, &self.gfx.dwrite, &fmt_xs, tip, (res_r.x + 12.0 * s, res_r.y + 9.0 * s), res_r.w - 24.0 * s, 16.0 * s, fade(if !preset.requires_key || self.config.has_api_key() { self.theme.success } else { self.theme.ink3 }, ga));
            }
        }
        y += 44.0 * s;

        let langs = [("en", "English"), ("ja", "日本語"), ("ko", "한국어"), ("zh", "中文"), ("fr", "Français"), ("de", "Deutsch")];
        let lw = (w - 5.0 * 6.0 * s) / 6.0;
        for (i, (code, lbl)) in langs.into_iter().enumerate() {
            let lr = RectF::new(x + i as f32 * (lw + 6.0 * s), y, lw, 26.0 * s);
            draw_pill_button(ctx, &self.gfx.dwrite, &fmt_xs, lr, lbl, self.config.translate_target_lang.eq_ignore_ascii_case(code), lr.contains(mouse.0, mouse.1), &self.theme, ga);
            self.hits.push(HitItem { rect: lr, action: HitAction::SelectTargetLang(code), hand: true });
        }
        y += 38.0 * s;

        for (i, (ms, lbl)) in [
            (0u32, tr(en, "仅手动 Tab", "Manual Tab")),
            (400, tr(en, "停顿 0.4s", "Pause 0.4s")),
            (800, tr(en, "停顿 0.8s", "Pause 0.8s")),
        ]
        .into_iter()
        .enumerate()
        {
            let pr = RectF::new(x + i as f32 * 102.0 * s, y, 94.0 * s, 26.0 * s);
            draw_pill_button(ctx, &self.gfx.dwrite, &fmt_xs, pr, lbl, self.config.aux_auto_debounce_ms == ms, pr.contains(mouse.0, mouse.1), &self.theme, ga);
            self.hits.push(HitItem { rect: pr, action: HitAction::SetDebounce(ms), hand: true });
        }
        y += 34.0 * s;

        let t_lbl = format!("{} s", self.config.ai_timeout_ms / 1000);
        self.draw_slider_row(x, y, w, 46.0 * s, 0, tr(en, "请求超时", "Request Timeout"), tr(en, "AI 请求超时上限", "Maximum AI HTTP timeout"), SliderKey::AiTimeoutSec, 2.0, 15.0, 1.0, &t_lbl, s, ga, dt, now, mouse);
        y += 46.0 * s;
        self.draw_toggle_row(x, y, w, 46.0 * s, 1, tr(en, "Shift+Tab 智能续写", "Shift+Tab Continuation"), tr(en, "候选栏按 Shift+Tab 续写后文", "Continue sentence with Shift+Tab"), ToggleKey::AiContinuation, s, ga, dt, now, mouse);
        y += 46.0 * s;
        self.draw_toggle_row(x, y, w, 46.0 * s, 2, tr(en, "翻译结果本地缓存", "Local Translation Cache"), tr(en, "重复词秒回结果，减少额度消耗", "Instant replay for repeated queries"), ToggleKey::AiCache, s, ga, dt, now, mouse);
    }

    // ------------------------------------------------------------------ 6 快捷键 / Shortcuts
    fn paint_keys(&mut self, x: f32, mut y: f32, w: f32, s: f32, ga: f32, dt: f32, now: f64, mouse: (f32, f32)) {
        let en = self.prefs.ui_lang.is_en();
        let Some(fmt_mono) = self.gfx.font(2, 11.2 * s, false, false) else { return; };
        let rows: [(&str, &str, &[&str]); 9] = [
            (tr(en, "中英切换", "Toggle Zh / En"), tr(en, "打字时快速切换中文 / 英文模式", "Quickly switch Chinese / English while typing"), &["Shift"]),
            (tr(en, "符号与花体面板", "Symbols & Fancy Fonts"), tr(en, "输入 /bd 标点 · /fh 符号 · /jt 箭头 · /f+词 花体", "Type /bd punct · /fh sym · /jt arrows · /f<word> fonts"), &["/"]),
            (tr(en, "中英标点切换", "Toggle Punctuation"), tr(en, "快速切换全角中文标点与半角英文标点", "Toggle full-width Chinese and half-width ASCII punctuation"), &["Ctrl", "."]),
            (tr(en, "候选翻译", "Translate Candidate"), tr(en, "翻译当前选中候选词，再按上屏", "Translate active candidate; press again to commit"), &["Tab"]),
            (tr(en, "智能续写", "Smart Continuation"), tr(en, "依据上下文预测后续句子", "Predict follow-up text from context"), &["Shift", "Tab"]),
            (tr(en, "切换分组", "Cycle Tabs"), tr(en, "在控制中心顶部分组之间循环", "Cycle between control center tabs"), &["Tab"]),
            (tr(en, "切换皮肤", "Cycle Skin"), tr(en, "循环切换三款主题（带扩散波纹）", "Switch across 3 crystal skins with iris wave"), &["Ctrl", "Shift", "T"]),
            (tr(en, "重置外观", "Reset Appearance"), tr(en, "恢复默认玻璃参数与布局", "Restore default glass parameters & layout"), &["Ctrl", "Shift", "R"]),
            (tr(en, "关闭面板", "Close Panel"), tr(en, "退出控制中心（内存归零）", "Close control center (0 MB steady RAM)"), &["Esc"]),
        ];
        let row_h = 54.0 * s;
        for (i, (name, desc, keys)) in rows.iter().enumerate() {
            let (r, ra) = self.draw_row_shell(x, y, w, row_h, i, name, desc, s, ga, dt, now, mouse);
            let mut rx = x + w;
            let cy = r.y + row_h * 0.5;
            for lbl in keys.iter().rev() {
                let (kw, kh) = kbd_size(&self.gfx.dwrite, &fmt_mono, s, lbl);
                let kr = RectF::new(rx - kw, cy - kh * 0.5, kw, kh);
                draw_kbd(&self.gfx.d2d_ctx, &self.gfx.dwrite, &fmt_mono, kr, s, &self.theme, lbl, ga * ra);
                rx -= kw + 5.0 * s;
            }
            y += row_h;
        }
    }

    fn draw_footer(&mut self, p_rect: RectF, pad_x: f32, foot_h: f32, radius: f32, s: f32, ga: f32) {
        let en = self.prefs.ui_lang.is_en();
        let top = p_rect.y + p_rect.h - foot_h;
        let Some(fmt_xs) = self.gfx.font(0, 10.6 * s, false, false) else { return; };
        let ctx = &self.gfx.d2d_ctx;
        unsafe {
            ctx.PushAxisAlignedClip(
                &D2D_RECT_F {
                    left: p_rect.x,
                    top,
                    right: p_rect.x + p_rect.w,
                    bottom: p_rect.y + p_rect.h,
                },
                windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );
        }
        fill_round_rect(ctx, p_rect, radius, fade(self.theme.foot_bg, ga));
        unsafe {
            ctx.PopAxisAlignedClip();
            if let Ok(hbr) = ctx.CreateSolidColorBrush(&fade(self.theme.hair, ga), None) {
                ctx.DrawLine(
                    D2D_POINT_2F { x: p_rect.x, y: top },
                    D2D_POINT_2F { x: p_rect.x + p_rect.w, y: top },
                    &hbr,
                    1.0,
                    None,
                );
            }
        }
        let right_txt = match &self.stats {
            Some(st) => format!(
                "{} · {:.1} MB · {} us",
                tr(en, "守护在线", "Online"),
                st.working_set_kb as f64 / 1024.0,
                st.avg_key_latency_us,
            ),
            None => tr(en, "守护离线", "Offline").to_owned(),
        };
        let (rw, _) = self.gfx.measure_text(&fmt_xs, &right_txt);
        if !self.status_text.is_empty() {
            let is_err = self.status_text.contains("失败")
                || self.status_text.contains("错误")
                || self.status_text.contains("无效")
                || self.status_text.contains("找不到")
                || self.status_text.contains("无法")
                || self.status_text.contains("须在");
            let status_col = if is_err { self.theme.danger } else { self.theme.ink2 };
            let max_lw = (p_rect.w - pad_x * 2.0 - rw - 24.0 * s).max(40.0);
            draw_text(
                ctx,
                &self.gfx.dwrite,
                &fmt_xs,
                &self.status_text,
                (p_rect.x + pad_x, top + (foot_h - 14.0 * s) * 0.5),
                max_lw,
                18.0 * s,
                fade(status_col, ga),
            );
        }
        draw_text(
            ctx,
            &self.gfx.dwrite,
            &fmt_xs,
            &right_txt,
            (p_rect.x + p_rect.w - pad_x - rw, top + (foot_h - 14.0 * s) * 0.5),
            rw + 10.0,
            18.0 * s,
            fade(self.theme.ink3, ga),
        );
    }

    fn save_placement(&self) {
        if !self.prefs.remember_pos {
            return;
        }
        let mut rc = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut rc) }.is_err() {
            return;
        }
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;
        if w < 200 || h < 200 {
            return;
        }
        let txt = format!("x={}\ny={}\nw={}\nh={}\nvalid=1\n", rc.left, rc.top, w, h);
        let _ = atomic_write(&self.data_dir.join(WINDOW_PLACE_FILE), txt.as_bytes());
    }
}

fn load_placement(data_dir: &Path) -> Option<(i32, i32, i32, i32)> {
    let raw = std::fs::read_to_string(data_dir.join(WINDOW_PLACE_FILE)).ok()?;
    let (mut x, mut y, mut w, mut h, mut valid) = (0i32, 0i32, 0i32, 0i32, false);
    for line in raw.lines() {
        let Some((k, v)) = line.split_once('=') else { continue; };
        match k.trim() {
            "x" => x = v.trim().parse().ok()?,
            "y" => y = v.trim().parse().ok()?,
            "w" => w = v.trim().parse().ok()?,
            "h" => h = v.trim().parse().ok()?,
            "valid" => valid = v.trim() == "1",
            _ => {}
        }
    }
    if !valid || w < 400 || h < 300 {
        return None;
    }
    let rc = RECT { left: x, top: y, right: x + w, bottom: y + h };
    let mon = unsafe { MonitorFromRect(&rc, MONITOR_DEFAULTTONULL) };
    if mon.is_invalid() {
        return None;
    }
    Some((x, y, w, h))
}

fn scheme_display_name(s: PinyinScheme) -> &'static str {
    match s {
        PinyinScheme::FullPinyin => "全拼",
        PinyinScheme::Xiaohe => "小鹤双拼",
        PinyinScheme::Ziranma => "自然码双拼",
        PinyinScheme::Microsoft => "微软双拼",
        PinyinScheme::Wubi86 => "五笔 86",
        PinyinScheme::JapaneseRomaji => "日语罗马音",
        PinyinScheme::Korean2Set => "韩语 (두벌식)",
    }
}

fn scheme_short_name_for(s: PinyinScheme, en: bool) -> &'static str {
    match (s, en) {
        (PinyinScheme::FullPinyin, false) => "全拼",
        (PinyinScheme::Xiaohe, false) => "小鹤",
        (PinyinScheme::Ziranma, false) => "自然码",
        (PinyinScheme::Microsoft, false) => "微软",
        (PinyinScheme::Wubi86, false) => "五笔",
        (PinyinScheme::JapaneseRomaji, false) => "日语",
        (PinyinScheme::Korean2Set, false) => "韩语",
        (PinyinScheme::FullPinyin, true) => "Pinyin",
        (PinyinScheme::Xiaohe, true) => "Xiaohe",
        (PinyinScheme::Ziranma, true) => "Ziranma",
        (PinyinScheme::Microsoft, true) => "MS SP",
        (PinyinScheme::Wubi86, true) => "Wubi 86",
        (PinyinScheme::JapaneseRomaji, true) => "Japanese",
        (PinyinScheme::Korean2Set, true) => "Korean",
    }
}

fn local_clock_hms() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    // Use Win32 local time so DST / timezone matches the taskbar clock exactly.
    #[repr(C)]
    #[derive(Default)]
    struct SystemTimeW {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    extern "system" {
        fn GetLocalTime(lp: *mut SystemTimeW);
    }
    let _ = secs;
    let mut st = SystemTimeW::default();
    unsafe {
        GetLocalTime(&mut st);
    }
    format!("{:02}:{:02}:{:02}", st.hour, st.minute, st.second)
}

fn clipboard_get_text(hwnd: HWND) -> Option<String> {
    unsafe {
        if OpenClipboard(hwnd).is_err() {
            return None;
        }
        let res = (|| -> Option<String> {
            let h = GetClipboardData(CF_UNICODETEXT_ID).ok()?;
            let ptr = GlobalLock(HGLOBAL(h.0)) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while *ptr.add(len) != 0 && len < 4096 {
                len += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(HGLOBAL(h.0));
            Some(s)
        })();
        let _ = CloseClipboard();
        res
    }
}

fn clipboard_set_text(hwnd: HWND, text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        if OpenClipboard(hwnd).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) {
            let ptr = GlobalLock(hmem) as *mut u16;
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                let _ = GlobalUnlock(hmem);
                let _ = SetClipboardData(CF_UNICODETEXT_ID, HANDLE(hmem.0));
            }
        }
        let _ = CloseClipboard();
    }
}

fn measure_active_dict_mb(data_dir: &Path) -> f64 {
    let ptr = data_dir.join("active_dict.txt");
    let target = std::fs::read_to_string(&ptr)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && !s.contains('/') && !s.contains('\\'))
        .map(|name| data_dir.join(name))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| data_dir.join("active.ddict"));
    std::fs::metadata(target)
        .map(|m| m.len() as f64 / (1024.0 * 1024.0))
        .unwrap_or(0.0)
}

fn run_sync_worker(
    data_dir: &Path,
    explicit_data_dir: bool,
    pipe_name: &str,
    local_only: bool,
) -> Result<String, String> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let sync_exe = exe_dir.join("daimon-sync.exe");
    if !sync_exe.is_file() {
        return Err(format!("找不到 {}", sync_exe.display()));
    }
    let flag = if local_only { "--local-only" } else { "--force-online" };
    let mut cmd = format!("\"{}\" {flag}", sync_exe.display());
    if explicit_data_dir {
        cmd.push_str(&format!(" --data-dir \"{}\"", data_dir.display()));
    }
    if !pipe_name.trim().is_empty() {
        cmd.push_str(&format!(" --pipe-name \"{}\"", pipe_name.trim()));
    }
    let app_w: Vec<u16> = sync_exe
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut cmd_w: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
    let si = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut pi = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessW(
            PCWSTR(app_w.as_ptr()),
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
        Some(st) => Ok(format!(
            "同步完成 · 词条 {} · 当前常驻 {:.1} MB",
            st.dict_entries,
            st.working_set_kb as f64 / 1024.0
        )),
        None => Ok("同步完成（守护启动后自动映射最新词库）".to_owned()),
    }
}

fn run_update_check_worker(data_dir: &Path) -> (String, String, String, String) {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let sync_exe = exe_dir.join("daimon-sync.exe");
    if !sync_exe.is_file() {
        return (
            "unreachable".to_owned(),
            String::new(),
            String::new(),
            format!("missing {}", sync_exe.display()),
        );
    }
    let cmd = format!(
        "\"{}\" --check-update --data-dir \"{}\"",
        sync_exe.display(),
        data_dir.display()
    );
    let app_w: Vec<u16> = sync_exe
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut cmd_w: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
    let si = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut pi = PROCESS_INFORMATION::default();
    let spawned = unsafe {
        CreateProcessW(
            PCWSTR(app_w.as_ptr()),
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
        .is_ok()
    };
    if !spawned {
        return (
            "unreachable".to_owned(),
            String::new(),
            String::new(),
            "failed to launch daimon-sync.exe".to_owned(),
        );
    }
    unsafe {
        let _ = WaitForSingleObject(pi.hProcess, 20_000);
        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
    }
    let result_path = data_dir.join("update_check_result.ini");
    let raw = std::fs::read_to_string(&result_path).unwrap_or_default();
    let mut status = "unreachable".to_owned();
    let mut version = String::new();
    let mut source = String::new();
    let mut error = String::new();
    for line in raw.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let v = v.trim();
        match k.trim() {
            "status" => status = v.to_owned(),
            "version" => version = v.to_owned(),
            "source" => source = v.to_owned(),
            "error" => error = v.to_owned(),
            _ => {}
        }
    }
    (status, version, source, error)
}

fn default_preset_sources() -> Vec<DictSourceEntry> {
    vec![
        DictSourceEntry {
            name: "rime_ice_8105".to_owned(),
            url: "https://cdn.jsdelivr.net/gh/iDvel/rime-ice@main/cn_dicts/8105.dict.yaml".to_owned(),
            fallback_url: Some("https://raw.githubusercontent.com/iDvel/rime-ice/main/cn_dicts/8105.dict.yaml".to_owned()),
            enabled: true,
        },
        DictSourceEntry {
            name: "rime_ice_base".to_owned(),
            url: "https://cdn.jsdelivr.net/gh/iDvel/rime-ice@main/cn_dicts/base.dict.yaml".to_owned(),
            fallback_url: Some("https://raw.githubusercontent.com/iDvel/rime-ice/main/cn_dicts/base.dict.yaml".to_owned()),
            enabled: true,
        },
        DictSourceEntry {
            name: "rime_ice_ext".to_owned(),
            url: "https://cdn.jsdelivr.net/gh/iDvel/rime-ice@main/cn_dicts/ext.dict.yaml".to_owned(),
            fallback_url: Some("https://raw.githubusercontent.com/iDvel/rime-ice/main/cn_dicts/ext.dict.yaml".to_owned()),
            enabled: true,
        },
        DictSourceEntry {
            name: "rime_ice_others".to_owned(),
            url: "https://cdn.jsdelivr.net/gh/iDvel/rime-ice@main/cn_dicts/others.dict.yaml".to_owned(),
            fallback_url: Some("https://raw.githubusercontent.com/iDvel/rime-ice/main/cn_dicts/others.dict.yaml".to_owned()),
            enabled: true,
        },
        DictSourceEntry {
            name: "rime_ice_tencent".to_owned(),
            url: "https://raw.githubusercontent.com/iDvel/rime-ice/main/cn_dicts/tencent.dict.yaml".to_owned(),
            fallback_url: Some("https://cdn.jsdelivr.net/gh/iDvel/rime-ice@main/cn_dicts/tencent.dict.yaml".to_owned()),
            enabled: false,
        },
        DictSourceEntry {
            name: "rime_ice_41448".to_owned(),
            url: "https://cdn.jsdelivr.net/gh/iDvel/rime-ice@main/cn_dicts/41448.dict.yaml".to_owned(),
            fallback_url: Some("https://raw.githubusercontent.com/iDvel/rime-ice/main/cn_dicts/41448.dict.yaml".to_owned()),
            enabled: false,
        },
    ]
}

fn dict_source_meta_for(name: &str, en: bool) -> (&'static str, &'static str) {
    match (name, en) {
        ("rime_ice_8105", false) => ("8105 常用字表", "通用规范常用汉字全字表（约 8,100+ 字）"),
        ("rime_ice_base", false) => ("base 核心词库", "高频现代汉语基础词库（约 54 万词条）"),
        ("rime_ice_ext", false) => ("ext 热门扩展词库", "流行词汇与专业扩展词库（约 34 万词条）"),
        ("rime_ice_others", false) => ("others 杂项容错词库", "网络口语、高频俗语与读音容错补充"),
        ("rime_ice_tencent", false) => ("tencent 腾讯大词库", "超大词向量词库（可选，自动注音合并）"),
        ("rime_ice_41448", false) => ("41448 全字表", "生僻字与繁体扩展字表（按需启用）"),
        (_, false) => ("自定义远程词源", "sync_sources.toml 配置的 HTTPS 词库源"),
        ("rime_ice_8105", true) => ("8105 Core Characters", "Standard simplified Hanzi set (~8,100 chars)"),
        ("rime_ice_base", true) => ("base Core Lexicon", "High-frequency modern Chinese base (~540K entries)"),
        ("rime_ice_ext", true) => ("ext Extended Lexicon", "Popular & domain vocabulary (~340K entries)"),
        ("rime_ice_others", true) => ("others Slang & Variants", "Colloquial phrases & pronunciation aliases"),
        ("rime_ice_tencent", true) => ("tencent Mega Dict", "Optional large wordlist (auto-annotated)"),
        ("rime_ice_41448", true) => ("41448 Full Hanzi Set", "Rare & traditional characters (opt-in)"),
        (_, true) => ("Custom Remote Source", "HTTPS source configured in sync_sources.toml"),
    }
}

fn load_dict_sources(data_dir: &Path) -> Vec<DictSourceEntry> {
    let path = data_dir.join("sync_sources.toml");
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return default_preset_sources();
    };
    let mut list: Vec<DictSourceEntry> = Vec::new();
    let mut cur: Option<DictSourceEntry> = None;
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if t == "[[sources]]" || t == "[[source]]" {
            if let Some(c) = cur.take() {
                if !c.url.is_empty() {
                    list.push(c);
                }
            }
            cur = Some(DictSourceEntry {
                name: String::new(),
                url: String::new(),
                fallback_url: None,
                enabled: true,
            });
            continue;
        }
        let Some((k, v)) = t.split_once('=') else { continue; };
        let val = v.trim().trim_matches('"').trim_matches('\'');
        if let Some(ref mut c) = cur {
            match k.trim() {
                "name" => c.name = val.to_owned(),
                "url" => c.url = val.to_owned(),
                "fallback_url" => c.fallback_url = if val.is_empty() { None } else { Some(val.to_owned()) },
                "enabled" => c.enabled = matches!(val.to_ascii_lowercase().as_str(), "true" | "1"),
                _ => {}
            }
        }
    }
    if let Some(c) = cur {
        if !c.url.is_empty() {
            list.push(c);
        }
    }
    if list.is_empty() {
        return default_preset_sources();
    }
    let is_legacy = !list.iter().any(|s| s.name == "rime_ice_others");
    if is_legacy {
        if let Some(ext) = list.iter_mut().find(|s| s.name == "rime_ice_ext") {
            ext.enabled = true;
        }
    }
    for def in default_preset_sources() {
        if !list.iter().any(|s| s.name == def.name) {
            list.push(def);
        }
    }
    list
}

fn save_dict_sources(data_dir: &Path, list: &[DictSourceEntry]) {
    let mut out = String::from(
        "# Daimon IME open-source dictionary sync sources (runtime fetch only)\n\
         # Primary: jsDelivr CDN (China-friendly) | Fallback: GitHub Raw\n",
    );
    for src in list {
        out.push_str("\n[[sources]]\n");
        out.push_str(&format!("name = \"{}\"\n", src.name.replace('"', "")));
        out.push_str(&format!("url = \"{}\"\n", src.url.replace('"', "")));
        if let Some(ref fb) = src.fallback_url {
            out.push_str(&format!("fallback_url = \"{}\"\n", fb.replace('"', "")));
        }
        out.push_str(&format!("enabled = {}\n", src.enabled));
    }
    let _ = atomic_write(&data_dir.join("sync_sources.toml"), out.as_bytes());
}

fn scan_custom_dicts(data_dir: &Path) -> Vec<(String, u64)> {
    let dir = data_dir.join("custom_dicts");
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<(String, u64)> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_file() {
                return None;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let low = name.to_ascii_lowercase();
            if low.ends_with(".txt") || low.ends_with(".dict.yaml") || low.ends_with(".yaml") || low.ends_with(".csv") || low.ends_with(".scel") {
                let len = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                Some((name, len))
            } else {
                None
            }
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[repr(C)]
struct OpenFileNameW {
    l_struct_size: u32,
    hwnd_owner: HWND,
    h_instance: isize,
    lpstr_filter: *const u16,
    lpstr_custom_filter: *mut u16,
    n_max_cust_filter: u32,
    n_filter_index: u32,
    lpstr_file: *mut u16,
    n_max_file: u32,
    lpstr_file_title: *mut u16,
    n_max_file_title: u32,
    lpstr_initial_dir: *const u16,
    lpstr_title: *const u16,
    flags: u32,
    n_file_offset: u16,
    n_file_extension: u16,
    lpstr_def_ext: *const u16,
    l_cust_data: isize,
    lpfn_hook: isize,
    lp_template_name: *const u16,
    pv_reserved: *mut c_void,
    dw_reserved: u32,
    flags_ex: u32,
}

#[link(name = "comdlg32")]
extern "system" {
    fn GetOpenFileNameW(lpofn: *mut OpenFileNameW) -> i32;
}

fn open_dict_file_dialog(hwnd: HWND) -> Option<PathBuf> {
    let filter: Vec<u16> = "词库文件 (*.txt;*.yaml;*.csv;*.scel)\0*.txt;*.yaml;*.csv;*.scel\0所有文件 (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = "导入自定义词库".encode_utf16().chain(std::iter::once(0)).collect();
    let mut buf = vec![0u16; 1024];
    let mut ofn = OpenFileNameW {
        l_struct_size: size_of::<OpenFileNameW>() as u32,
        hwnd_owner: hwnd,
        h_instance: 0,
        lpstr_filter: filter.as_ptr(),
        lpstr_custom_filter: std::ptr::null_mut(),
        n_max_cust_filter: 0,
        n_filter_index: 1,
        lpstr_file: buf.as_mut_ptr(),
        n_max_file: buf.len() as u32,
        lpstr_file_title: std::ptr::null_mut(),
        n_max_file_title: 0,
        lpstr_initial_dir: std::ptr::null(),
        lpstr_title: title.as_ptr(),
        flags: 0x0008_0000 | 0x0000_1000 | 0x0000_0800 | 0x0000_0008, // EXPLORER | FILEMUSTEXIST | PATHMUSTEXIST | NOCHANGEDIR
        n_file_offset: 0,
        n_file_extension: 0,
        lpstr_def_ext: std::ptr::null(),
        l_cust_data: 0,
        lpfn_hook: 0,
        lp_template_name: std::ptr::null(),
        pv_reserved: std::ptr::null_mut(),
        dw_reserved: 0,
        flags_ex: 0,
    };
    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok == 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    if len == 0 {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
}

fn load_embedded_app_icon(small: bool) -> HICON {
    unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else {
            return HICON::default();
        };
        let dpi = windows::Win32::UI::HiDpi::GetDpiForSystem().max(96);
        let metric = if small { SM_CXSMICON } else { SM_CXICON };
        let cx = GetSystemMetricsForDpi(metric, dpi).max(if small { 16 } else { 32 });
        match LoadImageW(
            hinst,
            PCWSTR(1 as *const u16),
            IMAGE_ICON,
            cx,
            cx,
            LR_DEFAULTCOLOR,
        ) {
            Ok(h) if !h.0.is_null() => HICON(h.0),
            _ => HICON::default(),
        }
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
        WM_NCCALCSIZE => LRESULT(0),
        WM_ERASEBKGND => LRESULT(1),
        WM_NCHITTEST => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PanelApp;
            if !ptr.is_null() {
                let mut pt = POINT {
                    x: (lparam.0 & 0xFFFF) as i16 as i32,
                    y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
                };
                let _ = ScreenToClient(hwnd, &mut pt);
                return (*ptr).hit_test_nc(pt);
            }
            LRESULT(HTCLIENT as isize)
        }
        WM_ENTERSIZEMOVE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PanelApp;
            if !ptr.is_null() {
                (*ptr).sizing = true;
            }
            LRESULT(0)
        }
        WM_EXITSIZEMOVE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PanelApp;
            if !ptr.is_null() {
                (*ptr).sizing = false;
            }
            LRESULT(0)
        }
        WM_SIZE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PanelApp;
            if !ptr.is_null() && (*ptr).sizing && wparam.0 != 1 {
                (*ptr).render_frame();
            }
            LRESULT(0)
        }
        WM_SYSCOMMAND => {
            if (wparam.0 & 0xFFF0) == SC_KEYMENU {
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DPICHANGED => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PanelApp;
            let new_dpi = (wparam.0 & 0xFFFF) as u32;
            if !ptr.is_null() && new_dpi >= 72 {
                (*ptr).dpi = new_dpi as f32 / 96.0;
                let r = lparam.0 as *const RECT;
                if !r.is_null() {
                    let rr = *r;
                    let _ = SetWindowPos(
                        hwnd,
                        HWND::default(),
                        rr.left,
                        rr.top,
                        rr.right - rr.left,
                        rr.bottom - rr.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PanelApp;
            if !ptr.is_null() {
                let x = (lparam.0 & 0xFFFF) as i16 as f32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                (*ptr).handle_mouse_move(x, y);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PanelApp;
            if !ptr.is_null() {
                let x = (lparam.0 & 0xFFFF) as i16 as f32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                (*ptr).handle_mouse_down(x, y);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PanelApp;
            if !ptr.is_null() {
                (*ptr).handle_mouse_up();
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PanelApp;
            if !ptr.is_null() {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
                (*ptr).handle_mouse_wheel(delta);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PanelApp;
            if !ptr.is_null() {
                (*ptr).handle_key_down(wparam.0 as u32);
            }
            LRESULT(0)
        }
        WM_CHAR => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PanelApp;
            if !ptr.is_null() {
                let st = &mut *ptr;
                if let Some(fi) = st.active_field {
                    let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                    if !ctrl {
                        if let Some(ch) = char::from_u32(wparam.0 as u32) {
                            if !ch.is_control() {
                                let mut buf = [0u8; 4];
                                st.fields[fi].insert_str(ch.encode_utf8(&mut buf));
                            }
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_APP_AI_TEST_DONE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PanelApp;
            if !ptr.is_null() {
                let st = &mut *ptr;
                if let Some((ok, _ms, message)) =
                    st.ai_test_result_shared.lock().ok().and_then(|mut g| g.take())
                {
                    st.ai_test_status = if ok {
                        TestStatus::Ok(message.clone())
                    } else {
                        TestStatus::Err(message.clone())
                    };
                    st.status_text = message;
                }
            }
            LRESULT(0)
        }
        WM_APP_SYNC_DONE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PanelApp;
            if !ptr.is_null() {
                let st = &mut *ptr;
                st.sync_running = false;
                if let Some(res) = st.sync_result_shared.lock().ok().and_then(|mut g| g.take()) {
                    st.status_text = match res {
                        Ok(msg) => msg,
                        Err(err) => format!("同步失败：{err}"),
                    };
                    st.refresh_stats();
                    st.dict_sources = load_dict_sources(&st.data_dir);
                    st.custom_dicts = scan_custom_dicts(&st.data_dir);
                }
            }
            LRESULT(0)
        }
        WM_APP_UPDATE_DONE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PanelApp;
            if !ptr.is_null() {
                let st = &mut *ptr;
                st.update_checking = false;
                let en = st.prefs.ui_lang.is_en();
                if let Some((status, version, source, err)) = st
                    .update_result_shared
                    .lock()
                    .ok()
                    .and_then(|mut g| g.take())
                {
                    match status.as_str() {
                        "update_available" => {
                            let msg = if en {
                                format!("New version {version} found via {source}")
                            } else {
                                format!("发现新版本 {version}（{source}）")
                            };
                            st.last_update_msg = msg.clone();
                            st.status_text = msg;
                            if let Some(notice) = UpdateNotice::load_pending(&st.data_dir) {
                                st.upgrade_modal.open_with(notice);
                            }
                        }
                        "up_to_date" => {
                            let msg = if en {
                                format!("Up to date on v{} (verified via {source})", env!("CARGO_PKG_VERSION"))
                            } else {
                                format!("已是最新版本 v{}（经 {source} 验证）", env!("CARGO_PKG_VERSION"))
                            };
                            st.last_update_msg = msg.clone();
                            st.status_text = msg;
                        }
                        "offline_blocked" => {
                            let msg = tr(
                                en,
                                "离线模式已开启，已跳过联网检查",
                                "Offline mode enabled; skipped network check",
                            )
                            .to_owned();
                            st.last_update_msg = msg.clone();
                            st.status_text = msg;
                        }
                        _ => {
                            let msg = if en {
                                format!("All update channels unreachable ({err})")
                            } else {
                                format!("所有更新源均不可达（请检查网络或切换镜像）：{err}")
                            };
                            st.last_update_msg = msg.clone();
                            st.status_text = msg;
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_SETTINGCHANGE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PanelApp;
            if !ptr.is_null() {
                let st = &mut *ptr;
                if st.config.follow_system_theme {
                    let target_id = resolve_effective_theme(&st.config.theme, true);
                    let target_skin = UiSkin::from_id(&target_id);
                    if target_skin != st.skin {
                        st.skin = target_skin;
                        st.theme = PanelTheme::for_skin(target_skin);
                        st.mark_bmp = None;
                        st.force_render = true;
                        st.render_frame();
                    }
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn is_os_light_theme() -> bool {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let mut val: u32 = 0;
    let mut size: u32 = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut val as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    status.is_ok() && val == 1
}

fn resolve_effective_theme(base_theme: &str, follow_system: bool) -> String {
    if !follow_system {
        return base_theme.to_owned();
    }
    if is_os_light_theme() {
        "ivory_gold".to_owned()
    } else if matches!(base_theme.trim(), "amethyst_night" | "lunar_frost") {
        "amethyst_night".to_owned()
    } else {
        "crimson_obsidian".to_owned()
    }
}

/// Runs the PanelUI-powered pure-Rust Daimon IME Control Center.
pub fn run_window(
    data_dir: PathBuf,
    explicit_data_dir: bool,
    pipe_name: String,
    preview_upgrade: bool,
) -> Result<(), String> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let hinstance =
        unsafe { GetModuleHandleW(None) }.map_err(|e| format!("GetModuleHandleW failed: {e}"))?;
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() };
    let icon_lg = load_embedded_app_icon(false);
    let icon_sm = load_embedded_app_icon(true);

    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance.into(),
        hIcon: icon_lg,
        hIconSm: icon_sm,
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

    let monitor = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let work = if unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() } {
        info.rcWork
    } else {
        let mut wa = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        unsafe {
            let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut wa as *mut _ as *mut c_void), Default::default());
        }
        wa
    };

    let prefs = PanelPrefs::load(&data_dir);
    let init_scale = unsafe {
        let d = windows::Win32::UI::HiDpi::GetDpiForSystem();
        if d == 0 { 1.0 } else { d as f32 / 96.0 }
    };
    let mut w = (DESIGN_WIDTH * init_scale).round() as i32;
    let mut h = (DESIGN_HEIGHT * init_scale).round() as i32;
    let mut x = work.left + ((work.right - work.left) - w) / 2;
    let mut y = work.top + ((work.bottom - work.top) - h) / 2;
    if prefs.remember_pos {
        if let Some((sx, sy, sw, sh)) = load_placement(&data_dir) {
            x = sx;
            y = sy;
            w = sw;
            h = sh;
        }
    }

    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_APPWINDOW.0 | WS_EX_NOREDIRECTIONBITMAP.0),
            WINDOW_CLASS,
            WINDOW_TITLE,
            WS_POPUP | WS_THICKFRAME | WS_CLIPCHILDREN | WS_MINIMIZEBOX,
            x,
            y,
            w,
            h,
            HWND::default(),
            None,
            hinstance,
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

    let nc_policy = DWMNCRP_DISABLED;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            &nc_policy as *const _ as *const c_void,
            size_of::<i32>() as u32,
        );
    }

    let dpi = unsafe {
        let d = GetDpiForWindow(hwnd);
        if d == 0 { 1.0 } else { d as f32 / 96.0 }
    };
    let mut rc = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut rc);
    }
    let gfx = PanelGfx::new(hwnd, (rc.right - rc.left).max(1) as u32, (rc.bottom - rc.top).max(1) as u32)?;
    let window_blur = WindowBlur::init(hwnd);

    let config = SettingsConfig::load_or_default(&data_dir);
    let effective_theme_id = resolve_effective_theme(&config.theme, config.follow_system_theme);
    let skin = UiSkin::from_id(&effective_theme_id);
    let theme = PanelTheme::for_skin(skin);
    let stats = fetch_daemon_stats(&pipe_name);
    let mem_history_seeded = stats.is_some();
    let initial_mb = stats.as_ref().map(|s| s.working_set_kb as f32 / 1024.0).unwrap_or(0.0);
    let snapshot_size_mb = measure_active_dict_mb(&data_dir);

    let fields = [
        D2dField::new(config.ai_endpoint.clone(), "https://api.deepseek.com/v1/chat/completions", false),
        D2dField::new(config.ai_model.clone(), "deepseek-chat", false),
        D2dField::new(String::new(), "Ctrl+V 粘贴 API Key（留空保留原密钥）", true),
    ];

    let now_inst = Instant::now();
    let blur_init = if prefs.blur_enabled { prefs.blur_radius } else { 0.0 };
    let dict_sources = load_dict_sources(&data_dir);
    let custom_dicts = scan_custom_dicts(&data_dir);
    let pending_notice = UpdateNotice::load_pending(&data_dir);
    let mut upgrade_modal = UpgradeModalState::new(
        pending_notice.clone().unwrap_or_else(UpdateNotice::reserved_preview),
    );
    if preview_upgrade || pending_notice.is_some() {
        upgrade_modal.open = true;
    }

    let mut app = Box::new(PanelApp {
        hwnd,
        gfx,
        window_blur,
        data_dir,
        explicit_data_dir,
        pipe_name,
        config,
        prefs: prefs.clone(),
        stats,
        snapshot_size_mb,
        vial_display_mb: initial_mb,
        vial_start: now_inst,
        mem_history: [initial_mb; 48],
        mem_history_seeded,
        last_stats_poll: now_inst,
        skin,
        theme,
        pending_skin: None,
        theme_origin: (w as f32 * 0.5, h as f32 * 0.5),
        theme_switch_req: false,
        dpi,
        scr_w: w as f32,
        scr_h: h as f32,
        start_instant: now_inst,
        last_frame: now_inst,
        section: 0,
        section_t: 0.0,
        displayed_scale: prefs.ui_scale,
        tab_spring: LiquidTabSpring::new(),
        motes: AmbientMoteField::new(),
        astrolabe: AstrolabeRig::new(),
        preview_showcase: PreviewShowcase::new(),
        section_parallax: SectionParallax::new(),
        prev_mouse: (-1000.0, -1000.0),
        mouse_vel: (0.0, 0.0),
        dev_confirm_open: false,
        dev_confirm_anim: 0.0,
        upgrade_modal,
        light_pos: (0.0, 0.0),
        light_alpha: 0.0,
        tilt: (0.0, 0.0),
        scroll: [0.0; SECTION_COUNT],
        scroll_target: [0.0; SECTION_COUNT],
        toggle_anims: [ToggleAnim::default(); 20],
        slider_anims: [SliderAnim::default(); 10],
        btn_anims: HashMap::new(),
        pressed_btn: None,
        row_hover: [0.0; 16],
        ripples: [Ripple::default(); 8],
        dict_sources,
        custom_dicts,
        mouse_pos: (-1000.0, -1000.0),
        mouse_valid: false,
        mouse_down: false,
        active_drag: None,
        scroll_drag: None,
        hover_slider: None,
        hover_toggle: None,
        hits: Vec::new(),
        shape: WindowShape::default(),
        last_applied_shape: None,
        force_render: true,
        header_bottom: 0.0,
        panel_visibility: 0.0,
        blur_tr: SliderTransition::new(blur_init),
        mark_bmp: None,
        fields,
        active_field: None,
        status_text: String::new(),
        sync_running: false,
        update_checking: false,
        last_update_msg: String::new(),
        ai_test_status: TestStatus::Idle,
        ai_test_result_shared: Arc::new(Mutex::new(None)),
        sync_result_shared: Arc::new(Mutex::new(None)),
        update_result_shared: Arc::new(Mutex::new(None)),
        prefs_dirty: false,
        config_dirty: false,
        last_reload_sent: now_inst,
        quit: false,
        swap_occluded: false,
        sizing: false,
        rendering: false,
    });
    app.sync_toggle_targets();

    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&mut *app as *mut PanelApp) as isize);
    }
    app.render_frame();
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }

    let mut msg = MSG::default();
    while !app.quit {
        let mut had_msg = false;
        unsafe {
            while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                had_msg = true;
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
                if msg.message == windows::Win32::UI::WindowsAndMessaging::WM_QUIT {
                    app.quit = true;
                }
            }
        }
        if app.quit {
            break;
        }
        if had_msg {
            app.force_render = true;
        }
        if unsafe { IsIconic(hwnd).as_bool() } {
            unsafe {
                let _ = MsgWaitForMultipleObjectsEx(None, u32::MAX, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
            continue;
        }
        if app.swap_occluded {
            let hr = unsafe { app.gfx.swap.Present(0, windows::Win32::Graphics::Dxgi::DXGI_PRESENT_TEST) };
            if hr == DXGI_STATUS_OCCLUDED {
                unsafe {
                    let _ = MsgWaitForMultipleObjectsEx(None, 50, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                }
                continue;
            }
            if hr.is_err() {
                break;
            }
            app.swap_occluded = false;
        }
        let now_s = app.now_secs();
        let active_anim = app.force_render
            || app.sync_running
            || app.update_checking
            || (app.section == 0 && !app.prefs.reduce_motion)
            || app.upgrade_modal.is_visible()
            || app.dev_confirm_open
            || app.dev_confirm_anim > 0.01
            || app.active_drag.is_some()
            || app.scroll_drag.is_some()
            || app.gfx.reveal.is_active()
            || (now_s - app.section_t) < 0.9
            || app.section_parallax.offset.x.abs() > 0.25
            || app.section_parallax.offset.v.abs() > 0.5
            || app.tab_spring.trail_alpha > 0.02
            || app.tab_spring.x.v.abs() > 0.5
            || app.ripples.iter().any(|r| r.used && (now_s - r.start) < 0.7)
            || app.tilt.0.abs() > 0.005
            || app.tilt.1.abs() > 0.005
            || app.light_alpha > 0.01
            || app.last_stats_poll.elapsed() >= Duration::from_secs(1)
            || (app.scroll[app.section] - app.scroll_target[app.section]).abs() > 0.25;
        if !active_anim {
            // Idle sleep keeps Control Center near 0% CPU until input or 1s stats tick.
            let wait_ms = 1000u32
                .saturating_sub(app.last_stats_poll.elapsed().as_millis().min(1000) as u32)
                .max(16);
            unsafe {
                let _ = MsgWaitForMultipleObjectsEx(None, wait_ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
            continue;
        }
        app.force_render = false;
        app.render_frame();
    }

    app.save_placement();
    if app.prefs_dirty {
        app.prefs.save(&app.data_dir);
    }
    if app.config_dirty {
        let _ = app.config.save(&app.data_dir);
        let _ = send_reload_config(&app.pipe_name);
    }

    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let _ = DestroyWindow(hwnd);
        if !icon_lg.0.is_null() {
            let _ = DestroyIcon(icon_lg);
        }
        if !icon_sm.0.is_null() {
            let _ = DestroyIcon(icon_sm);
        }
    }
    drop(app);
    Ok(())
}
