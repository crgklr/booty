; The installer for Windows. windows.ps1 runs it: ISCC /DVersion=<version> /DFiles=<folder with the programs> /O<folder for Booty-Setup.exe> windows.iss
; It installs for one person and so needs no administrator. winget knows it by AppId, name and publisher: never change those.
[Setup]
AppId={{7C1E6B52-3D0A-4E0B-9C57-B00755DCA2D1}
AppName=Booty
AppVerName=Booty
AppVersion={#Version}
AppPublisher=crgklr
AppPublisherURL=https://github.com/crgklr/booty
AppSupportURL=https://github.com/crgklr/booty/issues
VersionInfoVersion={#Version}
PrivilegesRequired=lowest
DefaultDirName={autopf}\Booty
DisableDirPage=yes
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputBaseFilename=Booty-Setup
SetupIconFile=booty.ico
UninstallDisplayIcon={app}\Booty.exe
WizardStyle=modern
Compression=lzma2
SolidCompression=yes

[Files]
Source: "{#Files}\*"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Booty"; Filename: "{app}\Booty.exe"

[Run]
Filename: "{app}\Booty.exe"; Description: "Open Booty"; Flags: nowait postinstall skipifsilent
; The app updating itself, see src/renew.rs. winget installs just as quietly, and then nothing should open.
Filename: "{app}\Booty.exe"; Flags: nowait; Check: Reopens

; Downloads that the app can get again: see src/places.rs.
[UninstallDelete]
Type: filesandordirs; Name: "{localappdata}\booty"

; Last: in here a line like this one is not a comment.
[Code]
function Reopens: Boolean;
begin
  Result := ExpandConstant('{param:REOPEN|0}') = '1';
end;
