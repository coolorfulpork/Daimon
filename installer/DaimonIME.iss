; SPDX-License-Identifier: Apache-2.0
; Daimon IME Inno Setup 6 installer script.
; Zero taskkill, zero PowerShell Bypass, zero schtasks, zero regsvr32.exe spawns.

#ifndef MyAppVersion
  #define MyAppVersion "1.2.1"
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
AppMutex=Local\DaimonImeDaemonV1
VersionInfoVersion={#MyAppVersion}.0
VersionInfoProductVersion={#MyAppVersion}.0
VersionInfoCompany={#MyAppPublisher}
VersionInfoProductName={#MyAppName}
VersionInfoDescription={#MyAppName} Setup Installer
VersionInfoCopyright=Copyright (c) 2026 Daimon Contributors (Apache-2.0)
VersionInfoOriginalFileName=DaimonIME-Setup-v{#MyAppVersion}-x64.exe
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
Compression=zip
SolidCompression=no
OutputDir=..\release
OutputBaseFilename=DaimonIME-Setup-v{#MyAppVersion}-x64
CloseApplications=yes
RestartApplications=no

[Languages]
#ifdef ZhIsl
Name: "chinesesimplified"; MessagesFile: "{#ZhIsl}"
#endif
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "autostart"; Description: "开机自动启动 Daimon 守护 / Start Daimon automatically at logon"; GroupDescription: "附加任务 / Additional tasks:"
Name: "desktopicon"; Description: "创建桌面快捷方式 / Create a desktop shortcut"; GroupDescription: "附加任务 / Additional tasks:"; Flags: unchecked

[Files]
Source: "..\dist\daimon_tsf_x64.dll"; DestDir: "{app}"; Flags: ignoreversion restartreplace uninsrestartdelete regserver 64bit
Source: "..\dist\daimon_tsf_x86.dll"; DestDir: "{app}"; Flags: ignoreversion restartreplace uninsrestartdelete regserver 32bit
Source: "..\dist\daimon-daemon.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\daimon-sync.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\daimon-settings.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\games.toml"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\PRIVACY.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Registry]
Root: HKLM; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "DaimonImeDaemon"; ValueData: """{app}\daimon-daemon.exe"""; Flags: uninsdeletevalue; Tasks: autostart

[Icons]
Name: "{autoprograms}\{#MyAppName}\Daimon IME 控制中心"; Filename: "{app}\daimon-settings.exe"; WorkingDir: "{app}"; IconFilename: "{app}\daimon-settings.exe"
Name: "{autoprograms}\{#MyAppName}\卸载 Daimon IME"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Daimon IME 控制中心"; Filename: "{app}\daimon-settings.exe"; WorkingDir: "{app}"; Tasks: desktopicon; IconFilename: "{app}\daimon-settings.exe"

[Run]
Filename: "{app}\daimon-daemon.exe"; WorkingDir: "{app}"; Flags: nowait runasoriginaluser
Filename: "{app}\daimon-settings.exe"; WorkingDir: "{app}"; Description: "打开 Daimon 控制中心 / Launch Daimon Control Center"; Flags: nowait postinstall runasoriginaluser skipifsilent

[Code]
const
  WM_CLOSE = $0010;

procedure CloseWindowIfExists(ClassName: String);
var
  Wnd: HWND;
begin
  Wnd := FindWindowByClassName(ClassName);
  if Wnd <> 0 then
    PostMessage(Wnd, WM_CLOSE, 0, 0);
end;

procedure GracefullyCloseDaimon();
var
  I: Integer;
begin
  CloseWindowIfExists('DaimonImePanelUIWindow');
  CloseWindowIfExists('DaimonImeTrayHostV1');
  for I := 1 to 15 do
  begin
    if (FindWindowByClassName('DaimonImeTrayHostV1') = 0) and
       (FindWindowByClassName('DaimonImePanelUIWindow') = 0) then
      Break;
    Sleep(100);
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  GracefullyCloseDaimon();
  Result := '';
end;

function InitializeUninstall(): Boolean;
begin
  GracefullyCloseDaimon();
  Result := True;
end;
