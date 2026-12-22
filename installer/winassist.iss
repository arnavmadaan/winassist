; WinAssist installer (Inno Setup 6). Per-user: no admin rights needed.
; Build: iscc /DAppVersion=0.1.0 /DExe=..\target\release\winassist.exe installer\winassist.iss

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef Exe
  #define Exe "..\target\release\winassist.exe"
#endif
; Windows version numbers can't hold a "-beta.1" suffix.
#define AppNumericVersion Pos("-", AppVersion) > 0 ? Copy(AppVersion, 1, Pos("-", AppVersion) - 1) : AppVersion
#define AppUserModelID "WinAssist.WinAssist"

[Setup]
AppId={{6C1F0C4E-6B0B-4E64-9D9B-6F1F2C0A7A11}
AppName=WinAssist
AppVersion={#AppVersion}
VersionInfoVersion={#AppNumericVersion}
VersionInfoProductName=WinAssist
VersionInfoDescription=WinAssist Setup
#ifdef Sign
; tools/release/package.ps1 defines the "release" sign tool. This also signs
; the uninstaller, which is generated while compiling.
SignTool=release
SignedUninstaller=yes
#endif
AppPublisher=WinAssist
AppPublisherURL=https://github.com/arnavmadaan/winassist
DefaultDirName={localappdata}\Programs\WinAssist
DefaultGroupName=WinAssist
DisableProgramGroupPage=yes
LicenseFile=..\LICENSE
InfoBeforeFile=..\PRIVACY.md
PrivilegesRequired=lowest
OutputDir=..\target\installer
OutputBaseFilename=WinAssist-Setup-{#AppVersion}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayIcon={app}\winassist.exe
UninstallDisplayName=WinAssist
; Close a running WinAssist before replacing or removing it.
CloseApplications=force
RestartApplications=no

[Tasks]
Name: "startatlogin"; Description: "Start WinAssist when I sign in (in the tray)"; Flags: checkedonce
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "{#Exe}"; DestDir: "{app}"; DestName: "winassist.exe"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\PRIVACY.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
; The AppUserModelID lets Windows show WinAssist's own name and icon on toasts.
Name: "{autoprograms}\WinAssist"; Filename: "{app}\winassist.exe"; AppUserModelID: "{#AppUserModelID}"
Name: "{autodesktop}\WinAssist"; Filename: "{app}\winassist.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "WinAssist"; ValueData: """{app}\winassist.exe"" --background"; Tasks: startatlogin; Flags: uninsdeletevalue

[Run]
Filename: "{app}\winassist.exe"; Description: "Open WinAssist"; Flags: nowait postinstall skipifsilent
; The app updates itself by running this installer with /SILENT /RELAUNCH=1.
Filename: "{app}\winassist.exe"; Flags: nowait; Check: StartedByUpdate

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/IM winassist.exe /F"; Flags: runhidden; RunOnceId: "StopWinAssist"

[Code]
function StartedByUpdate: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:RELAUNCH|0}') = '1');
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  { Start at login may have been switched on in the app itself. }
  if CurUninstallStep = usPostUninstall then
    RegDeleteValue(HKEY_CURRENT_USER, 'Software\Microsoft\Windows\CurrentVersion\Run', 'WinAssist');
end;
