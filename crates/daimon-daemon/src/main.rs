// SPDX-License-Identifier: Apache-2.0
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod app_memory;
mod aux_provider;
mod candidate_ui;
mod config;
mod game_shield;
mod motion;
mod pipe_server;
mod security;
mod tray;

use app_memory::AppMemory;
use aux_provider::{AuxConfig, AuxKind, AuxProvider, AuxSlot};
use candidate_ui::CandidateUi;
use config::{log_diag, resolve_data_dir, DaemonConfig};
use daimon_engine::{Engine, GameProfileRegistry};
use daimon_ipc::guids::IPC_PROTOCOL_VERSION;
use daimon_ipc::protocol::{CandidateItem, CaretRect, CompositionState, InputMode};
use game_shield::{diagnose_foreground, GameShieldMonitor, HandshakeRegistry};
use pipe_server::{run_pipe_server, DaemonMetrics};
use security::default_pipe_name;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::System::Console::{
    AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};

struct CliOptions {
    show_version: bool,
    show_check: bool,
    show_game_check: bool,
    headless: bool,
    demo_ui: bool,
    demo_long_candidate: bool,
    demo_tray_menu: bool,
    demo_float_bar: bool,
    offline_only: bool,
    no_game_shield: bool,
    data_dir: Option<PathBuf>,
    pipe_name: String,
}

