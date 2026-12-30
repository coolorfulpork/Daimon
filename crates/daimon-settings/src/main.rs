use daimon_ipc::guids::{IPC_PIPE_NAME, IPC_PROTOCOL_VERSION};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        println!("daimon-settings {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    println!(
        "daimon-settings {} (M0 skeleton, daemon pipe: {IPC_PIPE_NAME} v{IPC_PROTOCOL_VERSION}).",
        env!("CARGO_PKG_VERSION")
    );
}
