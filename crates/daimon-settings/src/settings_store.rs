// SPDX-License-Identifier: Apache-2.0
//! Zero-dependency `config.toml` persistence, DPAPI secret protection, atomic
//! file replacement, and structured dashboard formatting for `daimon-settings`.
//!
//! Field names and serialization match `daimon-daemon`'s `config.toml` schema.
//! API keys are encrypted via Windows DPAPI (`CryptProtectData`) and stored as
//! lowercase hexadecimal ciphertext in `api_key_dpapi_hex`; plaintext keys are
//! zeroized immediately after encryption and are never echoed to UI or stdout.

use daimon_engine::{PinyinScheme, SpecialFontStyle};
use daimon_ipc::protocol::{DaemonStats, InputMode};
use std::ffi::c_void;
use std::fmt;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{compiler_fence, AtomicU64, Ordering};
use windows::core::HSTRING;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};
use windows::Win32::Storage::FileSystem::{
    MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
};

pub const CONFIG_FILE_NAME: &str = "config.toml";
const DATA_DIR_ENV: &str = "DAIMON_DATA_DIR";

static ATOMIC_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Settings persisted in `<data_dir>/config.toml`, aligned with `daimon-daemon`.
#[derive(Clone, PartialEq, Eq)]
pub struct SettingsConfig {
    pub offline_only: bool,
    pub game_shield: bool,
    pub scheme: PinyinScheme,
    pub fuzzy_pinyin: bool,
    pub enable_typo_correction: bool,
    pub mixed_english: bool,
    pub chinese_punctuation: bool,
    pub special_font: SpecialFontStyle,
    pub auto_cn_en_space: bool,
    pub follow_system_theme: bool,
    pub show_floating_bar: bool,
    pub default_mode: InputMode,
    pub theme: String,
    pub candidate_layout: String,
    pub caret_smoothness: u8,
    pub glass_opacity: u8,
    pub page_size: u8,
    pub candidate_font_size: u8,
    pub candidate_radius: u8,
    pub ai_provider: String,
    pub translate_target_lang: String,
    pub ai_endpoint: String,
    pub ai_model: String,
    pub api_key_dpapi_hex: String,
    pub aux_auto_debounce_ms: u32,
    pub ai_timeout_ms: u32,
    pub ai_continuation_enabled: bool,
    pub ai_cache_enabled: bool,
}

impl Default for SettingsConfig {
    fn default() -> Self {
        Self {
            offline_only: true,
            game_shield: true,
            scheme: PinyinScheme::FullPinyin,
            fuzzy_pinyin: false,
            enable_typo_correction: true,
            mixed_english: true,
            chinese_punctuation: true,
            special_font: SpecialFontStyle::Normal,
            auto_cn_en_space: false,
            follow_system_theme: false,
            show_floating_bar: false,
            default_mode: InputMode::Chinese,
            theme: "crimson_obsidian".to_owned(),
            candidate_layout: "horizontal".to_owned(),
            caret_smoothness: 2,
            glass_opacity: 82,
            page_size: 7,
            candidate_font_size: 16,
            candidate_radius: 12,
            ai_provider: "deepseek".to_owned(),
            translate_target_lang: "en".to_owned(),
            ai_endpoint: "https://api.deepseek.com/v1/chat/completions".to_owned(),
            ai_model: "deepseek-chat".to_owned(),
            api_key_dpapi_hex: String::new(),
            aux_auto_debounce_ms: 0,
            ai_timeout_ms: 4000,
            ai_continuation_enabled: true,
            ai_cache_enabled: true,
        }
    }
}

impl fmt::Debug for SettingsConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SettingsConfig")
            .field("offline_only", &self.offline_only)
            .field("game_shield", &self.game_shield)
            .field("scheme", &self.scheme)
            .field("fuzzy_pinyin", &self.fuzzy_pinyin)
            .field("enable_typo_correction", &self.enable_typo_correction)
            .field("default_mode", &self.default_mode)
            .field("translate_target_lang", &self.translate_target_lang)
            .field("ai_endpoint", &self.ai_endpoint)
            .field("ai_model", &self.ai_model)
            .field(
                "api_key_status",
                &if self.has_api_key() {
                    "<configured>"
                } else {
                    "<not_configured>"
                },
            )
            .field("aux_auto_debounce_ms", &self.aux_auto_debounce_ms)
            .finish()
    }
}