fn parse_args() -> CliOptions {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut opts = CliOptions {
        show_version: false,
        show_check: false,
        show_game_check: false,
        headless: false,
        demo_ui: false,
        demo_long_candidate: false,
        demo_tray_menu: false,
        demo_float_bar: false,
        offline_only: false,
        no_game_shield: false,
        data_dir: None,
        pipe_name: default_pipe_name(),
    };

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--version" => opts.show_version = true,
            "--check" => opts.show_check = true,
            "--game-check" => opts.show_game_check = true,
            "--headless" => opts.headless = true,
            "--demo-ui" => opts.demo_ui = true,
            "--demo-long-candidate" => opts.demo_long_candidate = true,
            "--demo-tray-menu" => opts.demo_tray_menu = true,
            "--demo-float-bar" => opts.demo_float_bar = true,
            "--offline-only" => opts.offline_only = true,
            "--no-game-shield" => opts.no_game_shield = true,
            "--pipe-name" => {
                if let Some(name) = args.get(i + 1) {
                    opts.pipe_name = name.clone();
                    i += 1;
                }
            }
            other if other.starts_with("--pipe-name=") => {
                opts.pipe_name = other["--pipe-name=".len()..].to_owned();
            }
            "--data-dir" => {
                if let Some(dir) = args.get(i + 1) {
                    opts.data_dir = Some(PathBuf::from(dir));
                    i += 1;
                }
            }
            other if other.starts_with("--data-dir=") => {
                opts.data_dir = Some(PathBuf::from(&other["--data-dir=".len()..]));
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

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let opts = parse_args();

    if opts.show_version {
        attach_parent_console_if_needed();
        println!("daimon-daemon {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    let data_dir = resolve_data_dir(opts.data_dir.as_deref());
    if opts.demo_tray_menu {
        tray::run_demo_tray_menu(data_dir);
        return;
    }
    if opts.demo_float_bar {
        tray::run_demo_float_bar(data_dir);
        return;
    }
    let mut daemon_cfg = DaemonConfig::load_or_default(&data_dir);
    if opts.offline_only {
        daemon_cfg.offline_only = true;
    }
    if opts.no_game_shield {
        daemon_cfg.game_shield = false;
    }

    let handshake_registry = Arc::new(HandshakeRegistry::new());
    let game_profiles = Arc::new(GameProfileRegistry::load_with_overrides(&data_dir));

    if opts.show_game_check {
        attach_parent_console_if_needed();
        let diag = diagnose_foreground(&handshake_registry, &game_profiles);
        println!("daimon-daemon game-check");
        println!("  game_shield_enabled: {}", daemon_cfg.game_shield);
        println!("  game_profiles: {}", game_profiles.len());
        println!("  foreground_pid: {}", diag.pid);
        println!(
            "  foreground_exe: {}",
            diag.exe_name.as_deref().unwrap_or("<unknown>")
        );
        println!("  known_game: {}", diag.is_known_game);
        println!("  strict_anticheat: {}", diag.strict_anticheat);
        println!("  exclusive_fullscreen: {}", diag.is_exclusive_fullscreen);
        println!("  tsf_handshake: {}", diag.has_tsf_handshake);
        println!("  uiless_requested: {}", diag.uiless_requested);
        println!("  host_renders_ui: {}", diag.host_renders_ui);
        println!("  decision: {:?}", diag.decision);
        return;
    }

    let engine = Arc::new(Engine::with_data_dir(
        daemon_cfg.to_engine_config(),
        data_dir.clone(),
    ));
    let mut custom_snapshot_loaded = false;
    let pointer_path = data_dir.join("active_dict.txt");
    let active_dict_path = std::fs::read_to_string(&pointer_path)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| {
            !s.is_empty()
                && !s.contains('/')
                && !s.contains('\\')
                && !s.contains("..")
                && !s.contains(':')
        })
        .map(|name| data_dir.join(name))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| data_dir.join("active.ddict"));
    if active_dict_path.is_file() {
        let t0 = Instant::now();
        match engine.load_dict_file(&active_dict_path) {
            Ok(()) => {
                custom_snapshot_loaded = true;
                unsafe {
                    use windows::Win32::System::Memory::{
                        SetProcessWorkingSetSizeEx, SETPROCESSWORKINGSETSIZEEX_FLAGS,
                    };
                    use windows::Win32::System::Threading::GetCurrentProcess;
                    let _ = SetProcessWorkingSetSizeEx(
                        GetCurrentProcess(),
                        usize::MAX,
                        usize::MAX,
                        SETPROCESSWORKINGSETSIZEEX_FLAGS(0),
                    );
                }
                log_diag("dict.load_active", Some(t0.elapsed().as_micros()), Some(0));
            }
            Err(_) => {
                log_diag(
                    "dict.load_active_failed",
                    Some(t0.elapsed().as_micros()),
                    Some(-1),
                );
            }
        }
    }
    let app_memory = Arc::new(Mutex::new(AppMemory::load_or_new(
        Some(&data_dir),
        daemon_cfg.default_mode,
    )));

    if opts.show_check {
        attach_parent_console_if_needed();
        println!("daimon-daemon check ok");
        println!("  version: {}", env!("CARGO_PKG_VERSION"));
        println!(
            "  ipc_pipe: {} (protocol v{IPC_PROTOCOL_VERSION})",
            opts.pipe_name
        );
        println!("  data_dir: {}", data_dir.display());
        println!("  offline_only: {}", daemon_cfg.offline_only);
        println!("  game_shield: {}", daemon_cfg.game_shield);
        println!("  game_profiles: {}", game_profiles.len());
        println!("  default_scheme: {:?}", engine.config().scheme);
        println!("  dict_entries: {}", engine.dict().view().entry_count());
        println!("  custom_snapshot_loaded: {}", custom_snapshot_loaded);
        println!("  translate_target_lang: {}", daemon_cfg.translate_target_lang);
        println!("  aux_auto_debounce_ms: {}", daemon_cfg.aux_auto_debounce_ms);
        println!("  lexicon_entries: {}", engine.lexicon().len());
        println!("  target_resident_ram: 15-35 MB (idle 0% CPU)");
        return;
    }

    if opts.demo_long_candidate {
        let mut ui = match CandidateUi::start() {
            Ok(ui) => ui,
            Err(_) => std::process::exit(1),
        };
        let long_pre = format!("ni'hao{}", "'a".repeat(48));
        let long_txt = format!("你好{}", "啊".repeat(28));
        let comp = CompositionState {
            preedit: long_pre.clone(),
            caret_pos: long_pre.chars().count() as u16,
            candidates: vec![
                CandidateItem {
                    text: long_txt.clone(),
                    comment: None,
                },
                CandidateItem {
                    text: long_txt.clone(),
                    comment: None,
                },
                CandidateItem {
                    text: long_txt,
                    comment: None,
                },
            ],
            selected: 0,
            page_index: 0,
            total_candidates: 30,
            page_size: 3,
        };
        let handle = ui.handle();
        handle.update_appearance(candidate_ui::CandidateAppearance::from_config(&daemon_cfg));
        handle.update(
            Some(comp),
            CaretRect {
                left: 160,
                top: 220,
                right: 162,
                bottom: 244,
            },
            InputMode::Chinese,
            true,
            false,
        );
        std::thread::sleep(Duration::from_secs(6));
        handle.hide();
        ui.shutdown();
        return;
    }

    if opts.demo_ui {
        attach_parent_console_if_needed();
        let mut ui = match CandidateUi::start() {
            Ok(ui) => ui,
            Err(e) => {
                eprintln!("failed to start candidate UI: {e}");
                std::process::exit(1);
            }
        };
        let mut demo_comp = CompositionState {
            preedit: "ni'hao".to_owned(),
            caret_pos: 6,
            candidates: vec![
                CandidateItem {
                    text: "你好".to_owned(),
                    comment: None,
                },
                CandidateItem {
                    text: "拟好".to_owned(),
                    comment: None,
                },
                CandidateItem {
                    text: "你豪".to_owned(),
                    comment: None,
                },
                CandidateItem {
                    text: "泥号".to_owned(),
                    comment: None,
                },
                CandidateItem {
                    text: "腻好".to_owned(),
                    comment: None,
                },
            ],
            selected: 0,
            page_index: 0,
            total_candidates: 5,
            page_size: 7,
        };
        let handle = ui.handle();
        handle.update_appearance(candidate_ui::CandidateAppearance::from_config(&daemon_cfg));
        handle.update(
            Some(demo_comp.clone()),
            CaretRect::default(),
            InputMode::Chinese,
            true,
            false,
        );
        std::thread::sleep(Duration::from_millis(450));

        // Guardian Pill Spring slide: 1 -> 2.
        demo_comp.selected = 1;
        handle.update(
            Some(demo_comp.clone()),
            CaretRect::default(),
            InputMode::Chinese,
            true,
            false,
        );
        std::thread::sleep(Duration::from_millis(450));

        // Guardian Pill Spring slide: 2 -> 3.
        demo_comp.selected = 2;
        handle.update(
            Some(demo_comp),
            CaretRect::default(),
            InputMode::Chinese,
            true,
            false,
        );
        std::thread::sleep(Duration::from_millis(400));

        // Auxiliary Slot Breath Reveal (downward expand + 2 px scanning shimmer).
        handle.set_aux_slot(Some(AuxSlot::loading(AuxKind::Translation, "en")));
        std::thread::sleep(Duration::from_millis(550));

        handle.set_aux_slot(Some(AuxSlot::ready(AuxKind::Translation, "Hello", "en")));
        std::thread::sleep(Duration::from_millis(550));

        handle.hide();
        ui.shutdown();
        return;
    }

    let mut ui = if opts.headless {
        None
    } else {
        match CandidateUi::start() {
            Ok(u) => Some(u),
            Err(e) => {
                attach_parent_console_if_needed();
                eprintln!("failed to start candidate UI: {e}");
                std::process::exit(1);
            }
        }
    };

    let ui_handle = ui.as_ref().map(|u| {
        let h = u.handle();
        h.update_appearance(candidate_ui::CandidateAppearance::from_config(&daemon_cfg));
        h
    });
    let mut daemon_mutex_guard = None;
    if !opts.headless && !opts.demo_ui {
        use windows::core::w;
        use windows::Win32::System::Threading::CreateMutexW;
        if let Ok(h) = unsafe { CreateMutexW(None, false, w!("Local\\DaimonImeDaemonV1")) } {
            daemon_mutex_guard = Some(h);
        }
        // Optional one-shot background sync at startup strictly when offline_only == false.
        if !daemon_cfg.offline_only {
            if let Ok(cur_exe) = std::env::current_exe() {
                if let Some(dir) = cur_exe.parent() {
                    let sync_exe = dir.join("daimon-sync.exe");
                    if sync_exe.is_file() {
                        use std::os::windows::process::CommandExt;
                        let _ = std::process::Command::new(&sync_exe)
                            .args(["--boot-delay", "15", "--silent"])
                            .creation_flags(0x0800_0000)
                            .spawn();
                    }
                }
            }
        }
    }

    let aux_provider = Arc::new(AuxProvider::new(AuxConfig::from_daemon_config(&daemon_cfg)));
    let metrics = Arc::new(DaemonMetrics::new(
        daemon_cfg.offline_only,
        daemon_cfg.game_shield,
        custom_snapshot_loaded,
    ));
    let stop_flag = Arc::new(AtomicBool::new(false));
    let config_generation = Arc::new(AtomicU64::new(1));
    let mode_override_gen = Arc::new(AtomicU64::new(0));
    let mode_override_val = Arc::new(AtomicU8::new(u8::from(
        daemon_cfg.default_mode == InputMode::English,
    )));
    let mut tray_icon = if !opts.headless && !opts.demo_ui {
        match tray::TrayIcon::start(
            data_dir.clone(),
            opts.pipe_name.clone(),
            Arc::clone(&engine),
            Arc::clone(&aux_provider),
            Arc::clone(&metrics),
            ui_handle.clone(),
            Arc::clone(&config_generation),
            Arc::clone(&mode_override_gen),
            Arc::clone(&mode_override_val),
            Arc::clone(&stop_flag),
        ) {
            Ok(t) => Some(t),
            Err(e) => {
                log_diag("tray.start_failed", None, Some(-1));
                attach_parent_console_if_needed();
                eprintln!("warning: system tray disabled: {e}");
                None
            }
        }
    } else {
        None
    };
    let tray_handle = tray_icon.as_ref().map(|t| t.handle());

    let mut shield_monitor = if !opts.headless {
        match GameShieldMonitor::start(
            Arc::clone(&handshake_registry),
            Arc::clone(&game_profiles),
            ui_handle.clone(),
            tray_handle.clone(),
            metrics.game_shield_flag(),
        ) {
            Ok(monitor) => Some(monitor),
            Err(e) => {
                log_diag("shield.start_failed", None, Some(-1));
                attach_parent_console_if_needed();
                eprintln!("warning: game shield monitor disabled: {e}");
                None
            }
        }
    } else {
        None
    };

    let server_res = run_pipe_server(
        &opts.pipe_name,
        data_dir.clone(),
        Arc::clone(&engine),
        app_memory,
        game_profiles,
        handshake_registry,
        Arc::clone(&aux_provider),
        metrics,
        ui_handle,
        tray_handle,
        config_generation,
        mode_override_gen,
        mode_override_val,
        stop_flag,
    );

    if let Some(ref mut t) = tray_icon {
        t.shutdown();
    }

    aux_provider.shutdown();
    if let Some(ref mut monitor) = shield_monitor {
        monitor.shutdown();
    }
    let _ = engine.save_habits();
    if let Some(ref mut u) = ui {
        u.shutdown();
    }
    if let Some(h) = daemon_mutex_guard {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(h);
        }
    }

    if let Err(e) = server_res {
        attach_parent_console_if_needed();
        eprintln!("pipe server error: {e}");
        std::process::exit(1);
    }
}
