// SPDX-License-Identifier: Apache-2.0
//! Per-application input mode memory using strictly limited Win32 process
//! image queries (`PROCESS_QUERY_LIMITED_INFORMATION` + `QueryFullProcessImageNameW`).
//!
//! Never reads target process memory or inspects window contents.

use crate::config::atomic_write;
use daimon_ipc::protocol::InputMode;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER, HANDLE};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

const APP_MODES_FILE_NAME: &str = "app_modes.txt";

/// Executables that default to English input mode unless overridden by the user.
const ENGLISH_DEFAULT_APPS: &[&str] = &[
    "code.exe",
    "devenv.exe",
    "wt.exe",
    "powershell.exe",
    "pwsh.exe",
    "cmd.exe",
    "windowsterminal.exe",
    "cs2.exe",
    "valorant-win64-shipping.exe",
    "dota2.exe",
    "league of legends.exe",
];

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Queries the lowercase executable file name (e.g. `code.exe`) for `pid` using
/// `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` and `QueryFullProcessImageNameW`.
pub fn query_process_exe_name(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }

    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()? };
    let owned = OwnedHandle(handle);

    let mut capacity = 260usize;
    loop {
        let mut buf = vec![0u16; capacity];
        let mut len = buf.len() as u32;
        match unsafe {
            QueryFullProcessImageNameW(
                owned.0,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
        } {
            Ok(()) => {
                let full_path = String::from_utf16_lossy(&buf[..len as usize]);
                return extract_exe_basename(&full_path);
            }
            Err(e) if e.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() => {
                if capacity >= 32_768 {
                    return None;
                }
                capacity = capacity.saturating_mul(2);
            }
            Err(_) => return None,
        }
    }
}

/// Returns the built-in default input mode for `exe_name`.
///
/// IDEs, terminals, and common games default to `InputMode::English`;
/// general desktop apps use `fallback_default` (typically `InputMode::Chinese`).
pub fn default_mode_for_app(exe_name: &str, fallback_default: InputMode) -> InputMode {
    let normalized = normalize_exe_name(exe_name);
    if ENGLISH_DEFAULT_APPS.contains(&normalized.as_str()) {
        InputMode::English
    } else {
        fallback_default
    }
}

/// Tracks per-application input mode overrides with optional atomic disk persistence.
#[derive(Debug)]
pub struct AppMemory {
    overrides: HashMap<String, InputMode>,
    default_mode: InputMode,
    storage_path: Option<PathBuf>,
}

impl AppMemory {
    /// Creates an `AppMemory` instance backed by `<data_dir>/app_modes.txt` when
    /// `data_dir` is `Some`, loading any existing overrides.
    pub fn load_or_new(data_dir: Option<&Path>, default_mode: InputMode) -> Self {
        let storage_path = data_dir.map(|d| d.join(APP_MODES_FILE_NAME));
        let overrides = storage_path
            .as_deref()
            .and_then(|p| load_overrides(p).ok())
            .unwrap_or_default();
        Self {
            overrides,
            default_mode,
            storage_path,
        }
    }

    /// Creates an in-memory-only `AppMemory` without disk persistence.
    #[allow(dead_code)]
    pub fn in_memory(default_mode: InputMode) -> Self {
        Self {
            overrides: HashMap::new(),
            default_mode,
            storage_path: None,
        }
    }

    /// Resolves the initial input mode for an executable name.
    pub fn mode_for_app(&self, exe_name: Option<&str>) -> InputMode {
        let Some(name) = exe_name else {
            return self.default_mode;
        };
        let normalized = normalize_exe_name(name);
        if normalized.is_empty() {
            return self.default_mode;
        }
        if let Some(&saved) = self.overrides.get(&normalized) {
            return saved;
        }
        default_mode_for_app(&normalized, self.default_mode)
    }

    /// Queries the executable name for `pid` and resolves its initial input mode.
    pub fn mode_for_pid(&self, pid: u32) -> (Option<String>, InputMode) {
        let exe = query_process_exe_name(pid);
        let mode = self.mode_for_app(exe.as_deref());
        (exe, mode)
    }