impl SettingsConfig {
    /// Loads `<data_dir>/config.toml`, falling back to defaults when missing or
    /// partially malformed.
    pub fn load_or_default(data_dir: &Path) -> Self {
        let path = data_dir.join(CONFIG_FILE_NAME);
        match fs::read_to_string(&path) {
            Ok(content) => Self::parse_toml(&content),
            Err(_) => Self::default(),
        }
    }

    /// Parses flat TOML configuration without third-party dependencies.
    pub fn parse_toml(content: &str) -> Self {
        let mut cfg = Self::default();
        for raw_line in content.lines() {
            let trimmed_bom = raw_line.strip_prefix('\u{FEFF}').unwrap_or(raw_line);
            let line = strip_comment(trimmed_bom).trim();
            if line.is_empty() || line.starts_with('[') {
                continue;
            }
            let Some((raw_key, raw_val)) = line.split_once('=') else {
                continue;
            };
            let key = raw_key.trim();
            let val = unescape_toml_string(raw_val.trim());
            match key {
                "offline_only" => {
                    if let Some(b) = parse_bool(&val) {
                        cfg.offline_only = b;
                    }
                }
                "game_shield" => {
                    if let Some(b) = parse_bool(&val) {
                        cfg.game_shield = b;
                    }
                }
                "scheme" => {
                    if let Some(scheme) = parse_scheme(&val) {
                        cfg.scheme = scheme;
                    }
                }
                "fuzzy_pinyin" => {
                    if let Some(b) = parse_bool(&val) {
                        cfg.fuzzy_pinyin = b;
                    }
                }
                "enable_typo_correction" => {
                    if let Some(b) = parse_bool(&val) {
                        cfg.enable_typo_correction = b;
                    }
                }
                "mixed_english" => {
                    if let Some(b) = parse_bool(&val) {
                        cfg.mixed_english = b;
                    }
                }
                "auto_cn_en_space" => {
                    if let Some(b) = parse_bool(&val) {
                        cfg.auto_cn_en_space = b;
                    }
                }
                "follow_system_theme" => {
                    if let Some(b) = parse_bool(&val) {
                        cfg.follow_system_theme = b;
                    }
                }
                "show_floating_bar" => {
                    if let Some(b) = parse_bool(&val) {
                        cfg.show_floating_bar = b;
                    }
                }
                "chinese_punctuation" => {
                    if let Some(b) = parse_bool(&val) {
                        cfg.chinese_punctuation = b;
                    }
                }
                "special_font" => {
                    cfg.special_font = SpecialFontStyle::from_id(&val);
                }
                "default_mode" => {
                    if let Some(mode) = parse_input_mode(&val) {
                        cfg.default_mode = mode;
                    }
                }
                "theme" => {
                    let trimmed = val.trim();
                    if matches!(
                        trimmed,
                        "crimson_obsidian"
                            | "amethyst_night"
                            | "ivory_gold"
                            | "aurelia_gold"
                            | "lunar_frost"
                    ) {
                        cfg.theme = trimmed.to_owned();
                    }
                }
                "candidate_layout" => {
                    let trimmed = val.trim();
                    if matches!(trimmed, "horizontal" | "vertical") {
                        cfg.candidate_layout = trimmed.to_owned();
                    }
                }
                "caret_smoothness" => {
                    if let Ok(v) = val.trim().parse::<u8>() {
                        cfg.caret_smoothness = v.clamp(1, 3);
                    }
                }
                "glass_opacity" => {
                    if let Ok(v) = val.trim().parse::<u8>() {
                        cfg.glass_opacity = v.clamp(50, 95);
                    }
                }
                "page_size" => {
                    if let Ok(v) = val.trim().parse::<u8>() {
                        cfg.page_size = v.clamp(5, 9);
                    }
                }
                "candidate_font_size" => {
                    if let Ok(v) = val.trim().parse::<u8>() {
                        cfg.candidate_font_size = v.clamp(14, 20);
                    }
                }
                "candidate_radius" => {
                    if let Ok(v) = val.trim().parse::<u8>() {
                        cfg.candidate_radius = v.clamp(6, 20);
                    }
                }
                "ai_timeout_ms" => {
                    if let Ok(ms) = val.trim().parse::<u32>() {
                        cfg.ai_timeout_ms = ms.clamp(2000, 15000);
                    }
                }
                "ai_continuation_enabled" => {
                    if let Some(b) = parse_bool(&val) {
                        cfg.ai_continuation_enabled = b;
                    }
                }
                "ai_cache_enabled" => {
                    if let Some(b) = parse_bool(&val) {
                        cfg.ai_cache_enabled = b;
                    }
                }
                "ai_provider" => {
                    let trimmed = val.trim();
                    if !trimmed.is_empty() {
                        cfg.ai_provider = trimmed.to_owned();
                    }
                }
                "translate_target_lang" => {
                    let trimmed = val.trim();
                    if !trimmed.is_empty() {
                        cfg.translate_target_lang = trimmed.to_owned();
                    }
                }
                "ai_endpoint" => {
                    cfg.ai_endpoint = val.trim().to_owned();
                }
                "ai_model" => {
                    cfg.ai_model = val.trim().to_owned();
                }
                "api_key_dpapi_hex" => {
                    cfg.api_key_dpapi_hex = val.trim().to_owned();
                }
                "aux_auto_debounce_ms" => {
                    if let Ok(ms) = val.trim().parse::<u32>() {
                        cfg.aux_auto_debounce_ms = ms;
                    }
                }
                _ => {}
            }
        }
        cfg
    }

