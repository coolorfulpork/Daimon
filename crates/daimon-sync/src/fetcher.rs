// SPDX-License-Identifier: Apache-2.0
//! Dictionary source configuration, ETag state persistence, offline-mode guard,
//! local source reader, and native WinHTTP HTTPS client for `daimon-sync`.
//!
//! No third-party GPL dictionaries are bundled in source or binaries; external
//! Rime text sources are fetched strictly at runtime from user-configured HTTPS
//! endpoints when `offline_only = false`, or read from an explicit local file
//! via `--source-file`.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplashMode {
    FirstLaunch,
    EveryBoot,
    Silent,
}

impl SplashMode {
    pub fn from_config_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "every_boot" => Self::EveryBoot,
            "silent" => Self::Silent,
            _ => Self::FirstLaunch,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::FirstLaunch => "first_launch",
            Self::EveryBoot => "every_boot",
            Self::Silent => "silent",
        }
    }
}

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::fmt;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_ETAG, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_LAST_MODIFIED,
    WINHTTP_QUERY_STATUS_CODE,
};
use windows::Win32::Storage::FileSystem::{
    MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
};

const CONFIG_FILE_NAME: &str = "config.toml";
const SYNC_SOURCES_FILE_NAME: &str = "sync_sources.toml";
const SYNC_STATE_FILE_NAME: &str = "sync_state.toml";
const CACHE_DIR_NAME: &str = "sync_cache";

/// Maximum payload size accepted per remote dictionary source (128 MiB).
const MAX_REMOTE_PAYLOAD_BYTES: usize = 128 * 1024 * 1024;
/// Maximum payload size accepted per local custom dictionary file (32 MiB).
const MAX_CUSTOM_DICT_BYTES: u64 = 32 * 1024 * 1024;
const CUSTOM_DICTS_DIR_NAME: &str = "custom_dicts";
const WINHTTP_USER_AGENT: &str = concat!("DaimonImeSync/", env!("CARGO_PKG_VERSION"));

static ATOMIC_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Clean default template for `sync_sources.toml` (runtime HTTPS URLs only;
/// zero third-party GPL dictionaries are bundled in source or binaries).
pub const DEFAULT_SYNC_SOURCES_TEMPLATE: &str = "\
# Daimon IME open-source dictionary sync sources (runtime fetch only)\n\
# Primary: jsDelivr CDN (China-friendly) | Fallback: GitHub Raw\n\
\n\
[[sources]]\n\
name = \"rime_ice_8105\"\n\
url = \"https://cdn.jsdelivr.net/gh/iDvel/rime-ice@main/cn_dicts/8105.dict.yaml\"\n\
fallback_url = \"https://raw.githubusercontent.com/iDvel/rime-ice/main/cn_dicts/8105.dict.yaml\"\n\
enabled = true\n\
\n\
[[sources]]\n\
name = \"rime_ice_base\"\n\
url = \"https://cdn.jsdelivr.net/gh/iDvel/rime-ice@main/cn_dicts/base.dict.yaml\"\n\
fallback_url = \"https://raw.githubusercontent.com/iDvel/rime-ice/main/cn_dicts/base.dict.yaml\"\n\
enabled = true\n\
\n\
[[sources]]\n\
name = \"rime_ice_ext\"\n\
url = \"https://cdn.jsdelivr.net/gh/iDvel/rime-ice@main/cn_dicts/ext.dict.yaml\"\n\
fallback_url = \"https://raw.githubusercontent.com/iDvel/rime-ice/main/cn_dicts/ext.dict.yaml\"\n\
enabled = true\n\
\n\
[[sources]]\n\
name = \"rime_ice_others\"\n\
url = \"https://cdn.jsdelivr.net/gh/iDvel/rime-ice@main/cn_dicts/others.dict.yaml\"\n\
fallback_url = \"https://raw.githubusercontent.com/iDvel/rime-ice/main/cn_dicts/others.dict.yaml\"\n\
enabled = true\n\
\n\
[[sources]]\n\
name = \"rime_ice_tencent\"\n\
url = \"https://raw.githubusercontent.com/iDvel/rime-ice/main/cn_dicts/tencent.dict.yaml\"\n\
fallback_url = \"https://cdn.jsdelivr.net/gh/iDvel/rime-ice@main/cn_dicts/tencent.dict.yaml\"\n\
enabled = false\n\
\n\
[[sources]]\n\
name = \"rime_ice_41448\"\n\
url = \"https://cdn.jsdelivr.net/gh/iDvel/rime-ice@main/cn_dicts/41448.dict.yaml\"\n\
fallback_url = \"https://raw.githubusercontent.com/iDvel/rime-ice/main/cn_dicts/41448.dict.yaml\"\n\
enabled = true\n";

/// Ensures `<data_dir>/sync_sources.toml` contains all open-source preset URLs,
/// upgrading legacy 3-source files cleanly while preserving user toggles.
pub fn ensure_default_sources(data_dir: &Path) -> Result<PathBuf, FetchError> {
    let path = data_dir.join(SYNC_SOURCES_FILE_NAME);
    let mut existing = SyncSourcesConfig::load_or_default(data_dir);
    if existing.sources.is_empty() {
        atomic_write(&path, DEFAULT_SYNC_SOURCES_TEMPLATE.as_bytes())?;
        return Ok(path);
    }

    let is_legacy_3 = !existing.sources.iter().any(|s| s.name == "rime_ice_others");
    let defaults = SyncSourcesConfig::parse_toml(DEFAULT_SYNC_SOURCES_TEMPLATE);
    let mut changed = false;

    if is_legacy_3 {
        if let Some(ext) = existing
            .sources
            .iter_mut()
            .find(|s| s.name == "rime_ice_ext" && !s.enabled)
        {
            ext.enabled = true;
            changed = true;
        }
    }
    for def in defaults.sources {
        if !existing.sources.iter().any(|s| s.name == def.name) {
            existing.sources.push(def);
            changed = true;
        }
    }
    // Enable secondary 41448 char tier on upgrade so single-syllable rare chars stay complete.
    if let Some(s41448) = existing
        .sources
        .iter_mut()
        .find(|s| s.name == "rime_ice_41448" && !s.enabled)
    {
        s41448.enabled = true;
        changed = true;
    }
    if changed {
        let mut out = String::from(
            "# Daimon IME open-source dictionary sync sources (runtime fetch only)\n\
             # Primary: jsDelivr CDN (China-friendly) | Fallback: GitHub Raw\n",
        );
        for src in &existing.sources {
            out.push_str("\n[[sources]]\n");
            out.push_str(&format!("name = \"{}\"\n", escape_toml_str(&src.name)));
            out.push_str(&format!("url = \"{}\"\n", escape_toml_str(&src.url)));
            if let Some(ref fb) = src.fallback_url {
                out.push_str(&format!("fallback_url = \"{}\"\n", escape_toml_str(fb)));
            }
            out.push_str(&format!("enabled = {}\n", src.enabled));
        }
        atomic_write(&path, out.as_bytes())?;
    }
    Ok(path)
}

/// Errors produced during configuration reading, local file loading, or HTTPS fetching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    OfflineBlocked,
    InvalidUrl(String),
    HttpStatus(u32),
    PayloadTooLarge(usize),
    InvalidUtf8,
    WinHttp(String),
    Io(String),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OfflineBlocked => write!(f, "network request blocked by offline_only = true"),
            Self::InvalidUrl(msg) => write!(f, "invalid HTTPS source URL: {msg}"),
            Self::HttpStatus(code) => write!(f, "unexpected HTTP status code: {code}"),
            Self::PayloadTooLarge(bytes) => {
                write!(f, "remote payload exceeded safety limit ({bytes} bytes)")
            }
            Self::InvalidUtf8 => write!(f, "source payload is not valid UTF-8"),
            Self::WinHttp(msg) => write!(f, "WinHTTP error: {msg}"),
            Self::Io(msg) => write!(f, "I/O error: {msg}"),
        }
    }
}

