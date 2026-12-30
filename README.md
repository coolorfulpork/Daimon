# Daimon IME

A lightweight, smooth, gaming-compatible Windows input method built in pure Rust (`windows-rs` 0.58, TSF, Direct2D / DirectWrite / D3D11 / DirectComposition / DWM).

- **License**: [Apache-2.0](LICENSE)
- **Architecture & Hardening Rules**: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- **Motion Specification**: [docs/MOTION_SPEC.md](docs/MOTION_SPEC.md)
- **Privacy Policy**: [PRIVACY.md](PRIVACY.md)
- **Code Signing Policy**: [docs/CODE_SIGNING_POLICY.md](docs/CODE_SIGNING_POLICY.md)
- **Contributing**: [CONTRIBUTING.md](CONTRIBUTING.md)

## Download & Install (v1.0.0)

Download the latest release from [GitHub Releases](https://github.com/coolorfulpork/Daimon/releases/latest):

- **Installer (recommended)**: `DaimonIME-Setup-v1.0.0-x64.exe` — double-click to install, register x64 + x86 TSF DLLs, configure least-privilege logon tasks, and launch the Control Center.
- **Portable bundle**: `daimon-ime-windows-x64.zip` — extract and run `install.ps1` in an elevated PowerShell.
- **Checksums**: verify downloads against `SHA256SUMS.txt`.

Switch to **Daimon IME** anytime with `Win + Space`.

## Features (v1.0.0)

- **Ultra-light footprint**: Pure native Win32/Direct2D with static CRT (`+crt-static`, zero VC++ redistributable, zero WebView2/Electron). Resident `daimon-daemon.exe` runs at **`~10.5 MB` Working Set** with `0%` idle CPU.
- **7 Input Schemes**: Full Pinyin, Xiaohe, Ziranma, Microsoft Double Pinyin, Wubi 86, Japanese Romaji, and Korean 2-Set in a unified decoder with mixed Chinese/English input and smart typo tolerance.
- **Punctuation Palette & 10 Unicode Special Fonts**: Type `/` for quick symbols (`/bd`, `/fh`, `/jt`, `/sx`, `/xh`, `/xl`, `/dw`, `/bq`), `/f<text>` for instant styled text (Gothic, Script, Double-Struck, Bold Italic, Monospace, Circled, Small Caps, Fullwidth, Ornament Luna), and press `Ctrl + .` to toggle Chinese/English punctuation.
- **Liquid-Glass Control Center & Themes**: 3 curated themes (`CrimsonObsidian` default, `AmethystNight`, `IvoryGold`), real desktop frosted glass blur, crystal decanter live memory gauge (`0–50 MB` scale with `35 MB` line), liquid-glass buttons and refractive lens sliders, bilingual Chinese / English UI, and reserved local upgrade modal.
- **Real Windows 11 Acrylic Tray Menu**: Frameless `DWMSBT_TRANSIENTWINDOW` frosted glass popover (with Win10 acrylic fallback) for quick skin, layout, scheme, punctuation, font style, offline mode, and dictionary sync controls.
- **Local Habit Learning**: Exponential half-life frequency decay, bigram boosts, automatic new-word formation, `Ctrl+Del` suppression, and backspace-after-commit demotion.
- **Game Shield & Safe Fallback**: Automatic English pass-through for games (16 built-in profiles + `games.toml`) and fallback to Windows default IME on strict anti-cheat, unhandled exclusive fullscreen, or 300 ms TSF handshake timeout. Zero DLL injection or rendering hooks.
- **Offline-First Sync Worker**: `daimon-sync.exe` fetches open-source dictionaries on demand, atomically swaps `active.ddict` via OS mmap, notifies hot reload, and exits immediately (`0 MB` idle).
- **BYOK AI Translation Slot**: OpenAI-compatible provider presets with 256-entry LRU cache and DPAPI-encrypted API keys (`Tab` / `Shift+Tab`, never shifts top local candidates).

## Architecture

| Artifact | Arch | Role | Steady-State Footprint |
| :--- | :--- | :--- | :--- |
| `daimon_tsf_x64.dll` / `daimon_tsf_x86.dll` | `x64` / `x86` | Stateless TSF COM shell (UILess, fail-open IPC, zero network) | `< 300 KB` binary |
| `daimon-daemon.exe` | `x64` | Sole resident engine, D2D UI, Acrylic tray, Game Shield, IPC server | `~10.5 MB` RAM, `0%` idle CPU |
| `daimon-sync.exe` | `x64` | Boot-delayed differential sync, splash & status card | `0 MB` (exits after run) |
| `daimon-settings.exe` | `x64` | Native Win32 liquid-glass Control Center (zero network DLLs) | `0 MB` (exits on close) |

## Build & Package

```powershell
# Build all binaries (x64 + x86 TSF DLL) and run workspace tests
powershell -ExecutionPolicy Bypass -File scripts/build-all.ps1

# Build Inno Setup installer, portable zip, and SHA256SUMS.txt into release/
powershell -ExecutionPolicy Bypass -File scripts/package-installer.ps1
```

## Scripted Install / Uninstall

Run in an **elevated** PowerShell:

```powershell
# Install (registers x64 + x86 TSF DLLs and least-privilege logon tasks)
powershell -ExecutionPolicy Bypass -File scripts/install.ps1

# Optional custom non-C: data directory
powershell -ExecutionPolicy Bypass -File scripts/install.ps1 -DataDir D:\DaimonData

# Uninstall (preserves user data unless -PurgeData is passed)
powershell -ExecutionPolicy Bypass -File scripts/uninstall.ps1
```
