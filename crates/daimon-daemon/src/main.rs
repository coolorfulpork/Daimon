// SPDX-License-Identifier: Apache-2.0
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod candidate_ui;
mod pipe_server;

use candidate_ui::CandidateUi;
use daimon_engine::{Engine, EngineConfig};
use daimon_ipc::guids::{IPC_PIPE_NAME, IPC_PROTOCOL_VERSION};
use daimon_ipc::protocol::{CandidateItem, CaretRect, CompositionState, InputMode};
use pipe_server::run_pipe_server;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;
use windows::Win32::System::Console::{
    AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE,
};

struct CliOptions {
    show_version: bool,
    show_check: bool,
    headless: bool,
    demo_ui: bool,
    pipe_name: String,
}

fn parse_args() -> CliOptions {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut opts = CliOptions {
        show_version: false,
        show_check: false,
        headless: false,
        demo_ui: false,
        pipe_name: IPC_PIPE_NAME.to_owned(),
    };

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--version" => opts.show_version = true,
            "--check" => opts.show_check = true,
            "--headless" => opts.headless = true,
            "--demo-ui" => opts.demo_ui = true,
            "--pipe-name" => {
                if let Some(name) = args.get(i + 1) {
                    opts.pipe_name = name.clone();
                    i += 1;
                }
            }
            other if other.starts_with("--pipe-name=") => {
                opts.pipe_name = other["--pipe-name=".len()..].to_owned();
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
    let opts = parse_args();

    if opts.show_version {
        attach_parent_console_if_needed();
        println!("daimon-daemon {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    let engine = Engine::new(EngineConfig::default());

    if opts.show_check {
        attach_parent_console_if_needed();
        println!("daimon-daemon check ok");
        println!("  version: {}", env!("CARGO_PKG_VERSION"));
        println!("  ipc_pipe: {} (protocol v{IPC_PROTOCOL_VERSION})", opts.pipe_name);
        println!("  default_scheme: {:?}", engine.config().scheme);
        println!("  lexicon_entries: {}", engine.lexicon().len());
        println!("  target_resident_ram: 15-35 MB (idle 0% CPU)");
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
        let demo_comp = CompositionState {
            preedit: "nihao".to_owned(),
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
        };
        ui.handle().update(
            Some(demo_comp),
            CaretRect::default(),
            InputMode::Chinese,
            true,
            false,
        );
        std::thread::sleep(Duration::from_millis(2500));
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

    let ui_handle = ui.as_ref().map(|u| u.handle());
    let stop_flag = Arc::new(AtomicBool::new(false));

    if let Err(e) = run_pipe_server(&opts.pipe_name, engine.lexicon(), ui_handle, stop_flag) {
        attach_parent_console_if_needed();
        eprintln!("pipe server error: {e}");
        if let Some(ref mut u) = ui {
            u.shutdown();
        }
        std::process::exit(1);
    }

    if let Some(ref mut u) = ui {
        u.shutdown();
    }
}