    /// Serializes all configuration fields into deterministic flat TOML.
    pub fn to_toml(&self) -> String {
        let target_lang = if self.translate_target_lang.trim().is_empty() {
            "en"
        } else {
            self.translate_target_lang.trim()
        };
        format!(
            "# Daimon IME daemon configuration\n\
             offline_only = {}\n\
             game_shield = {}\n\
             scheme = \"{}\"\n\
             fuzzy_pinyin = {}\n\
             enable_typo_correction = {}\n\
             mixed_english = {}\n\
             chinese_punctuation = {}\n\
             special_font = \"{}\"\n\
             default_mode = \"{}\"\n\
             theme = \"{}\"\n\
             candidate_layout = \"{}\"\n\
             caret_smoothness = {}\n\
             glass_opacity = {}\n\
             page_size = {}\n\
             candidate_font_size = {}\n\
             candidate_radius = {}\n\
             ai_provider = \"{}\"\n\
             translate_target_lang = \"{}\"\n\
             ai_endpoint = \"{}\"\n\
             ai_model = \"{}\"\n\
             api_key_dpapi_hex = \"{}\"\n\
             aux_auto_debounce_ms = {}\n\
             ai_timeout_ms = {}\n\
             ai_continuation_enabled = {}\n\
             ai_cache_enabled = {}\n\
             auto_cn_en_space = {}\n\
             follow_system_theme = {}\n\
             show_floating_bar = {}\n",
            self.offline_only,
            self.game_shield,
            format_scheme(self.scheme),
            self.fuzzy_pinyin,
            self.enable_typo_correction,
            self.mixed_english,
            self.chinese_punctuation,
            self.special_font.id(),
            format_input_mode(self.default_mode),
            escape_toml_string(&self.theme),
            escape_toml_string(&self.candidate_layout),
            self.caret_smoothness.clamp(1, 3),
            self.glass_opacity.clamp(50, 95),
            self.page_size,
            self.candidate_font_size.clamp(14, 20),
            self.candidate_radius.clamp(6, 20),
            escape_toml_string(&self.ai_provider),
            escape_toml_string(target_lang),
            escape_toml_string(self.ai_endpoint.trim()),
            escape_toml_string(self.ai_model.trim()),
            escape_toml_string(self.api_key_dpapi_hex.trim()),
            self.aux_auto_debounce_ms,
            self.ai_timeout_ms.clamp(2000, 15000),
            self.ai_continuation_enabled,
            self.ai_cache_enabled,
            self.auto_cn_en_space,
            self.follow_system_theme,
            self.show_floating_bar,
        )
    }

