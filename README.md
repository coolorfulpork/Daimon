# Daimon IME

A lightweight, smooth, gaming-compatible Windows input method built in pure Rust (`windows-rs`, TSF, Direct2D/DirectWrite/DWM).

- **License**: [Apache-2.0](LICENSE)
- **Architecture & Hardening Rules**: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- **Motion Specification**: [docs/MOTION_SPEC.md](docs/MOTION_SPEC.md)
- **Privacy Policy**: [PRIVACY.md](PRIVACY.md)
- **Code Signing Policy**: [docs/CODE_SIGNING_POLICY.md](docs/CODE_SIGNING_POLICY.md)
- **Contributing**: [CONTRIBUTING.md](CONTRIBUTING.md)

## Features (v1.0)

- **Ultra-light footprint**: Pure native Win32/Direct2D with static CRT (`+crt-static`, zero VC++ redistributable requirement). Resident `daimon-daemon.exe` runs around ~13 MB Working Set with `0%` idle CPU.
- **Unified smart decoding**: Full Pinyin plus Xiaohe, Ziranma, and Microsoft Double Pinyin in a single syllable lattice (full + initialism mixed input, QWERTY adjacent-key / transposition / duplicate-letter / fuzzy / missing-`g` tolerance).
- **Local habit learning**: Exponential half-life frequency decay, bigram boosts, automatic new-word formation, `Ctrl+Del` suppression, and backspace-after-commit demotion.
- **Game Shield & safe fallback**: Automatic English pass-through for games (16 built-in profiles + `games.toml`), left-Shift toggle guard, chat-key Chinese toggle with Enter/Esc auto-return, `~` console lock, and automatic fallback to Windows default IME on strict anti-cheat, unhandled exclusive fullscreen, or 300 ms TSF handshake timeout. Zero DLL injection or rendering hooks.
- **Short-lived boot sync worker**: `daimon-sync.exe` fetches differential open-source dictionaries (offline-first default), maintains `habits.dat`, atomically builds `active.ddict`, notifies hot reload, plays an optional Dual-Arc splash + 280×68 status card, and exits immediately (`0 MB` idle).
- **Dedicated bottom-row translation & AI**: BYOK OpenAI-compatible provider with 256-entry LRU cache and DPAPI-encrypted API keys (`Tab` / `Shift+Tab`, never shifts top `1..7` local candidates).
- **On-demand native settings**: `daimon-settings.exe` provides live memory/latency telemetry, scheme and Game Shield controls, DPAPI masked key entry, and exits cleanly when closed (`0 MB` idle).

## Architecture

| Artifact | Arch | Role | Steady-State Footprint |
| :--- | :--- | :--- | :--- |
| `daimon_tsf_x64.dll` / `daimon_tsf_x86.dll` | `x64` / `x86` | Stateless TSF COM shell (UILess, fail-open IPC) | `< 300 KB` binary |
| `daimon-daemon.exe` | `x64` | Sole resident engine, D2D UI, Game Shield, IPC server | `~13 MB` RAM, `0%` idle CPU |
| `daimon-sync.exe` | `x64` | Boot-delayed differential sync, splash & status card | `0 MB` (exits after run) |
| `daimon-settings.exe` | `x64` | Native Win32 settings & telemetry dashboard | `0 MB` (exits on close) |

## Build

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-all.ps1
```

## Install / Uninstall

Run in an **elevated** PowerShell:

```powershell
# Install (registers x64 + x86 TSF DLLs and least-privilege logon tasks)
powershell -ExecutionPolicy Bypass -File scripts/install.ps1

# Optional custom non-C: data directory
powershell -ExecutionPolicy Bypass -File scripts/install.ps1 -DataDir D:\DaimonData

# Uninstall (preserves user data unless -PurgeData is passed)
powershell -ExecutionPolicy Bypass -File scripts/uninstall.ps1
```

## Motion Previews

```powershell
.\dist\daimon-daemon.exe --demo-ui
.\dist\daimon-sync.exe --demo-splash
.\dist\daimon-sync.exe --demo-card
```
