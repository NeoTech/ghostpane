; Inno Setup script. Build from the repository root after `cargo build --release`:
;   iscc /DAppVersion=0.1.0 installer\ghostpane.iss
#ifndef BinDir
  #define BinDir "..\target\release"
#endif
#ifndef AppVersion
  #error Pass the version: iscc /DAppVersion=x.y.z
#endif

[Setup]
AppId={{6E0C3B0B-6C0E-4C3B-9B0D-7F1B6B1D52A4}
AppName=Ghostpane
AppVersion={#AppVersion}
AppPublisher=NeoTech
AppPublisherURL=https://github.com/NeoTech/ghostpane
DefaultDirName={autopf}\Ghostpane
DisableProgramGroupPage=yes
; Installs for the current user, without asking for administrator rights.
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.22000
LicenseFile=..\LICENSE
UninstallDisplayIcon={app}\ghostpane.exe
OutputDir=..\dist
OutputBaseFilename=ghostpane-{#AppVersion}-setup
WizardStyle=modern

[Files]
Source: "{#BinDir}\ghostpane.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinDir}\ghostctl.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Ghostpane"; Filename: "{app}\ghostpane.exe"

[Registry]
; Ghostpane writes this itself (start_with_windows); only clean it up here.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Ghostpane"; Flags: uninsdeletevalue dontcreatekey

[Run]
Filename: "{app}\ghostpane.exe"; Description: "Start Ghostpane"; Flags: nowait postinstall skipifsilent

; After a self-update, which runs the installer silently with /RELAUNCH=1.
Filename: "{app}\ghostpane.exe"; Parameters: "--background --updated"; Flags: nowait; Check: Relaunch

[Code]
function Relaunch: Boolean;
begin
  Result := ExpandConstant('{param:RELAUNCH|0}') = '1';
end;

procedure Quit;
var
  Code: Integer;
begin
  if FileExists(ExpandConstant('{app}\ghostctl.exe')) then
    if Exec(ExpandConstant('{app}\ghostctl.exe'), 'quit', '', SW_HIDE, ewWaitUntilTerminated, Code) then
      Sleep(500);
end;

{ An upgrade can't replace the programs while they run. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Quit;
  Result := '';
end;

{ Give it a moment to exit before its files are deleted. }
procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if Step = usUninstall then Quit;
end;