    /// Atomically persists `<data_dir>/config.toml`.
    pub fn save(&self, data_dir: &Path) -> Result<PathBuf, String> {
        let path = data_dir.join(CONFIG_FILE_NAME);
        atomic_write(&path, self.to_toml().as_bytes())?;
        Ok(path)
    }

    /// Returns `true` when a syntactically valid non-empty DPAPI ciphertext hex
    /// blob is configured. Never exposes or decrypts the stored secret.
    pub fn has_api_key(&self) -> bool {
        let hex = self.api_key_dpapi_hex.trim();
        !hex.is_empty() && hex.len() % 2 == 0 && hex.bytes().all(|b| b.is_ascii_hexdigit())
    }

    /// Encrypts `plaintext_key` via DPAPI, updates `api_key_dpapi_hex`, and
    /// immediately zeroizes `plaintext_key` in memory.
    pub fn set_api_key_and_zeroize(&mut self, plaintext_key: &mut String) -> Result<(), String> {
        let encrypted_res = protect_api_key_hex(plaintext_key.as_str());
        zeroize_string(plaintext_key);
        let hex = encrypted_res?;
        self.api_key_dpapi_hex = hex;
        Ok(())
    }

    /// Clears the stored DPAPI ciphertext.
    pub fn clear_api_key(&mut self) {
        zeroize_string(&mut self.api_key_dpapi_hex);
    }
}

/// Resolves the data directory using the same precedence as `daimon-daemon`:
/// 1. `--data-dir` CLI override
/// 2. `DAIMON_DATA_DIR` environment variable
/// 3. `%LOCALAPPDATA%\DaimonIme`
/// 4. `%TEMP%\DaimonIme` fallback
pub fn resolve_data_dir(cli_override: Option<&Path>) -> PathBuf {
    if let Some(path) = cli_override {
        if !path.as_os_str().is_empty() {
            return path.to_path_buf();
        }
    }

    if let Ok(env_dir) = std::env::var(DATA_DIR_ENV) {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }

    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let trimmed = local_app_data.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join("DaimonIme");
        }
    }

    std::env::temp_dir().join("DaimonIme")
}

/// Encrypts `plaintext_key` with Windows DPAPI (`CryptProtectData`, current-user
/// scope, `CRYPTPROTECT_UI_FORBIDDEN`), zeroizes the internal plaintext copy,
/// and returns lowercase hexadecimal ciphertext.
pub fn protect_api_key_hex(plaintext_key: &str) -> Result<String, String> {
    let trimmed = plaintext_key.trim();
    if trimmed.is_empty() {
        return Err("API key must not be empty".to_owned());
    }

    let mut secret_bytes = trimmed.as_bytes().to_vec();
    let result = dpapi_protect_bytes(&secret_bytes);
    zeroize_bytes(&mut secret_bytes);
    let cipher = result?;
    Ok(encode_hex(&cipher))
}

/// Securely overwrites a byte slice with zeros using volatile writes so the
/// compiler cannot elide clearing sensitive buffers.
pub fn zeroize_bytes(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        unsafe {
            std::ptr::write_volatile(b, 0);
        }
    }
    compiler_fence(Ordering::SeqCst);
}

/// Securely overwrites a UTF-16 slice with zeros using volatile writes.
#[allow(dead_code)]
pub fn zeroize_u16(buf: &mut [u16]) {
    for w in buf.iter_mut() {
        unsafe {
            std::ptr::write_volatile(w, 0);
        }
    }
    compiler_fence(Ordering::SeqCst);
}

/// Securely overwrites and clears a `String`'s heap buffer.
pub fn zeroize_string(s: &mut String) {
    // Safety: overwriting every byte with 0 keeps the buffer valid UTF-8 before clear().
    let bytes = unsafe { s.as_bytes_mut() };
    zeroize_bytes(bytes);
    s.clear();
}

struct LocalAllocGuard {
    ptr: *mut c_void,
    zero_len: usize,
}

impl LocalAllocGuard {
    fn new(ptr: *mut c_void) -> Self {
        Self { ptr, zero_len: 0 }
    }

