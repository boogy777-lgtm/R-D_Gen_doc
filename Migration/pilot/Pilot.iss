; Parameters PilotVersion and PilotId are supplied by the isolated build.
[Setup]
AppId={#PilotId}
AppName=R-D Gen Doc Rust Pilot
AppVersion={#PilotVersion}
VersionInfoVersion={#PilotVersion}
AppVerName=R-D Gen Doc Rust Pilot {#PilotVersion}
DefaultDirName={localappdata}\Programs\RDGenDoc-Rust-Pilot
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SetupIconFile=payload\Assets\Burservis_B.ico
UninstallDisplayIcon={app}\GenDoc.exe
OutputBaseFilename=rdgen-pilot-win-x64-setup
OutputDir=.
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ChangesAssociations=no
ChangesEnvironment=no

[InstallDelete]
; PrepareToInstall refuses this folder without the existing pilot marker.
Type: files; Name: "{app}\rdgen-desktop.exe"
Type: files; Name: "{app}\rdgen-mcp.exe"

[Files]
Source: "payload\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Dirs]
Name: "{app}\Workspace"; Flags: uninsneveruninstall

[Icons]
Name: "{userprograms}\R-D Gen Doc Rust Pilot"; Filename: "{app}\GenDoc.exe"; WorkingDir: "{app}\Workspace"; IconFilename: "{app}\Assets\Burservis_B.ico"

[Code]
function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if FileExists(ExpandConstant('{app}\template.db')) or
     FileExists(ExpandConstant('{app}\appsettings.json')) or
     ((FileExists(ExpandConstant('{app}\GenDoc.exe')) or
       FileExists(ExpandConstant('{app}\rdgen-desktop.exe')) or
       FileExists(ExpandConstant('{app}\GenDoc_CLI.exe')) or
       FileExists(ExpandConstant('{app}\rdgen.exe')) or
       FileExists(ExpandConstant('{app}\rdgen-mcp.exe'))) and
      not FileExists(ExpandConstant('{app}\pilot-version.json'))) then
    Result := 'Choose a separate folder for R-D Gen Doc Rust Pilot.';
end;
