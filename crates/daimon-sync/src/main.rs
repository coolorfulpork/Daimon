// SPDX-License-Identifier: Apache-2.0
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod ai_bridge;
mod compiler;
mod fetcher;
mod scel;
mod sync_card;
mod updater;

use compiler::{
    cleanup_stale_snapshots, compile_and_write_snapshot, default_session_pipe_name,
    maintain_habits, notify_daemon_reload, CompileReport, HabitMaintenanceReport, NotifyOutcome,
};
use daimon_ipc::guids::IPC_PROTOCOL_VERSION;
use fetcher::{
    ensure_default_sources, fetch_sources, load_cached_enabled_sources, load_custom_dicts,
    read_offline_only, read_splash_mode, read_theme_and_opacity, FetchSummary, SyncSourcesConfig,
    SyncState, DEFAULT_SYNC_SOURCES_TEMPLATE,
};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};
use sync_card::{run_demo_card, SyncCard};
use windows::Win32::System::Console::{
    AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE,
};

const DATA_DIR_ENV: &str = "DAIMON_DATA_DIR";
const DIAG_LOG_ENV: &str = "DAIMON_DIAG_LOG";

#[derive(Debug, Clone, PartialEq, Eq)]
struct CliOptions {
    show_version: bool,
    aux_stdin: bool,
    check_update: bool,
    dry_run: bool,
    force_online: bool,
    local_only: bool,
    boot_delay_secs: u64,
    silent: bool,
    demo_card: bool,
    demo_splash: bool,
    data_dir: Option<PathBuf>,
    pipe_name: Option<String>,
    source_file: Option<PathBuf>,
}

impl Default for CliOptions {
    fn default() -> Self {
        Self {
            show_version: false,
            aux_stdin: false,
            check_update: false,
            dry_run: false,
            force_online: false,
            local_only: false,
            boot_delay_secs: 0,
            silent: false,
            demo_card: false,
            demo_splash: false,
            data_dir: None,
            pipe_name: None,
            source_file: None,
        }
    }
}

/// Summary of an end-to-end sync pipeline execution.
#[derive(Debug, Clone)]
struct SyncRunResult {
    fetch: FetchSummary,
    habits: HabitMaintenanceReport,
    compile: CompileReport,
    notify: NotifyOutcome,
}

fn parse_args_from<I>(args: I) -> CliOptions
where
    I: IntoIterator<Item = String>,
{
    let list: Vec<String> = args.into_iter().collect();
    let mut opts = CliOptions::default();
    let mut i = 0;

    while i < list.len() {
        match list[i].as_str() {
            "--version" => opts.show_version = true,
            "--aux-stdin" => opts.aux_stdin = true,
            "--check-update" => opts.check_update = true,
            "--dry-run" => opts.dry_run = true,
            "--force-online" => opts.force_online = true,
            "--local-only" => opts.local_only = true,
            "--silent" => opts.silent = true,
            "--demo-card" => opts.demo_card = true,
            "--demo-splash" => opts.demo_splash = true,
            "--boot-delay" => {
                if let Some(raw) = list.get(i + 1) {
                    if let Ok(secs) = raw.parse::<u64>() {
                        opts.boot_delay_secs = secs;
                    }
                    i += 1;
                }
            }
            other if other.starts_with("--boot-delay=") => {
                if let Ok(secs) = other["--boot-delay=".len()..].parse::<u64>() {
                    opts.boot_delay_secs = secs;
                }
            }
            "--data-dir" => {
                if let Some(dir) = list.get(i + 1) {
                    opts.data_dir = Some(PathBuf::from(dir));
                    i += 1;
                }
            }
            other if other.starts_with("--data-dir=") => {
                opts.data_dir = Some(PathBuf::from(&other["--data-dir=".len()..]));
            }
            "--pipe-name" => {
                if let Some(name) = list.get(i + 1) {
                    opts.pipe_name = Some(name.clone());
                    i += 1;
                }
            }
            other if other.starts_with("--pipe-name=") => {
                opts.pipe_name = Some(other["--pipe-name=".len()..].to_owned());
            }
            "--source-file" => {
                if let Some(file) = list.get(i + 1) {
                    opts.source_file = Some(PathBuf::from(file));
                    i += 1;
                }
            }
            other if other.starts_with("--source-file=") => {
                opts.source_file = Some(PathBuf::from(&other["--source-file=".len()..]));
            }
            _ => {}
        }
        i += 1;
    }

    opts
}