impl std::error::Error for FetchError {}

/// Single remote dictionary source entry from `sync_sources.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncSource {
    pub name: String,
    pub url: String,
    pub fallback_url: Option<String>,
    pub enabled: bool,
}

/// Parsed representation of `<data_dir>/sync_sources.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncSourcesConfig {
    pub sources: Vec<SyncSource>,
}

impl SyncSourcesConfig {
    /// Loads `<data_dir>/sync_sources.toml`, returning an empty source list if absent.
    pub fn load_or_default(data_dir: &Path) -> Self {
        let path = data_dir.join(SYNC_SOURCES_FILE_NAME);
        match fs::read_to_string(&path) {
            Ok(content) => Self::parse_toml(&content),
            Err(_) => Self::default(),
        }
    }

    /// Parses a minimal subset of TOML supporting `[[sources]]` tables.
    pub fn parse_toml(content: &str) -> Self {
        let mut sources = Vec::new();
        let mut current: Option<SyncSource> = None;

        for raw_line in content.lines() {
            let line = strip_comment(raw_line).trim();
            if line.is_empty() {
                continue;
            }
            if line == "[[sources]]" || line == "[[source]]" {
                if let Some(src) = current.take() {
                    if !src.url.is_empty() {
                        sources.push(src);
                    }
                }
                current = Some(SyncSource {
                    name: String::new(),
                    url: String::new(),
                    fallback_url: None,
                    enabled: true,
                });
                continue;
            }
            if line.starts_with('[') {
                if let Some(src) = current.take() {
                    if !src.url.is_empty() {
                        sources.push(src);
                    }
                }
                continue;
            }

            let Some((raw_key, raw_val)) = line.split_once('=') else {
                continue;
            };
            let key = raw_key.trim();
            let val = unquote(raw_val.trim());

            if let Some(ref mut src) = current {
                match key {
                    "name" => src.name = val.to_owned(),
                    "url" => src.url = val.to_owned(),
                    "fallback_url" => {
                        src.fallback_url = if val.is_empty() {
                            None
                        } else {
                            Some(val.to_owned())
                        };
                    }
                    "enabled" => {
                        if let Some(b) = parse_bool(val) {
                            src.enabled = b;
                        }
                    }
                    _ => {}
                }
            }
        }

        if let Some(src) = current {
            if !src.url.is_empty() {
                sources.push(src);
            }
        }

        for (idx, src) in sources.iter_mut().enumerate() {
            if src.name.is_empty() {
                src.name = format!("source_{}", idx + 1);
            }
        }

        Self { sources }
    }

