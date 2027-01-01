; SPDX-License-Identifier: Apache-2.0
; Daimon IME Inno Setup 6 installer script.
; Zero taskkill, zero PowerShell Bypass, zero schtasks, zero regsvr32.exe spawns.
; Zero forced reboot prompts: identical TSF DLLs are skipped by SHA-256 + COM check,
; and updated locked DLLs are hot-renamed in place with silent next-boot cleanup.

#ifndef MyAppVersion
  #define MyAppVersion "1.3.0"
#endif
#ifndef MyTsf64Sha256
  #define MyTsf64Sha256 ""
#endif
#ifndef MyTsf86Sha256
  #define MyTsf86Sha256 ""
#endif

#define MyAppName "Daimon IME"
#define MyAppPublisher "Daimon Open Source"
#define MyAppURL "https://github.com/coolorfulpork/Daimon"
#define MyTsfClsid "{7C3E92A4-1F6B-4D08-B5E2-3A7D8C916F40}"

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
CloseApplications=no
RestartApplications=no
RestartIfNeededByRun=no
ShowLanguageDialog=no
LanguageDetectionMethod=uilanguage
UsePreviousLanguage=no

[Languages]
Name: "chinesesimplified"; MessagesFile: "ChineseSimplified.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
english.TaskGroupAdditional=Additional tasks:
english.TaskAutostart=Start Daimon automatically at logon
english.TaskDesktopIcon=Create a desktop shortcut
english.RunLaunchSettings=Launch Daimon Control Center
english.IconControlCenter=Daimon IME Control Center
english.IconUninstall=Uninstall Daimon IME

[Tasks]
Name: "autostart"; Description: "{cm:TaskAutostart}"; GroupDescription: "{cm:TaskGroupAdditional}"
Name: "desktopicon"; Description: "{cm:TaskDesktopIcon}"; GroupDescription: "{cm:TaskGroupAdditional}"; Flags: unchecked

[Files]
Source: "..\dist\daimon_tsf_x64.dll"; DestDir: "{app}"; Flags: ignoreversion regserver 64bit; Check: ShouldInstallTsf64; BeforeInstall: PrepareLockedCurrentFile
Source: "..\dist\daimon_tsf_x86.dll"; DestDir: "{app}"; Flags: ignoreversion regserver 32bit; Check: ShouldInstallTsf86; BeforeInstall: PrepareLockedCurrentFile
Source: "..\dist\daimon-daemon.exe"; DestDir: "{app}"; Flags: ignoreversion; BeforeInstall: PrepareLockedCurrentFile
Source: "..\dist\daimon-sync.exe"; DestDir: "{app}"; Flags: ignoreversion; BeforeInstall: PrepareLockedCurrentFile
Source: "..\dist\daimon-settings.exe"; DestDir: "{app}"; Flags: ignoreversion; BeforeInstall: PrepareLockedCurrentFile
Source: "..\dist\games.toml"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\PRIVACY.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "DaimonImeDaemon"; ValueData: """{app}\daimon-daemon.exe"""; Flags: uninsdeletevalue; Tasks: autostart

[Icons]
Name: "{autoprograms}\{#MyAppName}\{cm:IconControlCenter}"; Filename: "{app}\daimon-settings.exe"; WorkingDir: "{app}"; IconFilename: "{app}\daimon-settings.exe"
Name: "{autoprograms}\{#MyAppName}\{cm:IconUninstall}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{cm:IconControlCenter}"; Filename: "{app}\daimon-settings.exe"; WorkingDir: "{app}"; Tasks: desktopicon; IconFilename: "{app}\daimon-settings.exe"

[UninstallDelete]
Type: files; Name: "{app}\*.old.*"
Type: files; Name: "{app}\*.del.*"
Type: dirifempty; Name: "{app}"

[Run]
Filename: "{app}\daimon-daemon.exe"; WorkingDir: "{app}"; Flags: nowait runasoriginaluser
Filename: "{app}\daimon-settings.exe"; WorkingDir: "{app}"; Description: "{cm:RunLaunchSettings}"; Flags: nowait postinstall runasoriginaluser skipifsilent

[Code]
const
  WM_CLOSE = $0010;
  MOVEFILE_DELAY_UNTIL_REBOOT = $00000004;

function MoveFileExWDelete(lpExistingFileName: String; lpNewFileName: LongInt; dwFlags: DWORD): BOOL;
  external 'MoveFileExW@kernel32.dll stdcall';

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
  CloseWindowIfExists('DaimonImeFloatBarV1');
  CloseWindowIfExists('DaimonImeTrayHostV1');
  for I := 1 to 25 do
  begin
    if (FindWindowByClassName('DaimonImeTrayHostV1') = 0) and
       (FindWindowByClassName('DaimonImeFloatBarV1') = 0) and
       (FindWindowByClassName('DaimonImePanelUIWindow') = 0) and
       (not CheckForMutexes('Local\DaimonImeDaemonV1')) then
      Break;
    Sleep(100);
  end;
end;

procedure SweepStaleBackupFiles(DirPath: String);
var
  FindRec: TFindRec;
  FullPath: String;
begin
  if not DirExists(DirPath) then
    Exit;
  if FindFirst(AddBackslash(DirPath) + '*.old.*', FindRec) then
  begin
    try
      repeat
        FullPath := AddBackslash(DirPath) + FindRec.Name;
        if not DeleteFile(FullPath) then
          MoveFileExWDelete(FullPath, 0, MOVEFILE_DELAY_UNTIL_REBOOT);
      until not FindNext(FindRec);
    finally
      FindClose(FindRec);
    end;
  end;
  if FindFirst(AddBackslash(DirPath) + '*.del.*', FindRec) then
  begin
    try
      repeat
        FullPath := AddBackslash(DirPath) + FindRec.Name;
        if not DeleteFile(FullPath) then
          MoveFileExWDelete(FullPath, 0, MOVEFILE_DELAY_UNTIL_REBOOT);
      until not FindNext(FindRec);
    finally
      FindClose(FindRec);
    end;
  end;
