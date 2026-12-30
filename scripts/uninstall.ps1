param(
    [string]$InstallDir = "$env:ProgramFiles\DaimonIme",
    [switch]$PurgeData,
    [switch]$Silent
)

$ErrorActionPreference = "Stop"

function Test-IsAdmin {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Assert-NoReparsePoint {
    param([string]$PathToCheck)
    if ([string]::IsNullOrWhiteSpace($PathToCheck)) { return }
    $current = [System.IO.Path]::GetFullPath($PathToCheck)
    while (-not [string]::IsNullOrEmpty($current)) {
        if (Test-Path -LiteralPath $current) {
            $item = Get-Item -LiteralPath $current -Force
            if (($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) {
                throw "Refusing to operate on reparse point / junction path: $current"
            }
        }
        $parent = Split-Path -Parent $current
        if ($parent -eq $current) { break }
        $current = $parent
    }
}

function Register-PendingDelete {
    param([string]$FilePath)
    try {
        $regPath = "HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager"
        $existing = @()
        try {
            $val = (Get-ItemProperty -Path $regPath -Name "PendingFileRenameOperations" -ErrorAction Stop).PendingFileRenameOperations
            if ($val) { $existing = @($val) }
        } catch {}
        $entry = "\??\$FilePath"
        $updated = $existing + @($entry, "")
        Set-ItemProperty -Path $regPath -Name "PendingFileRenameOperations" -Value ([string[]]$updated) -Type MultiString
    } catch {}
}

if (-not (Test-IsAdmin)) {
    throw "Administrator privileges are required to unregister and uninstall Daimon IME."
}

Assert-NoReparsePoint -PathToCheck $InstallDir

if (-not $Silent) {
    Write-Host "==> Uninstalling Daimon IME from $InstallDir" -ForegroundColor Cyan
}

# Remove scheduled logon tasks and Start Menu shortcut if present.
foreach ($taskName in @("DaimonImeDaemon", "DaimonImeBootSync")) {
    if (Get-Command Unregister-ScheduledTask -ErrorAction SilentlyContinue) {
        Unregister-ScheduledTask -TaskName $taskName -Confirm:$false -ErrorAction SilentlyContinue | Out-Null
    } else {
        $prevErr = $ErrorActionPreference
        $ErrorActionPreference = "Continue"
        schtasks.exe /Delete /F /TN $taskName 2>$null | Out-Null
        $ErrorActionPreference = $prevErr
    }
}
$ProgramsDir = [Environment]::GetFolderPath("CommonPrograms")
if (-not [string]::IsNullOrWhiteSpace($ProgramsDir)) {
    Remove-Item -LiteralPath (Join-Path $ProgramsDir "Daimon IME 控制中心.lnk") -Force -ErrorAction SilentlyContinue
}

# Stop running Daimon processes.
foreach ($procName in @("daimon-daemon", "daimon-sync", "daimon-settings")) {
    Get-Process -Name $procName -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
}
Start-Sleep -Milliseconds 250

$RegSvr64 = Join-Path $env:SystemRoot "System32\regsvr32.exe"
$RegSvr32 = Join-Path $env:SystemRoot "SysWOW64\regsvr32.exe"
$Tsf64 = Join-Path $InstallDir "daimon_tsf_x64.dll"
$Tsf32 = Join-Path $InstallDir "daimon_tsf_x86.dll"

if (Test-Path -LiteralPath $Tsf64) {
    Start-Process -FilePath $RegSvr64 -ArgumentList "/u", "/s", "`"$Tsf64`"" -Wait | Out-Null
}
if ((Test-Path -LiteralPath $Tsf32) -and (Test-Path -LiteralPath $RegSvr32)) {
    Start-Process -FilePath $RegSvr32 -ArgumentList "/u", "/s", "`"$Tsf32`"" -Wait | Out-Null
}

$RebootRecommended = $false
$KnownFiles = @(
    "daimon_tsf_x64.dll",
    "daimon_tsf_x86.dll",
    "daimon-daemon.exe",
    "daimon-sync.exe",
    "daimon-settings.exe"
)

if (Test-Path -LiteralPath $InstallDir) {
    foreach ($file in $KnownFiles) {
        $target = Join-Path $InstallDir $file
        if (-not (Test-Path -LiteralPath $target)) { continue }
        try {
            Remove-Item -LiteralPath $target -Force -ErrorAction Stop
        } catch {
            $stamp = Get-Date -Format "yyyyMMddHHmmss"
            $backup = "$target.del.$stamp"
            Rename-Item -LiteralPath $target -NewName (Split-Path -Leaf $backup) -Force -ErrorAction SilentlyContinue
            Register-PendingDelete -FilePath $backup
            $RebootRecommended = $true
        }
    }
    $remaining = Get-ChildItem -LiteralPath $InstallDir -Force -ErrorAction SilentlyContinue
    if (-not $remaining) {
        Remove-Item -LiteralPath $InstallDir -Force -ErrorAction SilentlyContinue
    }
}

if ($PurgeData) {
    $ConfiguredDataDir = [Environment]::GetEnvironmentVariable("DAIMON_DATA_DIR", "User")
    $TargetDataDir = if (-not [string]::IsNullOrWhiteSpace($ConfiguredDataDir)) {
        $ConfiguredDataDir
    } else {
        Join-Path $env:LOCALAPPDATA "DaimonIme"
    }
    if (Test-Path -LiteralPath $TargetDataDir) {
        Assert-NoReparsePoint -PathToCheck $TargetDataDir
        Remove-Item -LiteralPath $TargetDataDir -Recurse -Force -ErrorAction SilentlyContinue
    }
    [Environment]::SetEnvironmentVariable("DAIMON_DATA_DIR", $null, "User")
}

if (-not $Silent) {
    Write-Host "==> Daimon IME uninstalled." -ForegroundColor Green
    if (-not $PurgeData) {
        Write-Host "    User data preserved (pass -PurgeData to remove habits/config)."
    }
    if ($RebootRecommended) {
        Write-Warning "One or more DLLs were held by running apps and are scheduled for deletion on reboot."
    }
}