    /// Returns enabled sources only.
    pub fn enabled_sources(&self) -> impl Iterator<Item = &SyncSource> {
        self.sources.iter().filter(|s| s.enabled && !s.url.is_empty())
    }
}

/// Cached ETag metadata for a single dictionary source.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceSyncState {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub last_sync_unix: u64,
    pub cached_file: Option<String>,
}

/// Persisted synchronization state stored in `<data_dir>/sync_state.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncState {
    pub last_run_unix: u64,
    pub splash_shown: bool,
    pub sources: BTreeMap<String, SourceSyncState>,
}

impl SyncState {
    /// Loads `<data_dir>/sync_state.toml`, returning an empty state if absent.
    pub fn load_or_default(data_dir: &Path) -> Self {
        let path = data_dir.join(SYNC_STATE_FILE_NAME);
        match fs::read_to_string(&path) {
            Ok(content) => Self::parse_toml(&content),
            Err(_) => Self::default(),
        }
    }

    /// Parses minimal TOML state produced by [`SyncState::to_toml`].
    pub fn parse_toml(content: &str) -> Self {
        let mut state = Self::default();
        let mut current_source: Option<String> = None;

        for raw_line in content.lines() {
            let line = strip_comment(raw_line).trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with("[sources.") && line.ends_with(']') {
                let inner = &line["[sources.".len()..line.len() - 1];
                let name = unquote(inner.trim()).to_owned();
                if !name.is_empty() {
                    state.sources.entry(name.clone()).or_default();
                    current_source = Some(name);
                } else {
                    current_source = None;
                }
                continue;
            }
            if line.starts_with('[') {
                current_source = None;
                continue;
            }

            let Some((raw_key, raw_val)) = line.split_once('=') else {
                continue;
            };
            let key = raw_key.trim();
            let val = unquote_escaped(raw_val.trim());

            match (&current_source, key) {
                (None, "last_run_unix") => {
                    if let Ok(ts) = val.parse::<u64>() {
                        state.last_run_unix = ts;
                    }
                }
                (None, "splash_shown") => {
                    if let Some(b) = parse_bool(&val) {
                        state.splash_shown = b;
                    }
                }
                (Some(name), "etag") => {
                    if let Some(entry) = state.sources.get_mut(name) {
                        entry.etag = if val.is_empty() { None } else { Some(val) };
                    }
                }
                (Some(name), "last_modified") => {
                    if let Some(entry) = state.sources.get_mut(name) {
                        entry.last_modified = if val.is_empty() { None } else { Some(val) };
                    }
                }
                (Some(name), "last_sync_unix") => {
                    if let Some(entry) = state.sources.get_mut(name) {
                        if let Ok(ts) = val.parse::<u64>() {
                            entry.last_sync_unix = ts;
                        }
                    }
                }
                (Some(name), "cached_file") => {
                    if let Some(entry) = state.sources.get_mut(name) {
                        entry.cached_file = if val.is_empty() { None } else { Some(val) };
                    }
                }
                _ => {}
            }
        }

        state
    }

    /// Serializes state into deterministic minimal TOML.
    pub fn to_toml(&self) -> String {
        let mut out = String::new();
        out.push_str("# Daimon IME sync ETag cache state\n");
        out.push_str(&format!("last_run_unix = {}\n", self.last_run_unix));
        out.push_str(&format!("splash_shown = {}\n", self.splash_shown));

        for (name, rec) in &self.sources {
            out.push_str(&format!("\n[sources.\"{}\"]\n", escape_toml_str(name)));
            if let Some(ref etag) = rec.etag {
                out.push_str(&format!("etag = \"{}\"\n", escape_toml_str(etag)));
            }
            if let Some(ref lm) = rec.last_modified {
                out.push_str(&format!("last_modified = \"{}\"\n", escape_toml_str(lm)));
            }
            out.push_str(&format!("last_sync_unix = {}\n", rec.last_sync_unix));
            if let Some(ref cached) = rec.cached_file {
                out.push_str(&format!("cached_file = \"{}\"\n", escape_toml_str(cached)));
            }
        }
        out
    }

    /// Atomically persists `<data_dir>/sync_state.toml`.
    pub fn save(&self, data_dir: &Path) -> Result<PathBuf, FetchError> {
        let path = data_dir.join(SYNC_STATE_FILE_NAME);
        atomic_write(&path, self.to_toml().as_bytes())?;
        Ok(path)
    }
}