/// Resolves data directory precedence:
/// 1. `--data-dir` CLI override
/// 2. `DAIMON_DATA_DIR` environment variable
/// 3. `%LOCALAPPDATA%\DaimonIme`
fn resolve_data_dir(cli_override: Option<&Path>) -> PathBuf {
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

fn log_diag(event: &str, elapsed_ms: Option<u128>, code: i32) {
    if std::env::var_os(DIAG_LOG_ENV).as_deref() == Some(std::ffi::OsStr::new("1")) {
        let safe_event: String = event
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == '.')
            .take(64)
            .collect();
        match elapsed_ms {
            Some(ms) => eprintln!("event={safe_event} elapsed_ms={ms} code={code}"),
            None => eprintln!("event={safe_event} code={code}"),
        }
    }
}

fn run_sync_pipeline(
    data_dir: &Path,
    pipe_name: &str,
    source_file: Option<&Path>,
    force_online: bool,
    local_only: bool,
    card: Option<&SyncCard>,
) -> Result<SyncRunResult, String> {
    let started = Instant::now();
    let offline_only = if local_only {
        true
    } else if force_online {
        let _ = ensure_default_sources(data_dir);
        false
    } else {
        read_offline_only(data_dir)
    };

    if let Some(c) = card {
        if local_only {
            c.update("正在重新编译本地与自定义词库...", 0.25);
        } else if source_file.is_some() {
            c.update("正在读取本地词库源...", 0.22);
        } else if offline_only {
            c.update("离线模式：合并本地自定义词库...", 0.28);
        } else {
            c.update("正在检查 HTTPS 词库源更新...", 0.25);
        }
    }

    let mut fetch = if local_only && source_file.is_none() {
        FetchSummary {
            texts: load_cached_enabled_sources(data_dir),
            downloaded_count: 0,
            not_modified_count: 0,
            failed_count: 0,
            offline_skipped: true,
        }
    } else {
        fetch_sources(data_dir, source_file, offline_only).map_err(|e| e.to_string())?
    };
    let custom_texts = load_custom_dicts(data_dir);
    fetch.texts.extend(custom_texts);
    log_diag(
        "sync.fetch",
        Some(started.elapsed().as_millis()),
        fetch.downloaded_count as i32,
    );

    if let Some(c) = card {
        c.update("正在维护用户习惯数据...", 0.50);
    }
    let habits = maintain_habits(data_dir).map_err(|e| e.to_string())?;
    log_diag(
        "sync.habits",
        Some(started.elapsed().as_millis()),
        habits.learned_words as i32,
    );

    if let Some(c) = card {
        c.update("正在编译 .ddict 词库快照...", 0.78);
    }
    let compile =
        compile_and_write_snapshot(data_dir, &fetch.texts).map_err(|e| e.to_string())?;
    log_diag(
        "sync.compile",
        Some(started.elapsed().as_millis()),
        compile.compiled_entries as i32,
    );

    if let Some(c) = card {
        c.update("正在通知守护进程热切换...", 0.94);
    }
    let notify = notify_daemon_reload(pipe_name, &compile.snapshot_path);
    cleanup_stale_snapshots(data_dir, &compile.snapshot_path);
    let notify_code = match notify {
        NotifyOutcome::Reloaded => 0,
        NotifyOutcome::DaemonUnavailable => 1,
        NotifyOutcome::ProtocolMismatch => -1,
    };
    log_diag(
        "sync.notify",
        Some(started.elapsed().as_millis()),
        notify_code,
    );

    if let Some(c) = card {
        let done_msg = match notify {
            NotifyOutcome::Reloaded => "同步完成，快照已热切换",
            NotifyOutcome::DaemonUnavailable => "同步完成（守护进程未运行）",
            NotifyOutcome::ProtocolMismatch => "同步完成（跳过重载响应）",
        };
        c.update(done_msg, 1.0);
    }

    Ok(SyncRunResult {
        fetch,
        habits,
        compile,
        notify,
    })
}

