; WinAssist installer (Inno Setup 6). Per-user: no admin rights needed.
; Build: iscc /DAppVersion=0.1.0 /DExe=..\target\release\winassist.exe installer\winassist.iss

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef Exe
  #define Exe "..\target\release\winassist.exe"
#endif
#define AppUserModelID "WinAssist.WinAssist"

[Setup]
AppId={{6C1F0C4E-6B0B-4E64-9D9B-6F1F2C0A7A11}
AppName=WinAssist
AppVersion={#AppVersion}
AppPublisher=WinAssist
AppPublisherURL=https://github.com/arnavmadaan/winassist
DefaultDirName={localappdata}\Programs\WinAssist
DefaultGroupName=WinAssist
DisableProgramGroupPage=yes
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
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
; The AppUserModelID lets Windows show WinAssist's own name and icon on toasts.
Name: "{autoprograms}\WinAssist"; Filename: "{app}\winassist.exe"; AppUserModelID: "{#AppUserModelID}"
Name: "{autodesktop}\WinAssist"; Filename: "{app}\winassist.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "WinAssist"; ValueData: """{app}\winassist.exe"" --background"; Tasks: startatlogin; Flags: uninsdeletevalue

[Run]
Filename: "{app}\winassist.exe"; Description: "Open WinAssist"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/IM winassist.exe /F"; Flags: runhidden; RunOnceId: "StopWinAssist"

[Code]
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  { Start at login may have been switched on in the app itself. }
  if CurUninstallStep = usPostUninstall then
    RegDeleteValue(HKEY_CURRENT_USER, 'Software\Microsoft\Windows\CurrentVersion\Run', 'WinAssist');
end;