/// Outcome of a single conditional HTTPS GET request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpFetchOutcome {
    NotModified,
    Downloaded {
        body: String,
        etag: Option<String>,
        last_modified: Option<String>,
    },
}

/// Aggregated result of fetching local or configured remote dictionary sources.
#[derive(Debug, Clone, Default)]
pub struct FetchSummary {
    pub texts: Vec<String>,
    pub downloaded_count: usize,
    pub not_modified_count: usize,
    pub failed_count: usize,
    pub offline_skipped: bool,
}

/// Reads `offline_only` from `<data_dir>/config.toml`.
///
/// Defaults to `true` when `config.toml` is missing or omits the key so no
/// unexpected network traffic occurs before the user explicitly opts in.
pub fn read_offline_only(data_dir: &Path) -> bool {
    let path = data_dir.join(CONFIG_FILE_NAME);
    let Ok(content) = fs::read_to_string(&path) else {
        return true;
    };
    parse_offline_only(&content)
}

/// Parses `offline_only` from raw `config.toml` text (defaulting to `true`).
pub fn parse_offline_only(content: &str) -> bool {
    let mut offline_only = true;
    for raw_line in content.lines() {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() || line.starts_with('[') {
            continue;
        }
        let Some((raw_key, raw_val)) = line.split_once('=') else {
            continue;
        };
        if raw_key.trim() == "offline_only" {
            if let Some(b) = parse_bool(unquote(raw_val.trim())) {
                offline_only = b;
            }
        }
    }
    offline_only
}

/// Reads `splash_mode` from `<data_dir>/config.toml` (defaults to `SplashMode::FirstLaunch`).
pub fn read_splash_mode(data_dir: &Path) -> SplashMode {
    let path = data_dir.join(CONFIG_FILE_NAME);
    let Ok(content) = fs::read_to_string(&path) else {
        return SplashMode::FirstLaunch;
    };
    parse_splash_mode(&content)
}

/// Parses `splash_mode` from raw `config.toml` text (defaults to `SplashMode::FirstLaunch`).
pub fn parse_splash_mode(content: &str) -> SplashMode {
    let mut mode = SplashMode::FirstLaunch;
    for raw_line in content.lines() {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() || line.starts_with('[') {
            continue;
        }
        let Some((raw_key, raw_val)) = line.split_once('=') else {
            continue;
        };
        if raw_key.trim() == "splash_mode" {
            mode = SplashMode::from_config_str(unquote(raw_val.trim()));
        }
    }
    mode
}

/// Atomically records `splash_shown = true` in `<data_dir>/sync_state.toml`
/// without clobbering existing ETag or run timestamp fields.
#[allow(dead_code)]
pub fn mark_splash_shown(data_dir: &Path) -> Result<PathBuf, FetchError> {
    let mut state = SyncState::load_or_default(data_dir);
    state.splash_shown = true;
    state.save(data_dir)
}

/// Reads `(theme, glass_opacity)` from `<data_dir>/config.toml` so `SyncCard`
/// matches the user's active Daimon skin and glass opacity.
pub fn read_theme_and_opacity(data_dir: &Path) -> (String, u8) {
    let path = data_dir.join(CONFIG_FILE_NAME);
    let Ok(content) = fs::read_to_string(&path) else {
        return ("crimson_obsidian".to_owned(), 82);
    };
    let mut theme = "crimson_obsidian".to_owned();
    let mut opacity = 82u8;
    for raw_line in content.lines() {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() || line.starts_with('[') {
            continue;
        }
        let Some((raw_key, raw_val)) = line.split_once('=') else {
            continue;
        };
        match raw_key.trim() {
            "theme" => {
                let v = unquote(raw_val.trim()).trim();
                if !v.is_empty() {
                    theme = v.to_owned();
                }
            }
            "glass_opacity" => {
                if let Ok(v) = unquote(raw_val.trim()).trim().parse::<u8>() {
                    opacity = v.clamp(50, 95);
                }
            }
            _ => {}
        }
    }
    (theme, opacity)
}

/// Loads cached remote dictionary texts referenced by `sync_state.toml` for all
/// currently enabled sources without performing any network request.
pub fn load_cached_enabled_sources(data_dir: &Path) -> Vec<String> {
    let config = SyncSourcesConfig::load_or_default(data_dir);
    let state = SyncState::load_or_default(data_dir);
    let mut out = Vec::new();
    for src in config.enabled_sources() {
        if let Some(entry) = state.sources.get(&src.name) {
            if let Some(ref rel) = entry.cached_file {
                let path = data_dir.join(rel);
                if let Ok(text) = fs::read_to_string(&path) {
                    out.push(text);
                }
            }
        }
    }
    out
}

