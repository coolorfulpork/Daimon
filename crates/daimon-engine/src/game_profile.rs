// SPDX-License-Identifier: Apache-2.0
//! Built-in and user-overridable per-game IME behavior profiles.
//!
//! Defines chat-open keys, developer console keys, Left-Shift toggle suppression,
//! auto-return-to-English rules, and strict anti-cheat fallback flags without
//! any external TOML parsing crates.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

const GAMES_CONFIG_FILE: &str = "games.toml";

const VK_RETURN: u16 = 0x0D;
const VK_U: u16 = 0x55;
const VK_Y: u16 = 0x59;
const VK_OEM_3: u16 = 0xC0;

/// Per-game input shield and chat-key rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameProfile {
    /// Normalized lowercase executable file name (e.g. `"cs2.exe"`).
    pub exe_name: String,
    /// When `true`, single-tapping Left Shift never toggles Chinese/English mode.
    pub block_left_shift_toggle: bool,
    /// Virtual-key codes that open the in-game chat box and transition the session
    /// into Chinese chat mode while passing the key through to the game.
    pub chat_open_vks: Vec<u16>,
    /// Virtual-key codes that toggle an in-game developer console where English
    /// pass-through remains locked even if chat keys are pressed.
    pub console_vks: Vec<u16>,
    /// When `true`, pressing `Enter` with an empty preedit inside game chat
    /// passes `Enter` through and returns immediately to `InputMode::GamePassThrough`.
    pub auto_return_to_english_on_send: bool,
    /// When `true`, the daemon shield immediately falls back to the system IME
    /// because the title or launcher enforces strict anti-cheat policies.
    pub strict_anticheat_fallback: bool,
}

impl GameProfile {
    fn standard(
        exe_name: &str,
        chat_open_vks: &[u16],
        console_vks: &[u16],
        strict_anticheat_fallback: bool,
    ) -> Self {
        Self {
            exe_name: normalize_exe_name(exe_name),
            block_left_shift_toggle: true,
            chat_open_vks: chat_open_vks.to_vec(),
            console_vks: console_vks.to_vec(),
            auto_return_to_english_on_send: true,
            strict_anticheat_fallback,
        }
    }

    fn default_for_custom(exe_name: String) -> Self {
        Self {
            exe_name,
            block_left_shift_toggle: true,
            chat_open_vks: vec![VK_RETURN],
            console_vks: Vec::new(),
            auto_return_to_english_on_send: true,
            strict_anticheat_fallback: false,
        }
    }
}

/// Registry of known game profiles with optional `<data_dir>/games.toml` overrides.
#[derive(Debug, Clone)]
pub struct GameProfileRegistry {
    profiles: HashMap<String, GameProfile>,
}

impl Default for GameProfileRegistry {
    fn default() -> Self {
        Self::with_builtin_defaults()
    }
}

impl GameProfileRegistry {
    /// Creates a registry populated with built-in profiles for supported titles
    /// and strict anti-cheat platforms.
    pub fn with_builtin_defaults() -> Self {
        let builtins = [
            // Tactical FPS & Source 2 titles
            GameProfile::standard("cs2.exe", &[VK_Y, VK_U], &[VK_OEM_3], false),
            GameProfile::standard("dota2.exe", &[VK_RETURN], &[VK_OEM_3], false),
            // Enter-to-chat competitive and action titles
            GameProfile::standard("league of legends.exe", &[VK_RETURN], &[], false),
            GameProfile::standard("dnf.exe", &[VK_RETURN], &[], false),
            GameProfile::standard("r5apex.exe", &[VK_RETURN], &[], false),
            GameProfile::standard("r5apex_dx12.exe", &[VK_RETURN], &[], false),
            GameProfile::standard("helldivers2.exe", &[VK_RETURN], &[], false),
            GameProfile::standard("pathofexile2.exe", &[VK_RETURN], &[], false),
            GameProfile::standard("pathofexilesteam.exe", &[VK_RETURN], &[], false),
            GameProfile::standard("pathofexile2steam.exe", &[VK_RETURN], &[], false),
            GameProfile::standard("overwatch.exe", &[VK_RETURN], &[], false),
            GameProfile::standard("narakabladepoint.exe", &[VK_RETURN], &[], false),
            // Strict anti-cheat titles and competitive launchers
            GameProfile::standard("valorant-win64-shipping.exe", &[VK_RETURN], &[], true),
            GameProfile::standard("faceitclient.exe", &[], &[], true),
            GameProfile::standard("5eclient.exe", &[], &[], true),
            GameProfile::standard("perfectworldarena.exe", &[], &[], true),
        ];

        let mut profiles = HashMap::with_capacity(builtins.len());
        for profile in builtins {
            profiles.insert(profile.exe_name.clone(), profile);
        }
        Self { profiles }
    }

