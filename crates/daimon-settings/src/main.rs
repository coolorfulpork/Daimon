// SPDX-License-Identifier: Apache-2.0
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod ai_presets;
mod assets_v15;
mod emblem;
mod ipc_client;
mod panel_gfx;
mod panel_icons;
mod panel_math;
mod panel_theme;
mod panel_widgets;
mod settings_store;
mod splash;
mod ui;
mod upgrade_modal;
mod window_blur;

use daimon_engine::GameProfileRegistry;
use daimon_ipc::guids::IPC_PROTOCOL_VERSION;
use ipc_client::{fetch_daemon_stats, resolve_pipe_name};
use settings_store::{
    format_dashboard_report, format_input_mode, format_scheme, resolve_data_dir, zeroize_string,
    SettingsConfig,
};
use std::io::Read;
use std::path::PathBuf;
use windows::Win32::System::Console::{
    AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};

#[derive(Debug, Clone, PartialEq, Eq)]
struct CliOptions {
    show_version: bool,
    show_check: bool,
    dump_dashboard: bool,
    set_api_key_stdin: bool,
    no_splash: bool,
    preview_upgrade: bool,
    data_dir: Option<PathBuf>,
    pipe_name: Option<String>,
}

fn parse_args_from<I, S>(iter: I) -> CliOptions
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let args: Vec<String> = iter.into_iter().map(Into::into).collect();
    let mut opts = CliOptions {
        show_version: false,
        show_check: false,
        dump_dashboard: false,
        set_api_key_stdin: false,
        no_splash: false,
        preview_upgrade: false,
        data_dir: None,
        pipe_name: None,
    };

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--version" => opts.show_version = true,
            "--check" => opts.show_check = true,
            "--dump-dashboard" => opts.dump_dashboard = true,
            "--set-api-key-stdin" => opts.set_api_key_stdin = true,
            "--no-splash" => opts.no_splash = true,
            "--preview-upgrade" => opts.preview_upgrade = true,
            "--data-dir" => {
                if let Some(dir) = args.get(i + 1) {
                    opts.data_dir = Some(PathBuf::from(dir));
                    i += 1;
                }
            }
            other if other.starts_with("--data-dir=") => {
                opts.data_dir = Some(PathBuf::from(&other["--data-dir=".len()..]));
            }
            "--pipe-name" => {
                if let Some(name) = args.get(i + 1) {
                    opts.pipe_name = Some(name.clone());
                    i += 1;
                }
            }
            other if other.starts_with("--pipe-name=") => {
                opts.pipe_name = Some(other["--pipe-name=".len()..].to_owned());
            }
            _ => {}
        }
        i += 1;
    }

    opts
}