    #[cfg(test)]
    fn with_zeroize(ptr: *mut c_void, len: usize) -> Self {
        Self { ptr, zero_len: len }
    }
}

impl Drop for LocalAllocGuard {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                if self.zero_len > 0 {
                    let slice = std::slice::from_raw_parts_mut(self.ptr as *mut u8, self.zero_len);
                    zeroize_bytes(slice);
                }
                let _ = LocalFree(HLOCAL(self.ptr));
            }
        }
    }
}

fn dpapi_protect_bytes(plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let len = u32::try_from(plaintext.len())
        .map_err(|_| "API key exceeds maximum DPAPI payload length".to_owned())?;

    let mut empty_sentinel = 0u8;
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: len,
        pbData: if plaintext.is_empty() {
            &mut empty_sentinel as *mut u8
        } else {
            plaintext.as_ptr() as *mut u8
        },
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();

    unsafe {
        CryptProtectData(
            &in_blob,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("CryptProtectData failed: {e}"))?;
    }

    let _guard = LocalAllocGuard::new(out_blob.pbData as *mut c_void);
    if out_blob.pbData.is_null() || out_blob.cbData == 0 {
        return Err("CryptProtectData returned an empty ciphertext".to_owned());
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) };
    Ok(slice.to_vec())
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

/// Atomically writes `bytes` to `target` via a sibling temporary file, flush +
/// `sync_all`, and `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`.
pub fn atomic_write(target: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create directory {}: {e}", parent.display()))?;
        }
    }

    let seq = ATOMIC_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("config.toml");
    let tmp_name = format!("{file_name}.tmp.{}.{}", std::process::id(), seq);
    let tmp_path = target.with_file_name(tmp_name);

    let write_res = (|| -> std::io::Result<()> {
        let mut f = File::create(&tmp_path)?;
        f.write_all(bytes)?;
        f.flush()?;
        f.sync_all()?;
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("failed to write temp file {}: {e}", tmp_path.display()));
    }

    let src_w = HSTRING::from(tmp_path.as_os_str());
    let dst_w = HSTRING::from(target.as_os_str());
    let move_res = unsafe {
        MoveFileExW(
            &src_w,
            &dst_w,
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };

    if let Err(e) = move_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("MoveFileExW failed for {}: {e}", target.display()));
    }

    Ok(())
}

/// Formats a structured, non-secret dashboard summary for `--dump-dashboard`.
pub fn format_dashboard_report(
    config: &SettingsConfig,
    stats: Option<&DaemonStats>,
    data_dir: &Path,
    pipe_name: &str,
    local_game_profiles: usize,
) -> String {
    let mut out = String::with_capacity(512);
    out.push_str("daimon-settings dashboard\n");
    out.push_str(&format!("  pipe_name: {pipe_name}\n"));
    out.push_str(&format!("  data_dir: {}\n", data_dir.display()));

    match stats {
        Some(st) => {
            let ram_mb = st.working_set_kb as f64 / 1024.0;
            out.push_str("  daemon_status: online\n");
            out.push_str(&format!("  uptime_secs: {}\n", st.uptime_secs));
            out.push_str(&format!("  resident_memory_mb: {ram_mb:.2}\n"));
            out.push_str(&format!("  avg_key_latency_us: {}\n", st.avg_key_latency_us));
            out.push_str(&format!("  dict_entries: {}\n", st.dict_entries));
            out.push_str(&format!("  learned_words: {}\n", st.learned_words));
            out.push_str(&format!(
                "  custom_snapshot_loaded: {}\n",
                st.custom_snapshot_loaded
            ));
            out.push_str(&format!("  daemon_offline_only: {}\n", st.offline_only));
            out.push_str(&format!(
                "  daemon_game_shield: {}\n",
                st.game_shield_enabled
            ));
            out.push_str(&format!("  game_profiles: {}\n", st.game_profiles));
        }
        None => {
            out.push_str("  daemon_status: offline\n");
            out.push_str("  uptime_secs: N/A\n");
            out.push_str("  resident_memory_mb: N/A\n");
            out.push_str("  avg_key_latency_us: N/A\n");
            out.push_str("  dict_entries: N/A\n");
            out.push_str("  learned_words: N/A\n");
            out.push_str("  custom_snapshot_loaded: N/A\n");
            out.push_str(&format!("  game_profiles: {local_game_profiles}\n"));
        }
    }

    out.push_str(&format!("  config_offline_only: {}\n", config.offline_only));
    out.push_str(&format!("  config_game_shield: {}\n", config.game_shield));
    out.push_str(&format!("  scheme: {}\n", format_scheme(config.scheme)));
    out.push_str(&format!("  fuzzy_pinyin: {}\n", config.fuzzy_pinyin));
    out.push_str(&format!(
        "  enable_typo_correction: {}\n",
        config.enable_typo_correction
    ));
    out.push_str(&format!(
        "  default_mode: {}\n",
        format_input_mode(config.default_mode)
    ));
    out.push_str(&format!(
        "  translate_target_lang: {}\n",
        if config.translate_target_lang.trim().is_empty() {
            "en"
        } else {
            config.translate_target_lang.trim()
        }
    ));
    out.push_str(&format!(
        "  ai_endpoint: {}\n",
        if config.ai_endpoint.trim().is_empty() {
            "<unset>"
        } else {
            config.ai_endpoint.trim()
        }
    ));
    out.push_str(&format!(
        "  ai_model: {}\n",
        if config.ai_model.trim().is_empty() {
            "<unset>"
        } else {
            config.ai_model.trim()
        }
    ));
    out.push_str(&format!(
        "  aux_auto_debounce_ms: {}\n",
        config.aux_auto_debounce_ms
    ));
    out.push_str(&format!(
        "  api_key_status: {}\n",
        if config.has_api_key() {
            "configured"
        } else {
            "not_configured"
        }
    ));

    out
}

