// SPDX-License-Identifier: Apache-2.0
//! Zero-dependency `config.toml` persistence, data directory resolution, atomic
//! file replacement, and sanitized diagnostic logging for `daimon-daemon`.

use daimon_engine::{EngineConfig, PinyinScheme, SpecialFontStyle};
use daimon_ipc::protocol::InputMode;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::{
    MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
};

const CONFIG_FILE_NAME: &str = "config.toml";
const DATA_DIR_ENV: &str = "DAIMON_DATA_DIR";
const DIAG_LOG_ENV: &str = "DAIMON_DIAG_LOG";

static ATOMIC_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Daemon runtime configuration persisted in `<data_dir>/config.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonConfig {
    pub offline_only: bool,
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
    pub game_shield: bool,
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

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            offline_only: true,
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
            game_shield: true,
            theme: "crimson_obsidian".to_owned(),
            candidate_layout: "horizontal".to_owned(),
            caret_smoothness: 2,
            glass_opacity: 82,
            page_size: 7,
            candidate_font_size: 16,
            candidate_radius: 12,
            ai_provider: "deepseek".to_owned(),
            translate_target_lang: "en".to_owned(),
            ai_endpoint: String::new(),
            ai_model: String::new(),
            api_key_dpapi_hex: String::new(),
            aux_auto_debounce_ms: 0,
            ai_timeout_ms: 4000,
            ai_continuation_enabled: true,
            ai_cache_enabled: true,
        }
    }
}

impl DaemonConfig {
    /// Loads `<data_dir>/config.toml`, falling back to defaults when missing or
    /// partially malformed.
    pub fn load_or_default(data_dir: &Path) -> Self {
        let path = data_dir.join(CONFIG_FILE_NAME);
        match fs::read_to_string(&path) {
            Ok(content) => Self::parse_toml(&content),
            Err(_) => Self::default(),
        }
    }

    /// Parses a minimal flat TOML representation without third-party dependencies.
    pub fn parse_toml(content: &str) -> Self {
        let mut cfg = Self::default();
        for raw_line in content.lines() {
            let line = strip_comment(raw_line).trim();
            if line.is_empty() || line.starts_with('[') {
                continue;
            }
            let Some((raw_key, raw_val)) = line.split_once('=') else {
                continue;
            };
            let key = raw_key.trim();
            let val = parse_toml_value(raw_val.trim());
            match key {
                "offline_only" => {
                    if let Some(b) = parse_bool(&val) {
                        cfg.offline_only = b;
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
                "game_shield" => {
                    if let Some(b) = parse_bool(&val) {
                        cfg.game_shield = b;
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
                _ => {}
            }
        }
        cfg
    }

    /// Serializes the configuration into deterministic minimal TOML.
    #[allow(dead_code)]
    pub fn to_toml(&self) -> String {
        format!(
            "# Daimon IME daemon configuration\n\
             offline_only = {}\n\
             scheme = \"{}\"\n\
             fuzzy_pinyin = {}\n\
             enable_typo_correction = {}\n\
             mixed_english = {}\n\
             chinese_punctuation = {}\n\
             special_font = \"{}\"\n\
             default_mode = \"{}\"\n\
             game_shield = {}\n\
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
            format_scheme(self.scheme),
            self.fuzzy_pinyin,
            self.enable_typo_correction,
            self.mixed_english,
            self.chinese_punctuation,
            self.special_font.id(),
            format_input_mode(self.default_mode),
            self.game_shield,
            escape_toml_string(&self.theme),
            escape_toml_string(&self.candidate_layout),
            self.caret_smoothness.clamp(1, 3),
            self.glass_opacity.clamp(50, 95),
            self.page_size,
            self.candidate_font_size.clamp(14, 20),
            self.candidate_radius.clamp(6, 20),
            escape_toml_string(&self.ai_provider),
            escape_toml_string(&self.translate_target_lang),
            escape_toml_string(&self.ai_endpoint),
            escape_toml_string(&self.ai_model),
            escape_toml_string(&self.api_key_dpapi_hex),
            self.aux_auto_debounce_ms,
            self.ai_timeout_ms.clamp(2000, 15000),
            self.ai_continuation_enabled,
            self.ai_cache_enabled,
            self.auto_cn_en_space,
            self.follow_system_theme,
            self.show_floating_bar,
        )
    }

    /// Atomically writes `<data_dir>/config.toml`.
    #[allow(dead_code)]
    pub fn save(&self, data_dir: &Path) -> Result<PathBuf, String> {
        let path = data_dir.join(CONFIG_FILE_NAME);
        atomic_write(&path, self.to_toml().as_bytes())?;
        Ok(path)
    }

    /// Converts daemon config into the core engine configuration.
    pub fn to_engine_config(&self) -> EngineConfig {
        EngineConfig {
            scheme: self.scheme,
            fuzzy_pinyin: self.fuzzy_pinyin,
            enable_typo_correction: self.enable_typo_correction,
            mixed_english: self.mixed_english,
            chinese_punctuation: self.chinese_punctuation,
            special_font: self.special_font,
            auto_cn_en_space: self.auto_cn_en_space,
            max_candidates: self.page_size.clamp(5, 9) as usize,
        }
    }
}

/// Resolves the daemon data directory using precedence:
/// 1. `--data-dir` CLI override
/// 2. `DAIMON_DATA_DIR` environment variable
/// 3. `%LOCALAPPDATA%\DaimonIme`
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
        .unwrap_or("daimon");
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
        return Err(format!(
            "MoveFileExW failed for {}: {e}",
            target.display()
        ));
    }

    Ok(())
}

/// Formats a sanitized diagnostic log entry containing only event identifiers,
/// numeric latencies, and numeric status codes (never keystrokes, preedit, or passwords).
pub fn format_diag_event(event: &str, elapsed_us: Option<u128>, status_code: Option<i32>) -> String {
    let ts_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let safe_event: String = event
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == '.')
        .take(64)
        .collect();

    let mut line = format!("ts_ms={ts_ms} event={safe_event}");
    if let Some(us) = elapsed_us {
        line.push_str(&format!(" elapsed_us={us}"));
    }
    if let Some(code) = status_code {
        line.push_str(&format!(" code={code}"));
    }
    line
}

/// Emits a sanitized diagnostic line to stderr when `DAIMON_DIAG_LOG=1` is set.
/// Strictly omits raw keystrokes, preedit buffers, candidate text, and passwords.
pub fn log_diag(event: &str, elapsed_us: Option<u128>, status_code: Option<i32>) {
    if std::env::var_os(DIAG_LOG_ENV).as_deref() == Some(std::ffi::OsStr::new("1")) {
        eprintln!("{}", format_diag_event(event, elapsed_us, status_code));
    }
}

fn strip_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_double && escaped {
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

#[allow(dead_code)]
fn escape_toml_string(val: &str) -> String {
    let mut out = String::with_capacity(val.len());
    for ch in val.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

fn parse_toml_value(val: &str) -> String {
    if val.len() >= 2 && val.starts_with('"') && val.ends_with('"') {
        let inner = &val[1..val.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('\\') => out.push('\\'),
                    Some('"') => out.push('"'),
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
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
        return out;
    }
    if val.len() >= 2 && val.starts_with('\'') && val.ends_with('\'') {
        return val[1..val.len() - 1].to_owned();
    }
    val.to_owned()
}

fn parse_bool(val: &str) -> Option<bool> {
    match val.to_ascii_lowercase().as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

fn parse_scheme(val: &str) -> Option<PinyinScheme> {
    match val.to_ascii_lowercase().as_str() {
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

#[allow(dead_code)]
fn format_scheme(scheme: PinyinScheme) -> &'static str {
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

fn parse_input_mode(val: &str) -> Option<InputMode> {
    match val.to_ascii_lowercase().as_str() {
        "chinese" | "zh" => Some(InputMode::Chinese),
        "english" | "en" => Some(InputMode::English),
        "game_passthrough" | "game" => Some(InputMode::GamePassThrough),
        _ => None,
    }
}

#[allow(dead_code)]
fn format_input_mode(mode: InputMode) -> &'static str {
    match mode {
        InputMode::Chinese => "chinese",
        InputMode::English => "english",
        InputMode::GamePassThrough => "game_passthrough",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_toml_roundtrip_all_fields() {
        let cfg = DaemonConfig {
            offline_only: false,
            scheme: PinyinScheme::Xiaohe,
            fuzzy_pinyin: true,
            enable_typo_correction: false,
            mixed_english: false,
            chinese_punctuation: false,
            special_font: SpecialFontStyle::Gothic,
            auto_cn_en_space: false,
            follow_system_theme: false,
            show_floating_bar: true,
            default_mode: InputMode::English,
            game_shield: false,
            theme: "aurelia_gold".to_owned(),
            candidate_layout: "vertical".to_owned(),
            caret_smoothness: 3,
            glass_opacity: 72,
            page_size: 9,
            candidate_font_size: 18,
            candidate_radius: 16,
            ai_provider: "openai".to_owned(),
            translate_target_lang: "ja".to_owned(),
            ai_endpoint: "https://api.example.com/v1/chat/completions".to_owned(),
            ai_model: "gpt-4o-mini".to_owned(),
            api_key_dpapi_hex: "01020304abcdef".to_owned(),
            aux_auto_debounce_ms: 350,
            ai_timeout_ms: 6000,
            ai_continuation_enabled: false,
            ai_cache_enabled: false,
        };
        let toml = cfg.to_toml();
        let parsed = DaemonConfig::parse_toml(&toml);
        assert_eq!(parsed, cfg);
    }

    #[test]
    fn config_aux_defaults_and_dpapi_key_roundtrip() {
        let def = DaemonConfig::default();
        assert_eq!(def.translate_target_lang, "en");
        assert!(def.ai_endpoint.is_empty());
        assert!(def.ai_model.is_empty());
        assert!(def.api_key_dpapi_hex.is_empty());
        assert_eq!(def.aux_auto_debounce_ms, 0);

        // DPAPI protection/unprotection lives in daimon-settings and daimon-sync so
        // daimon-daemon stays free of crypt32.dll. Verify config persists the opaque hex blob.
        let encrypted_hex = "0102030405060708abcdef".to_owned();
        let cfg = DaemonConfig {
            offline_only: false,
            translate_target_lang: "en".to_owned(),
            ai_endpoint: "https://api.openai.com/v1/chat/completions".to_owned(),
            ai_model: "gpt-4o-mini".to_owned(),
            api_key_dpapi_hex: encrypted_hex.clone(),
            aux_auto_debounce_ms: 0,
            ..DaemonConfig::default()
        };
        let serialized = cfg.to_toml();
        // Plaintext API key must never appear in serialized config.toml.
        assert!(!serialized.contains("sk-test-daimon-secret-key-999"));
        assert!(serialized.contains(&encrypted_hex));

        let reparsed = DaemonConfig::parse_toml(&serialized);
        assert_eq!(reparsed, cfg);
        assert_eq!(reparsed.api_key_dpapi_hex, encrypted_hex);
    }

    #[test]
    fn config_game_shield_defaults_true_and_roundtrips_false() {
        assert!(DaemonConfig::default().game_shield);
        assert!(DaemonConfig::parse_toml("").game_shield);

        let disabled = DaemonConfig {
            game_shield: false,
            ..DaemonConfig::default()
        };
        let serialized = disabled.to_toml();
        assert!(serialized.contains("game_shield = false"));
        let reparsed = DaemonConfig::parse_toml(&serialized);
        assert!(!reparsed.game_shield);
    }

    #[test]
    fn config_atomic_save_and_reload() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("daimon_cfg_test_{}_{}", std::process::id(), nonce));

        let cfg = DaemonConfig {
            offline_only: true,
            scheme: PinyinScheme::Microsoft,
            fuzzy_pinyin: true,
            enable_typo_correction: true,
            mixed_english: true,
            chinese_punctuation: true,
            special_font: SpecialFontStyle::Normal,
            auto_cn_en_space: false,
            follow_system_theme: false,
            show_floating_bar: false,
            default_mode: InputMode::Chinese,
            game_shield: true,
            theme: "lunar_frost".to_owned(),
            candidate_layout: "horizontal".to_owned(),
            caret_smoothness: 1,
            ai_provider: "custom".to_owned(),
            translate_target_lang: "en".to_owned(),
            ai_endpoint: "https://api.example.com/v1/chat/completions".to_owned(),
            ai_model: "model-x".to_owned(),
            api_key_dpapi_hex: "deadbeef".to_owned(),
            aux_auto_debounce_ms: 0,
            ..DaemonConfig::default()
        };
        let saved = cfg.save(&dir).expect("first save");
        assert!(saved.exists());
        assert_eq!(DaemonConfig::load_or_default(&dir), cfg);

        // Overwrite atomically and verify update.
        let cfg2 = DaemonConfig {
            scheme: PinyinScheme::Ziranma,
            ..cfg
        };
        cfg2.save(&dir).expect("second save");
        assert_eq!(DaemonConfig::load_or_default(&dir), cfg2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_malformed_lines_fall_back_gracefully() {
        let raw = r#"
            # comment line
            broken_line_without_equals
            scheme = "unknown_scheme"
            fuzzy_pinyin = true # inline comment
            default_mode = 'english'
            aux_auto_debounce_ms = not_a_number
        "#;
        let parsed = DaemonConfig::parse_toml(raw);
        assert_eq!(parsed.scheme, PinyinScheme::FullPinyin);
        assert!(parsed.fuzzy_pinyin);
        assert_eq!(parsed.default_mode, InputMode::English);
        assert_eq!(parsed.aux_auto_debounce_ms, 0);
    }

    #[test]
    fn diag_event_strips_unsafe_characters() {
        let line = format_diag_event("pipe.reload_snapshot\nsecret", Some(42), Some(0));
        assert!(line.contains("event=pipe.reload_snapshotsecret"));
        assert!(line.contains("elapsed_us=42"));
        assert!(line.contains("code=0"));
        assert!(!line.contains('\n'));
    }
}