/// Loads all user-imported dictionary files from `<data_dir>/custom_dicts/`
/// (`.txt`, `.dict.yaml`, `.yaml`, `.csv`, `.scel`), skipping files larger than 32 MiB.
pub fn load_custom_dicts(data_dir: &Path) -> Vec<String> {
    let dir = data_dir.join(CUSTOM_DICTS_DIR_NAME);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            if !p.is_file() {
                return false;
            }
            let lower = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            lower.ends_with(".txt")
                || lower.ends_with(".dict.yaml")
                || lower.ends_with(".yaml")
                || lower.ends_with(".csv")
                || lower.ends_with(".scel")
        })
        .collect();
    paths.sort();

    let mut texts = Vec::new();
    for p in paths {
        let Ok(meta) = fs::metadata(&p) else {
            continue;
        };
        if meta.len() == 0 || meta.len() > MAX_CUSTOM_DICT_BYTES {
            continue;
        }
        let lower = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if let Ok(raw) = fs::read(&p) {
            if lower.ends_with(".scel") || crate::scel::is_scel_magic(&raw) {
                if let Ok(recs) = crate::scel::parse_scel_bytes(&raw) {
                    let mut buf = String::with_capacity(recs.len() * 24);
                    for r in recs {
                        buf.push_str(&r.word);
                        buf.push('\t');
                        buf.push_str(&r.pinyin);
                        buf.push('\t');
                        buf.push_str(&r.freq.to_string());
                        buf.push('\n');
                    }
                    if !buf.is_empty() {
                        texts.push(buf);
                    }
                }
            } else {
                texts.push(String::from_utf8_lossy(&raw).into_owned());
            }
        }
    }
    texts
}

/// Reads a local Rime dictionary text file directly without network activity.
pub fn load_local_source(path: &Path) -> Result<String, FetchError> {
    fs::read_to_string(path).map_err(|e| FetchError::Io(format!("{}: {e}", path.display())))
}

/// Fetches either the explicit `--source-file` or all enabled remote sources in
/// `<data_dir>/sync_sources.toml`, strictly enforcing `offline_only`.
pub fn fetch_sources(
    data_dir: &Path,
    source_file: Option<&Path>,
    offline_only: bool,
) -> Result<FetchSummary, FetchError> {
    if let Some(local_path) = source_file {
        let text = load_local_source(local_path)?;
        return Ok(FetchSummary {
            texts: vec![text],
            downloaded_count: 1,
            not_modified_count: 0,
            failed_count: 0,
            offline_skipped: false,
        });
    }

    if offline_only {
        return Ok(FetchSummary {
            texts: Vec::new(),
            downloaded_count: 0,
            not_modified_count: 0,
            failed_count: 0,
            offline_skipped: true,
        });
    }

    let config = SyncSourcesConfig::load_or_default(data_dir);
    let enabled: Vec<&SyncSource> = config.enabled_sources().collect();
    if enabled.is_empty() {
        return Ok(FetchSummary::default());
    }

    let mut state = SyncState::load_or_default(data_dir);
    let mut summary = FetchSummary::default();
    let now = now_unix_secs();

    for source in enabled {
        let existing_entry = state.sources.get(&source.name).cloned();
        let existing_etag = existing_entry.as_ref().and_then(|s| s.etag.as_deref());

        let fetch_res = match fetch_https_with_etag(&source.url, existing_etag, offline_only) {
            Ok(outcome) => Ok(outcome),
            Err(FetchError::OfflineBlocked) => Err(FetchError::OfflineBlocked),
            Err(primary_err) => {
                if let Some(ref fb) = source.fallback_url {
                    fetch_https_with_etag(fb, existing_etag, offline_only)
                } else {
                    Err(primary_err)
                }
            }
        };

        match fetch_res {
            Ok(HttpFetchOutcome::Downloaded {
                body,
                etag,
                last_modified,
            }) => {
                let cache_name = sanitize_cache_filename(&source.name);
                let cache_path = data_dir.join(CACHE_DIR_NAME).join(&cache_name);
                let cached_rel = if atomic_write(&cache_path, body.as_bytes()).is_ok() {
                    Some(format!("{CACHE_DIR_NAME}/{cache_name}"))
                } else {
                    None
                };

                state.sources.insert(
                    source.name.clone(),
                    SourceSyncState {
                        etag,
                        last_modified,
                        last_sync_unix: now,
                        cached_file: cached_rel,
                    },
                );
                summary.texts.push(body);
                summary.downloaded_count += 1;
            }
            Ok(HttpFetchOutcome::NotModified) => {
                if let Some(ref entry) = existing_entry {
                    if let Some(ref rel) = entry.cached_file {
                        let cached_path = data_dir.join(rel);
                        if let Ok(cached_text) = fs::read_to_string(&cached_path) {
                            summary.texts.push(cached_text);
                        }
                    }
                }
                let entry = state.sources.entry(source.name.clone()).or_default();
                entry.last_sync_unix = now;
                summary.not_modified_count += 1;
            }
            Err(FetchError::OfflineBlocked) => {
                summary.offline_skipped = true;
                return Ok(summary);
            }
            Err(_) => {
                // Fail-soft per source: reuse cached text if present so one unreachable
                // endpoint does not discard other valid sources.
                if let Some(ref entry) = existing_entry {
                    if let Some(ref rel) = entry.cached_file {
                        let cached_path = data_dir.join(rel);
                        if let Ok(cached_text) = fs::read_to_string(&cached_path) {
                            summary.texts.push(cached_text);
                        }
                    }
                }
                summary.failed_count += 1;
            }
        }
    }

    state.last_run_unix = now;
    let _ = state.save(data_dir);
    Ok(summary)
}

