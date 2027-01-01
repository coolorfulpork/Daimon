param(
    [string]$Version = ""
)

$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

if ([string]::IsNullOrWhiteSpace($Version)) {
    $cargoToml = Get-Content (Join-Path $Root "Cargo.toml") -Raw
    if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
        $Version = $Matches[1]
    } else {
        throw "Could not determine workspace version from Cargo.toml."
    }
}

$DistDir = Join-Path $Root "dist"
$Required = @(
    "daimon_tsf_x64.dll",
    "daimon_tsf_x86.dll",
    "daimon-daemon.exe",
    "daimon-sync.exe",
    "daimon-settings.exe",
    "games.toml"
)
foreach ($f in $Required) {
    $p = Join-Path $DistDir $f
    if (-not (Test-Path -LiteralPath $p)) {
        throw "Missing build artifact: $p. Run scripts\build-all.ps1 first."
    }
}

$Iscc = $null
$cmd = Get-Command iscc -ErrorAction SilentlyContinue
if ($cmd) {
    $Iscc = $cmd.Source
} else {
    $candidates = @(
        (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe"),
        "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
        "C:\Program Files\Inno Setup 6\ISCC.exe"
    )
    foreach ($c in $candidates) {
        if ($c -and (Test-Path -LiteralPath $c)) {
            $Iscc = $c
            break
        }
    }
}
if (-not $Iscc) {
    throw "ISCC.exe (Inno Setup 6) not found. Install JRSoftware.InnoSetup first."
}

$ReleaseDir = Join-Path $Root "release"
New-Item -ItemType Directory -Force -Path $ReleaseDir | Out-Null

$Tsf64Hash = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $DistDir "daimon_tsf_x64.dll")).Hash.ToLowerInvariant()
$Tsf86Hash = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $DistDir "daimon_tsf_x86.dll")).Hash.ToLowerInvariant()

$IsccArgs = @(
    "/DMyAppVersion=$Version",
    "/DMyTsf64Sha256=$Tsf64Hash",
    "/DMyTsf86Sha256=$Tsf86Hash"
)
$IssFile = Join-Path $Root "installer\DaimonIME.iss"
$IsccArgs += $IssFile

Write-Host "==> Compiling installer v$Version using $Iscc..." -ForegroundColor Cyan
& $Iscc @IsccArgs
if ($LASTEXITCODE -ne 0) {
    throw "ISCC.exe failed with exit code $LASTEXITCODE."
}

$SetupName = "DaimonIME-Setup-v$Version-x64.exe"
$SetupPath = Join-Path $ReleaseDir $SetupName
if (-not (Test-Path -LiteralPath $SetupPath)) {
    throw "Expected installer output missing: $SetupPath"
}

Write-Host "==> Creating portable bundle..." -ForegroundColor Cyan
$StageDir = Join-Path $ReleaseDir "_stage"
if (Test-Path -LiteralPath $StageDir) {
    Remove-Item -LiteralPath $StageDir -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null
try {
    Copy-Item -Path (Join-Path $DistDir "*") -Destination $StageDir -Force
    foreach ($extra in @(
        "scripts\install.ps1",
        "scripts\uninstall.ps1",
        "scripts\register-tasks.ps1",
        "LICENSE",
        "PRIVACY.md",
        "README.md"
    )) {
        Copy-Item -LiteralPath (Join-Path $Root $extra) -Destination $StageDir -Force
    }
    $ZipName = "daimon-ime-windows-x64.zip"
    $ZipPath = Join-Path $ReleaseDir $ZipName
    if (Test-Path -LiteralPath $ZipPath) {
        Remove-Item -LiteralPath $ZipPath -Force
    }
    Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $ZipPath -Force
} finally {
    if (Test-Path -LiteralPath $StageDir) {
        Remove-Item -LiteralPath $StageDir -Recurse -Force
    }
}

Write-Host "==> Generating SHA256SUMS.txt..." -ForegroundColor Cyan
$Sums = @()
Get-ChildItem -LiteralPath $DistDir -File | Sort-Object Name | ForEach-Object {
    $h = (Get-FileHash -Algorithm SHA256 -LiteralPath $_.FullName).Hash.ToLowerInvariant()
    $Sums += "$h  $($_.Name)"
}
foreach ($relName in @($SetupName, $ZipName)) {
    $rp = Join-Path $ReleaseDir $relName
    $h = (Get-FileHash -Algorithm SHA256 -LiteralPath $rp).Hash.ToLowerInvariant()
    $Sums += "$h  $relName"
}
$SumsPath = Join-Path $ReleaseDir "SHA256SUMS.txt"
$Sums | Set-Content -Path $SumsPath -Encoding ASCII

Write-Host "`n==> Release package summary:" -ForegroundColor Green
Get-ChildItem -LiteralPath $ReleaseDir -File | Select-Object Name, @{ Name = "SizeKB"; Expression = { [math]::Round($_.Length / 1KB, 1) } } | Format-Table -AutoSize
