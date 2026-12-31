# Code Signing Policy

This policy documents the open-source code signing model for **Daimon IME**.

> Status: Release artifacts are currently **unsigned** (verify integrity via `SHA256SUMS.txt` and public GitHub Actions provenance). We plan to re-apply for open-source code signing through [SignPath Foundation](https://signpath.org/) once community adoption grows.

## Purpose

Windows Text Services Framework (TSF) input methods are loaded into host applications, including games protected by anti-cheat and Trusted Mode checks. Authentic, verifiable code signatures built reproducibly from public source code reduce antivirus false positives and Windows SmartScreen warnings while maintaining full build transparency.

## Team Roles

Multi-factor authentication (MFA) is required for all accounts holding committer, reviewer, or approver roles on GitHub and SignPath.

- **Committers and Authors**: [@coolorfulpork](https://github.com/coolorfulpork) (`en4our`) — [GitHub repository contributors](https://github.com/coolorfulpork/Daimon/graphs/contributors)
- **Reviewers**: [@coolorfulpork](https://github.com/coolorfulpork) (`en4our`) — reviews pull requests and changes before merging into `main`
- **Approvers**: [@coolorfulpork](https://github.com/coolorfulpork) (`en4our`) — verifies tag provenance, CI test results, and PE import/export audits before approving each signing request in SignPath

## Signing Scope

### What Is Signed
Only release artifacts built automatically by GitHub Actions directly from tagged commits (`v*`) on the public repository `https://github.com/coolorfulpork/Daimon` are eligible for signing:

- `daimon_tsf_x64.dll` (64-bit stateless TSF COM shell)
- `daimon_tsf_x86.dll` (32-bit stateless TSF COM shell)
- `daimon-daemon.exe` (resident IME engine, Direct2D UI, Game Shield)
- `daimon-sync.exe` (one-shot dictionary sync, update checker, and BYOK AI bridge)
- `daimon-settings.exe` (native Win32 Control Center)
- `DaimonIME-Setup-v*-x64.exe` (Inno Setup Windows installer)

### What Is Not Signed
- Local developer builds or artifacts not produced by the official GitHub Actions workflow.
- Third-party GPL dictionaries (none are bundled in source code, binaries, or installers).
- User-supplied dictionary files, configuration files, or local habit data.

## Build Provenance & Security

- All signed builds run exclusively on clean `windows-latest` GitHub Actions runners via [`.github/workflows/ci.yml`](../.github/workflows/ci.yml) with `Cargo.lock` enforced (`--locked`).
- All binaries link the CRT statically (`+crt-static`) with `-D warnings` and remap local build paths.
- Automated PE gate checks enforce:
  - `daimon_tsf_x64.dll` / `daimon_tsf_x86.dll`: `< 500 KB`, zero networking imports, zero process spawning, zero hooks/injection, and strictly the 4 standard COM exports (`DllCanUnloadNow`, `DllGetClassObject`, `DllRegisterServer`, `DllUnregisterServer`).
  - `daimon-daemon.exe` and `daimon-settings.exe`: zero networking DLLs (`winhttp.dll`, `wininet.dll`, `ws2_32.dll`, `mswsock.dll`; and zero `crypt32.dll` in `daimon-daemon.exe`).
  - Zero WebView2 / Electron runtimes across all artifacts.
- Every GitHub Release publishes `SHA256SUMS.txt` alongside `DaimonIME-Setup-v*-x64.exe` and `daimon-ime-windows-x64.zip`.

## Privacy Policy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

See [PRIVACY.md](../PRIVACY.md) for Daimon IME's complete offline-first, zero-telemetry privacy guarantees.
