# Daimon IME

A lightweight, smooth, gaming-compatible Windows input method built in pure Rust (`windows-rs`, TSF, Direct2D/DirectComposition).

- **License**: [Apache-2.0](LICENSE)
- **Architecture & Scope**: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- **Current Milestone**: M0 (Workspace skeleton & dual-architecture build verification)

## Workspace Crates

- `crates/daimon-ipc` — Shared TSF GUIDs, Named Pipe constants, and binary length-prefixed IPC protocol.
- `crates/daimon-tsf` — Stateless `cdylib` TSF COM shell compiled for both `x64` and `x86`.
- `crates/daimon-engine` — Core pinyin decoding, scheme definitions, and candidate engine.
- `crates/daimon-daemon` — Sole resident background service (`15–35 MB` target RAM, `0%` idle CPU).
- `crates/daimon-sync` — Short-lived boot-delayed dictionary sync and habit consolidation worker.
- `crates/daimon-settings` — On-demand settings and telemetry dashboard executable.

## Local Build

Requires Rust (`stable-x86_64-pc-windows-msvc` + `i686-pc-windows-msvc` target) and MSVC C++ Build Tools (with Windows 10/11 SDK).

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-all.ps1
```

Compiled outputs are copied to `dist/`:
- `dist/daimon_tsf_x64.dll`
- `dist/daimon_tsf_x86.dll`
- `dist/daimon-daemon.exe`
- `dist/daimon-sync.exe`
- `dist/daimon-settings.exe`
