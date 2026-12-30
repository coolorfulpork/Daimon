$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

$CargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if (Test-Path $CargoBin) {
    $env:PATH = "$CargoBin;$env:PATH"
}

Write-Host "==> Running workspace tests..." -ForegroundColor Cyan
cargo test --workspace
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "==> Building x64 release artifacts..." -ForegroundColor Cyan
cargo build --workspace --release
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "==> Building x86 TSF DLL (i686-pc-windows-msvc)..." -ForegroundColor Cyan
cargo build -p daimon-tsf --target i686-pc-windows-msvc --release
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$Dist = Join-Path $Root "dist"
New-Item -ItemType Directory -Force -Path $Dist | Out-Null

$Artifacts = @(
    @{ Src = "target\release\daimon_tsf.dll";                        Dst = "dist\daimon_tsf_x64.dll" },
    @{ Src = "target\i686-pc-windows-msvc\release\daimon_tsf.dll";   Dst = "dist\daimon_tsf_x86.dll" },
    @{ Src = "target\release\daimon-daemon.exe";                     Dst = "dist\daimon-daemon.exe" },
    @{ Src = "target\release\daimon-sync.exe";                       Dst = "dist\daimon-sync.exe" },
    @{ Src = "target\release\daimon-settings.exe";                   Dst = "dist\daimon-settings.exe" }
)

Write-Host "==> Collecting artifacts into dist/..." -ForegroundColor Cyan
foreach ($item in $Artifacts) {
    $srcPath = Join-Path $Root $item.Src
    $dstPath = Join-Path $Root $item.Dst
    if (-not (Test-Path $srcPath)) {
        throw "Expected artifact missing: $srcPath"
    }
    Copy-Item -Force -Path $srcPath -Destination $dstPath
}

Write-Host "`n==> Build summary:" -ForegroundColor Green
Get-ChildItem $Dist | Select-Object Name, @{ Name = "SizeKB"; Expression = { [math]::Round($_.Length / 1KB, 1) } } | Format-Table -AutoSize