fn attach_parent_console_if_needed() {
    unsafe {
        let stdout_ok = GetStdHandle(STD_OUTPUT_HANDLE)
            .map(|h| !h.is_invalid() && !h.0.is_null())
            .unwrap_or(false);
        if !stdout_ok {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

fn apply_api_key_from_reader<R: Read>(
    reader: &mut R,
    data_dir: &std::path::Path,
) -> Result<PathBuf, String> {
    let mut raw_key = String::new();
    if let Err(e) = reader.read_to_string(&mut raw_key) {
        zeroize_string(&mut raw_key);
        return Err(format!("failed to read API key from stdin: {e}"));
    }
    let mut cfg = SettingsConfig::load_or_default(data_dir);
    if let Err(e) = cfg.set_api_key_and_zeroize(&mut raw_key) {
        zeroize_string(&mut raw_key);
        return Err(format!("failed to encrypt API key: {e}"));
    }
    cfg.save(data_dir)
        .map_err(|e| format!("failed to save config.toml: {e}"))
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let opts = parse_args_from(std::env::args().skip(1));

    if opts.show_version {
        attach_parent_console_if_needed();
        println!("daimon-settings {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    let explicit_data_dir = opts.data_dir.is_some();
    let data_dir = resolve_data_dir(opts.data_dir.as_deref());
    let pipe_name = resolve_pipe_name(opts.pipe_name.as_deref());

    if opts.set_api_key_stdin {
        attach_parent_console_if_needed();
        let mut stdin = std::io::stdin();
        match apply_api_key_from_reader(&mut stdin, &data_dir) {
            Ok(path) => {
                println!("api_key_status: configured (dpapi)");
                println!("config_path: {}", path.display());
            }
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        return;
    }

    let config = SettingsConfig::load_or_default(&data_dir);
    let local_game_profiles = GameProfileRegistry::load_with_overrides(&data_dir).len();

    if opts.show_check {
        attach_parent_console_if_needed();
        println!("daimon-settings check ok");
        println!("  version: {}", env!("CARGO_PKG_VERSION"));
        println!("  ipc_pipe: {pipe_name} (protocol v{IPC_PROTOCOL_VERSION})");
        println!("  data_dir: {}", data_dir.display());
        println!("  offline_only: {}", config.offline_only);
        println!("  game_shield: {}", config.game_shield);
        println!("  game_profiles: {local_game_profiles}");
        println!("  scheme: {}", format_scheme(config.scheme));
        println!("  default_mode: {}", format_input_mode(config.default_mode));
        println!(
            "  api_key_status: {}",
            if config.has_api_key() {
                "configured"
            } else {
                "not_configured"
            }
        );
        return;
    }

    if opts.dump_dashboard {
        attach_parent_console_if_needed();
        let stats = fetch_daemon_stats(&pipe_name);
        let report = format_dashboard_report(
            &config,
            stats.as_ref(),
            &data_dir,
            &pipe_name,
            local_game_profiles,
        );
        print!("{report}");
        return;
    }

    if !opts.no_splash {
        let _ = splash::run_dual_arc_splash();
    }

    if let Err(e) = ui::run_window(data_dir, explicit_data_dir, pipe_name, opts.preview_upgrade) {
        attach_parent_console_if_needed();
        eprintln!("failed to start settings UI: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_argument_parsing_supports_all_flags() {
        let opts = parse_args_from([
            "--version",
            "--check",
            "--dump-dashboard",
            "--set-api-key-stdin",
            "--data-dir",
            r"D:\CustomData",
            "--pipe-name",
            r"\\.\pipe\CustomPipe",
        ]);
        assert!(opts.show_version);
        assert!(opts.show_check);
        assert!(opts.dump_dashboard);
        assert!(opts.set_api_key_stdin);
        assert_eq!(opts.data_dir, Some(PathBuf::from(r"D:\CustomData")));
        assert_eq!(opts.pipe_name.as_deref(), Some(r"\\.\pipe\CustomPipe"));

        let eq_opts = parse_args_from([
            "--data-dir=E:\\Daimon",
            "--pipe-name=\\\\.\\pipe\\Pipe2",
        ]);
        assert_eq!(eq_opts.data_dir, Some(PathBuf::from(r"E:\Daimon")));
        assert_eq!(eq_opts.pipe_name.as_deref(), Some(r"\\.\pipe\Pipe2"));
    }

    #[test]
    fn set_api_key_from_reader_encrypts_and_persists_without_plaintext() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "daimon_settings_stdin_key_test_{}_{}",
            std::process::id(),
            nonce
        ));

        let secret = "sk-stdin-secret-token-xyz789";
        let mut input = format!("{secret}\r\n").into_bytes();
        let mut cursor = std::io::Cursor::new(&input);
        let saved_path = apply_api_key_from_reader(&mut cursor, &dir).expect("save api key");
        settings_store::zeroize_bytes(&mut input);

        let raw_toml = std::fs::read_to_string(&saved_path).expect("read config.toml");
        assert!(!raw_toml.contains(secret));

        let loaded = SettingsConfig::load_or_default(&dir);
        assert!(loaded.has_api_key());

        let mut empty_cursor = std::io::Cursor::new(b"   \n");
        assert!(apply_api_key_from_reader(&mut empty_cursor, &dir).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