fn log_run_summary(summary: &SyncRunResult) {
    let entries = summary.compile.compiled_entries.min(i32::MAX as usize) as i32;
    let downloaded = summary.fetch.downloaded_count.min(i32::MAX as usize) as i32;
    let learned = summary.habits.learned_words.min(i32::MAX as usize) as i32;
    let notify_code = match summary.notify {
        NotifyOutcome::Reloaded => 0,
        NotifyOutcome::DaemonUnavailable => 1,
        NotifyOutcome::ProtocolMismatch => -1,
    };
    log_diag("sync.complete.entries", None, entries);
    log_diag("sync.complete.fetch", None, downloaded);
    log_diag("sync.complete.habits", None, learned);
    log_diag("sync.complete.notify", None, notify_code);
}

fn main() -> ExitCode {
    let opts = parse_args_from(std::env::args().skip(1));

    if opts.show_version {
        attach_parent_console_if_needed();
        println!("daimon-sync {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }

    if opts.aux_stdin {
        let code = ai_bridge::run_aux_stdin();
        return if code == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    if opts.demo_card {
        if opts.silent {
            return ExitCode::SUCCESS;
        }
        return match run_demo_card() {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        };
    }

    if opts.demo_splash {
        // Opening splash now lives in daimon-settings; keep flag as clean no-op for compatibility.
        return ExitCode::SUCCESS;
    }

    let data_dir = resolve_data_dir(opts.data_dir.as_deref());
    if opts.check_update {
        let code = updater::run_check_update(&data_dir, opts.force_online);
        return if code == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    let pipe_name = opts
        .pipe_name
        .clone()
        .unwrap_or_else(default_session_pipe_name);

    if opts.dry_run {
        attach_parent_console_if_needed();
        let offline_only = read_offline_only(&data_dir);
        let splash_mode = read_splash_mode(&data_dir);
        let sync_state = SyncState::load_or_default(&data_dir);
        let sources_cfg = SyncSourcesConfig::load_or_default(&data_dir);
        let enabled_sources = sources_cfg.enabled_sources().count();
        println!("daimon-sync dry-run ok");
        println!("  data_dir: {}", data_dir.display());
        println!("  offline_only: {offline_only}");
        println!("  splash_mode: {}", splash_mode.as_str());
        println!("  splash_shown: {}", sync_state.splash_shown);
        println!("  enabled_sources: {enabled_sources}");
        println!("  source_file_override: {}", opts.source_file.is_some());
        println!("  boot_delay_secs: {}", opts.boot_delay_secs);
        println!("  silent: {}", opts.silent);
        println!("  ipc_pipe: {pipe_name} (v{IPC_PROTOCOL_VERSION})");
        println!("  steady_state_ram: 0 MB (short-lived worker)");
        if enabled_sources == 0 && !data_dir.join("sync_sources.toml").exists() {
            println!("  sync_sources_template_lines: {}", DEFAULT_SYNC_SOURCES_TEMPLATE.lines().count());
        }
        return ExitCode::SUCCESS;
    }

    if opts.boot_delay_secs > 0 {
        thread::sleep(Duration::from_secs(opts.boot_delay_secs));
    }

    let (theme, glass_opacity) = read_theme_and_opacity(&data_dir);
    let card = if opts.silent {
        None
    } else {
        SyncCard::start_themed(
            "Daimon 词库同步",
            "正在初始化同步任务...",
            0.08,
            &theme,
            glass_opacity,
        )
        .ok()
    };

    let result = run_sync_pipeline(
        &data_dir,
        &pipe_name,
        opts.source_file.as_deref(),
        opts.force_online,
        opts.local_only,
        card.as_ref(),
    );

    match result {
        Ok(summary) => {
            if let Some(c) = card {
                c.finish_and_close(Duration::from_millis(520));
            }
            log_run_summary(&summary);
            ExitCode::SUCCESS
        }
        Err(_) => {
            if let Some(c) = card {
                c.update("同步失败，请检查配置与文件权限", 1.0);
                c.finish_and_close(Duration::from_millis(500));
            }
            log_diag("sync.failed", None, -1);
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daimon_engine::CompiledDict;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "daimon_sync_e2e_test_{}_{}_{}",
            std::process::id(),
            nonce,
            tag
        ))
    }

    #[test]
    fn cli_arg_parser_supports_all_flags_and_equals_syntax() {
        let args = vec![
            "--boot-delay".to_owned(),
            "15".to_owned(),
            "--silent".to_owned(),
            "--data-dir=D:\\DaimonData".to_owned(),
            "--pipe-name".to_owned(),
            r"\\.\pipe\CustomPipe".to_owned(),
            "--source-file=C:\\tmp\\extra.dict.yaml".to_owned(),
        ];
        let opts = parse_args_from(args);
        assert_eq!(opts.boot_delay_secs, 15);
        assert!(opts.silent);
        assert_eq!(opts.data_dir, Some(PathBuf::from(r"D:\DaimonData")));
        assert_eq!(opts.pipe_name.as_deref(), Some(r"\\.\pipe\CustomPipe"));
        assert_eq!(
            opts.source_file,
            Some(PathBuf::from(r"C:\tmp\extra.dict.yaml"))
        );
        assert!(!opts.dry_run);
        assert!(!opts.demo_card);
        assert!(!opts.demo_splash);
        assert!(!opts.show_version);

        let splash_opts = parse_args_from(vec!["--demo-splash".to_owned()]);
        assert!(splash_opts.demo_splash);
        assert!(!splash_opts.demo_card);
    }

    #[test]
    fn source_file_end_to_end_produces_valid_active_ddict_and_habits() {
        let dir = temp_dir("source_file_e2e");
        fs::create_dir_all(&dir).unwrap();

        // Enforce offline_only = true to verify --source-file works completely offline.
        fs::write(dir.join("config.toml"), "offline_only = true\n").unwrap();

        let rime_path = dir.join("local_extra.dict.yaml");
        let rime_content = "\
---\n\
name: local_test\n\
version: \"1.0\"\n\
...\n\
# Local test terms\n\
守护进程\tshou hu jin cheng\t2400\n\
零常驻内存\tling chang zhu nei cun\t1900\n";
        fs::write(&rime_path, rime_content).unwrap();

        let missing_pipe = format!(
            r"\\.\pipe\DaimonSyncE2eMissing_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );

        let res = run_sync_pipeline(&dir, &missing_pipe, Some(&rime_path), false, false, None)
            .expect("e2e sync pipeline should succeed");

        assert_eq!(res.fetch.downloaded_count, 1);
        assert!(!res.fetch.offline_skipped);
        assert_eq!(res.habits.learned_words, 0);
        assert_eq!(res.compile.external_entries, 2);
        assert_eq!(res.notify, NotifyOutcome::DaemonUnavailable);

        let pointer = std::fs::read_to_string(dir.join("active_dict.txt"))
            .expect("active_dict.txt should exist")
            .trim()
            .to_owned();
        let snapshot_path = dir.join(pointer);
        assert!(snapshot_path.exists());
        assert!(dir.join("habits.dat").exists());

        let dict = CompiledDict::from_file(&snapshot_path)
            .expect("active.ddict should be valid and readable");
        let view = dict.view();
        assert!(view.lookup_exact("nihao").iter().any(|e| e.word == "你好"));
        assert!(view
            .lookup_exact("shouhujincheng")
            .iter()
            .any(|e| e.word == "守护进程"));
        assert!(view
            .lookup_initials("lcznc")
            .iter()
            .any(|e| e.word == "零常驻内存"));

        let _ = fs::remove_dir_all(&dir);
    }
}
