<div align="center">

<img src="docs/media/logo.png" width="112" alt="Daimon IME Logo" />

# Daimon IME

**Pure-Rust · Ultra-Lightweight · Liquid-Glass · Gaming-Compatible Windows Input Method**

[简体中文](README.md) · **English** · [繁體中文](README.zh-TW.md) · [日本語](README.ja.md) · [한국어](README.ko.md)

[![Release](https://img.shields.io/github/v/release/coolorfulpork/Daimon?label=Release&color=c92a3e&style=flat-square)](https://github.com/coolorfulpork/Daimon/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/coolorfulpork/Daimon/ci.yml?branch=main&label=CI&style=flat-square)](https://github.com/coolorfulpork/Daimon/actions)
[![License](https://img.shields.io/badge/License-Apache%202.0-blue?style=flat-square)](LICENSE)
[![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011%20(x64%20%2B%20x86)-0078D4?style=flat-square)](#download--install-v130)
[![RAM](https://img.shields.io/badge/Resident%20RAM-~9.9%20MB-2ea44f?style=flat-square)](#architecture--process-footprint)
[![CPU](https://img.shields.io/badge/Idle%20CPU-0%25-2ea44f?style=flat-square)](#architecture--process-footprint)

<p>
  <a href="#live-motion--feature-showcase">Showcase</a> ·
  <a href="#download--install-v130">Download</a> ·
  <a href="#key-features">Features</a> ·
  <a href="#shortcuts">Shortcuts</a> ·
  <a href="#architecture--process-footprint">Architecture</a> ·
  <a href="#build--package">Build</a> ·
  <a href="#references--acknowledgments">References</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

</div>

---

> **Daimon IME** is built from scratch in pure Rust (`windows-rs` 0.58) on native Windows APIs (TSF / Direct2D / DirectWrite / D3D11 / DirectComposition / DWM). Compiled with a static CRT (`+crt-static`), it ships with **zero WebView2, zero Electron, and zero VC++ redistributable dependencies**, running at **`~9.9 MB` resident RAM** and **`0%` idle CPU**.

## Live Motion & Feature Showcase

> All animations below are recorded directly from the real Windows application.

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/media/splash-awakening.gif" alt="Daimon Awakening Splash" /><br />
      <sub><b>Awakening Splash</b> — DirectComposition premultiplied-alpha rounded clip with zero halos</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/media/telemetry-eclipse.gif" alt="Eclipse Pulse RAM Telemetry" /><br />
      <sub><b>Eclipse Pulse Telemetry</b> — 270° glass dial + 48-sample waveform, sleeps on tab switch</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/media/themes-showcase.gif" alt="3 Liquid-Glass Themes" /><br />
      <sub><b>3 Liquid-Glass Themes</b> — CrimsonObsidian (default) / AmethystNight / IvoryGold</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/media/tilt-3d.gif" alt="3D Cursor-Proximity Tilt" /><br />
      <sub><b>3D Cursor-Proximity Tilt</b> — Perspective projection with edge refraction and smooth settle</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/media/ai-translate.gif" alt="Live AI Translation Slot" /><br />
      <sub><b>Live AI Translation Slot</b> — <code>Tab</code> triggers shimmer fetch & isolated result; press again to commit</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/media/candidate-motion.gif" alt="Candidate Pill Spring & Smooth Caret" /><br />
      <sub><b>Candidate Pill Spring & Caret</b> — Critically damped capsule slide + 2px always-on glowing caret</sub>
    </td>
  </tr>
</table>

---

## Download & Install (v1.3.0)

Download the latest release from [GitHub Releases](https://github.com/coolorfulpork/Daimon/releases/latest):

| Artifact | Description |
| :--- | :--- |
| **`DaimonIME-Setup-v1.3.0-x64.exe`** | **Recommended installer**: double-click to install or hot-upgrade with zero forced app-close dialogs or restarts; registers x64 + x86 TSF DLLs, configures `HKCU` autostart, and opens the Control Center |
| `daimon-ime-windows-x64.zip` | Portable archive: extract and run `scripts/install.ps1` from an elevated PowerShell |
| `SHA256SUMS.txt` | SHA-256 verification checksums for all release artifacts |

> **Mirror fallback**: If GitHub is slow or unreachable, use **Overview → Check Updates** inside the Control Center to fall back automatically across `GitHub API → jsDelivr CDN → Fastly jsDelivr → GitHub Raw`, with mirror download buttons (`ghfast.top` / `gh-proxy.com`).

- **Switch IME**: press **`Win + Space`** anytime and select **Daimon IME**.
- **Uninstall**: via **Windows Settings → Apps**, Start Menu **Uninstall Daimon IME**, or `scripts/uninstall.ps1` (preserves user dictionaries and habits unless `-PurgeData` is passed).
- **Code Signing**: Release artifacts are currently **unsigned** and built reproducibly on GitHub Actions; verify integrity via `SHA256SUMS.txt`. Open-source code signing via [SignPath Foundation](https://signpath.org/) is planned for a future re-application. (See [Code Signing Policy](docs/CODE_SIGNING_POLICY.md) and [Privacy Policy](PRIVACY.md).)

---

## Key Features

- **Ultra-Light & Network-Isolated**: Pure Win32 / Direct2D with static CRT. All networking (`winhttp.dll` / `crypt32.dll`) is isolated inside the one-shot `daimon-sync.exe` helper; `daimon-daemon.exe`, `daimon-settings.exe`, and both TSF DLLs carry **zero network DLLs**.
- **7 Input Schemes + Mixed CN/EN**: Full Pinyin, Xiaohe, Ziranma, Microsoft Double Pinyin, Wubi 86, Japanese Romaji, and Korean 2-Set in one decoder with lightweight typo tolerance and mixed Chinese/English input.
- **Symbol Palette & 10 Special Fonts**: Type `/` for quick symbol categories (`/bd`, `/fh`, `/jt`, `/sx`, `/xh`, `/xl`, `/dw`, `/bq`), `/f<text>` for 10 instant Unicode font styles, and `Ctrl + .` to toggle Chinese/English punctuation.
- **Liquid-Glass Control Center & 3D Celestial Armillary**: 3 curated themes with follow-system light/dark switching, bilingual Chinese / English UI, real DWM frosted glass blur, 3D perspective cursor tilt, and a console-only **3D Celestial Armillary** (front/back hemisphere orbital occlusion, 48-tick counter-rotating bezel, dynamic constellation tethers, ignition & click resonance shockwaves; zero refraction & zero background overhead when closed).
- **Minimal Floating Badge & Zero-Stutter Typing**: Non-activating `34×34 DIP` mode badge (strictly mutually exclusive with tray icon; fixed idle `Shift` toggle & cross-window focus sync with `550ms` hold guard), async background habit persistence, and `D2D1_PRESENT_OPTIONS_IMMEDIATELY`.
- **Productivity Tools & Sogou `.scel` Import**: Single-commit English prefix recall, instant 2–8 char slang promotion, inline `=` calculator, `rq`/`sj` date/time snippets, optional CN/EN auto-spacing (`auto_cn_en_space`), and pure-Rust Sogou `.scel` cell-dictionary import.
- **Auto-Expanding Candidate Bar**: Dynamically widens up to `84%` of the current monitor work area (capped at `1480 DIP`) with emergency preedit wrapping, 2D spring carets, and multi-row horizontal candidate flow.
- **Windows 11 Acrylic Tray Menu**: Frameless `DWMSBT_TRANSIENTWINDOW` popover (Win10 acrylic fallback) for quick skin, layout, scheme, punctuation, font style, offline mode, and dictionary sync toggles.
- **Local Habit Learning**: Exponential half-life frequency decay, bigram boosts, automatic new-word formation, `Ctrl + Del` suppression, and backspace-after-commit demotion—all stored strictly locally.
- **Game Shield & Native Launcher Support**:
  - Desktop matchmaking launchers (**5E Arena, Perfect World Arena, FACEIT**) stay unmanaged so lobby and friend chat input work natively;
  - Actual 3D game binaries (e.g., `cs2.exe`, `dota2.exe`, configured via external `games.toml`) default to safe English pass-through and fall back on strict anti-cheat, exclusive fullscreen, or 300 ms handshake timeout;
  - Fallback **prioritizes enabled zh-CN system IMEs** (e.g., Microsoft Pinyin) instead of locking users into an English-only layout. Zero DLL injection or rendering hooks.
- **Offline-First Dictionary Sync**: `daimon-sync.exe` fetches open-source dictionaries on demand, atomically swaps `active.ddict` via OS `mmap`, triggers hot reload, and exits (`0 MB` idle). Offline mode blocks all outbound requests.
- **BYOK AI Translation & Continuation Slot**: OpenAI-compatible presets with a 256-entry LRU cache and DPAPI-encrypted API keys (`Tab` / `Shift + Tab`, never shifts top local candidates).

---

## Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Win + Space` | Switch between system IMEs and Daimon IME |
| `Shift` (tap) | Toggle Chinese / English mode (Left Shift blocked in games by default) |
| `Ctrl + .` | Toggle Chinese full-width / English half-width punctuation |
| `/` + code | Open symbol palette (`/bd`, `/fh`, `/jt`, `/sx`, `/bq`, etc.) |
| `/f` + text | Convert text into one of 10 Unicode special font styles |
| `Tab` / `Shift + Tab` | Trigger AI translation / continuation slot (press again to commit) |
| `=` + expr | Inline arithmetic calculator |
| `rq` / `sj` | Instant current date / time candidates |
| `Ctrl + Del` | Suppress or delete the currently selected learned candidate |

---

## Architecture & Process Footprint

| Artifact | Arch | Role | Steady-State Footprint |
| :--- | :---: | :--- | :--- |
| `daimon_tsf_x64.dll` / `daimon_tsf_x86.dll` | `x64` / `x86` | Stateless TSF COM shell (UILess, fail-open IPC, 4 standard exports, 0 network DLLs) | `< 330 KB` binary |
| `daimon-daemon.exe` | `x64` | Sole resident engine, Direct2D UI, Acrylic tray, Game Shield, IPC server (0 `winhttp.dll` / `crypt32.dll`) | `~9.9 MB` RAM, `0%` idle CPU |
| `daimon-sync.exe` | `x64` | Network-isolated helper for dict sync, multi-channel update checks, and AI bridge (`--aux-stdin`) | `0 MB` (exits after run) |
| `daimon-settings.exe` | `x64` | Native Win32 liquid-glass Control Center & Eclipse telemetry (0 network DLLs) | `0 MB` (exits on close) |

---

## Build & Package

```powershell
# Build all binaries (x64 + x86 TSF DLLs) and run workspace tests
powershell -ExecutionPolicy Bypass -File scripts/build-all.ps1

# Package Inno Setup installer, portable zip, and SHA256SUMS.txt into release/
powershell -ExecutionPolicy Bypass -File scripts/package-installer.ps1
```

Scripted install / uninstall (elevated PowerShell):

```powershell
powershell -ExecutionPolicy Bypass -File scripts/install.ps1
powershell -ExecutionPolicy Bypass -File scripts/install.ps1 -DataDir D:\DaimonData
powershell -ExecutionPolicy Bypass -File scripts/uninstall.ps1
```

---

## References & Acknowledgments

Thanks to the open-source projects, engineering references, and creators whose work inspired Daimon IME's architecture, liquid-glass shaders, motion physics, and dictionary pipeline (full third-party notices in [NOTICE](NOTICE)):

### Open-Source Projects & Engineering References
| Project / Resource | Author / Maintainer | Reference Scope |
| :--- | :--- | :--- |
| **Panel UI** (MIT License) | Original UI Design: **万宸舟** · C++ Optimization: **LNate** (`LNate.cn`) | Control Center glass architecture, HLSL 3D tilt/reveal/HostBackdrop shaders, vector icon paths, and spring math (ported to pure Rust; see [NOTICE](NOTICE)) |
| [MetasequoiaIME / 水杉输入法](https://github.com/metasequoiaime/msime-windows) | **苏小凡Channel** ([BV1jbpA6hEHo](https://www.bilibili.com/video/BV1jbpA6hEHo/)) | Windows TSF IME architecture and real-world UX pitfalls reference |
| [qyin-liquid-glass](https://github.com/Qyin24/qyin-liquid-glass) | **Qyin24** | Liquid-glass refraction and frosted surface styling reference |
| [LeiBox](https://leibox.pantoria.cn/) | **LeiBox** | Micro-interaction curves (`liquid-glass-button`, `liquid-glass-slider`, `glass-badge-upgrade`) |
| [Rime Ice / 雾凇拼音](https://github.com/iDvel/rime-ice) | **iDvel** | Runtime on-demand open-source Chinese dictionary sources (fetched by `daimon-sync`, never bundled) |

### Design & Motion Inspiration Videos (Bilibili)
- **吴哲轩chris** — [一个页面布局 skill，让 AI 做出高级感后台](https://www.bilibili.com/video/BV1xn2jzdEgV/)
- **元神别宋了** — [我把 300 种 UI 效果做成了能交互的提示词百科｜UI Atlas](https://www.bilibili.com/video/BV1CL1fzKE16/)
- **长耳朵的猫君** — [本地大模型让整句盲打，首选一次打对，不卡顿｜Nova 星语输入法](https://www.bilibili.com/video/BV1A61tzUEzs/)
- **夕风寒** — [Gemini！猫神降临！氖猫设计的 UI 审美实在是太强大了](https://www.bilibili.com/video/BV14qyGzrEmP/)
- **学会ae就改名-Arvin** — [“我梦见一片焦土，一株破土而生的新蕊”](https://www.bilibili.com/video/BV126bS6FEDe/)

---

## Changelog

See [CHANGELOG.md](CHANGELOG.md) for the full release history.

**Latest `v1.3.0` (2027-01-01)**:
- Added console-only **3D Celestial Armillary** astrolabe centerpiece (front/back hemisphere occlusion, 48-tick counter-rotating bezel, constellation tethers, ignition & click resonance shockwaves; zero refraction & zero background overhead).
- Zero-restart / zero-close-apps hot upgrade installer (`CloseApplications=no`, SHA-256 skip, `HKCU` autostart with legacy cleanup).
- Added non-activating `34×34 DIP` floating badge; fixed idle `Shift` toggle & cross-window focus sync with `550ms` hold guard.
- Added single-commit English prefix recall, slang promotion, async habit saves, `=` calculator, `rq`/`sj` date/time, optional CN/EN auto-spacing, pure-Rust `.scel` import, and follow-system theme.

---

## Documentation & License

- **License**: [Apache-2.0](LICENSE) (see [NOTICE](NOTICE))
- **Architecture & Hardening**: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- **Motion Specification**: [docs/MOTION_SPEC.md](docs/MOTION_SPEC.md)
- **Privacy Policy**: [PRIVACY.md](PRIVACY.md)
- **Code Signing Policy**: [docs/CODE_SIGNING_POLICY.md](docs/CODE_SIGNING_POLICY.md)
- **Contributing**: [CONTRIBUTING.md](CONTRIBUTING.md)
