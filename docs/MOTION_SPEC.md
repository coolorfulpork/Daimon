# Daimon IME Motion Specification

Inspired by tactile component micro-interactions (such as [LeiBox](https://leibox.pantoria.cn/)) and tailored to **Daimon**'s dual nature (*guardian* low-footprint desktop companion and *tactical* zero-distraction gaming shield).

## Engineering Constraints

- **Pure native rendering**: Direct2D + DirectWrite + DirectComposition (`DWM` rounded corners / backdrop). Zero WebView2, zero Electron, zero Chromium runtime.
- **Event-driven idle cost**: `0%` CPU and zero active animation timers when no composition is open or motion has settled.
- **Fast-typing convergence**: Whenever inter-keystroke interval `< 60 ms`, non-essential spring interpolation snaps immediately to the target state to guarantee zero ghosting and crisp readability.
- **Layout stability rule**: Auxiliary rows (translation / AI continuation) never shift, reorder, or reflow the top `1..7` local candidate row.

## Signature Motion Primitives

| # | Primitive | Context | Physics / Curve | Duration | Fast-Typing / Game Guard |
| :- | :--- | :--- | :--- | :--- | :--- |
| 1 | **Guardian Pill Spring** | Sliding selection capsule across local candidates `1..7` | Critically damped spring (ζ = 1.0, ω ≈ 38 rad/s) | ~90–120 ms settle | Snaps immediately when typing interval `< 60 ms` |
| 2 | **Dual-Nature Polarity Flip** | Switching between daily *Guardian Glass* (frosted Mica/Acrylic) and *Game Tactical Strip* (high-contrast solid translucent border) | Ease-out cubic opacity + 2% subtle scale | 120 ms | Blur disabled automatically in Game Shield mode to protect frame times |
| 3 | **Auxiliary Slot Breath Reveal** | Dedicated bottom row for BYOK Translation / AI continuation (`Tab`) | Vertical height expand `0 → row_height` (ease-out cubic) + 2 px scanning shimmer while loading | 140 ms expand / 900 ms shimmer cycle | Strictly vertical downward expansion; top `1..7` row stays locked |
| 4 | **Retraction Micro-Pulse** | Backspace-after-commit demotion feedback | Single muted opacity pulse on retracted glyph indicator | 90 ms | No bounce; skipped in Game Shield mode |
| 5 | **Mode Halo Micro-Bubble** | Minimal `28×28` DIP dual-arc glyph (`中` / `EN` / `锁`) beside caret on mode switch | 18 ms rise + ease-out hold + fade | 450 ms total | Optional toggle; zero focus steal (`WS_EX_NOACTIVATE \| WS_EX_TRANSPARENT`) |
| 6 | **Daimon Core Sync Card** | Boot-delayed `daimon-sync.exe` bottom-right `280×68` DIP status card | Slide up `12 px` + 2 px progress hairline sweep + fade out on exit | 1–3 s total lifetime | Process terminates immediately after fade; OS reclaims 100% RAM (`0 MB` steady state) |
| 7 | **Dual-Arc Awakening Splash** | Plays when the user opens `daimon-settings.exe` (and automatically on first install) | Center obsidian card with crimson + sacred-gold dual-arc convergence, accent sweep, `DAIMON` wordmark reveal, and smooth fade-out | ~1.05 s total | Runs strictly inside `daimon-settings.exe` (never interrupts background boot sync); skipped via `--no-splash` or CLI flags |
| 8 | **Always-On Smooth Preedit Caret & Glide** | 2 px solid glowing rounded caret (`alpha = 1.0`, zero blinking) inside candidate preedit row + 110 ms D2D entrance fade/float | Critically damped glide (`omega = 62 / 46 / 34` configurable) via DirectWrite `HitTestTextPosition` | ~65–90 ms settle | Zero blinking; timer kills immediately once settled (`0%` idle CPU); game mode renders instantaneously |
| 9 | **Guardian Pill Accent Bar** | Sliding selection capsule with 3 px left glowing accent bar and subtle border across `1..7` candidates | Critically damped spring (`omega = 36`) | ~95 ms settle | Matches Daimon themes (`crimson_obsidian` default, `aurelia_gold`, `lunar_frost`); hot-swaps via `ReloadConfig` |

## Milestone Mapping

- **M4 (Current)**: Structural support for the dedicated bottom `AuxSlot` row in `daimon-daemon` and the transient `280×68` DIP bottom-right sync card in `daimon-sync.exe` with 2 px progress hairline.
- **M5+ Polish Pass**: Full `DirectComposition` / VSync-paced spring interpolation for Guardian Pill Spring, Dual-Nature Polarity Flip, Mode Halo Micro-Bubble, and final visual palette tuning.
