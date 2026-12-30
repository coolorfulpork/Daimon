// SPDX-License-Identifier: Apache-2.0
//! Native Win32 settings and performance dashboard window.
//!
//! Runs strictly on demand using standard Win32 controls (zero WebView2 /
//! Electron overhead) and exits the process completely when the window closes.

use crate::ipc_client::fetch_daemon_stats;
use crate::settings_store::{zeroize_string, zeroize_u16, SettingsConfig};
use daimon_engine::{GameProfileRegistry, PinyinScheme};
use daimon_ipc::protocol::{DaemonStats, InputMode};
use std::ffi::c_void;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, DeleteObject, UpdateWindow, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    COLOR_BTNFACE, DEFAULT_CHARSET, DEFAULT_PITCH, FF_DONTCARE, FW_NORMAL, FW_SEMIBOLD, HBRUSH,
    HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateProcessW, CREATE_NO_WINDOW, PROCESS_INFORMATION, STARTUPINFOW,
};
use windows::Win32::UI::Controls::{
    InitCommonControlsEx, ICC_STANDARD_CLASSES, ICC_WIN95_CLASSES, INITCOMMONCONTROLSEX,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, IsDialogMessageW, LoadCursorW,
    MessageBoxW, PostQuitMessage, RegisterClassExW, SendMessageW, SetWindowLongPtrW,
    SetWindowTextW, ShowWindow, TranslateMessage, BM_GETCHECK, BM_SETCHECK, BN_CLICKED,
    BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_GROUPBOX, BS_PUSHBUTTON, CBS_DROPDOWNLIST, CB_ADDSTRING,
    CB_GETCURSEL, CB_SETCURSEL, CREATESTRUCTW, CW_USEDEFAULT, ES_AUTOHSCROLL, ES_PASSWORD,
    ES_READONLY, GWLP_USERDATA, HMENU, IDCANCEL, IDC_ARROW, MB_ICONERROR, MB_OK, MSG, SW_SHOW,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_DESTROY, WM_NCCREATE,
    WM_SETFONT, WNDCLASSEXW, WS_CAPTION, WS_CHILD, WS_EX_CLIENTEDGE, WS_GROUP, WS_MINIMIZEBOX,
    WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

const WINDOW_CLASS: PCWSTR = w!("DaimonImeSettingsWindowV1");
const WINDOW_TITLE: PCWSTR = w!("Daimon IME 设置与性能仪表盘");

const BST_UNCHECKED_VAL: usize = 0;
const BST_CHECKED_VAL: usize = 1;

// Control IDs
const ID_CHK_OFFLINE_ONLY: isize = 101;
const ID_CMB_SCHEME: isize = 201;
const ID_CMB_DEFAULT_MODE: isize = 202;
const ID_CHK_FUZZY: isize = 203;
const ID_CHK_TYPO: isize = 204;
const ID_EDT_DATA_DIR: isize = 205;
const ID_BTN_SYNC_NOW: isize = 206;
const ID_CHK_GAME_SHIELD: isize = 301;
const ID_EDT_TARGET_LANG: isize = 401;
const ID_EDT_DEBOUNCE_MS: isize = 402;
const ID_EDT_AI_ENDPOINT: isize = 403;
const ID_EDT_AI_MODEL: isize = 404;
const ID_EDT_API_KEY: isize = 405;
const ID_BTN_CLEAR_KEY: isize = 406;
const ID_BTN_REFRESH: isize = 501;
const ID_BTN_SAVE: isize = 502;
const ID_BTN_CLOSE: isize = 503;

struct UiControls {
    lbl_daemon_status: HWND,
    lbl_memory_latency: HWND,
    lbl_dict_habits: HWND,
    chk_offline_only: HWND,

    cmb_scheme: HWND,
    cmb_default_mode: HWND,
    chk_fuzzy: HWND,
    chk_typo: HWND,
    edt_data_dir: HWND,

    chk_game_shield: HWND,
    lbl_game_rules: HWND,

    edt_target_lang: HWND,
    edt_debounce_ms: HWND,
    edt_ai_endpoint: HWND,
    edt_ai_model: HWND,
    edt_api_key: HWND,
    lbl_api_key_status: HWND,

    lbl_status_bar: HWND,
}

impl Default for UiControls {
    fn default() -> Self {
        Self {
            lbl_daemon_status: HWND::default(),
            lbl_memory_latency: HWND::default(),
            lbl_dict_habits: HWND::default(),
            chk_offline_only: HWND::default(),
            cmb_scheme: HWND::default(),
            cmb_default_mode: HWND::default(),
            chk_fuzzy: HWND::default(),
            chk_typo: HWND::default(),
            edt_data_dir: HWND::default(),
            chk_game_shield: HWND::default(),
            lbl_game_rules: HWND::default(),
            edt_target_lang: HWND::default(),
            edt_debounce_ms: HWND::default(),
            edt_ai_endpoint: HWND::default(),
            edt_ai_model: HWND::default(),
            edt_api_key: HWND::default(),
            lbl_api_key_status: HWND::default(),
            lbl_status_bar: HWND::default(),
        }
    }
}

struct WindowState {
    data_dir: PathBuf,
    explicit_data_dir: bool,
    pipe_name: String,
    config: SettingsConfig,
    local_game_profiles: usize,
    controls: UiControls,
    font_regular: HFONT,
    font_bold: HFONT,
}

impl WindowState {
    fn new(data_dir: PathBuf, explicit_data_dir: bool, pipe_name: String) -> Self {
        let config = SettingsConfig::load_or_default(&data_dir);
        let local_game_profiles = GameProfileRegistry::load_with_overrides(&data_dir).len();
        Self {
            data_dir,
            explicit_data_dir,
            pipe_name,
            config,
            local_game_profiles,
            controls: UiControls::default(),
            font_regular: HFONT::default(),
            font_bold: HFONT::default(),
        }
    }

    fn cleanup_gdi(&mut self) {
        unsafe {
            if !self.font_regular.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(self.font_regular.0));
                self.font_regular = HFONT::default();
            }
            if !self.font_bold.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(self.font_bold.0));
                self.font_bold = HFONT::default();
            }
        }
    }

    fn build_controls(&mut self, hwnd: HWND) {
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let dpi = if dpi == 0 { 96 } else { dpi };
        let sc = |v: i32| ((v as i64 * dpi as i64 + 48) / 96) as i32;

        self.font_regular = create_ui_font(sc(14), FW_NORMAL.0 as i32);
        self.font_bold = create_ui_font(sc(14), FW_SEMIBOLD.0 as i32);

        let margin = sc(14);
        let full_w = sc(572);
        let inner_x = margin + sc(12);
        let inner_w = full_w - sc(24);
        let mut y = sc(12);

        // 1. Overview Dashboard
        let dash_h = sc(126);
        let grp_dash = create_groupbox(hwnd, "概览仪表盘", margin, y, full_w, dash_h);
        set_font(grp_dash, self.font_bold);

        let mut cy = y + sc(24);
        self.controls.lbl_daemon_status =
            create_static(hwnd, "守护进程状态: 检测中...", inner_x, cy, inner_w, sc(20));
        set_font(self.controls.lbl_daemon_status, self.font_bold);

        cy += sc(22);
        self.controls.lbl_memory_latency = create_static(
            hwnd,
            "常驻内存: -- MB    |    平均击键延迟: -- us",
            inner_x,
            cy,
            inner_w,
            sc(20),
        );
        set_font(self.controls.lbl_memory_latency, self.font_regular);

        cy += sc(22);
        self.controls.lbl_dict_habits = create_static(
            hwnd,
            "词库条目: --    |    已学习惯词: --",
            inner_x,
            cy,
            inner_w,
            sc(20),
        );
        set_font(self.controls.lbl_dict_habits, self.font_regular);

        cy += sc(24);
        self.controls.chk_offline_only = create_checkbox(
            hwnd,
            "仅离线模式 (offline_only — 启用后严禁发起任何网络请求)",
            inner_x,
            cy,
            inner_w,
            sc(22),
            ID_CHK_OFFLINE_ONLY,
        );
        set_font(self.controls.chk_offline_only, self.font_regular);

        y += dash_h + sc(10);

        // 2. Input & Lexicon
        let input_h = sc(136);
        let grp_input = create_groupbox(hwnd, "输入与词库", margin, y, full_w, input_h);
        set_font(grp_input, self.font_bold);

        cy = y + sc(26);
        let lbl_scheme = create_static(hwnd, "输入方案:", inner_x, cy + sc(3), sc(72), sc(20));
        set_font(lbl_scheme, self.font_regular);
        self.controls.cmb_scheme = create_combobox(
            hwnd,
            inner_x + sc(76),
            cy,
            sc(188),
            sc(140),
            ID_CMB_SCHEME,
        );
        set_font(self.controls.cmb_scheme, self.font_regular);
        for item in ["全拼 (full_pinyin)", "小鹤双拼 (xiaohe)", "自然码双拼 (ziranma)", "微软双拼 (microsoft)"] {
            combo_add_string(self.controls.cmb_scheme, item);
        }

        let lbl_mode = create_static(hwnd, "默认模式:", inner_x + sc(286), cy + sc(3), sc(72), sc(20));
        set_font(lbl_mode, self.font_regular);
        self.controls.cmb_default_mode = create_combobox(
            hwnd,
            inner_x + sc(362),
            cy,
            sc(186),
            sc(120),
            ID_CMB_DEFAULT_MODE,
        );
        set_font(self.controls.cmb_default_mode, self.font_regular);
        for item in ["中文 (chinese)", "英文 (english)"] {
            combo_add_string(self.controls.cmb_default_mode, item);
        }

        cy += sc(34);
        self.controls.chk_fuzzy = create_checkbox(
            hwnd,
            "启用模糊音 (fuzzy_pinyin)",
            inner_x,
            cy,
            sc(240),
            sc(22),
            ID_CHK_FUZZY,
        );
        set_font(self.controls.chk_fuzzy, self.font_regular);

        self.controls.chk_typo = create_checkbox(
            hwnd,
            "启用按键纠错 (enable_typo_correction)",
            inner_x + sc(260),
            cy,
            sc(288),
            sc(22),
            ID_CHK_TYPO,
        );
        set_font(self.controls.chk_typo, self.font_regular);

        cy += sc(32);
        let lbl_dir = create_static(hwnd, "数据目录:", inner_x, cy + sc(4), sc(72), sc(20));
        set_font(lbl_dir, self.font_regular);
        self.controls.edt_data_dir = create_edit(
            hwnd,
            inner_x + sc(76),
            cy,
            sc(366),
            sc(24),
            ID_EDT_DATA_DIR,
            ES_AUTOHSCROLL as u32 | ES_READONLY as u32,
        );
        set_font(self.controls.edt_data_dir, self.font_regular);

        let btn_sync = create_button(
            hwnd,
            "立即同步",
            inner_x + sc(450),
            cy - sc(1),
            sc(98),
            sc(26),
            ID_BTN_SYNC_NOW,
            false,
        );
        set_font(btn_sync, self.font_regular);

        y += input_h + sc(10);

        // 3. Game Shield
        let shield_h = sc(64);
        let grp_shield = create_groupbox(hwnd, "游戏护盾", margin, y, full_w, shield_h);
        set_font(grp_shield, self.font_bold);

        cy = y + sc(26);
        self.controls.chk_game_shield = create_checkbox(
            hwnd,
            "启用游戏护盾 (全屏/防误切自动保护)",
            inner_x,
            cy,
            sc(310),
            sc(22),
            ID_CHK_GAME_SHIELD,
        );
        set_font(self.controls.chk_game_shield, self.font_regular);

        self.controls.lbl_game_rules = create_static(
            hwnd,
            "内置规则数: --",
            inner_x + sc(324),
            cy + sc(2),
            sc(224),
            sc(20),
        );
        set_font(self.controls.lbl_game_rules, self.font_regular);

        y += shield_h + sc(10);

        // 4. Translation & AI
        let ai_h = sc(166);
        let grp_ai = create_groupbox(hwnd, "翻译与 AI (BYOK 独立底行)", margin, y, full_w, ai_h);
        set_font(grp_ai, self.font_bold);

        cy = y + sc(26);
        let lbl_lang = create_static(hwnd, "目标语种:", inner_x, cy + sc(4), sc(76), sc(20));
        set_font(lbl_lang, self.font_regular);
        self.controls.edt_target_lang = create_edit(
            hwnd,
            inner_x + sc(80),
            cy,
            sc(120),
            sc(24),
            ID_EDT_TARGET_LANG,
            ES_AUTOHSCROLL as u32,
        );
        set_font(self.controls.edt_target_lang, self.font_regular);

        let lbl_debounce = create_static(
            hwnd,
            "自动防抖(ms, 0=仅Tab):",
            inner_x + sc(220),
            cy + sc(4),
            sc(168),
            sc(20),
        );
        set_font(lbl_debounce, self.font_regular);
        self.controls.edt_debounce_ms = create_edit(
            hwnd,
            inner_x + sc(392),
            cy,
            sc(156),
            sc(24),
            ID_EDT_DEBOUNCE_MS,
            ES_AUTOHSCROLL as u32,
        );
        set_font(self.controls.edt_debounce_ms, self.font_regular);

        cy += sc(32);
        let lbl_ep = create_static(hwnd, "Endpoint:", inner_x, cy + sc(4), sc(76), sc(20));
        set_font(lbl_ep, self.font_regular);
        self.controls.edt_ai_endpoint = create_edit(
            hwnd,
            inner_x + sc(80),
            cy,
            inner_w - sc(80),
            sc(24),
            ID_EDT_AI_ENDPOINT,
            ES_AUTOHSCROLL as u32,
        );
        set_font(self.controls.edt_ai_endpoint, self.font_regular);

        cy += sc(32);
        let lbl_model = create_static(hwnd, "Model:", inner_x, cy + sc(4), sc(76), sc(20));
        set_font(lbl_model, self.font_regular);
        self.controls.edt_ai_model = create_edit(
            hwnd,
            inner_x + sc(80),
            cy,
            inner_w - sc(80),
            sc(24),
            ID_EDT_AI_MODEL,
            ES_AUTOHSCROLL as u32,
        );
        set_font(self.controls.edt_ai_model, self.font_regular);

        cy += sc(32);
        let lbl_key = create_static(hwnd, "API Key:", inner_x, cy + sc(4), sc(76), sc(20));
        set_font(lbl_key, self.font_regular);
        self.controls.edt_api_key = create_edit(
            hwnd,
            inner_x + sc(80),
            cy,
            sc(230),
            sc(24),
            ID_EDT_API_KEY,
            ES_AUTOHSCROLL as u32 | ES_PASSWORD as u32,
        );
        set_font(self.controls.edt_api_key, self.font_regular);

        self.controls.lbl_api_key_status = create_static(
            hwnd,
            "未配置",
            inner_x + sc(318),
            cy + sc(4),
            sc(142),
            sc(20),
        );
        set_font(self.controls.lbl_api_key_status, self.font_regular);

        let btn_clear_key = create_button(
            hwnd,
            "清除 Key",
            inner_x + sc(464),
            cy - sc(1),
            sc(84),
            sc(26),
            ID_BTN_CLEAR_KEY,
            false,
        );
        set_font(btn_clear_key, self.font_regular);

        y += ai_h + sc(14);

        // 5. Footer actions: Status + Refresh / Save / Close
        self.controls.lbl_status_bar =
            create_static(hwnd, "就绪", margin, y + sc(6), sc(286), sc(22));
        set_font(self.controls.lbl_status_bar, self.font_regular);

        let btn_refresh = create_button(
            hwnd,
            "刷新",
            margin + sc(296),
            y,
            sc(84),
            sc(30),
            ID_BTN_REFRESH,
            false,
        );
        set_font(btn_refresh, self.font_regular);

        let btn_save = create_button(
            hwnd,
            "保存",
            margin + sc(390),
            y,
            sc(84),
            sc(30),
            ID_BTN_SAVE,
            true,
        );
        set_font(btn_save, self.font_bold);

        let btn_close = create_button(
            hwnd,
            "关闭",
            margin + sc(484),
            y,
            sc(84),
            sc(30),
            ID_BTN_CLOSE,
            false,
        );
        set_font(btn_close, self.font_regular);

        self.populate_config_controls();
        self.refresh_dashboard();
    }

    fn populate_config_controls(&self) {
        set_checkbox(self.controls.chk_offline_only, self.config.offline_only);
        set_checkbox(self.controls.chk_fuzzy, self.config.fuzzy_pinyin);
        set_checkbox(self.controls.chk_typo, self.config.enable_typo_correction);
        set_checkbox(self.controls.chk_game_shield, self.config.game_shield);

        let scheme_idx = match self.config.scheme {
            PinyinScheme::FullPinyin => 0,
            PinyinScheme::Xiaohe => 1,
            PinyinScheme::Ziranma => 2,
            PinyinScheme::Microsoft => 3,
        };
        combo_set_cursel(self.controls.cmb_scheme, scheme_idx);

        let mode_idx = match self.config.default_mode {
            InputMode::English => 1,
            InputMode::Chinese | InputMode::GamePassThrough => 0,
        };
        combo_set_cursel(self.controls.cmb_default_mode, mode_idx);

        set_text(
            self.controls.edt_data_dir,
            &self.data_dir.display().to_string(),
        );
        set_text(
            self.controls.edt_target_lang,
            &self.config.translate_target_lang,
        );
        set_text(
            self.controls.edt_debounce_ms,
            &self.config.aux_auto_debounce_ms.to_string(),
        );
        set_text(self.controls.edt_ai_endpoint, &self.config.ai_endpoint);
        set_text(self.controls.edt_ai_model, &self.config.ai_model);

        // Never populate or echo plaintext or ciphertext into the password input box.
        set_text(self.controls.edt_api_key, "");
        self.update_api_key_status_label();
    }

    fn update_api_key_status_label(&self) {
        let label = if self.config.has_api_key() {
            "状态: 已配置 (DPAPI)"
        } else {
            "状态: 未配置"
        };
        set_text(self.controls.lbl_api_key_status, label);
    }

    fn refresh_dashboard(&mut self) {
        self.local_game_profiles = GameProfileRegistry::load_with_overrides(&self.data_dir).len();
        let stats = fetch_daemon_stats(&self.pipe_name);
        self.apply_dashboard_stats(stats.as_ref());
        let msg = if stats.is_some() {
            "仪表盘已刷新（守护进程在线）"
        } else {
            "仪表盘已刷新（守护进程离线）"
        };
        set_text(self.controls.lbl_status_bar, msg);
    }

    fn apply_dashboard_stats(&self, stats: Option<&DaemonStats>) {
        match stats {
            Some(st) => {
                let ram_mb = st.working_set_kb as f64 / 1024.0;
                let snap_tag = if st.custom_snapshot_loaded {
                    "外部词库快照"
                } else {
                    "内置词库"
                };
                set_text(
                    self.controls.lbl_daemon_status,
                    &format!("守护进程状态: 在线  (运行 {}s · {})", st.uptime_secs, snap_tag),
                );
                set_text(
                    self.controls.lbl_memory_latency,
                    &format!(
                        "常驻内存: {:.2} MB    |    平均击键延迟: {} us",
                        ram_mb, st.avg_key_latency_us
                    ),
                );
                set_text(
                    self.controls.lbl_dict_habits,
                    &format!(
                        "词库条目: {}    |    已学习惯词: {}",
                        st.dict_entries, st.learned_words
                    ),
                );
                set_text(
                    self.controls.lbl_game_rules,
                    &format!("内置/生效规则数: {} 条", st.game_profiles),
                );
            }
            None => {
                set_text(
                    self.controls.lbl_daemon_status,
                    "守护进程状态: 离线（未连接到 daimon-daemon）",
                );
                set_text(
                    self.controls.lbl_memory_latency,
                    "常驻内存: -- MB    |    平均击键延迟: -- us",
                );
                set_text(
                    self.controls.lbl_dict_habits,
                    "词库条目: --    |    已学习惯词: --",
                );
                set_text(
                    self.controls.lbl_game_rules,
                    &format!("内置规则数: {} 条", self.local_game_profiles),
                );
            }
        }
    }

    fn handle_save(&mut self, hwnd: HWND) {
        self.config.offline_only = is_checked(self.controls.chk_offline_only);
        self.config.fuzzy_pinyin = is_checked(self.controls.chk_fuzzy);
        self.config.enable_typo_correction = is_checked(self.controls.chk_typo);
        self.config.game_shield = is_checked(self.controls.chk_game_shield);

        self.config.scheme = match combo_get_cursel(self.controls.cmb_scheme) {
            1 => PinyinScheme::Xiaohe,
            2 => PinyinScheme::Ziranma,
            3 => PinyinScheme::Microsoft,
            _ => PinyinScheme::FullPinyin,
        };

        self.config.default_mode = match combo_get_cursel(self.controls.cmb_default_mode) {
            1 => InputMode::English,
            _ => InputMode::Chinese,
        };

        let target_lang = read_edit_text(self.controls.edt_target_lang);
        let trimmed_lang = target_lang.trim();
        self.config.translate_target_lang = if trimmed_lang.is_empty() {
            "en".to_owned()
        } else {
            trimmed_lang.to_owned()
        };

        let debounce_raw = read_edit_text(self.controls.edt_debounce_ms);
        let debounce_trimmed = debounce_raw.trim();
        if debounce_trimmed.is_empty() {
            self.config.aux_auto_debounce_ms = 0;
        } else {
            match debounce_trimmed.parse::<u32>() {
                Ok(ms) => self.config.aux_auto_debounce_ms = ms,
                Err(_) => {
                    show_error(hwnd, "自动防抖毫秒数必须为非负整数（0 表示仅手动 Tab 触发）。");
                    return;
                }
            }
        }

        self.config.ai_endpoint = read_edit_text(self.controls.edt_ai_endpoint)
            .trim()
            .to_owned();
        self.config.ai_model = read_edit_text(self.controls.edt_ai_model)
            .trim()
            .to_owned();

        // Read API Key from ES_PASSWORD control, encrypt via DPAPI, clear control, and zeroize memory.
        let mut raw_key = read_edit_secret_and_clear(self.controls.edt_api_key);
        if !raw_key.trim().is_empty() {
            if let Err(e) = self.config.set_api_key_and_zeroize(&mut raw_key) {
                zeroize_string(&mut raw_key);
                show_error(hwnd, &format!("API Key DPAPI 加密失败: {e}"));
                return;
            }
        } else {
            zeroize_string(&mut raw_key);
        }

        match self.config.save(&self.data_dir) {
            Ok(_) => {
                self.update_api_key_status_label();
                set_text(
                    self.controls.lbl_status_bar,
                    "配置已原子保存至 config.toml（重启守护进程后生效）",
                );
            }
            Err(e) => {
                show_error(hwnd, &format!("保存 config.toml 失败: {e}"));
            }
        }
    }

    fn handle_clear_key(&mut self) {
        set_text(self.controls.edt_api_key, "");
        self.config.clear_api_key();
        self.update_api_key_status_label();
        set_text(
            self.controls.lbl_status_bar,
            "已清除内存中的 API Key，点击「保存」写入配置",
        );
    }

    fn handle_sync_now(&self, hwnd: HWND) {
        match launch_sibling_sync(&self.data_dir, self.explicit_data_dir) {
            Ok(pid) => {
                set_text(
                    self.controls.lbl_status_bar,
                    &format!("已拉起 daimon-sync.exe (PID {pid})"),
                );
            }
            Err(e) => {
                set_text(self.controls.lbl_status_bar, "拉起 daimon-sync.exe 失败");
                show_error(hwnd, &e);
            }
        }
    }
}

