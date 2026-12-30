param(
    [string]$InstallDir = $PSScriptRoot
)

$ErrorActionPreference = "Stop"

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

Assert-NoReparsePoint -PathToCheck $InstallDir

$DaemonExe = Join-Path $InstallDir "daimon-daemon.exe"
$SyncExe = Join-Path $InstallDir "daimon-sync.exe"
$CurrentUser = [Security.Principal.WindowsIdentity]::GetCurrent().Name

$Trigger = New-ScheduledTaskTrigger -AtLogOn -User $CurrentUser
$Principal = New-ScheduledTaskPrincipal -UserId $CurrentUser -LogonType Interactive -RunLevel Limited
$Settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries

$DaemonAction = New-ScheduledTaskAction -Execute $DaemonExe
Register-ScheduledTask -TaskName "DaimonImeDaemon" -Action $DaemonAction -Trigger $Trigger -Principal $Principal -Settings $Settings -Force | Out-Null

$SyncAction = New-ScheduledTaskAction -Execute $SyncExe -Argument "--boot-delay 15"
Register-ScheduledTask -TaskName "DaimonImeBootSync" -Action $SyncAction -Trigger $Trigger -Principal $Principal -Settings $Settings -Force | Out-Null
