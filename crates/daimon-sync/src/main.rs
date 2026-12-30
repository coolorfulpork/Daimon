use daimon_ipc::guids::{IPC_PIPE_NAME, IPC_PROTOCOL_VERSION};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        println!("daimon-sync {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    if args.iter().any(|a| a == "--dry-run") {
        println!("daimon-sync dry-run ok");
        println!("  lifecycle: boot(+15s) -> sync -> build mmap snapshot -> notify {IPC_PIPE_NAME} (v{IPC_PROTOCOL_VERSION}) -> exit");
        println!("  steady_state_ram: 0 MB (short-lived worker)");
        return;
    }

    println!(
        "daimon-sync {} (M0 skeleton). Run with --dry-run or --version.",
        env!("CARGO_PKG_VERSION")
    );
}
