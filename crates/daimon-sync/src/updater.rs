// SPDX-License-Identifier: Apache-2.0
//! Multi-channel update checker executed via `daimon-sync.exe --check-update`.
//!
//! Keeps `daimon-settings.exe` and `daimon-daemon.exe` completely free of network
//! DLL imports. Strictly respects `offline_only == true` in `config.toml`.
//! When online, falls back cleanly across:
//! 1. GitHub Releases API (`api.github.com`)
//! 2. jsDelivr CDN (`cdn.jsdelivr.net`)
//! 3. Fastly jsDelivr CDN (`fastly.jsdelivr.net`)
//! 4. GitHub Raw manifest (`raw.githubusercontent.com`)

use crate::fetcher::{atomic_write, read_offline_only};
use std::ffi::c_void;
use std::path::Path;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_FLAG_SECURE, WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

const MAX_RESPONSE_BYTES: usize = 256 * 1024;
const MAX_JSON_DEPTH: usize = 32;
const HTTP_TIMEOUT_MS: i32 = 4_000;
const RESULT_FILE: &str = "update_check_result.ini";
const NOTICE_FILE: &str = "update_notice.ini";
const DEFAULT_RELEASES_URL: &str = "https://github.com/coolorfulpork/Daimon/releases";

const CHANNELS: &[(&str, &str, ChannelKind)] = &[
    (
        "GitHub API",
        "https://api.github.com/repos/coolorfulpork/Daimon/releases/latest",
        ChannelKind::GitHubReleaseApi,
    ),
    (
        "jsDelivr CDN",
        "https://cdn.jsdelivr.net/gh/coolorfulpork/Daimon@main/version.json",
        ChannelKind::VersionManifest,
    ),
    (
        "Fastly jsDelivr",
        "https://fastly.jsdelivr.net/gh/coolorfulpork/Daimon@main/version.json",
        ChannelKind::VersionManifest,
    ),
    (
        "GitHub Raw",
        "https://raw.githubusercontent.com/coolorfulpork/Daimon/main/version.json",
        ChannelKind::VersionManifest,
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChannelKind {
    GitHubReleaseApi,
    VersionManifest,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub title_zh: String,
    pub title_en: String,
    pub notes_zh: String,
    pub notes_en: String,
    pub download_url: String,
    pub mirror_url: String,
    pub source: String,
}

struct WinHttpGuard(*mut c_void);

impl Drop for WinHttpGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

pub fn is_safe_https_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.len() > 512 || !trimmed.starts_with("https://") {
        return false;
    }
    let after_scheme = &trimmed["https://".len()..];
    let host_end = after_scheme.find('/').unwrap_or(after_scheme.len());
    let host = &after_scheme[..host_end];
    if host.is_empty() || host.contains('@') {
        return false;
    }
    !trimmed
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>'))
}

fn parse_https_host_path(url: &str) -> Option<(String, String, u16)> {
    if !is_safe_https_url(url) {
        return None;
    }
    let rest = &url["https://".len()..];
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().ok()?),
        None => (authority, 443),
    };
    if host.is_empty() {
        return None;
    }
    Some((host.to_owned(), path.to_owned(), port))
}

