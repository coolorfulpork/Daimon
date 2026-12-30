# Daimon Architecture & Scope Specification

**Daimon** is an open-source, lightweight, gaming-compatible Windows input method (IME) built with Rust and native Win32/TSF/Direct2D APIs, licensed under **Apache-2.0**.

> Naming: *Daimon* (Greek) — dual spirit acting as both guardian and companion. For this IME, it guards ultra-low footprint and gaming stability while staying quietly adaptive to typing habits.

## 1. License & Dictionary Strategy

- Source code and official binaries are licensed under **Apache-2.0**.
- External open-source dictionaries (such as GPL-3.0 `rime-ice`) are **not** bundled or statically compiled into the installer. Instead, `daimon-sync.exe` dynamically fetches differential updates at runtime and compiles local read-only `mmap` snapshots, keeping license boundaries clean.

## 2. Process Topology (Cold/Hot Separation)

| Component | Lifetime | Target Footprint | Responsibilities |
| :--- | :--- | :--- | :--- |
| `daimon_tsf_x64.dll` / `daimon_tsf_x86.dll` | Loaded in-process by `msctf.dll` | `< 500 KB` binary, stateless | Minimal TSF COM shell: key forwarding, pass-through in game mode, `ITfEditSession` commit, UILess protocol reporting, IPC handshake heartbeat. Zero business logic or networking. |
| `daimon-daemon.exe` | Sole resident background process | `15–35 MB` RAM, `0%` idle CPU | Decoding engine (`mmap` Trie/FST + SQLite WAL habit DB + full/double pinyin + Lattice/Viterbi typo correction), Direct2D/DirectWrite/DirectComposition candidate UI (`WS_EX_NOACTIVATE \| WS_EX_TOPMOST \| WS_EX_TOOLWINDOW`), game shield (`SetWinEventHook` + 300 ms handshake fallback), SDDL-protected Named Pipe server, translation/AI dispatch. |
| `daimon-sync.exe` | Boot-delayed (15 s) short-lived worker | Runs `1–3 s`, then exits (`0 MB` idle) | Optional compact sync card: fetches differential hotwords and community game rules JSON, runs habit decay and new-word consolidation, atomically builds read-only `mmap` snapshot, signals daemon swap, exits immediately so Windows reclaims 100% of temporary memory. |
| `daimon-settings.exe` | On-demand UI | `0 MB` when closed | Performance telemetry dashboard, dictionary sources, BYOK API keys, JSON skin settings, game compatibility diagnostics. |

## 3. Game Compatibility & Anti-Cheat Safety

- **Zero prohibited techniques**: No DLL injection into games, no DirectX/Vulkan `Present` hooking, no unsigned kernel drivers, no game memory reading.
- **Automatic game shield**:
  1. Detects foreground game process via `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)`.
  2. Defaults to English pass-through with left-Shift toggle suppression to avoid WASD conflicts.
  3. Switches to Chinese on configured chat keys and snaps back to English on commit (`Enter`) or cancel (`Esc`).
  4. **300 ms TSF handshake fallback**: If a game blocks the third-party TSF DLL (e.g., CS2 default Trusted Mode, Vanguard, FACEIT, 5E, Perfect World) or runs exclusive fullscreen without UILess self-rendering, Daimon automatically falls back to the Windows default IME and restores itself upon switching back to the desktop.
- **Note on CS local callout glossary**: Intentionally excluded from scope. Translation uses the unified pluggable provider below.

## 3.1 Production Hardening & Pitfall Prevention Rules

Lessons distilled from real-world Windows TSF IME issues and user feedback:

