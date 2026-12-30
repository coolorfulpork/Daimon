# Privacy Policy

**Daimon IME** is designed to be **offline-first, transparent, and zero-telemetry**.

## Core Guarantees

- **Zero Telemetry & Zero Ads**: Daimon collects no analytics, crash beacons, usage metrics, or advertising identifiers.
- **Offline-First Default**: `offline_only` defaults to `true`. In offline mode, neither `daimon-daemon.exe` nor `daimon-sync.exe` initializes any WinHTTP network requests.
- **Password & Sensitive Input Lock**: When a focused field reports password or private input scope (`IS_PASSWORD` / `IS_PRIVATE`), Daimon passes keystrokes straight through without composition, habit learning, word creation, or persistence.
- **Encrypted API Keys (BYOK)**: If you optionally configure an OpenAI-compatible endpoint for translation or continuation (`Tab` / `Shift+Tab`), your API key is encrypted with Windows DPAPI (`CryptProtectData`), stored only as ciphertext (`api_key_dpapi_hex`), decrypted transiently in memory during requests, and zeroized immediately after use. Neither settings UI nor diagnostic commands echo plaintext keys.
- **Sanitized Diagnostics**: Diagnostic logs record only high-level event tags, error codes, and timings — never raw characters, preedit text, window titles, or passwords.
- **No In-Process Networking**: `daimon_tsf_x64.dll` and `daimon_tsf_x86.dll` contain zero networking imports and never read host application memory.

## Local Data Control

All mutable user data (`config.toml`, `habits.dat`, `active.ddict`, `sync_state.toml`, `app_modes.txt`) lives inside one directory (default `%LOCALAPPDATA%\DaimonIme`), which can be relocated to any non-`C:` drive via `DAIMON_DATA_DIR` or `--data-dir`. Running `scripts\uninstall.ps1 -PurgeData` removes all local data completely.
