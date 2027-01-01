; Anora's Windows installer (Inno Setup 6).
; Build the app first:  cargo build --release -p anora
; Then, from the repository root:  iscc installer\anora.iss
; Output: target\installer\Anora-Setup-<version>.exe

#define AppName "Anora"
#define AppVersion "1.13.3"
#define AppExe "anora.exe"
#define AppGuid "{6F3C2B8E-4D1A-4E7B-9C55-5A0E2D9B7F31}"
#define Root ".."

[Setup]
AppId={{#AppGuid}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Anora contributors
AppPublisherURL=https://github.com/skidium/Anora
AppSupportURL=https://github.com/skidium/Anora/issues
AppUpdatesURL=https://github.com/skidium/Anora/releases
; Per-user install: no admin prompt, goes to %LOCALAPPDATA%\Programs\Anora.
PrivilegesRequired=lowest
; For everyone on this PC: run it with /ALLUSERS (the updater does, over such an install).
PrivilegesRequiredOverridesAllowed=commandline
DefaultDirName={autopf}\{#AppName}
; Same AppId as when it was called Sonora, so it replaces that install; but in its own folder.
UsePreviousAppDir=no
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
LicenseFile={#Root}\LICENSE
OutputDir={#Root}\target\installer
OutputBaseFilename=Anora-Setup-{#AppVersion}
SetupIconFile={#Root}\crates\ui\assets\anora.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#Root}\target\release\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "{#Root}\NOTICE"; DestDir: "{app}"; DestName: "NOTICE.txt"; Flags: ignoreversion
Source: "{#Root}\README.md"; DestDir: "{app}"; Flags: ignoreversion
; The browser extension, to load unpacked if you want Anora to follow your browser's accounts.
Source: "{#Root}\extension\*"; DestDir: "{app}\extension"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{group}\Anora browser extension"; Filename: "{app}\extension"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[InstallDelete]
; What an install from before the rename left behind.
Type: filesandordirs; Name: "{autopf}\Sonora"
Type: filesandordirs; Name: "{autoprograms}\Sonora"
Type: files; Name: "{autodesktop}\Sonora.lnk"

[Registry]
; "Start with Windows" (set from Anora's settings) goes with the app.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Anora"; Flags: uninsdeletevalue dontcreatekey

; Default music player registration (Settings -> Apps -> Default apps & Open With).
; Uses HKA so per-user installs write to HKCU (no admin prompt) and /ALLUSERS writes to HKLM.
Root: HKA; Subkey: "Software\Classes\Anora.Audio"; ValueType: string; ValueData: "Anora Audio File"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Anora.Audio\DefaultIcon"; ValueType: string; ValueData: """{app}\{#AppExe}"",0"
Root: HKA; Subkey: "Software\Classes\Anora.Audio\shell\open\command"; ValueType: string; ValueData: """{app}\{#AppExe}"" ""%1"""

Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "{#AppName}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\DefaultIcon"; ValueType: string; ValueData: """{app}\{#AppExe}"",0"
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\shell\open\command"; ValueType: string; ValueData: """{app}\{#AppExe}"" ""%1"""

Root: HKA; Subkey: "Software\Anora\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "{#AppName}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Anora\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Anora music player"
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Anora"; ValueData: "Software\Anora\Capabilities"; Flags: uninsdeletevalue

Root: HKA; Subkey: "Software\Classes\.mp3\OpenWithProgids"; ValueType: string; ValueName: "Anora.Audio"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.flac\OpenWithProgids"; ValueType: string; ValueName: "Anora.Audio"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.m4a\OpenWithProgids"; ValueType: string; ValueName: "Anora.Audio"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.aac\OpenWithProgids"; ValueType: string; ValueName: "Anora.Audio"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.ogg\OpenWithProgids"; ValueType: string; ValueName: "Anora.Audio"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.oga\OpenWithProgids"; ValueType: string; ValueName: "Anora.Audio"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.opus\OpenWithProgids"; ValueType: string; ValueName: "Anora.Audio"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.wav\OpenWithProgids"; ValueType: string; ValueName: "Anora.Audio"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.aiff\OpenWithProgids"; ValueType: string; ValueName: "Anora.Audio"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.aif\OpenWithProgids"; ValueType: string; ValueName: "Anora.Audio"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.alac\OpenWithProgids"; ValueType: string; ValueName: "Anora.Audio"; ValueData: ""; Flags: uninsdeletevalue

Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mp3"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".flac"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".m4a"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".aac"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".ogg"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".oga"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".opus"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".wav"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".aiff"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".aif"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".alac"; ValueData: ""

Root: HKA; Subkey: "Software\Anora\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mp3"; ValueData: "Anora.Audio"
Root: HKA; Subkey: "Software\Anora\Capabilities\FileAssociations"; ValueType: string; ValueName: ".flac"; ValueData: "Anora.Audio"
Root: HKA; Subkey: "Software\Anora\Capabilities\FileAssociations"; ValueType: string; ValueName: ".m4a"; ValueData: "Anora.Audio"
Root: HKA; Subkey: "Software\Anora\Capabilities\FileAssociations"; ValueType: string; ValueName: ".aac"; ValueData: "Anora.Audio"
Root: HKA; Subkey: "Software\Anora\Capabilities\FileAssociations"; ValueType: string; ValueName: ".ogg"; ValueData: "Anora.Audio"
Root: HKA; Subkey: "Software\Anora\Capabilities\FileAssociations"; ValueType: string; ValueName: ".oga"; ValueData: "Anora.Audio"
Root: HKA; Subkey: "Software\Anora\Capabilities\FileAssociations"; ValueType: string; ValueName: ".opus"; ValueData: "Anora.Audio"
Root: HKA; Subkey: "Software\Anora\Capabilities\FileAssociations"; ValueType: string; ValueName: ".wav"; ValueData: "Anora.Audio"
Root: HKA; Subkey: "Software\Anora\Capabilities\FileAssociations"; ValueType: string; ValueName: ".aiff"; ValueData: "Anora.Audio"
Root: HKA; Subkey: "Software\Anora\Capabilities\FileAssociations"; ValueType: string; ValueName: ".aif"; ValueData: "Anora.Audio"
Root: HKA; Subkey: "Software\Anora\Capabilities\FileAssociations"; ValueType: string; ValueName: ".alac"; ValueData: "Anora.Audio"

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
; Anora's own updater runs this silently with /RELAUNCH=1: start it again.
Filename: "{app}\{#AppExe}"; Flags: nowait runasoriginaluser; Check: RelaunchAfterUpdate

[Code]
// Opened by a person: Anora's own window (crates/ui/src/installer.rs) takes the
// wizard's place, and runs this setup again, silently. If it can't open, the wizard does.
function InitializeSetup: Boolean;
var Code: Integer;
begin
  Result := True;
  if WizardSilent or (ExpandConstant('{param:wizard|0}') = '1') or IsAdminInstallMode then
    exit;
  ExtractTemporaryFile('{#AppExe}');
  if Exec(ExpandConstant('{tmp}\{#AppExe}'), '--install-window "' + ExpandConstant('{srcexe}') + '" "' + ExpandConstant('{autopf}\{#AppName}') + '"', '', SW_SHOWNORMAL, ewWaitUntilTerminated, Code) and (Code = 0) then
    Result := False;
end;

// How far it is, in thousandths, for that window.
procedure CurInstallProgressChanged(CurProgress, MaxProgress: Integer);
var Path: String;
begin
  Path := ExpandConstant('{param:progress|}');
  if (Path <> '') and (MaxProgress > 0) then
    SaveStringToFile(Path, IntToStr(Round(CurProgress * 1000.0 / MaxProgress)), False);
end;

const RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';

// "Start with Windows" from before the rename: keep it on, pointing at the new exe.
procedure CurStepChanged(CurStep: TSetupStep);
var Old: String;
begin
  // Windows' list of apps opens Anora's own window for removing it. Not for an
  // install for everyone, whose uninstaller has to ask for an administrator first.
  if (CurStep = ssPostInstall) and not IsAdminInstallMode then
    RegWriteStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{#AppGuid}_is1', 'UninstallString',
      '"' + ExpandConstant('{app}\{#AppExe}') + '" --uninstall-window "' + ExpandConstant('{uninstallexe}') + '"');
  if (CurStep = ssPostInstall) and RegQueryStringValue(HKCU, RunKey, 'Sonora', Old) then
  begin
    RegWriteStringValue(HKCU, RunKey, '{#AppName}', '"' + ExpandConstant('{app}\{#AppExe}') + '"');
    RegDeleteValue(HKCU, RunKey, 'Sonora');
  end;
end;

function RelaunchAfterUpdate: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:relaunch|0}') = '1');
end;