/// Performs a native WinHTTP HTTPS GET request with optional `If-None-Match` ETag header.
///
/// Strictly refuses to initialize WinHTTP when `offline_only == true`.
pub fn fetch_https_with_etag(
    url: &str,
    etag: Option<&str>,
    offline_only: bool,
) -> Result<HttpFetchOutcome, FetchError> {
    if offline_only {
        return Err(FetchError::OfflineBlocked);
    }

    let parsed = parse_https_url(url)?;

    let agent_w = HSTRING::from(WINHTTP_USER_AGENT);
    let session = WinHttpHandle::new(unsafe {
        WinHttpOpen(
            &agent_w,
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    })
    .map_err(|e| FetchError::WinHttp(format!("WinHttpOpen failed: {e}")))?;

    // Resolve: 5s, Connect: 5s, Send: 10s, Receive: 15s.
    unsafe {
        let _ = WinHttpSetTimeouts(session.0, 5_000, 5_000, 10_000, 15_000);
    }

    let host_w = HSTRING::from(parsed.host.as_str());
    let connect = WinHttpHandle::new(unsafe { WinHttpConnect(session.0, &host_w, parsed.port, 0) })
        .map_err(|e| FetchError::WinHttp(format!("WinHttpConnect failed: {e}")))?;

    let verb_w = HSTRING::from("GET");
    let path_w = HSTRING::from(parsed.path_and_query.as_str());
    let request = WinHttpHandle::new(unsafe {
        WinHttpOpenRequest(
            connect.0,
            &verb_w,
            &path_w,
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    })
    .map_err(|e| FetchError::WinHttp(format!("WinHttpOpenRequest failed: {e}")))?;

    if let Some(tag) = etag
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0))
    {
        let header = format!("If-None-Match: {tag}\r\n");
        let header_w: Vec<u16> = header.encode_utf16().collect();
        unsafe {
            WinHttpAddRequestHeaders(
                request.0,
                &header_w,
                WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
            )
            .map_err(|e| FetchError::WinHttp(format!("WinHttpAddRequestHeaders failed: {e}")))?;
        }
    }

    unsafe {
        WinHttpSendRequest(request.0, None, None, 0, 0, 0)
            .map_err(|e| FetchError::WinHttp(format!("WinHttpSendRequest failed: {e}")))?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())
            .map_err(|e| FetchError::WinHttp(format!("WinHttpReceiveResponse failed: {e}")))?;
    }

    let status = query_status_code(request.0)?;
    if status == 304 {
        return Ok(HttpFetchOutcome::NotModified);
    }
    if status != 200 {
        return Err(FetchError::HttpStatus(status));
    }

    let resp_etag = query_optional_header(request.0, WINHTTP_QUERY_ETAG);
    let resp_last_modified = query_optional_header(request.0, WINHTTP_QUERY_LAST_MODIFIED);

    let mut payload = Vec::new();
    loop {
        let mut available = 0u32;
        unsafe {
            WinHttpQueryDataAvailable(request.0, &mut available).map_err(|e| {
                FetchError::WinHttp(format!("WinHttpQueryDataAvailable failed: {e}"))
            })?;
        }
        if available == 0 {
            break;
        }
        let chunk_len = (available as usize).min(65_536);
        if payload.len().saturating_add(chunk_len) > MAX_REMOTE_PAYLOAD_BYTES {
            return Err(FetchError::PayloadTooLarge(
                payload.len().saturating_add(chunk_len),
            ));
        }
        let mut buf = vec![0u8; chunk_len];
        let mut bytes_read = 0u32;
        unsafe {
            WinHttpReadData(
                request.0,
                buf.as_mut_ptr() as *mut c_void,
                chunk_len as u32,
                &mut bytes_read,
            )
            .map_err(|e| FetchError::WinHttp(format!("WinHttpReadData failed: {e}")))?;
        }
        if bytes_read == 0 {
            break;
        }
        payload.extend_from_slice(&buf[..bytes_read as usize]);
    }

    let body = String::from_utf8(payload).map_err(|_| FetchError::InvalidUtf8)?;
    Ok(HttpFetchOutcome::Downloaded {
        body,
        etag: resp_etag,
        last_modified: resp_last_modified,
    })
}

/// Atomically writes `bytes` to `target` via sibling temporary file, flush +
/// `sync_all`, and `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`.
pub fn atomic_write(target: &Path, bytes: &[u8]) -> Result<(), FetchError> {
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| FetchError::Io(format!("create_dir_all {}: {e}", parent.display())))?;
        }
    }

    let seq = ATOMIC_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("daimon_sync");
    let tmp_path = target.with_file_name(format!("{file_name}.tmp.{}.{seq}", std::process::id()));

    let write_res = (|| -> std::io::Result<()> {
        let mut f = File::create(&tmp_path)?;
        f.write_all(bytes)?;
        f.flush()?;
        f.sync_all()?;
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(FetchError::Io(format!(
            "write temp {}: {e}",
            tmp_path.display()
        )));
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
        return Err(FetchError::Io(format!(
            "MoveFileExW {}: {e}",
            target.display()
        )));
    }

    Ok(())
}