pub fn format_scheme(scheme: PinyinScheme) -> &'static str {
    match scheme {
        PinyinScheme::FullPinyin => "full_pinyin",
        PinyinScheme::Xiaohe => "xiaohe",
        PinyinScheme::Ziranma => "ziranma",
        PinyinScheme::Microsoft => "microsoft",
        PinyinScheme::Wubi86 => "wubi86",
        PinyinScheme::JapaneseRomaji => "japanese",
        PinyinScheme::Korean2Set => "korean",
    }
}

pub fn format_input_mode(mode: InputMode) -> &'static str {
    match mode {
        InputMode::Chinese => "chinese",
        InputMode::English => "english",
        InputMode::GamePassThrough => "game_passthrough",
    }
}

fn strip_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_double && !in_single => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn escape_toml_string(val: &str) -> String {
    let mut out = String::with_capacity(val.len());
    for ch in val.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\r' | '\n' => {}
            _ => out.push(ch),
        }
    }
    out
}

fn unescape_toml_string(raw: &str) -> String {
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        let inner = &raw[1..raw.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('\\') => out.push('\\'),
                    Some('"') => out.push('"'),
                    Some('t') => out.push('\t'),
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(ch);
            }
        }
        out
    } else if raw.len() >= 2 && raw.starts_with('\'') && raw.ends_with('\'') {
        raw[1..raw.len() - 1].to_owned()
    } else {
        raw.to_owned()
    }
}

