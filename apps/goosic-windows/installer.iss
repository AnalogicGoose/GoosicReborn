#ifndef AppVersion
  #define AppVersion "0.2.3"
#endif
#ifndef Shell
  #define Shell "winui"
#endif

[Setup]
AppId={{B676925B-C362-48FD-8486-1A0735400D53}
AppName=Goosic
AppVersion={#AppVersion}
AppPublisher=AnalogicGoose
AppPublisherURL=https://github.com/AnalogicGoose/GoosicReborn
DefaultDirName={localappdata}\Programs\Goosic
DefaultGroupName=Goosic
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir=..\..\dist
OutputBaseFilename=Goosic-{#AppVersion}-windows-x64-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\Goosic.Windows.exe
LicenseFile=..\..\dist\installer-license.txt
CloseApplications=yes
RestartApplications=no

[Tasks]
; Require a fresh opt-in so an upgrade respects a shortcut the user deleted.
Name: desktopicon; Description: "Create a desktop shortcut"; Flags: unchecked checkedonce

[Files]
Source: "..\..\dist\Goosic-{#AppVersion}-windows-x64\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\..\dist\installer-tools\MicrosoftEdgeWebview2Setup.exe"; Flags: dontcopy

[Icons]
Name: "{group}\Goosic"; Filename: "{app}\Goosic.Windows.exe"
Name: "{userdesktop}\Goosic"; Filename: "{app}\Goosic.Windows.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\Goosic.Windows.exe"; Description: "Launch Goosic"; Flags: nowait postinstall skipifsilent
; The in-app updater runs Setup silently with /RELAUNCH=1 after closing Goosic, and expects it
; back once the new files are in place.
Filename: "{app}\Goosic.Windows.exe"; Flags: nowait; Check: RelaunchAfterUpdate

[Code]
function RelaunchAfterUpdate: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:RELAUNCH|0}') = '1');
end;

#if Shell == "gpui"
// The WinUI app was hundreds of files, .NET among them, and Setup only ever adds and replaces. What
// is not part of this app goes once this app is in place, so that a Setup that fails halfway leaves
// a Goosic that opens. Only where WinUI is known to have been, in a folder that is Goosic's own.
function BelongsHere(Name: String): Boolean;
begin
  Name := Lowercase(Name);
  // build-installer.ps1 refuses to build when the package holds anything this does not name.
  Result := (Pos('unins', Name) = 1) or (Name = '.') or (Name = '..')
    or (Name = 'goosic.windows.exe') or (Name = 'goosic-service.exe')
    or (Name = 'goosic-web-host.exe') or (Name = 'license') or (Name = 'license-gpl-3.0')
    or (Name = 'third_party_notices.md');
end;

function ClearOnce(Folder: String): Boolean;
var
  Found: TFindRec;
begin
  Result := True;
  if FindFirst(Folder + '\*', Found) then begin
    try
      repeat
        if not BelongsHere(Found.Name) then begin
          if Found.Attributes and FILE_ATTRIBUTE_DIRECTORY <> 0 then begin
            if not DelTree(Folder + '\' + Found.Name, True, True, True) then
              Result := False;
          end else if not DeleteFile(Folder + '\' + Found.Name) then begin
            Log('Still in use: ' + Found.Name);
            Result := False;
          end;
        end;
      until not FindNext(Found);
    finally
      FindClose(Found);
    end;
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Folder: String;
  Tries: Integer;
begin
  if CurStep <> ssPostInstall then
    exit;
  Folder := ExpandConstant('{app}');
  if not FileExists(Folder + '\Goosic.Windows.dll')
    or not FileExists(Folder + '\goosic-web-host.exe') then
    exit;
  if CompareText(ExtractFileName(Folder), 'Goosic') <> 0 then
    exit;
  for Tries := 1 to 20 do begin
    if ClearOnce(Folder) then
      exit;
    Sleep(500);
  end;
end;
#endif

function HasWebView2: Boolean;
var Version: String;
begin
  Result := (RegQueryStringValue(HKLM32, 'SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', Version) or
    RegQueryStringValue(HKCU, 'SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', Version)) and
    (Version <> '') and (Version <> '0.0.0.0');
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var ExitCode: Integer;
begin
  Result := '';
  if not HasWebView2 then begin
    ExtractTemporaryFile('MicrosoftEdgeWebview2Setup.exe');
    if not Exec(ExpandConstant('{tmp}\MicrosoftEdgeWebview2Setup.exe'), '/silent /install', '', SW_HIDE, ewWaitUntilTerminated, ExitCode) then
      Result := 'Microsoft WebView2 could not be started. Install the WebView2 Evergreen Runtime and run Setup again.'
    else if not HasWebView2 then
      Result := 'Microsoft WebView2 could not be installed. Check your internet connection and run Setup again.';
  end;
end;
