; The setup.exe of aiseed press for Windows (Inno Setup). It is started by
; packaging/make-officepress-windows.sh:
;
;   ISCC.exe /DVersion=<version> /DSrc=<folder> /DOffice=<setup.exe of aiseed office> packaging\windows\officepress.iss
;
; As for aiseed office (aiseed-office.iss): no rights of an administrator are needed, the place is
; %LOCALAPPDATA%\Programs\aiseed press, and nothing is signed, so SmartScreen shows a warning.

#ifndef Version
  #error "/DVersion= is needed"
#endif
#ifndef Src
  #error "/DSrc= is needed"
#endif
#ifndef Office
  #error "/DOffice= is needed"
#endif

[Setup]
; Never change the AppId: an update finds the installed version with it
AppId={{92932305-0331-4E2A-920F-DF210AFBBC48}
AppName=aiseed press
AppVersion={#Version}
AppPublisher=aiseed-dev
AppPublisherURL=https://github.com/aiseed-dev/office/tree/main/officepress
DefaultDirName={autopf}\aiseed press
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\out
OutputBaseFilename=aiseed-press-{#Version}-windows-x86_64-setup
SetupIconFile=..\icons\dev.aiseed.officepress.ico
UninstallDisplayIcon={app}\dev.aiseed.officepress.ico
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
ja.InstallingOffice=aiseed office を入れています(aiseed press の画面に使います)...
en.InstallingOffice=Installing aiseed office (aiseed press runs in its window)...
ja.NoOffice=aiseed office を入れられませんでした。次のページからダウンロードして入れてください。
en.NoOffice=aiseed office could not be installed. Please download it from this page and install it.

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[InstallDelete]
; Up to 0.1.0a3 the app had the name OfficePress. An update stays in the folder it has
Type: files; Name: "{autoprograms}\OfficePress.lnk"
Type: files; Name: "{autodesktop}\OfficePress.lnk"
; An update puts new folders in place of the old ones: a module that is gone must not stay
Type: filesandordirs; Name: "{app}\python"
Type: filesandordirs; Name: "{app}\git"

[Files]
Source: "{#Src}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#Office}"; DestDir: "{tmp}"; DestName: "aiseed-office-setup.exe"; Flags: ignoreversion; Check: NeedsOffice

[Icons]
; pythonw.exe has no black window. The working folder is the home folder: the app looks for a site there
Name: "{autoprograms}\aiseed press"; Filename: "{app}\python\pythonw.exe"; Parameters: "-X utf8 -I -m officepress app"; WorkingDir: "{%USERPROFILE}"; IconFilename: "{app}\dev.aiseed.officepress.ico"
Name: "{autodesktop}\aiseed press"; Filename: "{app}\python\pythonw.exe"; Parameters: "-X utf8 -I -m officepress app"; WorkingDir: "{%USERPROFILE}"; IconFilename: "{app}\dev.aiseed.officepress.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\python\pythonw.exe"; Parameters: "-X utf8 -I -m officepress app"; WorkingDir: "{%USERPROFILE}"; Description: "{cm:LaunchProgram,aiseed press}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; What Python wrote there. The sites and the settings of the user are in other folders and stay
Type: filesandordirs; Name: "{app}\python"

[Code]
const
  { The AppId of aiseed-office.iss }
  OfficeKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{8F3A6C21-7B4E-4E2A-9C1D-0A5E2B7D3F60}_is1';
  OfficePage = 'https://github.com/aiseed-dev/office/releases';
  { The oldest alpha with what the app uses, as in the control file of the .deb }
  OldestAlpha = 19;

function NeedsOffice: Boolean;
var
  Dir, Ver: String;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, OfficeKey, 'InstallLocation', Dir) then
    if not RegQueryStringValue(HKEY_LOCAL_MACHINE, OfficeKey, 'InstallLocation', Dir) then
      Dir := '';
  Result := (Dir = '') or not FileExists(AddBackslash(Dir) + 'aiseed-office.exe');
  if not Result then
  begin
    if not RegQueryStringValue(HKEY_CURRENT_USER, OfficeKey, 'DisplayVersion', Ver) then
      if not RegQueryStringValue(HKEY_LOCAL_MACHINE, OfficeKey, 'DisplayVersion', Ver) then
        Ver := '';
    if Pos('0.1.0-alpha.', Ver) = 1 then
      Result := StrToIntDef(Copy(Ver, Length('0.1.0-alpha.') + 1, 9), OldestAlpha) < OldestAlpha;
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Code: Integer;
begin
  if (CurStep = ssPostInstall) and NeedsOffice then
  begin
    WizardForm.StatusLabel.Caption := CustomMessage('InstallingOffice');
    { /NOCLOSEAPPLICATIONS: an old aiseed office that is open may have a document in it }
    if not Exec(ExpandConstant('{tmp}\aiseed-office-setup.exe'),
        '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOCLOSEAPPLICATIONS', '', SW_HIDE, ewWaitUntilTerminated, Code) or
      (Code <> 0) or NeedsOffice then
    begin
      Log('aiseed office: exit code ' + IntToStr(Code));
      SuppressibleMsgBox(CustomMessage('NoOffice') + #13#10#13#10 + OfficePage, mbError, MB_OK, IDOK);
    end;
  end;
end;