struct WinHttpHandle(*mut c_void);

impl WinHttpHandle {
    fn new(raw: *mut c_void) -> Result<Self, windows::core::Error> {
        if raw.is_null() {
            Err(windows::core::Error::from_win32())
        } else {
            Ok(Self(raw))
        }
    }
}

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn query_status_code(request: *mut c_void) -> Result<u32, FetchError> {
    let mut status_code: u32 = 0;
    let mut len: u32 = std::mem::size_of::<u32>() as u32;
    unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status_code as *mut u32 as *mut c_void),
            &mut len,
            std::ptr::null_mut(),
        )
        .map_err(|e| FetchError::WinHttp(format!("WinHttpQueryHeaders(status) failed: {e}")))?;
    }
    Ok(status_code)
}

fn query_optional_header(request: *mut c_void, info_level: u32) -> Option<String> {
    let mut len: u32 = 0;
    let _ = unsafe {
        WinHttpQueryHeaders(
            request,
            info_level,
            PCWSTR::null(),
            None,
            &mut len,
            std::ptr::null_mut(),
        )
    };
    if len == 0 {
        return None;
    }
    let word_count = (len as usize).div_ceil(2);
    let mut buf = vec![0u16; word_count];
    let ok = unsafe {
        WinHttpQueryHeaders(
            request,
            info_level,
            PCWSTR::null(),
            Some(buf.as_mut_ptr() as *mut c_void),
            &mut len,
            std::ptr::null_mut(),
        )
    };
    if ok.is_err() {
        return None;
    }
    let actual_words = (len as usize / 2).min(buf.len());
    let text = String::from_utf16_lossy(&buf[..actual_words]);
    let trimmed = text.trim().trim_end_matches('\0');
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedHttpsUrl {
    host: String,
    port: u16,
    path_and_query: String,
}

fn parse_https_url(raw: &str) -> Result<ParsedHttpsUrl, FetchError> {
    let trimmed = raw.trim();
    let Some(rest) = trimmed.strip_prefix("https://") else {
        return Err(FetchError::InvalidUrl("only https:// URLs are allowed".to_owned()));
    };
    if rest.is_empty() {
        return Err(FetchError::InvalidUrl("missing host".to_owned()));
    }

    let (authority, path_and_query) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };

    if authority.is_empty() || authority.contains('@') {
        return Err(FetchError::InvalidUrl("invalid authority".to_owned()));
    }

    let (host, port) = if let Some((h, p)) = authority.rsplit_once(':') {
        if h.is_empty() {
            return Err(FetchError::InvalidUrl("missing host before port".to_owned()));
        }
        let port_num = p
            .parse::<u16>()
            .map_err(|_| FetchError::InvalidUrl("invalid port".to_owned()))?;
        (h.to_owned(), port_num)
    } else {
        (authority.to_owned(), 443u16)
    };

    if host.contains(char::is_whitespace) {
        return Err(FetchError::InvalidUrl("whitespace in host".to_owned()));
    }

    Ok(ParsedHttpsUrl {
        host,
        port,
        path_and_query: path_and_query.to_owned(),
    })
}

fn sanitize_cache_filename(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(48)
        .collect();
    if safe.is_empty() {
        "source.txt".to_owned()
    } else {
        format!("{safe}.txt")
    }
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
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

fn unquote(val: &str) -> &str {
    if val.len() >= 2
        && ((val.starts_with('"') && val.ends_with('"'))
            || (val.starts_with('\'') && val.ends_with('\'')))
    {
        &val[1..val.len() - 1]
    } else {
        val
    }
}

fn unquote_escaped(val: &str) -> String {
    let inner = unquote(val);
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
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
    out
}

fn escape_toml_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            other => out.push(other),
        }
    }
    out
}