end;

procedure PrepareLockedFileReplace(DestPath: String);
var
  BaseBackup: String;
  BackupPath: String;
  Suffix: Integer;
begin
  if not FileExists(DestPath) then
    Exit;
  if DeleteFile(DestPath) then
    Exit;
  { File is mapped in running processes (e.g. Explorer/WeChat holding TSF DLL).
    NTFS allows renaming an open image file; schedule the renamed copy for silent
    next-boot cleanup so Inno Setup never forces a reboot prompt or closes other apps. }
  BaseBackup := DestPath + '.old.' + GetDateTimeString('yyyymmddhhnnss', #0, #0);
  BackupPath := BaseBackup;
  Suffix := 1;
  while FileExists(BackupPath) and (Suffix <= 20) do
  begin
    BackupPath := BaseBackup + '.' + IntToStr(Suffix);
    Suffix := Suffix + 1;
  end;
  if RenameFile(DestPath, BackupPath) then
    MoveFileExWDelete(BackupPath, 0, MOVEFILE_DELAY_UNTIL_REBOOT);
end;

procedure PrepareLockedCurrentFile();
begin
  PrepareLockedFileReplace(ExpandConstant(CurrentFileName));
end;

function ShouldInstallTsfDll(DestPath: String; ExpectedSha256: String; Is64Bit: Boolean): Boolean;
var
  RootKey: Integer;
  RegPath: String;
  CurServer: String;
begin
  Result := True;
  if (ExpectedSha256 = '') or (not FileExists(DestPath)) then
    Exit;
  if Is64Bit then
    RootKey := HKLM64
  else
    RootKey := HKLM32;
  RegPath := 'Software\Classes\CLSID\{#MyTsfClsid}\InprocServer32';
  if RegQueryStringValue(RootKey, RegPath, '', CurServer) then
  begin
    if (CompareText(CurServer, DestPath) = 0) and
       (CompareText(GetSHA256OfFile(DestPath), ExpectedSha256) = 0) then
    begin
      { Identical TSF DLL already registered at this exact path: skip overwrite cleanly. }
      Result := False;
    end;
  end;
end;

function ShouldInstallTsf64(): Boolean;
begin
  Result := ShouldInstallTsfDll(ExpandConstant('{app}\daimon_tsf_x64.dll'), '{#MyTsf64Sha256}', True);
end;

function ShouldInstallTsf86(): Boolean;
begin
  Result := ShouldInstallTsfDll(ExpandConstant('{app}\daimon_tsf_x86.dll'), '{#MyTsf86Sha256}', False);
end;

procedure CleanupLegacyAutostart(RemoveUserRun: Boolean);
var
  RunKey: String;
  ApprovedKey: String;
begin
  RunKey := 'Software\Microsoft\Windows\CurrentVersion\Run';
  ApprovedKey := 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run';
  { Always remove legacy HKLM Run entries created by earlier versions. }
  RegDeleteValue(HKLM64, RunKey, 'DaimonImeDaemon');
  RegDeleteValue(HKLM32, RunKey, 'DaimonImeDaemon');
  RegDeleteValue(HKLM64, ApprovedKey, 'DaimonImeDaemon');
  RegDeleteValue(HKLM32, ApprovedKey, 'DaimonImeDaemon');
  if RemoveUserRun then
  begin
    RegDeleteValue(HKCU, RunKey, 'DaimonImeDaemon');
    RegDeleteValue(HKCU, ApprovedKey, 'DaimonImeDaemon');
  end;
end;

procedure SweepDefaultProgramFilesRemnants(CurrentAppDir: String);
var
  LegacyDir: String;
begin
  LegacyDir := ExpandConstant('{commonpf}\DaimonIme');
  SweepStaleBackupFiles(CurrentAppDir);
  if CompareText(RemoveBackslashUnlessRoot(LegacyDir), RemoveBackslashUnlessRoot(CurrentAppDir)) <> 0 then
  begin
    SweepStaleBackupFiles(LegacyDir);
    RemoveDir(LegacyDir);
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  GracefullyCloseDaimon();
  SweepDefaultProgramFilesRemnants(ExpandConstant('{app}'));
  NeedsRestart := False;
  Result := '';
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    CleanupLegacyAutostart(not WizardIsTaskSelected('autostart'));
    SweepDefaultProgramFilesRemnants(ExpandConstant('{app}'));
  end;
end;

function InitializeUninstall(): Boolean;
begin
  GracefullyCloseDaimon();
  Result := True;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  AppDir: String;
begin
  AppDir := ExpandConstant('{app}');
  if CurUninstallStep = usUninstall then
  begin
    CleanupLegacyAutostart(True);
  end
  else if CurUninstallStep = usPostUninstall then
  begin
    { If any running app still held a TSF DLL during uninstall, move it aside for
      silent next-boot removal so the install directory stays clean without reboot prompt. }
    PrepareLockedFileReplace(AddBackslash(AppDir) + 'daimon_tsf_x64.dll');
    PrepareLockedFileReplace(AddBackslash(AppDir) + 'daimon_tsf_x86.dll');
    SweepDefaultProgramFilesRemnants(AppDir);
    RemoveDir(AppDir);
    if DirExists(AppDir) then
      MoveFileExWDelete(AppDir, 0, MOVEFILE_DELAY_UNTIL_REBOOT);
  end;
end;
