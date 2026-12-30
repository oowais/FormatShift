; FormatShift Windows installer (NSIS).
; Built by .github/workflows/release-windows.yml:
;   makensis /DVERSION=<ver> /DROOT=<repo root> packaging\nsis\formatshift.nsi
; The install layout places binaries\ next to formatshift.exe, which the
; app's walk-up binary discovery finds automatically.

Unicode True

!ifndef VERSION
  !define VERSION "0.1.0"
!endif
!ifndef ROOT
  !define ROOT "."
!endif

Name "FormatShift ${VERSION}"
OutFile "${ROOT}\packaging\out\FormatShift-${VERSION}-Setup.exe"
InstallDir "$PROGRAMFILES64\FormatShift"
InstallDirRegKey HKLM "Software\FormatShift" "InstallDir"
RequestExecutionLevel admin
SetCompressor lzma

VIProductVersion "${VERSION}.0.0"
VIAddVersionKey "ProductName" "FormatShift"
VIAddVersionKey "FileDescription" "FormatShift offline file converter"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"

Page directory
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

Section "Install"
  SetOutPath $INSTDIR
  File "${ROOT}\target\release\formatshift.exe"

  SetOutPath "$INSTDIR\binaries"
  File "${ROOT}\binaries\ffmpeg.exe"
  File "${ROOT}\binaries\ffprobe.exe"
  File "${ROOT}\binaries\realesrgan-ncnn-vulkan.exe"
  File /nonfatal "${ROOT}\binaries\vcomp140.dll"

  SetOutPath "$INSTDIR\binaries\models"
  File "${ROOT}\binaries\models\realesrgan-x4plus.param"
  File "${ROOT}\binaries\models\realesrgan-x4plus.bin"

  SetOutPath $INSTDIR
  File "${ROOT}\LICENSE"
  File "${ROOT}\THIRD-PARTY.md"

  WriteUninstaller "$INSTDIR\uninstall.exe"

  WriteRegStr HKLM "Software\FormatShift" "InstallDir" "$INSTDIR"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\FormatShift" "DisplayName" "FormatShift"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\FormatShift" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\FormatShift" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\FormatShift" "Publisher" "FormatShift"
  WriteRegDWORD HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\FormatShift" "NoModify" 1
  WriteRegDWORD HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\FormatShift" "NoRepair" 1

  CreateDirectory "$SMPROGRAMS\FormatShift"
  CreateShortCut "$SMPROGRAMS\FormatShift\FormatShift.lnk" "$INSTDIR\formatshift.exe"
  CreateShortCut "$SMPROGRAMS\FormatShift\Uninstall FormatShift.lnk" "$INSTDIR\uninstall.exe"
SectionEnd

Section "Uninstall"
  Delete "$SMPROGRAMS\FormatShift\FormatShift.lnk"
  Delete "$SMPROGRAMS\FormatShift\Uninstall FormatShift.lnk"
  RMDir "$SMPROGRAMS\FormatShift"

  Delete "$INSTDIR\formatshift.exe"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\THIRD-PARTY.md"
  Delete "$INSTDIR\uninstall.exe"
  RMDir /r "$INSTDIR\binaries"
  RMDir "$INSTDIR"

  DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\FormatShift"
  DeleteRegKey HKLM "Software\FormatShift"
SectionEnd
