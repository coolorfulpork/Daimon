; SPDX-License-Identifier: Apache-2.0
; Daimon IME Inno Setup 6 installer script.

#ifndef MyAppVersion
  #define MyAppVersion "1.0.0"
#endif

#define MyAppName "Daimon IME"
#define MyAppPublisher "Daimon Open Source"
#define MyAppURL "https://github.com/coolorfulpork/Daimon"

[Setup]
AppId={{8E92D6F4-4B7A-4A5B-9E2E-6F41D0A10B9C}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} v{#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}/issues
AppUpdatesURL={#MyAppURL}/releases
VersionInfoVersion={#MyAppVersion}.0
VersionInfoCompany={#MyAppPublisher}
VersionInfoProductName={#MyAppName}
DefaultDirName={autopf}\DaimonIme
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
LicenseFile=..\LICENSE
SetupIconFile=daimon.ico
UninstallDisplayIcon={app}\daimon-settings.exe
UninstallDisplayName={#MyAppName}
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
OutputDir=..\release
OutputBaseFilename=DaimonIME-Setup-v{#MyAppVersion}-x64
CloseApplications=no
RestartApplications=no

[Languages]
#ifdef ZhIsl
Name: "chinesesimplified"; MessagesFile: "{#ZhIsl}"
#endif
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "autostart"; Description: "开机自动启动 Daimon 守护与词库同步 / Start Daimon automatically at logon"; GroupDescription: "附加任务 / Additional tasks:"
Name: "desktopicon"; Description: "创建桌面快捷方式 / Create a desktop shortcut"; GroupDescription: "附加任务 / Additional tasks:"; Flags: unchecked

[Files]
Source: "..\dist\daimon_tsf_x64.dll"; DestDir: "{app}"; Flags: ignoreversion restartreplace uninsrestartdelete
Source: "..\dist\daimon_tsf_x86.dll"; DestDir: "{app}"; Flags: ignoreversion restartreplace uninsrestartdelete
Source: "..\dist\daimon-daemon.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\daimon-sync.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\daimon-settings.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\scripts\install.ps1"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\scripts\uninstall.ps1"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\scripts\register-tasks.ps1"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\PRIVACY.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#MyAppName}\Daimon IME 控制中心"; Filename: "{app}\daimon-settings.exe"; WorkingDir: "{app}"; IconFilename: "{app}\daimon-settings.exe"
Name: "{autoprograms}\{#MyAppName}\卸载 Daimon IME"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Daimon IME 控制中心"; Filename: "{app}\daimon-settings.exe"; WorkingDir: "{app}"; Tasks: desktopicon; IconFilename: "{app}\daimon-settings.exe"

[Run]
Filename: "{sys}\regsvr32.exe"; Parameters: "/s ""{app}\daimon_tsf_x64.dll"""; Flags: runhidden waituntilterminated
Filename: "{syswow64}\regsvr32.exe"; Parameters: "/s ""{app}\daimon_tsf_x86.dll"""; Check: FileExists(ExpandConstant('{syswow64}\regsvr32.exe')); Flags: runhidden waituntilterminated
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\register-tasks.ps1"" -InstallDir ""{app}"""; Tasks: autostart; Flags: runhidden waituntilterminated
Filename: "{app}\daimon-daemon.exe"; WorkingDir: "{app}"; Flags: nowait runasoriginaluser
Filename: "{app}\daimon-settings.exe"; WorkingDir: "{app}"; Description: "打开 Daimon 控制中心 / Launch Daimon Control Center"; Flags: nowait postinstall runasoriginaluser skipifsilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM daimon-daemon.exe"; RunOnceId: "KillDaemon"; Flags: runhidden waituntilterminated
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM daimon-settings.exe"; RunOnceId: "KillSettings"; Flags: runhidden waituntilterminated
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM daimon-sync.exe"; RunOnceId: "KillSync"; Flags: runhidden waituntilterminated
Filename: "{sys}\schtasks.exe"; Parameters: "/Delete /F /TN DaimonImeDaemon"; RunOnceId: "DelTaskDaemon"; Flags: runhidden waituntilterminated
Filename: "{sys}\schtasks.exe"; Parameters: "/Delete /F /TN DaimonImeBootSync"; RunOnceId: "DelTaskSync"; Flags: runhidden waituntilterminated
Filename: "{sys}\regsvr32.exe"; Parameters: "/u /s ""{app}\daimon_tsf_x64.dll"""; RunOnceId: "UnregTsf64"; Flags: runhidden waituntilterminated
Filename: "{syswow64}\regsvr32.exe"; Parameters: "/u /s ""{app}\daimon_tsf_x86.dll"""; RunOnceId: "UnregTsf86"; Check: FileExists(ExpandConstant('{syswow64}\regsvr32.exe')); Flags: runhidden waituntilterminated

[Code]
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM daimon-daemon.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM daimon-settings.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM daimon-sync.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Sleep(250);
  Result := '';
end;
