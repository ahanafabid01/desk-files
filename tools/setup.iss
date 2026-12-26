; The installer. build.cmd compiles it with Inno Setup and passes the version.
#ifndef VERSION
  #error Run build.cmd, which passes the version.
#endif

[Setup]
AppId=DeskFiles
AppName=Desk Files
AppVersion={#VERSION}
AppVerName=Desk Files {#VERSION}
AppPublisher=Desk Files
VersionInfoVersion={#VERSION}
SourceDir=..
OutputDir=.
OutputBaseFilename=DeskFilesSetup
SetupIconFile=tools\app.ico
UninstallDisplayIcon={app}\DeskFiles.exe
SetupArchitecture=x64
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
; For all users in Program Files. "/CURRENTUSER" installs without administrator rights.
PrivilegesRequired=admin
PrivilegesRequiredOverridesAllowed=commandline
DefaultDirName={autopf}\Desk Files
DisableProgramGroupPage=yes
DisableWelcomePage=no
; An update keeps what is there and offers the extras unticked.
UsePreviousTasks=no
UsedUserAreasWarning=no
SetupMutex=DeskFilesSetup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern dynamic windows11
WizardImageFile=tools\setup-light.png
WizardImageFileDynamicDark=tools\setup-dark.png
WizardSmallImageFile=tools\setup-icon.png
WizardSmallImageFileDynamicDark=tools\setup-icon.png

[Messages]
WelcomeLabel2=This will install [name/ver] on your computer.%n%nDesk Files is a fast file manager with tabs, search and picture previews. It can open your folders instead of File Explorer.
FinishedLabel=Desk Files is installed. Open it from the Start menu.%n%nTo remove it, go to Settings > Apps > Installed apps.

[Tasks]
Name: replace; Description: "Use Desk Files instead of File Explorer"; GroupDescription: "File Explorer:"; Flags: unchecked
Name: desktop; Description: "Create a desktop shortcut"; GroupDescription: "Other:"; Flags: unchecked

[Files]
Source: "DeskFiles.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Desk Files"; Filename: "{app}\DeskFiles.exe"; Comment: "Browse and manage your files"
Name: "{autodesktop}\Desk Files"; Filename: "{app}\DeskFiles.exe"; Tasks: desktop

[Registry]
Root: HKCU; Subkey: "Software\DeskFiles"; Flags: dontcreatekey uninsdeletekey

[Run]
; As the person who started Setup: the choice is kept per user.
Filename: "{app}\DeskFiles.exe"; Parameters: "--replace --quiet"; StatusMsg: "Opening folders with Desk Files..."; Tasks: replace; Flags: runasoriginaluser
; After an update: goes on taking the place of File Explorer if that was on, and does nothing otherwise.
Filename: "{app}\DeskFiles.exe"; Parameters: "--watch"; Tasks: not replace; Flags: runasoriginaluser nowait
Filename: "{app}\DeskFiles.exe"; Description: "Open Desk Files now"; Flags: postinstall nowait skipifsilent

[UninstallRun]
; Before the program goes: otherwise Windows would look for a file manager that is no longer there.
Filename: "{app}\DeskFiles.exe"; Parameters: "--restore"; RunOnceId: "restore"

[Code]
{ The helper that waits for File Explorer windows has the program file open. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var I: Integer; W: HWND;
begin
  for I := 1 to 40 do begin
    W := FindWindowByClassName('DeskFilesWatch');
    if W = 0 then Break;
    PostMessage(W, $10, 0, 0);
    Sleep(50);
  end;
  Result := '';
end;

{ Every open window is a program of its own. }
procedure CurUninstallStepChanged(Step: TUninstallStep);
var I: Integer; W: HWND;
begin
  if Step <> usAppMutexCheck then Exit;
  for I := 1 to 50 do begin
    W := FindWindowByClassName('DeskFiles');
    if W = 0 then Exit;
    PostMessage(W, $10, 0, 0);
    Sleep(100);
  end;
  SuppressibleMsgBox('Desk Files is still open. Close its windows, then uninstall again.', mbError, MB_OK, IDOK);
  Abort;
end;