/// Launches the native Win32 settings window and runs its message loop until
/// the user closes it.
pub fn run_window(
    data_dir: PathBuf,
    explicit_data_dir: bool,
    pipe_name: String,
) -> Result<(), String> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let icc = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES | ICC_WIN95_CLASSES,
        };
        let _ = InitCommonControlsEx(&icc);
    }

    let hinstance = unsafe { GetModuleHandleW(None) }
        .map_err(|e| format!("GetModuleHandleW failed: {e}"))?;

    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(settings_wnd_proc),
        hInstance: hinstance.into(),
        hCursor: cursor,
        hbrBackground: HBRUSH((COLOR_BTNFACE.0 as usize + 1) as *mut c_void),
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

    let state = Box::new(WindowState::new(data_dir, explicit_data_dir, pipe_name));
    let state_ptr = Box::into_raw(state);

    let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_VISIBLE;
    let hwnd = match unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            WINDOW_CLASS,
            WINDOW_TITLE,
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            616,
            612,
            HWND::default(),
            HMENU::default(),
            hinstance,
            Some(state_ptr as *const c_void),
        )
    } {
        Ok(h) => h,
        Err(e) => {
            unsafe {
                drop(Box::from_raw(state_ptr));
            }
            return Err(format!("CreateWindowExW failed: {e}"));
        }
    };

    // Adjust outer frame size for actual monitor DPI once the window exists.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi > 0 && dpi != 96 {
        let w = ((616_i64 * dpi as i64 + 48) / 96) as i32;
        let h = ((612_i64 * dpi as i64 + 48) / 96) as i32;
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                hwnd,
                HWND::default(),
                0,
                0,
                w,
                h,
                windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE
                    | windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER,
            );
        }
    }

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);
    }

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, HWND::default(), 0, 0) }.as_bool() {
        unsafe {
            if !IsDialogMessageW(hwnd, &msg).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    Ok(())
}

unsafe extern "system" fn settings_wnd_proc(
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
        WM_CREATE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowState;
            if !ptr.is_null() {
                (*ptr).build_controls(hwnd);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let ctrl_id = (wparam.0 & 0xFFFF) as isize;
            let notify = ((wparam.0 >> 16) & 0xFFFF) as u32;
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowState;
            if !ptr.is_null() && (notify == BN_CLICKED || ctrl_id == IDCANCEL.0 as isize) {
                let state = &mut *ptr;
                match ctrl_id {
                    ID_BTN_SAVE => state.handle_save(hwnd),
                    ID_BTN_REFRESH => state.refresh_dashboard(),
                    ID_BTN_SYNC_NOW => state.handle_sync_now(hwnd),
                    ID_BTN_CLEAR_KEY => state.handle_clear_key(),
                    ID_BTN_CLOSE => {
                        let _ = DestroyWindow(hwnd);
                    }
                    id if id == IDCANCEL.0 as isize => {
                        let _ = DestroyWindow(hwnd);
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowState;
            if !ptr.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let mut boxed = Box::from_raw(ptr);
                boxed.cleanup_gdi();
                drop(boxed);
            }
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn launch_sibling_sync(data_dir: &Path, explicit_data_dir: bool) -> Result<u32, String> {
    let exe_path = std::env::current_exe()
        .map_err(|e| format!("无法定位当前可执行文件路径: {e}"))?;
    let exe_dir = exe_path
        .parent()
        .ok_or_else(|| "无法解析当前可执行文件所在目录".to_owned())?;
    let sync_exe = exe_dir.join("daimon-sync.exe");
    if !sync_exe.exists() {
        return Err(format!(
            "未在同目录找到同步程序: {}",
            sync_exe.display()
        ));
    }

    let cmd_str = if explicit_data_dir {
        format!(
            "\"{}\" --data-dir \"{}\"",
            sync_exe.display(),
            data_dir.display()
        )
    } else {
        format!("\"{}\"", sync_exe.display())
    };

    let app_w = HSTRING::from(sync_exe.as_os_str());
    let mut cmd_w: Vec<u16> = cmd_str.encode_utf16().chain(std::iter::once(0)).collect();
    let si = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut pi = PROCESS_INFORMATION::default();

    unsafe {
        CreateProcessW(
            &app_w,
            PWSTR(cmd_w.as_mut_ptr()),
            None,
            None,
            false,
            CREATE_NO_WINDOW,
            None,
            PCWSTR::null(),
            &si,
            &mut pi,
        )
        .map_err(|e| format!("CreateProcessW 启动 daimon-sync.exe 失败: {e}"))?;

        let pid = pi.dwProcessId;
        if !pi.hThread.is_invalid() && !pi.hThread.0.is_null() {
            let _ = CloseHandle(pi.hThread);
        }
        if !pi.hProcess.is_invalid() && !pi.hProcess.0.is_null() {
            let _ = CloseHandle(pi.hProcess);
        }
        Ok(pid)
    }
}

fn create_ui_font(height: i32, weight: i32) -> HFONT {
    unsafe {
        CreateFontW(
            -height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            w!("Microsoft YaHei UI"),
        )
    }
}

fn set_font(hwnd: HWND, font: HFONT) {
    if !hwnd.0.is_null() && !font.0.is_null() {
        unsafe {
            let _ = SendMessageW(hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
        }
    }
}

fn create_groupbox(parent: HWND, text: &str, x: i32, y: i32, w: i32, h: i32) -> HWND {
    let text_w = HSTRING::from(text);
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("BUTTON"),
            &text_w,
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(BS_GROUPBOX as u32),
            x,
            y,
            w,
            h,
            parent,
            HMENU::default(),
            None,
            None,
        )
        .unwrap_or_default()
    }
}

fn create_static(parent: HWND, text: &str, x: i32, y: i32, w: i32, h: i32) -> HWND {
    let text_w = HSTRING::from(text);
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            &text_w,
            WS_CHILD | WS_VISIBLE,
            x,
            y,
            w,
            h,
            parent,
            HMENU::default(),
            None,
            None,
        )
        .unwrap_or_default()
    }
}

fn create_checkbox(
    parent: HWND,
    text: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: isize,
) -> HWND {
    let text_w = HSTRING::from(text);
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("BUTTON"),
            &text_w,
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
            x,
            y,
            w,
            h,
            parent,
            HMENU(id as *mut c_void),
            None,
            None,
        )
        .unwrap_or_default()
    }
}