fn parse_semver(raw: &str) -> Option<(u32, u32, u32)> {
    let s = raw.trim().trim_start_matches(['v', 'V']);
    let core = s.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(remote: &str, current: &str) -> bool {
    match (parse_semver(remote), parse_semver(current)) {
        (Some(r), Some(c)) => r > c,
        _ => false,
    }
}

#[derive(Debug, Clone)]
enum JsonVal {
    Null,
    Bool,
    Num,
    Str(String),
    Arr(Vec<JsonVal>),
    Obj(Vec<(String, JsonVal)>),
}

impl JsonVal {
    fn get(&self, key: &str) -> Option<&JsonVal> {
        match self {
            JsonVal::Obj(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            JsonVal::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    fn as_arr(&self) -> Option<&[JsonVal]> {
        match self {
            JsonVal::Arr(a) => Some(a.as_slice()),
            _ => None,
        }
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn parse_val(&mut self, depth: usize) -> Option<JsonVal> {
        if depth > MAX_JSON_DEPTH {
            return None;
        }
        self.skip_ws();
        let b = *self.bytes.get(self.pos)?;
        match b {
            b'"' => self.parse_str().map(JsonVal::Str),
            b'{' => {
                self.pos += 1;
                let mut fields = Vec::new();
                self.skip_ws();
                if self.bytes.get(self.pos) == Some(&b'}') {
                    self.pos += 1;
                    return Some(JsonVal::Obj(fields));
                }
                loop {
                    self.skip_ws();
                    let k = self.parse_str()?;
                    self.skip_ws();
                    if self.bytes.get(self.pos) != Some(&b':') {
                        return None;
                    }
                    self.pos += 1;
                    let v = self.parse_val(depth + 1)?;
                    fields.push((k, v));
                    self.skip_ws();
                    match self.bytes.get(self.pos)? {
                        b',' => self.pos += 1,
                        b'}' => {
                            self.pos += 1;
                            return Some(JsonVal::Obj(fields));
                        }
                        _ => return None,
                    }
                }
            }
            b'[' => {
                self.pos += 1;
                let mut items = Vec::new();
                self.skip_ws();
                if self.bytes.get(self.pos) == Some(&b']') {
                    self.pos += 1;
                    return Some(JsonVal::Arr(items));
                }
                loop {
                    let v = self.parse_val(depth + 1)?;
                    items.push(v);
                    self.skip_ws();
                    match self.bytes.get(self.pos)? {
                        b',' => self.pos += 1,
                        b']' => {
                            self.pos += 1;
                            return Some(JsonVal::Arr(items));
                        }
                        _ => return None,
                    }
                }
            }
            b't' if self.bytes[self.pos..].starts_with(b"true") => {
                self.pos += 4;
                Some(JsonVal::Bool)
            }
            b'f' if self.bytes[self.pos..].starts_with(b"false") => {
                self.pos += 5;
                Some(JsonVal::Bool)
            }
            b'n' if self.bytes[self.pos..].starts_with(b"null") => {
                self.pos += 4;
                Some(JsonVal::Null)
            }
            b'-' | b'0'..=b'9' => {
                while self.pos < self.bytes.len()
                    && matches!(self.bytes[self.pos], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
                {
                    self.pos += 1;
                }
                Some(JsonVal::Num)
            }
            _ => None,
        }
    }

    fn parse_str(&mut self) -> Option<String> {
        if self.bytes.get(self.pos) != Some(&b'"') {
            return None;
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            self.pos += 1;
            if b == b'"' {
                return Some(out);
            }
            if b == b'\\' {
                let esc = *self.bytes.get(self.pos)?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'u' => {
                        let hex = self.bytes.get(self.pos..self.pos + 4)?;
                        self.pos += 4;
                        let code = u16::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?;
                        if (0xD800..=0xDBFF).contains(&code)
                            && self.bytes.get(self.pos..self.pos + 2) == Some(b"\\u")
                        {
                            let low_hex = self.bytes.get(self.pos + 2..self.pos + 6)?;
                            let low = u16::from_str_radix(std::str::from_utf8(low_hex).ok()?, 16).ok()?;
                            if (0xDC00..=0xDFFF).contains(&low) {
                                self.pos += 6;
                                let scalar = 0x10000
                                    + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                                if let Some(ch) = char::from_u32(scalar) {
                                    out.push(ch);
                                }
                                continue;
                            }
                        }
                        if let Some(ch) = char::from_u32(code as u32) {
                            out.push(ch);
                        }
                    }
                    _ => return None,
                }
            } else {
                // Decode UTF-8 multi-byte sequence cleanly.
                let start = self.pos - 1;
                let width = match b {
                    0x00..=0x7F => 1,
                    0xC0..=0xDF => 2,
                    0xE0..=0xEF => 3,
                    0xF0..=0xF7 => 4,
                    _ => return None,
                };
                let end = start + width;
                let s = std::str::from_utf8(self.bytes.get(start..end)?).ok()?;
                out.push_str(s);
                self.pos = end;
            }
        }
        None
    }
}

fn summarize_release_body(body: &str, max_chars: usize) -> String {
    let cleaned: String = body
        .lines()
        .map(|l| l.trim().trim_start_matches(['#', '-', '*', '>']).trim())
        .filter(|l| !l.is_empty())
        .take(2)
        .collect::<Vec<_>>()
        .join("\n");
    let mut out = String::new();
    for ch in cleaned.chars().take(max_chars) {
        out.push(ch);
    }
    if cleaned.chars().count() > max_chars {
        out.push('…');
    }
    out
}

pub fn parse_github_release_json(json: &str, source: &str) -> Option<ReleaseInfo> {
    let root = JsonParser::new(json).parse_val(0)?;
    let tag = root.get("tag_name")?.as_str()?.trim();
    if parse_semver(tag).is_none() {
        return None;
    }
    let html_url = root
        .get("html_url")
        .and_then(JsonVal::as_str)
        .filter(|u| is_safe_https_url(u))
        .unwrap_or(DEFAULT_RELEASES_URL);
    let body = root.get("body").and_then(JsonVal::as_str).unwrap_or("");
    let setup_url = root
        .get("assets")
        .and_then(JsonVal::as_arr)
        .and_then(|assets| {
            assets.iter().find_map(|a| {
                let name = a.get("name")?.as_str()?;
                if name.ends_with(".exe") && name.contains("Setup") {
                    a.get("browser_download_url")
                        .and_then(JsonVal::as_str)
                        .filter(|u| is_safe_https_url(u))
                } else {
                    None
                }
            })
        });
    let download_url = setup_url.unwrap_or(html_url).to_owned();
    let mirror_url = setup_url
        .map(|u| format!("https://ghfast.top/{u}"))
        .filter(|u| is_safe_https_url(u))
        .unwrap_or_default();
    let ver = format!("v{}", tag.trim_start_matches(['v', 'V']));
    let summary = summarize_release_body(body, 96);
    let notes_zh = if summary.is_empty() {
        format!("发现新版本 {ver}，可前往发行页或使用加速镜像下载。")
    } else {
        summary.clone()
    };
    let notes_en = if summary.is_empty() {
        format!("New version {ver} is available via GitHub or CDN mirror.")
    } else {
        summary
    };
    Some(ReleaseInfo {
        title_zh: format!("Daimon IME {ver}"),
        title_en: format!("Daimon IME {ver}"),
        version: ver,
        notes_zh,
        notes_en,
        download_url,
        mirror_url,
        source: source.to_owned(),
    })
}

pub fn parse_version_manifest_json(json: &str, source: &str) -> Option<ReleaseInfo> {
    let root = JsonParser::new(json).parse_val(0)?;
    let raw_ver = root.get("version")?.as_str()?.trim();
    if parse_semver(raw_ver).is_none() {
        return None;
    }
    let ver = format!("v{}", raw_ver.trim_start_matches(['v', 'V']));
    let title_zh = root
        .get("title_zh")
        .and_then(JsonVal::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("Daimon IME {ver}"));
    let title_en = root
        .get("title_en")
        .and_then(JsonVal::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("Daimon IME {ver}"));
    let notes_zh = root
        .get("notes_zh")
        .and_then(JsonVal::as_str)
        .unwrap_or("发现新版本，可通过 GitHub 或镜像源下载更新。")
        .to_owned();
    let notes_en = root
        .get("notes_en")
        .and_then(JsonVal::as_str)
        .unwrap_or("A newer release is available via GitHub or CDN mirror.")
        .to_owned();
    let download_url = root
        .get("download_url")
        .and_then(JsonVal::as_str)
        .filter(|u| is_safe_https_url(u))
        .or_else(|| {
            root.get("github_url")
                .and_then(JsonVal::as_str)
                .filter(|u| is_safe_https_url(u))
        })
        .unwrap_or(DEFAULT_RELEASES_URL)
        .to_owned();
    let mirror_url = root
        .get("mirror_urls")
        .and_then(JsonVal::as_arr)
        .and_then(|arr| {
            arr.iter()
                .filter_map(JsonVal::as_str)
                .find(|u| is_safe_https_url(u))
        })
        .unwrap_or("")
        .to_owned();
    Some(ReleaseInfo {
        version: ver,
        title_zh,
        title_en,
        notes_zh,
        notes_en,
        download_url,
        mirror_url,
        source: source.to_owned(),
    })
}

fn http_get_https(url: &str) -> Result<String, String> {
    let (host, path, port) = parse_https_host_path(url).ok_or_else(|| "invalid url".to_owned())?;
    let ua = HSTRING::from(format!("DaimonImeSync/{}", env!("CARGO_PKG_VERSION")));
    let host_w = HSTRING::from(host);
    let path_w = HSTRING::from(path);

    let session = unsafe {
        WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    };
    if session.is_null() {
        return Err("WinHttpOpen failed".to_owned());
    }
    let _session_guard = WinHttpGuard(session);

    unsafe {
        let _ = WinHttpSetTimeouts(
            session,
            HTTP_TIMEOUT_MS,
            HTTP_TIMEOUT_MS,
            HTTP_TIMEOUT_MS,
            HTTP_TIMEOUT_MS,
        );
        let policy = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
        let _ = WinHttpSetOption(
            Some(session),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(std::slice::from_raw_parts(
                (&policy as *const u32).cast::<u8>(),
                std::mem::size_of::<u32>(),
            )),
        );
    }

    let conn = unsafe { WinHttpConnect(session, PCWSTR(host_w.as_ptr()), port, 0) };
    if conn.is_null() {
        return Err("connect failed".to_owned());
    }
    let _conn_guard = WinHttpGuard(conn);

    let req = unsafe {
        WinHttpOpenRequest(
            conn,
            w!("GET"),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    };
    if req.is_null() {
        return Err("open request failed".to_owned());
    }
    let _req_guard = WinHttpGuard(req);

    unsafe {
        WinHttpSendRequest(req, None, None, 0, 0, 0).map_err(|_| "send failed".to_owned())?;
        WinHttpReceiveResponse(req, std::ptr::null_mut())
            .map_err(|_| "receive failed".to_owned())?;
    }

    let mut status = 0u32;
    let mut status_len = std::mem::size_of::<u32>() as u32;
    unsafe {
        WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status as *mut u32).cast::<c_void>()),
            &mut status_len,
            std::ptr::null_mut(),
        )
        .map_err(|_| "query status failed".to_owned())?;
    }
    if !(200..300).contains(&status) {
        return Err(format!("HTTP {status}"));
    }

    let mut buf = Vec::with_capacity(8192);
    loop {
        let mut avail = 0u32;
        if unsafe { WinHttpQueryDataAvailable(req, &mut avail) }.is_err() || avail == 0 {
            break;
        }
        let chunk_len = (avail as usize).min(MAX_RESPONSE_BYTES.saturating_sub(buf.len()));
        if chunk_len == 0 {
            break;
        }
        let mut chunk = vec![0u8; chunk_len];
        let mut read = 0u32;
        if unsafe { WinHttpReadData(req, chunk.as_mut_ptr().cast::<c_void>(), chunk_len as u32, &mut read) }.is_err()
            || read == 0
        {
            break;
        }
        buf.extend_from_slice(&chunk[..read as usize]);
        if buf.len() >= MAX_RESPONSE_BYTES {
            break;
        }
    }
    String::from_utf8(buf).map_err(|_| "invalid utf8".to_owned())
}

fn sanitize_ini_value(s: &str) -> String {
    s.replace('\r', "").replace('\n', "\\n")
}

fn write_result(data_dir: &Path, status: &str, version: &str, source: &str, error: &str) {
    let body = format!(
        "status={}\nversion={}\nsource={}\nerror={}\n",
        sanitize_ini_value(status),
        sanitize_ini_value(version),
        sanitize_ini_value(source),
        sanitize_ini_value(error),
    );
    let _ = atomic_write(&data_dir.join(RESULT_FILE), body.as_bytes());
}

fn write_notice(data_dir: &Path, info: &ReleaseInfo) {
    let body = format!(
        "version={}\ntitle_zh={}\ntitle_en={}\nnotes_zh={}\nnotes_en={}\ndownload_url={}\nmirror_url={}\nsource={}\ndismissed=false\n",
        sanitize_ini_value(&info.version),
        sanitize_ini_value(&info.title_zh),
        sanitize_ini_value(&info.title_en),
        sanitize_ini_value(&info.notes_zh),
        sanitize_ini_value(&info.notes_en),
        sanitize_ini_value(&info.download_url),
        sanitize_ini_value(&info.mirror_url),
        sanitize_ini_value(&info.source),
    );
    let _ = atomic_write(&data_dir.join(NOTICE_FILE), body.as_bytes());
}

/// Checks GitHub API then CDN mirrors for a newer Daimon IME release and writes
/// `update_check_result.ini` (plus `update_notice.ini` when an update is found).
pub fn run_check_update(data_dir: &Path, force_online: bool) -> i32 {
    let _ = std::fs::create_dir_all(data_dir);
    if !force_online && read_offline_only(data_dir) {
        write_result(data_dir, "offline_blocked", "", "", "offline mode enabled");
        return 0;
    }

    let current = env!("CARGO_PKG_VERSION");
    let mut last_err = String::new();
    for &(source, url, kind) in CHANNELS {
        match http_get_https(url) {
            Ok(body) => {
                let parsed = match kind {
                    ChannelKind::GitHubReleaseApi => parse_github_release_json(&body, source),
                    ChannelKind::VersionManifest => parse_version_manifest_json(&body, source),
                };
                if let Some(info) = parsed {
                    if is_newer_version(&info.version, current) {
                        write_notice(data_dir, &info);
                        write_result(data_dir, "update_available", &info.version, source, "");
                    } else {
                        write_result(data_dir, "up_to_date", &info.version, source, "");
                    }
                    return 0;
                }
                last_err = format!("{source}: invalid payload");
            }
            Err(e) => {
                last_err = format!("{source}: {e}");
            }
        }
    }

    write_result(data_dir, "unreachable", "", "", &last_err);
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_v_prefix_and_ordering() {
        assert!(is_newer_version("v1.2.1", "1.2.0"));
        assert!(is_newer_version("2.0.0", "1.9.9"));
        assert!(!is_newer_version("v1.2.0", "1.2.0"));
        assert!(!is_newer_version("1.1.9", "1.2.0"));
        assert!(!is_newer_version("invalid", "1.2.0"));
    }

    #[test]
    fn parses_github_release_and_synthesizes_mirror() {
        let raw = r###"{
            "tag_name": "v1.3.0",
            "html_url": "https://github.com/coolorfulpork/Daimon/releases/tag/v1.3.0",
            "body": "## Highlights\n- Faster decoder\n- Better UI",
            "assets": [
                { "name": "DaimonIME-Setup-v1.3.0-x64.exe", "browser_download_url": "https://github.com/coolorfulpork/Daimon/releases/download/v1.3.0/DaimonIME-Setup-v1.3.0-x64.exe" }
            ]
        }"###;
        let info = parse_github_release_json(raw, "GitHub API").expect("parse github release");
        assert_eq!(info.version, "v1.3.0");
        assert!(info.download_url.ends_with("DaimonIME-Setup-v1.3.0-x64.exe"));
        assert!(info.mirror_url.starts_with("https://ghfast.top/https://github.com/"));
        assert_eq!(info.source, "GitHub API");
    }

    #[test]
    fn parses_cdn_version_manifest_json() {
        let raw = r#"{
            "version": "1.2.5",
            "title_zh": "新版本 v1.2.5",
            "notes_zh": "修复已知问题",
            "download_url": "https://github.com/coolorfulpork/Daimon/releases/download/v1.2.5/DaimonIME-Setup-v1.2.5-x64.exe",
            "mirror_urls": [
                "http://insecure.example/bad.exe",
                "https://ghfast.top/https://github.com/coolorfulpork/Daimon/releases/download/v1.2.5/DaimonIME-Setup-v1.2.5-x64.exe"
            ]
        }"#;
        let info = parse_version_manifest_json(raw, "jsDelivr CDN").expect("parse manifest");
        assert_eq!(info.version, "v1.2.5");
        assert!(info.mirror_url.starts_with("https://ghfast.top/"));
        assert_eq!(info.source, "jsDelivr CDN");
    }

    #[test]
    fn url_validator_blocks_unsafe_schemes_and_userinfo() {
        assert!(is_safe_https_url("https://cdn.jsdelivr.net/gh/coolorfulpork/Daimon@main/version.json"));
        assert!(!is_safe_https_url("http://cdn.jsdelivr.net/x"));
        assert!(!is_safe_https_url("https://user@github.com/a"));
        assert!(!is_safe_https_url("https://github.com/a b"));
    }
}
