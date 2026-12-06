; NSIS installer for the native PixelDeck app (per-user, no admin rights needed).
; Build with scripts/package-native.ps1, which passes VERSION and SOURCE.

Unicode true
!include "MUI2.nsh"

!ifndef VERSION
  !define VERSION "0.2.1"
!endif
!ifndef SOURCE
  !define SOURCE "..\..\target\release"
!endif

Name "PixelDeck"
OutFile "..\..\target\PixelDeck-${VERSION}-setup.exe"
InstallDir "$LOCALAPPDATA\Programs\PixelDeck"
InstallDirRegKey HKCU "Software\PixelDeck" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma

!define MUI_ICON "..\assets\favicon.ico"
!define MUI_UNICON "..\assets\favicon.ico"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\pixeldeck-native.exe"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "Install"
  SetOutPath "$INSTDIR"
  ; Ask a running copy to quit is not possible without IPC; overwrite fails loudly if it is running.
  File "${SOURCE}\pixeldeck-native.exe"
  SetOutPath "$INSTDIR\scripts"
  File "..\scripts\README.md"
  SetOutPath "$INSTDIR"
  WriteRegStr HKCU "Software\PixelDeck" "InstallDir" "$INSTDIR"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\PixelDeck.lnk" "$INSTDIR\pixeldeck-native.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\PixelDeck" "DisplayName" "PixelDeck"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\PixelDeck" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\PixelDeck" "DisplayIcon" "$INSTDIR\pixeldeck-native.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\PixelDeck" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\PixelDeck" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\PixelDeck" "NoRepair" 1
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\pixeldeck-native.exe"
  Delete "$INSTDIR\scripts\README.md"
  RMDir "$INSTDIR\scripts"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\PixelDeck.lnk"
  ; Launch at login is removed too; user data in %APPDATA%\pixeldeck-native is kept.
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "PixelDeck"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\PixelDeck"
  DeleteRegKey HKCU "Software\PixelDeck"
SectionEnd