fn create_combobox(parent: HWND, x: i32, y: i32, w: i32, h: i32, id: isize) -> HWND {
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("COMBOBOX"),
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            x,
            y,
            w,
            h,
            parent,
            HMENU(id as *mut c_void),
            None,
            None,
        )
        .unwrap_or_default()
    }
}

fn create_edit(
    parent: HWND,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: isize,
    extra_style: u32,
) -> HWND {
    unsafe {
        CreateWindowExW(
            WS_EX_CLIENTEDGE,
            w!("EDIT"),
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(extra_style),
            x,
            y,
            w,
            h,
            parent,
            HMENU(id as *mut c_void),
            None,
            None,
        )
        .unwrap_or_default()
    }
}

#[allow(clippy::too_many_arguments)]
fn create_button(
    parent: HWND,
    text: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: isize,
    is_default: bool,
) -> HWND {
    let text_w = HSTRING::from(text);
    let bs = if is_default {
        BS_DEFPUSHBUTTON as u32
    } else {
        BS_PUSHBUTTON as u32
    };
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("BUTTON"),
            &text_w,
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_GROUP | WINDOW_STYLE(bs),
            x,
            y,
            w,
            h,
            parent,
            HMENU(id as *mut c_void),
            None,
            None,
        )
        .unwrap_or_default()
    }
}

