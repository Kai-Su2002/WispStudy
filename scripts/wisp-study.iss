; Wisp Study's Windows setup (Inno Setup 6), compiled by scripts/package-windows.ps1
; from the folder the portable zip is made of:
;
;   ISCC /DAppVersion=0.9.0 /DSource=<folder> /DOutput=<dist> /DBaseName=<file name without .exe> scripts\wisp-study.iss
;
; It installs for the current user, without administrator rights, into
; %LOCALAPPDATA%\Programs\Wisp Study: a folder the app can write, so 自动下载更新
; replaces the files there as it does in a portable folder (src/updater.rs).
; The library (Documents\WispStudy, or Documents\WispPaper kept from before the rename)
; and the settings are not the setup's:
; removing the app leaves them.

#ifndef AppVersion
  #error AppVersion is not defined: compile through scripts/package-windows.ps1
#endif
#ifndef Source
  #error Source is not defined: compile through scripts/package-windows.ps1
#endif
#ifndef Output
  #define Output SourcePath + "..\dist"
#endif
#ifndef BaseName
  #define BaseName "WispStudy-v" + AppVersion + "-windows-x64-setup"
#endif

[Setup]
; The entry among the system's apps is the key WispPaper_is1 (src/updater.rs writes its version after an update).
; AppId keeps the name the app had before it was renamed (Wisp Paper), so this setup updates an
; existing install in place, in the folder it was installed to.
AppId=WispPaper
AppName=Wisp Study
AppVersion={#AppVersion}
; No version in the entry's name: the app updates itself, and the name would stay behind.
AppVerName=Wisp Study
AppPublisher=Wisp Study
AppPublisherURL=https://github.com/xuzhougeng/WispStudy
AppSupportURL=https://github.com/xuzhougeng/WispStudy/issues
AppUpdatesURL=https://github.com/xuzhougeng/WispStudy/releases
VersionInfoVersion={#AppVersion}
PrivilegesRequired=lowest
DefaultDirName={autopf}\Wisp Study
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SetupIconFile={#SourcePath}..\assets\branding\app-icon.ico
UninstallDisplayIcon={app}\WispStudy.exe
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
OutputDir={#Output}
OutputBaseFilename={#BaseName}
; The app keeps running behind its tray icon after its window is closed.
CloseApplications=force
RestartApplications=no
; The PDF entry under Open with is told to Explorer at once.
ChangesAssociations=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
; Not every Inno Setup carries the Chinese messages.
#if FileExists(CompilerPath + "Languages\ChineseSimplified.isl")
Name: "zh"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"
#endif

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Flags: ignoreversion

[InstallDelete]
; What an install from before the rename (Wisp Paper) leaves that this one does not
; write over: the app under its old name, its shortcuts, and what an update of it left.
Type: files; Name: "{app}\WispPaper.exe"
Type: files; Name: "{autoprograms}\Wisp Paper.lnk"
Type: files; Name: "{autodesktop}\Wisp Paper.lnk"
Type: filesandordirs; Name: "{app}\.wisp-paper-update"

[Icons]
; The Start menu shortcut is what Windows search finds the app by. (No BOM in this file: keep it ASCII.)
Name: "{autoprograms}\Wisp Study"; Filename: "{app}\WispStudy.exe"; Comment: "Wisp Study, a literature library"
Name: "{autodesktop}\Wisp Study"; Filename: "{app}\WispStudy.exe"; Tasks: desktopicon

[Registry]
; App Paths: Win+R, the search box and `start WispStudy` find the app by its file name without
; it being on PATH. HKA is HKCU for this per-user setup; the key goes with the app when it is removed.
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\WispStudy.exe"; ValueType: string; ValueName: ""; ValueData: "{app}\WispStudy.exe"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\WispStudy.exe"; ValueType: string; ValueName: "Path"; ValueData: "{app}"
; PDFs under Open with (the right button), without taking them over as their default: the
; file is the first argument, handed to a window already open (src/background.rs, src/open_file.rs).
Root: HKA; Subkey: "Software\Classes\WispStudy.pdf"; ValueType: string; ValueName: ""; ValueData: "PDF (Wisp Study)"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\WispStudy.pdf\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\WispStudy.exe,0"
Root: HKA; Subkey: "Software\Classes\WispStudy.pdf\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\WispStudy.exe"" ""%1"""
Root: HKA; Subkey: "Software\Classes\.pdf\OpenWithProgids"; ValueType: string; ValueName: "WispStudy.pdf"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\Applications\WispStudy.exe"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "Wisp Study"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\WispStudy.exe\SupportedTypes"; ValueType: string; ValueName: ".pdf"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\WispStudy.exe\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\WispStudy.exe"" ""%1"""
; The app among Default apps of the system's settings, where the person may choose it for PDFs (src/default_reader.rs opens
; them at the name under RegisteredApplications). It is listed there, no more: the default stays what it was.
Root: HKA; Subkey: "Software\Wisp Study"; Flags: uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Wisp Study\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Wisp Study"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Wisp Study\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "A literature library that reads PDFs"
Root: HKA; Subkey: "Software\Wisp Study\Capabilities"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: "{app}\WispStudy.exe,0"
Root: HKA; Subkey: "Software\Wisp Study\Capabilities\FileAssociations"; ValueType: string; ValueName: ".pdf"; ValueData: "WispStudy.pdf"
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Wisp Study"; ValueData: "Software\Wisp Study\Capabilities"; Flags: uninsdeletevalue

[Run]
Filename: "{app}\WispStudy.exe"; Description: "{cm:LaunchProgram,Wisp Study}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
; A program that is running cannot be deleted.
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM WispStudy.exe"; Flags: runhidden; RunOnceId: "StopWispStudy"

[UninstallDelete]
; What an update left beside the app.
Type: filesandordirs; Name: "{app}\.wisp-study-update"

[Code]
// The app from before the rename (WispPaper.exe) may still be running behind its tray icon,
// and a running program cannot be deleted: it is stopped before [InstallDelete] removes it.
// CloseApplications may pass it over: no file of [Files] replaces it any more.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM WispPaper.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Result := '';
end;
