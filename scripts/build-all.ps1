$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

$CargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if (Test-Path $CargoBin) {
    $env:PATH = "$CargoBin;$env:PATH"
}

# Scrub local developer paths and PDB absolute paths from release artifacts.
$RemapFlags = @(
    "-C", "target-feature=+crt-static",
    "-D", "warnings",
    "--remap-path-prefix=$($env:USERPROFILE)=~",
    "--remap-path-prefix=$Root=.",
    "-C", "link-arg=/PDBALTPATH:%_PDB%"
)
if ($env:CARGO_ENCODED_RUSTFLAGS) {
    $env:CARGO_ENCODED_RUSTFLAGS = $env:CARGO_ENCODED_RUSTFLAGS + [char]0x1f + ($RemapFlags -join [char]0x1f)
} else {
    $env:CARGO_ENCODED_RUSTFLAGS = ($RemapFlags -join [char]0x1f)
}
# Ensure CARGO_ENCODED_RUSTFLAGS takes precedence cleanly without conflicting RUSTFLAGS.
Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue

Write-Host "==> Building daimon-sync helper for integration tests..." -ForegroundColor Cyan
cargo build --bin daimon-sync --locked
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "==> Running workspace tests (locked)..." -ForegroundColor Cyan
cargo test --workspace --locked
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "==> Building x64 release artifacts..." -ForegroundColor Cyan
cargo build --workspace --release --locked
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "==> Building x86 TSF DLL (i686-pc-windows-msvc)..." -ForegroundColor Cyan
cargo build -p daimon-tsf --target i686-pc-windows-msvc --release --locked
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$Dist = Join-Path $Root "dist"
New-Item -ItemType Directory -Force -Path $Dist | Out-Null

$Artifacts = @(
    @{ Src = "target\release\daimon_tsf.dll";                        Dst = "dist\daimon_tsf_x64.dll" },
    @{ Src = "target\i686-pc-windows-msvc\release\daimon_tsf.dll";   Dst = "dist\daimon_tsf_x86.dll" },
    @{ Src = "target\release\daimon-daemon.exe";                     Dst = "dist\daimon-daemon.exe" },
    @{ Src = "target\release\daimon-sync.exe";                       Dst = "dist\daimon-sync.exe" },
    @{ Src = "target\release\daimon-settings.exe";                   Dst = "dist\daimon-settings.exe" },
    @{ Src = "installer\games.toml";                                 Dst = "dist\games.toml" }
)

Write-Host "==> Collecting artifacts into dist/..." -ForegroundColor Cyan
foreach ($item in $Artifacts) {
    $srcPath = Join-Path $Root $item.Src
    $dstPath = Join-Path $Root $item.Dst
    if (-not (Test-Path -LiteralPath $srcPath)) {
        throw "Expected artifact missing: $srcPath"
    }
    Copy-Item -Force -LiteralPath $srcPath -Destination $dstPath
}

Write-Host "`n==> Build summary:" -ForegroundColor Green
Get-ChildItem $Dist | Select-Object Name, @{ Name = "SizeKB"; Expression = { [math]::Round($_.Length / 1KB, 1) } } | Format-Table -AutoSize