fn parse_bool(val: &str) -> Option<bool> {
    match val.trim().to_ascii_lowercase().as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

fn parse_scheme(val: &str) -> Option<PinyinScheme> {
    match val.trim().to_ascii_lowercase().as_str() {
        "full_pinyin" | "fullpinyin" | "full" => Some(PinyinScheme::FullPinyin),
        "xiaohe" => Some(PinyinScheme::Xiaohe),
        "ziranma" => Some(PinyinScheme::Ziranma),
        "microsoft" | "ms" => Some(PinyinScheme::Microsoft),
        "wubi86" | "wubi" => Some(PinyinScheme::Wubi86),
        "japanese" | "jp" | "romaji" => Some(PinyinScheme::JapaneseRomaji),
        "korean" | "kr" | "hangul" => Some(PinyinScheme::Korean2Set),
        _ => None,
    }
}

fn parse_input_mode(val: &str) -> Option<InputMode> {
    match val.trim().to_ascii_lowercase().as_str() {
        "chinese" | "zh" => Some(InputMode::Chinese),
        "english" | "en" => Some(InputMode::English),
        "game_passthrough" | "game" => Some(InputMode::GamePassThrough),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    use windows::Win32::Security::Cryptography::CryptUnprotectData;

    fn decode_hex_test(hex: &str) -> Vec<u8> {
        assert_eq!(hex.len() % 2, 0);
        let bytes = hex.as_bytes();
        let mut out = Vec::with_capacity(bytes.len() / 2);
        for pair in bytes.chunks_exact(2) {
            let s = std::str::from_utf8(pair).unwrap();
            out.push(u8::from_str_radix(s, 16).unwrap());
        }
        out
    }

    fn dpapi_unprotect_test(cipher: &[u8]) -> Vec<u8> {
        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: cipher.len() as u32,
            pbData: cipher.as_ptr() as *mut u8,
        };
        let mut out_blob = CRYPT_INTEGER_BLOB::default();
        unsafe {
            CryptUnprotectData(
                &in_blob,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
            .expect("CryptUnprotectData");
        }
        let len = out_blob.cbData as usize;
        let _guard = LocalAllocGuard::with_zeroize(out_blob.pbData as *mut c_void, len);
        unsafe { std::slice::from_raw_parts(out_blob.pbData, len) }.to_vec()
    }

    #[test]
    fn config_toml_all_fields_roundtrip_and_atomic_save() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "daimon_settings_cfg_test_{}_{}",
            std::process::id(),
            nonce
        ));

        let hex_cipher = protect_api_key_hex("sk-test-roundtrip-9876543210").expect("protect key");
        let cfg = SettingsConfig {
            offline_only: false,
            game_shield: false,
            scheme: PinyinScheme::Xiaohe,
            fuzzy_pinyin: true,
            enable_typo_correction: false,
            mixed_english: false,
            chinese_punctuation: false,
            special_font: SpecialFontStyle::Script,
            auto_cn_en_space: false,
            follow_system_theme: false,
            show_floating_bar: true,
            default_mode: InputMode::English,
            theme: "aurelia_gold".to_owned(),
            candidate_layout: "vertical".to_owned(),
            caret_smoothness: 3,
            glass_opacity: 68,
            page_size: 9,
            candidate_font_size: 19,
            candidate_radius: 18,
            ai_provider: "openai".to_owned(),
            translate_target_lang: "ja".to_owned(),
            ai_endpoint: "https://api.example.com/v1/chat/completions".to_owned(),
            ai_model: "gpt-4o-mini".to_owned(),
            api_key_dpapi_hex: hex_cipher,
            aux_auto_debounce_ms: 450,
            ai_timeout_ms: 8000,
            ai_continuation_enabled: false,
            ai_cache_enabled: false,
        };

        let toml = cfg.to_toml();
        let parsed = SettingsConfig::parse_toml(&toml);
        assert_eq!(parsed, cfg);

        let saved_path = cfg.save(&dir).expect("atomic save first");
        assert!(saved_path.exists());
        assert_eq!(SettingsConfig::load_or_default(&dir), cfg);

        // Atomic overwrite with modified fields.
        let cfg2 = SettingsConfig {
            offline_only: true,
            game_shield: true,
            scheme: PinyinScheme::Microsoft,
            default_mode: InputMode::Chinese,
            aux_auto_debounce_ms: 0,
            ..cfg
        };
        cfg2.save(&dir).expect("atomic save overwrite");
        assert_eq!(SettingsConfig::load_or_default(&dir), cfg2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dpapi_protect_hides_plaintext_and_has_api_key_is_accurate() {
        let mut cfg = SettingsConfig::default();
        assert!(!cfg.has_api_key());

        cfg.api_key_dpapi_hex = "not-valid-hex!".to_owned();
        assert!(!cfg.has_api_key());

        cfg.api_key_dpapi_hex = "abc".to_owned();
        assert!(!cfg.has_api_key());

        let raw_secret = "sk-daimon-secret-never-store-plaintext-42";
        let mut secret_buf = raw_secret.to_owned();
        cfg.set_api_key_and_zeroize(&mut secret_buf)
            .expect("DPAPI protect should succeed");

        assert!(secret_buf.is_empty());
        assert!(cfg.has_api_key());
        assert!(!cfg.api_key_dpapi_hex.contains(raw_secret));
        assert!(!cfg
            .api_key_dpapi_hex
            .contains(&encode_hex(raw_secret.as_bytes())));

        // Verify Debug formatting never exposes ciphertext or plaintext.
        let dbg_str = format!("{cfg:?}");
        assert!(dbg_str.contains("<configured>"));
        assert!(!dbg_str.contains(raw_secret));
        assert!(!dbg_str.contains(&cfg.api_key_dpapi_hex));

        // Verify DPAPI ciphertext decrypts back to the exact secret.
        let cipher_bytes = decode_hex_test(&cfg.api_key_dpapi_hex);
        let recovered = dpapi_unprotect_test(&cipher_bytes);
        assert_eq!(recovered.as_slice(), raw_secret.as_bytes());

        cfg.clear_api_key();
        assert!(!cfg.has_api_key());
        assert!(protect_api_key_hex("   ").is_err());
    }

    #[test]
    fn dump_dashboard_formats_online_and_offline_without_leaking_key() {
        let raw_secret = "sk-super-secret-dashboard-key";
        let mut cfg = SettingsConfig {
            offline_only: false,
            game_shield: true,
            scheme: PinyinScheme::Ziranma,
            fuzzy_pinyin: true,
            enable_typo_correction: true,
            mixed_english: true,
            chinese_punctuation: true,
            special_font: SpecialFontStyle::Normal,
            auto_cn_en_space: false,
            follow_system_theme: false,
            show_floating_bar: false,
            default_mode: InputMode::Chinese,
            theme: "crimson_obsidian".to_owned(),
            candidate_layout: "horizontal".to_owned(),
            caret_smoothness: 2,
            ai_provider: "openai".to_owned(),
            translate_target_lang: "en".to_owned(),
            ai_endpoint: "https://api.openai.com/v1/chat/completions".to_owned(),
            ai_model: "gpt-4o-mini".to_owned(),
            api_key_dpapi_hex: String::new(),
            aux_auto_debounce_ms: 0,
            ..SettingsConfig::default()
        };
        let mut key_copy = raw_secret.to_owned();
        cfg.set_api_key_and_zeroize(&mut key_copy)
            .expect("protect api key");

        let stats = DaemonStats {
            uptime_secs: 3600,
            working_set_kb: 16_384,
            avg_key_latency_us: 280,
            dict_entries: 12_345,
            learned_words: 99,
            game_profiles: 16,
            offline_only: false,
            game_shield_enabled: true,
            custom_snapshot_loaded: true,
        };

        let data_dir = Path::new(r"D:\DaimonData");
        let pipe = r"\\.\pipe\DaimonImeIpcV1_S1";

        let online_text = format_dashboard_report(&cfg, Some(&stats), data_dir, pipe, 16);
        assert!(online_text.contains("daemon_status: online"));
        assert!(online_text.contains("resident_memory_mb: 16.00"));
        assert!(online_text.contains("avg_key_latency_us: 280"));
        assert!(online_text.contains("dict_entries: 12345"));
        assert!(online_text.contains("learned_words: 99"));
        assert!(online_text.contains("game_profiles: 16"));
        assert!(online_text.contains("scheme: ziranma"));
        assert!(online_text.contains("api_key_status: configured"));
        assert!(!online_text.contains(raw_secret));
        assert!(!online_text.contains(&cfg.api_key_dpapi_hex));

        cfg.clear_api_key();
        let offline_text = format_dashboard_report(&cfg, None, data_dir, pipe, 16);
        assert!(offline_text.contains("daemon_status: offline"));
        assert!(offline_text.contains("resident_memory_mb: N/A"));
        assert!(offline_text.contains("avg_key_latency_us: N/A"));
        assert!(offline_text.contains("dict_entries: N/A"));
        assert!(offline_text.contains("learned_words: N/A"));
        assert!(offline_text.contains("game_profiles: 16"));
        assert!(offline_text.contains("api_key_status: not_configured"));
    }
}
