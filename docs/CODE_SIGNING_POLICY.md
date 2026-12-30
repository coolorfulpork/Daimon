# Code Signing Policy

This policy describes the open-source code signing model for **Daimon IME** (planned integration with [SignPath Foundation](https://signpath.org/) / [SignPath.io](https://about.signpath.io/)).

> Status: Policy template prepared for v1.0 open-source release. Signing requests will be enabled once the public GitHub repository is published and onboarded to SignPath Foundation.

## Purpose

Windows Text Services Framework (TSF) input methods are loaded into host applications, including games protected by anti-cheat and Trusted Mode checks. Authentic, verifiable code signatures built reproducibly from public source code reduce false positives while keeping full transparency.

## Signing Scope

Only release binaries built directly by GitHub Actions from tagged commits on `main` are eligible for signing:

- `daimon_tsf_x64.dll`
- `daimon_tsf_x86.dll`
- `daimon-daemon.exe`
- `daimon-sync.exe`
- `daimon-settings.exe`

Third-party GPL dictionaries and user-supplied data files are never bundled into signed installers or binaries.

## Build Provenance & Security

- Builds run exclusively on clean `windows-latest` GitHub Actions runners with `Cargo.lock` enforced (`--locked`).
- All binaries link the CRT statically (`+crt-static`) to eliminate external VC++ redistributable tampering or launch failures.
- `daimon_tsf_*.dll` contains zero networking imports, zero process spawning, zero hooks/injection, and exports exactly the 4 standard COM entry points.
- Every release publishes `SHA256SUMS.txt` alongside `daimon-ime-windows-x64.zip`.

## Team Roles

- **Committers and Reviewers**: Project maintainers listed in the repository's maintainer configuration (`main` branch protected, PR review required before merge).
- **Approvers**: Designated release owners who verify tag provenance, test outputs, and PE audit checks before approving each signing request in SignPath.

## Privacy Statement

See [PRIVACY.md](../PRIVACY.md) for Daimon IME's offline-first, zero-telemetry privacy guarantees.
