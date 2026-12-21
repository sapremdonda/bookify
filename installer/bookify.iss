; Bookify installer (Inno Setup 6). Built by scripts\package-windows.ps1:
;   ISCC.exe /DAppVersion=0.1.0 /DAppBuild=12 /DPayloadDir=C:\...\dist\Bookify installer\bookify.iss
;
; Classic wizard: Welcome -> License -> Install location -> Start-menu folder -> Options
; -> Ready -> Installing -> Finish ("Launch Bookify").
;
; Installs per user (no admin prompt) into %LOCALAPPDATA%\Programs\Bookify, so the in-app
; updater can replace bookify.exe / pdfium.dll later without elevation.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef AppBuild
  #define AppBuild "0"
#endif
#ifndef PayloadDir
  #define PayloadDir "..\dist\Bookify"
#endif
#ifndef OutputDir
  #define OutputDir "..\dist"
#endif

#define AppName "Bookify"
#define AppExe "bookify.exe"
#define AppPublisher "Bookify"

[Setup]
; Never change AppId: it is how upgrades find the existing installation.
AppId={{5B7C2E41-9D3A-4F6B-8E21-7C0A1D4B9F63}
AppName={#AppName}
AppVersion={#AppVersion} (build {#AppBuild})
AppVerName={#AppName} {#AppVersion} (build {#AppBuild})
VersionInfoVersion={#AppVersion}.{#AppBuild}
VersionInfoProductVersion={#AppVersion}.{#AppBuild}
VersionInfoDescription={#AppName} Setup
AppPublisher={#AppPublisher}
AppCopyright=Copyright (c) 2026 The Bookify authors

; Per-user install: {autopf} = %LOCALAPPDATA%\Programs when not elevated.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
UsePreviousAppDir=yes
UsePreviousGroup=yes

ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0

; Wizard pages, like a classic MSI setup.
WizardStyle=modern
WizardSizePercent=100
DisableWelcomePage=no
DisableDirPage=no
DisableProgramGroupPage=no
DisableReadyPage=no
DisableFinishedPage=no
AllowNoIcons=yes
LicenseFile=..\LICENSE-MIT
WizardImageFile=wizard-large.bmp,wizard-large@2x.bmp
WizardSmallImageFile=wizard-small.bmp,wizard-small@2x.bmp
SetupIconFile=..\assets\bookify.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}

; Close a running Bookify before replacing files, and offer to restart it.
CloseApplications=yes
RestartApplications=yes
ChangesAssociations=yes

OutputDir={#OutputDir}
OutputBaseFilename=Bookify-Setup-x64
Compression=lzma2/ultra64
SolidCompression=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "pdfopenwith"; Description: "Add Bookify to the ""Open with"" menu for PDF files"; GroupDescription: "File associations:"
Name: "ebookopenwith"; Description: "Add Bookify to the ""Open with"" menu for EPUB e-books and CBZ comics"; GroupDescription: "File associations:"

[Files]
Source: "{#PayloadDir}\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PayloadDir}\pdfium.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PayloadDir}\PDFIUM-LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "..\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{group}\{cm:UninstallProgram,{#AppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Registry]
; "Open with" entry for PDFs (does not take over the default PDF app).
Root: HKA; Subkey: "Software\Classes\Bookify.pdf"; ValueType: string; ValueName: ""; ValueData: "PDF document (Bookify)"; Flags: uninsdeletekey; Tasks: pdfopenwith
Root: HKA; Subkey: "Software\Classes\Bookify.pdf\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#AppExe},0"; Tasks: pdfopenwith
Root: HKA; Subkey: "Software\Classes\Bookify.pdf\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%1"""; Tasks: pdfopenwith
Root: HKA; Subkey: "Software\Classes\.pdf\OpenWithProgids"; ValueType: string; ValueName: "Bookify.pdf"; ValueData: ""; Flags: uninsdeletevalue; Tasks: pdfopenwith
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".pdf"; ValueData: ""; Flags: uninsdeletekey; Tasks: pdfopenwith
; "Open with" entry for .epub.
Root: HKA; Subkey: "Software\Classes\Bookify.epub"; ValueType: string; ValueName: ""; ValueData: "EPUB e-book (Bookify)"; Flags: uninsdeletekey; Tasks: ebookopenwith
Root: HKA; Subkey: "Software\Classes\Bookify.epub\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#AppExe},0"; Tasks: ebookopenwith
Root: HKA; Subkey: "Software\Classes\Bookify.epub\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%1"""; Tasks: ebookopenwith
Root: HKA; Subkey: "Software\Classes\.epub\OpenWithProgids"; ValueType: string; ValueName: "Bookify.epub"; ValueData: ""; Flags: uninsdeletevalue; Tasks: ebookopenwith
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".epub"; ValueData: ""; Flags: uninsdeletekey; Tasks: ebookopenwith
; "Open with" entry for .cbz.
Root: HKA; Subkey: "Software\Classes\Bookify.cbz"; ValueType: string; ValueName: ""; ValueData: "Comic archive (Bookify)"; Flags: uninsdeletekey; Tasks: ebookopenwith
Root: HKA; Subkey: "Software\Classes\Bookify.cbz\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#AppExe},0"; Tasks: ebookopenwith
Root: HKA; Subkey: "Software\Classes\Bookify.cbz\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%1"""; Tasks: ebookopenwith
Root: HKA; Subkey: "Software\Classes\.cbz\OpenWithProgids"; ValueType: string; ValueName: "Bookify.cbz"; ValueData: ""; Flags: uninsdeletevalue; Tasks: ebookopenwith
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".cbz"; ValueData: ""; Flags: uninsdeletekey; Tasks: ebookopenwith

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; Files the in-app updater may leave next to the exe.
Type: files; Name: "{app}\pdfium.dll.old"
Type: files; Name: "{app}\*.__selfdelete__.exe"

[Code]
// Reading progress, bookmarks and notes live in %APPDATA%\bookify\Bookify\data.
// Ask before deleting them on uninstall (default: keep).
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  DataDir: String;
begin
  if CurUninstallStep = usPostUninstall then
  begin
    DataDir := ExpandConstant('{userappdata}\bookify');
    if DirExists(DataDir) and (not UninstallSilent) then
      if MsgBox('Also delete your Bookify library (reading progress, bookmarks and notes)?',
                mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
        DelTree(DataDir, True, True, True);
  end;
end;
