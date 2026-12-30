param(
    [string]$InstallDir = "$env:ProgramFiles\DaimonIme",
    [string]$DataDir = "",
    [switch]$NoAutoStart,
    [switch]$Silent,
    [switch]$SkipBuildCheck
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

function Copy-WithLockedFallback {
    param(
        [string]$Source,
        [string]$Destination
    )
    if (-not (Test-Path -LiteralPath $Destination)) {
        Copy-Item -LiteralPath $Source -Destination $Destination -Force
        return $false
    }
    try {
        Copy-Item -LiteralPath $Source -Destination $Destination -Force -ErrorAction Stop
        return $false
    } catch {
        $stamp = Get-Date -Format "yyyyMMddHHmmss"
        $backup = "$Destination.old.$stamp"
        Rename-Item -LiteralPath $Destination -NewName (Split-Path -Leaf $backup) -Force
        Register-PendingDelete -FilePath $backup
        Copy-Item -LiteralPath $Source -Destination $Destination -Force
        return $true
    }
}

if (-not (Test-IsAdmin)) {
    throw "Administrator privileges are required to install and register Daimon IME."
}

$RepoRoot = Split-Path -Parent $PSScriptRoot
$DistDir = Join-Path $RepoRoot "dist"
if (-not (Test-Path -LiteralPath $DistDir)) {
    # Support running from extracted release zip where binaries sit next to scripts or root.
    if (Test-Path -LiteralPath (Join-Path $PSScriptRoot "daimon_tsf_x64.dll")) {
        $DistDir = $PSScriptRoot
    } elseif (Test-Path -LiteralPath (Join-Path $RepoRoot "daimon_tsf_x64.dll")) {
        $DistDir = $RepoRoot
    }
}

$RequiredFiles = @(
    "daimon_tsf_x64.dll",
    "daimon_tsf_x86.dll",
    "daimon-daemon.exe",
    "daimon-sync.exe",
    "daimon-settings.exe"
)

if (-not $SkipBuildCheck) {
    foreach ($file in $RequiredFiles) {
        $src = Join-Path $DistDir $file
        if (-not (Test-Path -LiteralPath $src)) {
            throw "Missing required artifact: $src. Run scripts\build-all.ps1 first."
        }
    }
}

Assert-NoReparsePoint -PathToCheck $InstallDir
if (-not [string]::IsNullOrWhiteSpace($DataDir)) {
    Assert-NoReparsePoint -PathToCheck $DataDir
}

if (-not $Silent) {
    Write-Host "==> Installing Daimon IME into $InstallDir" -ForegroundColor Cyan
}

# Stop running Daimon user-space processes cleanly before replacing binaries.
foreach ($procName in @("daimon-daemon", "daimon-sync", "daimon-settings")) {
    Get-Process -Name $procName -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
}
Start-Sleep -Milliseconds 250

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
Get-ChildItem -LiteralPath $InstallDir -Force -ErrorAction SilentlyContinue | ForEach-Object {
    if (($_.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) {
        throw "Refusing to overwrite reparse point inside install dir: $($_.FullName)"
    }
}

$RebootRecommended = $false
foreach ($file in $RequiredFiles) {
    $src = Join-Path $DistDir $file
    $dst = Join-Path $InstallDir $file
    if (Test-Path -LiteralPath $src) {
        if (Copy-WithLockedFallback -Source $src -Destination $dst) {
            $RebootRecommended = $true
        }
    }
}

if (-not [string]::IsNullOrWhiteSpace($DataDir)) {
    New-Item -ItemType Directory -Force -Path $DataDir | Out-Null
    [Environment]::SetEnvironmentVariable("DAIMON_DATA_DIR", [System.IO.Path]::GetFullPath($DataDir), "User")
    if (-not $Silent) {
        Write-Host "==> Configured user DAIMON_DATA_DIR=$DataDir" -ForegroundColor Cyan
    }
}

$RegSvr64 = Join-Path $env:SystemRoot "System32\regsvr32.exe"
$RegSvr32 = Join-Path $env:SystemRoot "SysWOW64\regsvr32.exe"
$Tsf64 = Join-Path $InstallDir "daimon_tsf_x64.dll"
$Tsf32 = Join-Path $InstallDir "daimon_tsf_x86.dll"

$p64 = Start-Process -FilePath $RegSvr64 -ArgumentList "/s", "`"$Tsf64`"" -Wait -PassThru
if ($p64.ExitCode -ne 0) {
    throw "Failed to register x64 TSF DLL (exit code $($p64.ExitCode))."
}

if (Test-Path -LiteralPath $RegSvr32) {
    $p32 = Start-Process -FilePath $RegSvr32 -ArgumentList "/s", "`"$Tsf32`"" -Wait -PassThru
    if ($p32.ExitCode -ne 0) {
        throw "Failed to register x86 TSF DLL (exit code $($p32.ExitCode))."
    }
}

if (-not $NoAutoStart) {
    $DaemonExe = Join-Path $InstallDir "daimon-daemon.exe"
    $SyncExe = Join-Path $InstallDir "daimon-sync.exe"
    $SettingsExe = Join-Path $InstallDir "daimon-settings.exe"
    $CurrentUser = [Security.Principal.WindowsIdentity]::GetCurrent().Name

    # Register least-privilege (non-elevated) logon tasks using structured cmdlets
    # to avoid Windows PowerShell 5.1 schtasks.exe quoting issues on paths with spaces.
    $Trigger = New-ScheduledTaskTrigger -AtLogOn -User $CurrentUser
    $Principal = New-ScheduledTaskPrincipal -UserId $CurrentUser -LogonType Interactive -RunLevel Limited
    $Settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries

    $DaemonAction = New-ScheduledTaskAction -Execute $DaemonExe
    Register-ScheduledTask -TaskName "DaimonImeDaemon" -Action $DaemonAction -Trigger $Trigger -Principal $Principal -Settings $Settings -Force | Out-Null

    $SyncAction = New-ScheduledTaskAction -Execute $SyncExe -Argument "--boot-delay 15"
    Register-ScheduledTask -TaskName "DaimonImeBootSync" -Action $SyncAction -Trigger $Trigger -Principal $Principal -Settings $Settings -Force | Out-Null

    # Create Start Menu shortcut for the Daimon Control Center.
    try {
        $ProgramsDir = [Environment]::GetFolderPath("CommonPrograms")
        if (-not [string]::IsNullOrWhiteSpace($ProgramsDir)) {
            $ShortcutPath = Join-Path $ProgramsDir "Daimon IME 控制中心.lnk"
            $WshShell = New-Object -ComObject WScript.Shell
            $Shortcut = $WshShell.CreateShortcut($ShortcutPath)
            $Shortcut.TargetPath = $SettingsExe
            $Shortcut.WorkingDirectory = $InstallDir
            $Shortcut.Description = "Daimon IME 设置与性能控制中心"
            $Shortcut.Save()
        }
    } catch {
        Write-Warning "Failed to create Start Menu shortcut: $($_.Exception.Message)"
    }

    if (-not $Silent) {
        try {
            Start-ScheduledTask -TaskName "DaimonImeDaemon" -ErrorAction SilentlyContinue
        } catch {}
    }
}

if (-not $Silent) {
    Write-Host "`n==> Daimon IME installed and registered successfully." -ForegroundColor Green
    Write-Host "    Start daemon as your normal user: `"$InstallDir\daimon-daemon.exe`""
    Write-Host "    Open settings dashboard:          `"$InstallDir\daimon-settings.exe`""
    Write-Host "    Switch input method with Win+Space -> Daimon IME"
    if ($RebootRecommended) {
        Write-Warning "An older TSF DLL was in use and scheduled for removal on reboot. Reopen running apps or sign out/in to load the updated DLL everywhere."
    }
}
