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
| 7 | **Dual-Arc Awakening Splash** | First-launch / optional boot splash morphing into bottom-right sync card | Center dual-arc emblem convergence + light sweep + shrink-dock transition | ~1.2 s total | `WS_EX_NOACTIVATE \| WS_EX_TRANSPARENT \| WS_EX_LAYERED`; 3-mode setting (Every Boot / First Launch / Silent); exits to `0 MB` |
| 8 | **Preedit Smooth Caret & Caret-Follow Glide** | 2 px rounded caret inside candidate preedit row + small same-line candidate window step | Critically damped glide + sinusoidal breathing blink (~65 ms caret, ~70 ms window) | 65–70 ms settle | Snaps immediately on `< 60 ms` rapid typing, line wrap, or window change |
| 9 | **Experimental Smooth Caret Overlay** | Optional desktop-only zero-injection 2 px transparent caret driven by TSF `GetTextExt` | Interpolated screen-space glide over reported caret rect | ~65 ms settle | Strictly zero injection; auto-disabled in Game Shield mode and when host omits caret updates |

## Milestone Mapping

- **M4 (Current)**: Structural support for the dedicated bottom `AuxSlot` row in `daimon-daemon` and the transient `280×68` DIP bottom-right sync card in `daimon-sync.exe` with 2 px progress hairline.
- **M5+ Polish Pass**: Full `DirectComposition` / VSync-paced spring interpolation for Guardian Pill Spring, Dual-Nature Polarity Flip, Mode Halo Micro-Bubble, and final visual palette tuning.