    /// Loads built-in defaults and applies optional overrides from `<data_dir>/games.toml`.
    ///
    /// Missing files, unreadable files, and malformed lines are tolerated silently
    /// so the registry never fails or panics.
    pub fn load_with_overrides(data_dir: &Path) -> Self {
        let mut registry = Self::with_builtin_defaults();
        let path = data_dir.join(GAMES_CONFIG_FILE);
        if let Ok(content) = fs::read_to_string(&path) {
            registry.apply_toml_overrides(&content);
        }
        registry
    }

    /// Looks up a game profile by executable name or full path (case-insensitive).
    pub fn find_by_exe(&self, exe_name: &str) -> Option<GameProfile> {
        let normalized = normalize_exe_name(exe_name);
        if normalized.is_empty() {
            return None;
        }
        self.profiles.get(&normalized).cloned()
    }

    /// Returns `true` if `exe_name` matches a registered game profile.
    pub fn is_known_game(&self, exe_name: &str) -> bool {
        let normalized = normalize_exe_name(exe_name);
        !normalized.is_empty() && self.profiles.contains_key(&normalized)
    }

    /// Returns the number of registered game profiles.
    pub fn len(&self) -> usize {
        self.profiles.len()
    }

    /// Returns `true` if the registry contains no profiles.
    pub fn is_empty(&self) -> bool {
        self.profiles.is_empty()
    }

    /// Applies user overrides from a minimal TOML document.
    ///
    /// Supports both `[[game]]` / `[[games]]` array-of-tables blocks with an
    /// `exe_name = "..."` field and table headers such as `["cs2.exe"]` or
    /// `[game."cs2.exe"]`. Malformed lines are skipped without panicking.
    pub fn apply_toml_overrides(&mut self, content: &str) {
        let mut active: Option<PendingProfile> = None;

        for raw_line in content.lines() {
            let trimmed_bom = raw_line.strip_prefix('\u{FEFF}').unwrap_or(raw_line);
            let line = strip_comment(trimmed_bom).trim();
            if line.is_empty() {
                continue;
            }

            if line.starts_with('[') {
                if let Some(pending) = active.take() {
                    self.commit_pending(pending);
                }
                active = parse_section_header(line);
                continue;
            }

            let Some(ref mut pending) = active else {
                continue;
            };
            let Some((raw_key, raw_val)) = line.split_once('=') else {
                continue;
            };
            let key = raw_key.trim();
            let val = raw_val.trim();

            match key {
                "exe_name" | "exe" => {
                    if let Some(raw_exe) = parse_string(val) {
                        let norm = normalize_exe_name(raw_exe);
                        if !norm.is_empty() {
                            pending.exe_name = Some(norm);
                        }
                    }
                }
                "block_left_shift_toggle" => {
                    if let Some(b) = parse_bool(val) {
                        pending.block_left_shift_toggle = Some(b);
                    }
                }
                "chat_open_vks" => {
                    if let Some(vks) = parse_vk_list(val) {
                        pending.chat_open_vks = Some(vks);
                    }
                }
                "console_vks" => {
                    if let Some(vks) = parse_vk_list(val) {
                        pending.console_vks = Some(vks);
                    }
                }
                "auto_return_to_english_on_send" => {
                    if let Some(b) = parse_bool(val) {
                        pending.auto_return_to_english_on_send = Some(b);
                    }
                }
                "strict_anticheat_fallback" => {
                    if let Some(b) = parse_bool(val) {
                        pending.strict_anticheat_fallback = Some(b);
                    }
                }
                _ => {}
            }
        }

        if let Some(pending) = active.take() {
            self.commit_pending(pending);
        }
    }

    fn commit_pending(&mut self, pending: PendingProfile) {
        let Some(exe_name) = pending.exe_name else {
            return;
        };
        if exe_name.is_empty() {
            return;
        }

        let mut profile = self
            .profiles
            .get(&exe_name)
            .cloned()
            .unwrap_or_else(|| GameProfile::default_for_custom(exe_name.clone()));

        if let Some(v) = pending.block_left_shift_toggle {
            profile.block_left_shift_toggle = v;
        }
        if let Some(v) = pending.chat_open_vks {
            profile.chat_open_vks = v;
        }
        if let Some(v) = pending.console_vks {
            profile.console_vks = v;
        }
        if let Some(v) = pending.auto_return_to_english_on_send {
            profile.auto_return_to_english_on_send = v;
        }
        if let Some(v) = pending.strict_anticheat_fallback {
            profile.strict_anticheat_fallback = v;
        }

        self.profiles.insert(exe_name, profile);
    }
}

