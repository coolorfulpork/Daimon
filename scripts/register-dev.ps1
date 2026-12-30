param(
    [switch]$Register,
    [switch]$Unregister
)

$ErrorActionPreference = "Stop"

if ($Register -eq $Unregister) {
    Write-Host "Usage: .\scripts\register-dev.ps1 -Register | -Unregister" -ForegroundColor Yellow
    exit 1
}

$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = New-Object Security.Principal.WindowsPrincipal($identity)
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Write-Error "Administrator privileges are required to register or unregister TSF COM DLLs."
    exit 1
}

$Root = Split-Path -Parent $PSScriptRoot
$DllX64 = Join-Path $Root "dist\daimon_tsf_x64.dll"
$DllX86 = Join-Path $Root "dist\daimon_tsf_x86.dll"

foreach ($dll in @($DllX64, $DllX86)) {
    if (-not (Test-Path $dll)) {
        Write-Error "Missing artifact: $dll. Run scripts\build-all.ps1 first."
        exit 1
    }
}

$RegSvr64 = Join-Path $env:SystemRoot "System32\regsvr32.exe"
$RegSvr32 = Join-Path $env:SystemRoot "SysWOW64\regsvr32.exe"

$Args64 = if ($Register) { @("/s", $DllX64) } else { @("/u", "/s", $DllX64) }
$Args32 = if ($Register) { @("/s", $DllX86) } else { @("/u", "/s", $DllX86) }
$ActionLabel = if ($Register) { "Registering" } else { "Unregistering" }

Write-Host "==> $ActionLabel x64 TSF DLL: $DllX64" -ForegroundColor Cyan
& $RegSvr64 @Args64
if ($LASTEXITCODE -ne 0) {
    Write-Error "regsvr32 (x64) failed with exit code $LASTEXITCODE"
    exit $LASTEXITCODE
}

if (Test-Path $RegSvr32) {
    Write-Host "==> $ActionLabel x86 TSF DLL: $DllX86" -ForegroundColor Cyan
    & $RegSvr32 @Args32
    if ($LASTEXITCODE -ne 0) {
        Write-Error "regsvr32 (x86) failed with exit code $LASTEXITCODE"
        exit $LASTEXITCODE
    }
} else {
    Write-Warning "SysWOW64\regsvr32.exe not found; skipped x86 registration."
}

Write-Host "==> Done." -ForegroundColor Green