fn parse_bool(val: &str) -> Option<bool> {
    match val.to_ascii_lowercase().as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "daimon_sync_fetch_test_{}_{}_{}",
            std::process::id(),
            nonce,
            tag
        ))
    }

    #[test]
    fn offline_only_defaults_true_and_parses_config_toml() {
        let dir = temp_dir("offline_cfg");
        assert!(read_offline_only(&dir));

        assert!(parse_offline_only(""));
        assert!(parse_offline_only("offline_only = true\n"));
        assert!(!parse_offline_only("offline_only = false # user opt-in\n"));

        atomic_write(&dir.join(CONFIG_FILE_NAME), b"offline_only = false\n").unwrap();
        assert!(!read_offline_only(&dir));

        atomic_write(&dir.join(CONFIG_FILE_NAME), b"offline_only = true\n").unwrap();
        assert!(read_offline_only(&dir));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn offline_only_strictly_blocks_network_requests() {
        let err = fetch_https_with_etag("https://example.invalid/dict.yaml", None, true)
            .expect_err("offline_only=true must reject network request");
        assert_eq!(err, FetchError::OfflineBlocked);

        let dir = temp_dir("offline_guard");
        let sources_toml = r#"
[[sources]]
name = "remote_test"
url = "https://example.invalid/dict.yaml"
enabled = true
"#;
        atomic_write(&dir.join(SYNC_SOURCES_FILE_NAME), sources_toml.as_bytes()).unwrap();

        let summary = fetch_sources(&dir, None, true).expect("offline fetch should succeed safely");
        assert!(summary.offline_skipped);
        assert_eq!(summary.downloaded_count, 0);
        assert!(summary.texts.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn etag_sync_state_atomic_roundtrip() {
        let dir = temp_dir("etag_rt");
        let mut state = SyncState {
            last_run_unix: 1_735_000_000,
            splash_shown: false,
            sources: BTreeMap::new(),
        };
        state.sources.insert(
            "community_base".to_owned(),
            SourceSyncState {
                etag: Some("W/\"abc-123\"".to_owned()),
                last_modified: Some("Mon, 30 Dec 2026 07:00:00 GMT".to_owned()),
                last_sync_unix: 1_735_000_000,
                cached_file: Some("sync_cache/community_base.txt".to_owned()),
            },
        );
        state.sources.insert(
            "extra_terms".to_owned(),
            SourceSyncState {
                etag: Some("\"def456\"".to_owned()),
                last_modified: None,
                last_sync_unix: 1_735_000_123,
                cached_file: None,
            },
        );

        let saved_path = state.save(&dir).expect("atomic save of sync_state.toml");
        assert!(saved_path.exists());

        let reloaded = SyncState::load_or_default(&dir);
        assert_eq!(reloaded, state);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_sources_toml_parses_enabled_and_disabled_entries() {
        let raw = r#"
# User configured dictionary sources
[[sources]]
name = "base"
url = "https://example.invalid/base.dict.yaml"
enabled = true

[[sources]]
name = "disabled_src"
url = "https://example.invalid/disabled.dict.yaml"
enabled = false
"#;
        let cfg = SyncSourcesConfig::parse_toml(raw);
        assert_eq!(cfg.sources.len(), 2);
        let enabled: Vec<&SyncSource> = cfg.enabled_sources().collect();
        assert_eq!(enabled.len(), 1);
        assert_eq!(enabled[0].name, "base");
        assert_eq!(enabled[0].url, "https://example.invalid/base.dict.yaml");
    }

    #[test]
    fn https_url_parser_rejects_non_https_and_accepts_ports() {
        assert!(parse_https_url("http://example.invalid/a.txt").is_err());
        assert!(parse_https_url("ftp://example.invalid/a.txt").is_err());

        let ok = parse_https_url("https://cdn.example.invalid:8443/dicts/core.yaml?v=1").unwrap();
        assert_eq!(ok.host, "cdn.example.invalid");
        assert_eq!(ok.port, 8443);
        assert_eq!(ok.path_and_query, "/dicts/core.yaml?v=1");
    }

    #[test]
    fn splash_mode_config_and_sync_state_splash_shown_roundtrip() {
        let dir = temp_dir("splash_state_rt");
        assert_eq!(read_splash_mode(&dir), SplashMode::FirstLaunch);
        assert_eq!(parse_splash_mode(""), SplashMode::FirstLaunch);
        assert_eq!(
            parse_splash_mode("splash_mode = \"every_boot\" # boot animation\n"),
            SplashMode::EveryBoot
        );
        assert_eq!(
            parse_splash_mode("splash_mode = \"silent\"\n"),
            SplashMode::Silent
        );

        atomic_write(&dir.join(CONFIG_FILE_NAME), b"splash_mode = \"every_boot\"\n").unwrap();
        assert_eq!(read_splash_mode(&dir), SplashMode::EveryBoot);

        // Initial state has splash_shown = false.
        let initial = SyncState::load_or_default(&dir);
        assert!(!initial.splash_shown);

        // Atomic mark_splash_shown persists true and preserves existing fields.
        let mut seeded = SyncState {
            last_run_unix: 1_735_111_222,
            splash_shown: false,
            sources: BTreeMap::new(),
        };
        seeded.sources.insert(
            "core".to_owned(),
            SourceSyncState {
                etag: Some("\"v1\"".to_owned()),
                last_modified: None,
                last_sync_unix: 1_735_111_222,
                cached_file: None,
            },
        );
        seeded.save(&dir).unwrap();

        mark_splash_shown(&dir).expect("mark_splash_shown should succeed atomically");
        let reloaded = SyncState::load_or_default(&dir);
        assert!(reloaded.splash_shown);
        assert_eq!(reloaded.last_run_unix, 1_735_111_222);
        assert_eq!(
            reloaded.sources.get("core").and_then(|s| s.etag.as_deref()),
            Some("\"v1\"")
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
