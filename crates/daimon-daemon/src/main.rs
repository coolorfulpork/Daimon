use daimon_engine::{Engine, EngineConfig};
use daimon_ipc::guids::{IPC_PIPE_NAME, IPC_PROTOCOL_VERSION};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        println!("daimon-daemon {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    let engine = Engine::new(EngineConfig::default());

    if args.iter().any(|a| a == "--check") {
        println!("daimon-daemon check ok");
        println!("  version: {}", env!("CARGO_PKG_VERSION"));
        println!("  ipc_pipe: {IPC_PIPE_NAME} (protocol v{IPC_PROTOCOL_VERSION})");
        println!("  default_scheme: {:?}", engine.config().scheme);
        println!("  target_resident_ram: 15-35 MB (idle 0% CPU)");
        return;
    }

    println!(
        "daimon-daemon {} initialized (M0 skeleton, pipe: {IPC_PIPE_NAME}). Run with --check or --version.",
        env!("CARGO_PKG_VERSION")
    );
}