fn combo_add_string(hwnd: HWND, text: &str) {
    let text_w = HSTRING::from(text);
    unsafe {
        let _ = SendMessageW(
            hwnd,
            CB_ADDSTRING,
            WPARAM(0),
            LPARAM(text_w.as_ptr() as isize),
        );
    }
}

fn combo_set_cursel(hwnd: HWND, index: usize) {
    unsafe {
        let _ = SendMessageW(hwnd, CB_SETCURSEL, WPARAM(index), LPARAM(0));
    }
}

fn combo_get_cursel(hwnd: HWND) -> isize {
    unsafe { SendMessageW(hwnd, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0 }
}

fn set_checkbox(hwnd: HWND, checked: bool) {
    let state = if checked {
        BST_CHECKED_VAL
    } else {
        BST_UNCHECKED_VAL
    };
    unsafe {
        let _ = SendMessageW(hwnd, BM_SETCHECK, WPARAM(state), LPARAM(0));
    }
}

fn is_checked(hwnd: HWND) -> bool {
    unsafe { SendMessageW(hwnd, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 as usize == BST_CHECKED_VAL }
}

fn set_text(hwnd: HWND, text: &str) {
    if !hwnd.0.is_null() {
        let text_w = HSTRING::from(text);
        unsafe {
            let _ = SetWindowTextW(hwnd, &text_w);
        }
    }
}

fn read_edit_text(hwnd: HWND) -> String {
    if hwnd.0.is_null() {
        return String::new();
    }
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len as usize) + 1];
    let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if copied <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..copied as usize])
}

/// Reads the password edit box, immediately clears the UI control, and zeroizes
/// the intermediate UTF-16 buffer.
fn read_edit_secret_and_clear(hwnd: HWND) -> String {
    if hwnd.0.is_null() {
        return String::new();
    }
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        set_text(hwnd, "");
        return String::new();
    }
    let mut buf = vec![0u16; (len as usize) + 1];
    let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
    set_text(hwnd, "");
    let secret = if copied > 0 {
        String::from_utf16_lossy(&buf[..copied as usize])
    } else {
        String::new()
    };
    zeroize_u16(&mut buf);
    secret
}

fn show_error(hwnd: HWND, msg: &str) {
    let msg_w = HSTRING::from(msg);
    unsafe {
        let _ = MessageBoxW(hwnd, &msg_w, WINDOW_TITLE, MB_OK | MB_ICONERROR);
    }
}