    /// Records a user-initiated mode switch for `exe_name` and atomically persists
    /// the updated table when disk storage is enabled.
    pub fn record_mode(&mut self, exe_name: &str, mode: InputMode) -> Result<(), String> {
        if mode == InputMode::GamePassThrough {
            return Ok(());
        }
        let normalized = normalize_exe_name(exe_name);
        if normalized.is_empty() {
            return Ok(());
        }
        if self.overrides.get(&normalized) == Some(&mode) {
            return Ok(());
        }
        self.overrides.insert(normalized, mode);
        self.save()
    }

    /// Atomically persists the override map when a storage path is configured.
    pub fn save(&self) -> Result<(), String> {
        let Some(ref path) = self.storage_path else {
            return Ok(());
        };
        let mut entries: Vec<(&String, &InputMode)> = self.overrides.iter().collect();
        entries.sort_by(|a, b| a.0.cmp(b.0));

        let mut out = String::from("# Daimon IME per-app mode overrides\n");
        for (exe, mode) in entries {
            let mode_str = match mode {
                InputMode::Chinese => "chinese",
                InputMode::English => "english",
                InputMode::GamePassThrough => continue,
            };
            out.push_str(exe);
            out.push('=');
            out.push_str(mode_str);
            out.push('\n');
        }
        atomic_write(path, out.as_bytes())
    }
}

fn extract_exe_basename(path: &str) -> Option<String> {
    let base = path.rsplit(['\\', '/']).next()?.trim();
    if base.is_empty() {
        None
    } else {
        Some(base.to_ascii_lowercase())
    }
}

fn normalize_exe_name(name: &str) -> String {
    name.trim()
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

fn load_overrides(path: &Path) -> Result<HashMap<String, InputMode>, String> {
    let content = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut map = HashMap::new();
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let exe = normalize_exe_name(k);
        if exe.is_empty() {
            continue;
        }
        let mode = match v.trim().to_ascii_lowercase().as_str() {
            "chinese" => InputMode::Chinese,
            "english" => InputMode::English,
            _ => continue,
        };
        map.insert(exe, mode);
    }
    Ok(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn builtin_default_rules_match_ide_terminal_games_and_desktop() {
        for app in [
            "code.exe",
            "Code.EXE",
            "devenv.exe",
            "wt.exe",
            "powershell.exe",
            "pwsh.exe",
            "cmd.exe",
            "windowsterminal.exe",
            "cs2.exe",
            "valorant-win64-shipping.exe",
            "dota2.exe",
            "league of legends.exe",
        ] {
            assert_eq!(
                default_mode_for_app(app, InputMode::Chinese),
                InputMode::English,
                "expected English default for {app}"
            );
        }

        for app in ["notepad.exe", "wechat.exe", "chrome.exe", "winword.exe"] {
            assert_eq!(
                default_mode_for_app(app, InputMode::Chinese),
                InputMode::Chinese,
                "expected Chinese default for {app}"
            );
        }
    }

    #[test]
    fn query_current_process_exe_name_succeeds() {
        let exe = query_process_exe_name(std::process::id()).expect("should resolve own exe name");
        assert!(exe.ends_with(".exe"), "unexpected exe name: {exe}");
    }

    #[test]
    fn record_mode_persists_atomically_and_reloads() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "daimon_appmem_test_{}_{}",
            std::process::id(),
            nonce
        ));

        let mut mem = AppMemory::load_or_new(Some(&dir), InputMode::Chinese);
        assert_eq!(mem.mode_for_app(Some("code.exe")), InputMode::English);
        assert_eq!(mem.mode_for_app(Some("notepad.exe")), InputMode::Chinese);

        mem.record_mode("code.exe", InputMode::Chinese)
            .expect("record code.exe override");
        mem.record_mode("notepad.exe", InputMode::English)
            .expect("record notepad.exe override");

        // Reload from disk into a fresh instance.
        let reloaded = AppMemory::load_or_new(Some(&dir), InputMode::Chinese);
        assert_eq!(reloaded.mode_for_app(Some("code.exe")), InputMode::Chinese);
        assert_eq!(
            reloaded.mode_for_app(Some("notepad.exe")),
            InputMode::English
        );
        assert_eq!(
            reloaded.mode_for_app(Some("league of legends.exe")),
            InputMode::English
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
