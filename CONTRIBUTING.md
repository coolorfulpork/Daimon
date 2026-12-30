# Contributing to Daimon IME

Thank you for helping keep Daimon IME fast, clean, gaming-safe, and fully open source under **Apache-2.0**.

## Prerequisites

- Windows 10/11
- Rust stable toolchain with both x64 and x86 targets:
  ```powershell
  rustup default stable-x86_64-pc-windows-msvc
  rustup target add i686-pc-windows-msvc
  ```
- Visual Studio 2022 Build Tools (`Microsoft.VisualStudio.Workload.VCTools`) with Windows 10/11 SDK
- Python 3.10+ (for PE verification checks)

## Build & Test

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-all.ps1
```

All outputs are placed under `dist/`.

## Engineering Red Lines

Before opening a pull request, verify your changes respect these invariants (see [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)):

1. **Ultra-lightweight footprint**: No Electron, no WebView2, no heavy C dependencies. Keep `daimon_tsf_*.dll` under `500 KB`, statically linked (`+crt-static`), exporting strictly the 4 undecorated COM symbols (`DllCanUnloadNow`, `DllGetClassObject`, `DllRegisterServer`, `DllUnregisterServer`).
2. **Zero idle CPU**: Event-driven loops only; stop animation timers when UI is hidden or settled.
3. **Anti-cheat & security safety**: Never inject DLLs, hook DirectX/Vulkan/OpenGL, load unsigned kernel drivers, read game memory, or spawn `daimon-daemon.exe` from inside `daimon_tsf`. Use session-scoped pipes with tightened user SID + `AC` SDDL and `SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION`.
4. **License hygiene**: Keep code and built-in lexicons clean **Apache-2.0**. Do **not** commit GPL-3.0 dictionaries (e.g., `rime-ice`) directly into the repository; fetch them dynamically at runtime via `daimon-sync`.
5. **Candidate stability**: Auxiliary translation/AI rows must remain in the dedicated bottom slot and never displace local candidates `1..7`.
6. **Secret hygiene**: Never store or log plaintext API keys or raw user keystrokes; always use Windows DPAPI.