1. **IPC Session & Identity Isolation**: Per-session Named Pipe (`\\.\pipe\DaimonImeIpcV1_S<SessionId>`), `FILE_FLAG_FIRST_PIPE_INSTANCE` on the first server instance to prevent pipe squatting, SDDL tightened from `WD` to current user SID + AppContainer `AC` (`D:(A;;GRGW;;;{user_sid})(A;;GRGW;;;AC)S:(ML;;NW;;;LW)`), and client connection with `SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION`.
2. **Zero Privilege Escalation / DLL Hijacking**: `daimon_tsf` MUST NEVER spawn `daimon-daemon.exe` from inside a host process (prevents elevated hosts from spawning an elevated daemon). Any dynamic system DLL load MUST specify `LOAD_LIBRARY_SEARCH_SYSTEM32`.
3. **Null-Context Passthrough**: In `OnTestKeyDown`/`OnKeyDown`/`OnTestKeyUp`/`OnKeyUp`, if no valid `ITfContext` exists, pass keys through immediately without touching IPC (prevents WASD lockup in games without TSF/IMM contexts).
4. **Document Teardown Safety**: Clear pending compositions and cached key state inside `OnUninitDocumentMgr` / `OnPopContext` and send `Reset` without re-entering edit sessions on dying documents (prevents permanent input freeze when busy apps close documents).
5. **Single-Key Pairing**: Keep `OnTestKey*` / `OnKey*` consumption and commit decisions strictly paired so no host receives duplicated characters.
6. **Stable Candidate Slots**: AI continuation and translation MUST live in a dedicated bottom row and NEVER displace or reorder local candidates `1..7` or shift horizontal layout.
7. **Click-Through & Dirty-Checked Rendering**: Candidate popup uses `WS_EX_TRANSPARENT` (or tight card region) so transparent margins/shadows never block clicks behind the window, and skips redundant Direct2D `Present` calls when visual state is unchanged.
8. **Unified Lattice & Ergonomics**: Jointly score full pinyin and initialism/mixed input inside the same lattice; support adjacent-key, transposition, repeated-letter, and fuzzy/missing-`g` tolerance; keep decimals (`1.5`), times (`12:30`), URLs, and emails half-width; support `Ctrl+Del` removal and backspace-after-commit demotion so rejected words never rise to rank 1.
9. **Secret Protection & Non-C: Storage**: Encrypt any stored BYOK API keys with Windows DPAPI (`CryptProtectData`); never log raw keystrokes or passwords in diagnostics; allow custom non-`C:` data directories with atomic temp-file replacement to prevent data loss on full disks.
10. **Visual Polish Deferral**: During M2/M3, keep the candidate popup minimal and functional while prioritizing correctness, game safety, and memory footprint; final visual styling and skin polish follow once core engineering milestones are verified.

## 4. Feature Roadmap

### v1.0 (P0 Core MVP)
- Full Pinyin and Double Pinyin (Xiaohe, Ziranma, Microsoft), typo correction (adjacent keys, transposition, missing/extra letters, fuzzy pinyin, initialism), decayed frequency + user N-gram + auto word creation, `Ctrl+Del` demote/remove, plain-text/Rime dictionary import.
- Game shield: auto-English, left-Shift lock, chat-key toggle & auto-return, 300 ms handshake auto-fallback to Windows default IME.
- Short-lived `daimon-sync.exe` boot worker with optional 2 s frosted-glass status card.
- Pluggable candidate-bar translation & AI continuation: hotkey (`Tab`/`;`) and optional debounce trigger; built-in BYOK cloud translation & LLM continuation; lazy-loaded offline NMT subprocess slot reserved.
- Native Win11 Mica/Acrylic candidate window (Win10 graceful fallback), dark/light system theme sync, per-app state memory, password/incognito learning lock, live memory/latency telemetry dashboard.

### v1.1 (P1)
- Downloadable offline quantized NMT plugin (auto-unloads subprocess when idle).
- Mis-typed English-to-Chinese rollback and commit undo via Backspace.
- Smart half-width punctuation (`1.5`, `https://`), optional CN/EN spacing.
- Prefix quick tools (`=` calculator, `rq`/`sj` date/time, `;` emoji/symbols), Sogou `.scel` import, JSON skin themes.

### v2.0 (P2)
- External zero-injection mini chat bar (clipboard paste fallback for strict anti-cheat titles).
- Encrypted WebDAV/OneDrive sync, portable single-directory mode, optional on-demand clipboard/voice/OCR plugins.

### Non-Goals (Anti-Bloat Red Lines)
- No ads, trending popups, news/weather widgets, dynamic skin store, forced login, browser/context-menu bloat, always-resident updater daemons, embedded AI chat sidebars, always-resident local LLMs, or built-in CS local callout glossary.

## 5. Milestones

- **M0** — Toolchain setup, workspace skeleton, dual-arch (`x64` + `x86`) DLL + binaries compiling with static CRT and verified COM exports.
- **M1** — Minimal typing loop: TSF COM registration, UILess support, SDDL Named Pipe IPC, stub/basic engine, borderless D2D candidate popup.
- **M2** — Smart engine & visual polish: `mmap` dictionary, full/double pinyin, typo correction, SQLite habit decay, Mica/Acrylic high-refresh animations, per-app memory, privacy shield.
- **M3** — Game shield real-world testing: auto-English, Shift guard, chat-key toggle, 300 ms fallback validation in CS2 and other DX/Vulkan titles.
- **M4** — `daimon-sync.exe` boot card + differential open-source sync + BYOK translation/AI continuation + `daimon-settings.exe`.
- **M5** — Installer/uninstaller (dual-arch registration), GitHub Actions reproducible builds, SignPath open-source code signing, v1.0 release.
