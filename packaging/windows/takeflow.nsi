; Takeflow NSIS installer — pure NSIS, no bundler required.
; Built with: makensis /DSOURCE_DIR=<dir with takeflow.exe + takeflow-mcp.exe> takeflow.nsi

Unicode True

!include "MUI2.nsh"

!ifndef SOURCE_DIR
  !define SOURCE_DIR "..\..\target\release"
!endif
!ifndef APP_VERSION
  !define APP_VERSION "0.2.0"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "Takeflow_${APP_VERSION}_x64-setup.exe"
!endif

Name "Takeflow"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\Takeflow"
InstallDirRegKey HKCU "Software\Takeflow" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ShowInstDetails show

!define MUI_ICON "..\..\assets\icons\icon.ico"
!define MUI_UNICON "..\..\assets\icons\icon.ico"
!define MUI_ABORTWARNING

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "Takeflow (required)" SEC_MAIN
  SectionIn RO
  SetOutPath "$INSTDIR"
  ; Per-user install: shortcuts and the registry belong to the person running it.
  SetShellVarContext current

  File "${SOURCE_DIR}\takeflow.exe"
  File "${SOURCE_DIR}\takeflow-mcp.exe"

  WriteUninstaller "$INSTDIR\uninstall.exe"

  CreateShortCut "$SMPROGRAMS\Takeflow.lnk" "$INSTDIR\takeflow.exe"
  CreateShortCut "$DESKTOP\Takeflow.lnk" "$INSTDIR\takeflow.exe"

  WriteRegStr HKCU "Software\Takeflow" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Takeflow" "DisplayName" "Takeflow"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Takeflow" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Takeflow" "Publisher" "Takeflow"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Takeflow" "DisplayIcon" "$INSTDIR\takeflow.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Takeflow" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Takeflow" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Takeflow" "NoRepair" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Takeflow" "EstimatedSize" 12000
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Takeflow" "InstallLocation" "$INSTDIR"
SectionEnd

Section "Uninstall"
  SetShellVarContext current
  Delete "$INSTDIR\takeflow.exe"
  Delete "$INSTDIR\takeflow-mcp.exe"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\Takeflow.lnk"
  Delete "$DESKTOP\Takeflow.lnk"

  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Takeflow"
  DeleteRegKey HKCU "Software\Takeflow"
SectionEnd
