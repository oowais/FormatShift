; FormatShift Windows installer — Inno Setup 7 (modern wizard style).
;
; CI compiles this with:
;   ISCC.exe /DAppVersion=<ver> /DStageDir=<abs staging dir> /DOutDir=<abs out dir> packaging/innosetup/formatshift.iss
;
; The staging dir must contain: formatshift.exe, binaries\ (ffmpeg, ffprobe,
; realesrgan-ncnn-vulkan + models), LICENSE, THIRD-PARTY.md, README.md.
; Relative paths below (images) resolve against this script's directory.
;
; Wizard flow is intentionally short (3 screens):
;   additional tasks (desktop shortcut) -> installing -> completed/launch.
; The license text still ships inside the install folder as LICENSE.

#ifndef AppVersion
#define AppVersion "0.0.0"
#endif
#ifndef StageDir
#define StageDir "stage"
#endif
#ifndef OutDir
#define OutDir "."
#endif

#define AppId "{{9A0BBEC8-5D28-47A0-8F2A-C116A68431D7}}"

[Setup]
AppId={#AppId}
AppName=FormatShift
AppVersion={#AppVersion}
VersionInfoVersion={#AppVersion}.0
AppPublisher=FormatShift contributors
DefaultDirName={localappdata}\FormatShift
PrivilegesRequired=lowest
OutputDir={#OutDir}
OutputBaseFilename=FormatShift-{#AppVersion}-Setup
SetupIconFile=..\appimage\formatshift.ico
WizardStyle=modern
WizardImageFile=wizard-image.png
WizardSmallImageFile=..\appimage\formatshift.png
UninstallDisplayIcon={app}\formatshift.exe
MinVersion=10.0
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
Compression=lzma2/max
SolidCompression=yes
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes

[Files]
Source: "{#StageDir}\formatshift.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\binaries\*"; DestDir: "{app}\binaries"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#StageDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\THIRD-PARTY.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Additional icons:"

[Icons]
Name: "{autoprograms}\FormatShift"; Filename: "{app}\formatshift.exe"
Name: "{autodesktop}\FormatShift"; Filename: "{app}\formatshift.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\formatshift.exe"; Description: "Launch FormatShift"; Flags: postinstall nowait skipifsilent