#[derive(Default)]
struct PendingProfile {
    exe_name: Option<String>,
    block_left_shift_toggle: Option<bool>,
    chat_open_vks: Option<Vec<u16>>,
    console_vks: Option<Vec<u16>>,
    auto_return_to_english_on_send: Option<bool>,
    strict_anticheat_fallback: Option<bool>,
}

fn normalize_exe_name(name: &str) -> String {
    name.trim()
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

fn strip_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    for (idx, ch) in line.char_indices() {
        match ch {
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_double && !in_single => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn parse_section_header(line: &str) -> Option<PendingProfile> {
    if line.starts_with("[[") {
        if !line.ends_with("]]") || line.len() < 4 {
            return None;
        }
        let inner = line[2..line.len() - 2].trim().to_ascii_lowercase();
        if inner == "game" || inner == "games" {
            return Some(PendingProfile::default());
        }
        return None;
    }

    if !line.ends_with(']') || line.len() < 3 {
        return None;
    }
    let inner = line[1..line.len() - 1].trim();
    if inner.is_empty() {
        return None;
    }

    let target = if let Some(rest) = inner
        .strip_prefix("games.")
        .or_else(|| inner.strip_prefix("game."))
    {
        rest.trim()
    } else {
        inner
    };

    let unquoted = unquote_optional(target)?;
    let norm = normalize_exe_name(unquoted);
    if norm.is_empty() {
        return None;
    }
    Some(PendingProfile {
        exe_name: Some(norm),
        ..PendingProfile::default()
    })
}

fn unquote_optional(val: &str) -> Option<&str> {
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('"') {
        if trimmed.len() >= 2 && trimmed.ends_with('"') {
            return Some(&trimmed[1..trimmed.len() - 1]);
        }
        return None;
    }
    if trimmed.starts_with('\'') {
        if trimmed.len() >= 2 && trimmed.ends_with('\'') {
            return Some(&trimmed[1..trimmed.len() - 1]);
        }
        return None;
    }
    Some(trimmed)
}

fn parse_string(val: &str) -> Option<&str> {
    unquote_optional(val)
}

fn parse_bool(val: &str) -> Option<bool> {
    let raw = unquote_optional(val)?;
    match raw.to_ascii_lowercase().as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

fn parse_vk_list(val: &str) -> Option<Vec<u16>> {
    let trimmed = val.trim();
    if !trimmed.starts_with('[') || !trimmed.ends_with(']') {
        return None;
    }
    let inner = trimmed[1..trimmed.len() - 1].trim();
    if inner.is_empty() {
        return Some(Vec::new());
    }

    let mut result = Vec::new();
    for raw_item in inner.split(',') {
        let item = raw_item.trim();
        if item.is_empty() {
            continue;
        }
        let vk = parse_single_vk(item)?;
        if !result.contains(&vk) {
            result.push(vk);
        }
    }
    Some(result)
}

fn parse_single_vk(token: &str) -> Option<u16> {
    let raw = unquote_optional(token)?.trim();
    if raw.is_empty() {
        return None;
    }
    if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
        return u16::from_str_radix(hex, 16).ok();
    }
    if let Ok(dec) = raw.parse::<u16>() {
        return Some(dec);
    }
    match raw.to_ascii_lowercase().as_str() {
        "enter" | "return" => Some(VK_RETURN),
        "~" | "`" | "tilde" | "grave" | "oem_3" => Some(VK_OEM_3),
        s if s.len() == 1 => {
            let b = s.as_bytes()[0];
            if b.is_ascii_alphabetic() {
                Some(b.to_ascii_uppercase() as u16)
            } else {
                None
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn builtin_defaults_cover_core_games_and_anticheat_flags() {
        let reg = GameProfileRegistry::with_builtin_defaults();
        assert!(!reg.is_empty());
        assert!(reg.len() >= 13);

        // CS2 profile: Y/U chat, ~ console, non-strict fallback
        let cs2 = reg.find_by_exe("CS2.EXE").expect("cs2 built-in");
        assert_eq!(cs2.exe_name, "cs2.exe");
        assert!(cs2.block_left_shift_toggle);
        assert_eq!(cs2.chat_open_vks, vec![0x59, 0x55]);
        assert_eq!(cs2.console_vks, vec![0xC0]);
        assert!(cs2.auto_return_to_english_on_send);
        assert!(!cs2.strict_anticheat_fallback);

        // Full Windows path lookup works identically to basename
        assert!(reg.is_known_game(r"C:\Program Files (x86)\Steam\steamapps\common\Counter-Strike Global Offensive\game\bin\win64\cs2.exe"));
        assert_eq!(
            reg.find_by_exe(r"D:\Games\Dota2\dota2.exe")
                .expect("dota2")
                .console_vks,
            vec![0xC0]
        );

        // Strict anti-cheat platforms
        for strict_exe in [
            "valorant-win64-shipping.exe",
            "FACEITClient.exe",
            "5eclient.exe",
            "PerfectWorldArena.exe",
        ] {
            let prof = reg
                .find_by_exe(strict_exe)
                .unwrap_or_else(|| panic!("missing strict profile {strict_exe}"));
            assert!(
                prof.strict_anticheat_fallback,
                "expected strict fallback for {strict_exe}"
            );
        }

        // Non-strict Enter-to-chat games
        for enter_game in [
            "dota2.exe",
            "r5apex.exe",
            "helldivers2.exe",
            "pathofexile2.exe",
            "dnf.exe",
            "overwatch.exe",
            "narakabladepoint.exe",
            "League of Legends.exe",
        ] {
            let prof = reg
                .find_by_exe(enter_game)
                .unwrap_or_else(|| panic!("missing game profile {enter_game}"));
            assert!(!prof.strict_anticheat_fallback);
            assert_eq!(prof.chat_open_vks, vec![0x0D]);
            assert!(prof.block_left_shift_toggle);
            assert!(prof.auto_return_to_english_on_send);
        }

        // Non-game desktop executables are not registered
        assert!(!reg.is_known_game("notepad.exe"));
        assert_eq!(reg.find_by_exe("wechat.exe"), None);
        assert_eq!(reg.find_by_exe(""), None);
    }

    #[test]
    fn load_with_overrides_applies_valid_rules_and_skips_malformed_lines() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "daimon_games_toml_test_{}_{}",
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).expect("create temp dir");

        // Missing file falls back cleanly to built-in defaults
        let reg_missing = GameProfileRegistry::load_with_overrides(&dir);
        assert_eq!(
            reg_missing.find_by_exe("cs2.exe").unwrap().chat_open_vks,
            vec![0x59, 0x55]
        );

        let toml = r#"
            # Corrupted preamble line without section
            orphan_key = true

            [[game]]
            exe_name = "CS2.exe"
            chat_open_vks = [0x59, 0x55, 0x0D]
            block_left_shift_toggle = false

            ["CustomShooter.exe"]
            chat_open_vks = [0x54] # T key
            console_vks = [0xC0]
            auto_return_to_english_on_send = false
            strict_anticheat_fallback = false

            [[broken_unclosed_section
            exe_name = "ignored.exe"

            [[game]]
            exe_name = "partial_bad.exe"
            not_a_key_value_line
            block_left_shift_toggle = maybe
            chat_open_vks = [0xZZZZ, bad]
            strict_anticheat_fallback = true

            [[game]]
            exe_name = ""
            strict_anticheat_fallback = true
        "#;
        fs::write(dir.join("games.toml"), toml).expect("write games.toml");

        let reg = GameProfileRegistry::load_with_overrides(&dir);

        // CS2 built-in entry partially overridden while preserving untouched console_vks
        let cs2 = reg.find_by_exe("cs2.exe").expect("cs2 overridden");
        assert_eq!(cs2.chat_open_vks, vec![0x59, 0x55, 0x0D]);
        assert!(!cs2.block_left_shift_toggle);
        assert_eq!(cs2.console_vks, vec![0xC0]);
        assert!(!cs2.strict_anticheat_fallback);

        // Custom game added via table header
        let custom = reg
            .find_by_exe(r"E:\Games\CustomShooter.exe")
            .expect("custom game added");
        assert_eq!(custom.exe_name, "customshooter.exe");
        assert_eq!(custom.chat_open_vks, vec![0x54]);
        assert_eq!(custom.console_vks, vec![0xC0]);
        assert!(!custom.auto_return_to_english_on_send);
        assert!(!custom.strict_anticheat_fallback);

        // Broken section ignored
        assert!(!reg.is_known_game("ignored.exe"));

        // Entry with malformed fields keeps defaults for bad fields and applies valid fields
        let partial = reg
            .find_by_exe("partial_bad.exe")
            .expect("partial_bad added");
        assert!(partial.block_left_shift_toggle);
        assert_eq!(partial.chat_open_vks, vec![0x0D]);
        assert!(partial.strict_anticheat_fallback);

        let _ = fs::remove_dir_all(&dir);
    }
}
