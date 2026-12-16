; aiseed office の Windows の入れ物(Inno Setup)。
;
;   ISCC.exe /DVersion=0.1.0-alpha.1 /DSrc=<包んだフォルダ> packaging\windows\aiseed-office.iss
;
; **zip をやめてこれにした**(発注者 2026-08-17「Windows は zip では
; よくないのでは」)。zip では
;   - スタートメニューに出ない
;   - アンインストールできない
;   - .xlsx / .docx を関連付けられない
;   - 利用者に「展開して aiseed-office.exe を探して起こす」をさせる
; の4つが全部そのままだった。
;
; **署名はしていない**(発注者 2026-08-17「安定したら Microsoft Store から
; 出せばいい」)。それまで SmartScreen が出るので、Releases の説明で
; 「詳細情報 → 実行」と正直に案内する。
;
; **管理者権限を求めない**(PrivilegesRequired=lowest)。会社の PC でも
; 試せるようにするため — アルファで一番効く。入る先は
; %LOCALAPPDATA%\Programs\aiseed office。

#ifndef Version
  #define Version "0.0.0"
#endif
#ifndef Src
  #define Src "..\out\windows"
#endif

[Setup]
AppId={{8F3A6C21-7B4E-4E2A-9C1D-0A5E2B7D3F60}
AppName=aiseed office
AppVersion={#Version}
AppPublisher=aiseed-dev
AppPublisherURL=https://github.com/aiseed-dev/officework
DefaultDirName={autopf}\aiseed office
DefaultGroupName=aiseed office
; 入れ先を選ばせない(迷う所を減らす)。変えたい人は /DIR= で渡せる
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\out
OutputBaseFilename=aiseed-office-{#Version}-windows-x86_64-setup
SetupIconFile=..\icons\dev.aiseed.office.ico
UninstallDisplayIcon={app}\aiseed-office.exe
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; Python は同梱しない(2026-09-04)。本体だけで 130MB ほど
DiskSpanning=no

[Languages]
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked
; **関連付けは既定で切っておく。** いま使っている表計算やワープロを
; 黙って横取りしない(入れただけで既定が変わるのは事故のもと)
Name: "assocxlsx"; Description: ".xlsx を aiseed office で開く"; Flags: unchecked
Name: "assocdocx"; Description: ".docx を aiseed office で開く"; Flags: unchecked
; **うちの形は既定で入れる。** 横取りにならないので断る理由がない
Name: "assocadoc"; Description: ".adoc を aiseed office で開く"

[Files]
Source: "{#Src}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
; **配るのは aiseed-office 1本**(SEKKEI 段11)
Name: "{group}\aiseed office";      Filename: "{app}\aiseed-office.exe"
Name: "{group}\はじめに";        Filename: "{app}\はじめに.md"
Name: "{group}\{cm:UninstallProgram,aiseed office}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\aiseed office"; Filename: "{app}\aiseed-office.exe"; Tasks: desktopicon

[Registry]
; **HKCU に書く**(管理者権限を求めないので HKLM は使えない)。
; 選ばれた関連付けだけ。消すときは一緒に消える
Root: HKCU; Subkey: "Software\Classes\aiseed-office.xlsx"; ValueType: string; ValueName: ""; ValueData: "Excel ブック"; Flags: uninsdeletekey; Tasks: assocxlsx
Root: HKCU; Subkey: "Software\Classes\aiseed-office.xlsx\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\aiseed-office.exe,0"; Tasks: assocxlsx
Root: HKCU; Subkey: "Software\Classes\aiseed-office.xlsx\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\aiseed-office.exe"" ""%1"""; Tasks: assocxlsx
Root: HKCU; Subkey: "Software\Classes\.xlsx"; ValueType: string; ValueName: ""; ValueData: "aiseed-office.xlsx"; Flags: uninsdeletevalue; Tasks: assocxlsx

Root: HKCU; Subkey: "Software\Classes\aiseed-office.docx"; ValueType: string; ValueName: ""; ValueData: "Word 文書"; Flags: uninsdeletekey; Tasks: assocdocx
Root: HKCU; Subkey: "Software\Classes\aiseed-office.docx\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\aiseed-office.exe,0"; Tasks: assocdocx
Root: HKCU; Subkey: "Software\Classes\aiseed-office.docx\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\aiseed-office.exe"" ""%1"""; Tasks: assocdocx
Root: HKCU; Subkey: "Software\Classes\.docx"; ValueType: string; ValueName: ""; ValueData: "aiseed-office.docx"; Flags: uninsdeletevalue; Tasks: assocdocx

; うちの形(.adoc)。**二重の拡張子(.sheet.adoc)も .adoc として届く** —
; Windows は最後の拡張子だけを見るので、これ1つで両方に効きます。
; 表か文章かは aiseed office が名前を見て決めます
Root: HKCU; Subkey: "Software\Classes\aiseed-office.adoc"; ValueType: string; ValueName: ""; ValueData: "aiseed office の文書"; Flags: uninsdeletekey; Tasks: assocadoc
Root: HKCU; Subkey: "Software\Classes\aiseed-office.adoc\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\aiseed-office.exe,0"; Tasks: assocadoc
Root: HKCU; Subkey: "Software\Classes\aiseed-office.adoc\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\aiseed-office.exe"" ""%1"""; Tasks: assocadoc
Root: HKCU; Subkey: "Software\Classes\.adoc"; ValueType: string; ValueName: ""; ValueData: "aiseed-office.adoc"; Flags: uninsdeletevalue; Tasks: assocadoc

[Run]
Filename: "{app}\aiseed-office.exe"; Description: "{cm:LaunchProgram,aiseed office}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; 前の版が同梱していた Python の残り(__pycache__ など)は [Files] の控えに
; 無いので、あれば消す。**利用者の ~/.config\aiseed-office には触らない** —
; マクロと設定は利用者の物
Type: filesandordirs; Name: "{app}\python"
