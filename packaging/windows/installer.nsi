; Prism NSIS Installer Script
; Produces a per-user, silent-compatible installer matching Prism's distribution specification.

Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"

!ifndef PRODUCT_NAME
  !define PRODUCT_NAME "Prism"
!endif

!ifndef PRODUCT_PUBLISHER
  !define PRODUCT_PUBLISHER "Prism"
!endif

!ifndef PRODUCT_WEB_SITE
  !define PRODUCT_WEB_SITE "https://github.com/Summpot/prism"
!endif

!ifndef VERSION
  !define VERSION "0.1.0"
!endif

!ifndef ARCH
  !define ARCH "x64"
!endif

!ifndef OUTFILE
  !define OUTFILE "Prism_${VERSION}_${ARCH}-setup.exe"
!endif

!ifndef BIN_PATH
  !define BIN_PATH "target\release\prism-gui.exe"
!endif

!ifndef ICON_PATH
  !define ICON_PATH "crates\prism\icons\icon.ico"
!endif

Name "${PRODUCT_NAME}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\Prism"
InstallDirRegKey HKCU "Software\Prism" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma

; Interface Configuration
!define MUI_ABORTWARNING
!define MUI_ICON "${ICON_PATH}"
!define MUI_UNICON "${ICON_PATH}"

; Installer Pages
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\prism-gui.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Launch ${PRODUCT_NAME}"
!insertmacro MUI_PAGE_FINISH

; Uninstaller Pages
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_UNPAGE_FINISH

; Language
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "SimpChinese"

Section "Install" SecInstall
    SetOutPath "$INSTDIR"
    ; The updater exits after launching us. Retry briefly while Windows
    ; releases the mapped image. Never stop a CLI or server by process name.
    SetOverwrite try
    StrCpy $0 0
    ${Do}
        ClearErrors
        File "/oname=prism-gui.exe" "${BIN_PATH}"
        ${IfNot} ${Errors}
            ${ExitDo}
        ${EndIf}
        IntOp $0 $0 + 1
        ${If} $0 >= 20
            MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Close Prism in the system tray, then retry." /SD IDCANCEL IDRETRY +2
            Abort
            StrCpy $0 0
        ${EndIf}
        Sleep 250
    ${Loop}
    SetOverwrite on

    ; Create uninstaller
    WriteUninstaller "$INSTDIR\uninstall.exe"

    ; Record install directory
    WriteRegStr HKCU "Software\Prism" "InstallDir" "$INSTDIR"

    ; Shortcuts
    CreateDirectory "$SMPROGRAMS\Prism"
    CreateShortcut "$SMPROGRAMS\Prism\Prism.lnk" "$INSTDIR\prism-gui.exe" "" "$INSTDIR\prism-gui.exe" 0
    CreateShortcut "$SMPROGRAMS\Prism\Uninstall Prism.lnk" "$INSTDIR\uninstall.exe" "" "$INSTDIR\uninstall.exe" 0
    CreateShortcut "$DESKTOP\Prism.lnk" "$INSTDIR\prism-gui.exe" "" "$INSTDIR\prism-gui.exe" 0

    ; Register prism:// protocol
    WriteRegStr HKCU "Software\Classes\prism" "" "URL:Prism Protocol"
    WriteRegStr HKCU "Software\Classes\prism" "URL Protocol" ""
    WriteRegStr HKCU "Software\Classes\prism\DefaultIcon" "" "$INSTDIR\prism-gui.exe,0"
    WriteRegStr HKCU "Software\Classes\prism\shell" "" "open"
    WriteRegStr HKCU "Software\Classes\prism\shell\open\command" "" '"$INSTDIR\prism-gui.exe" "%1"'

    ; Register Add/Remove Programs uninstall entry
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" "DisplayName" "${PRODUCT_NAME}"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" "DisplayIcon" "$INSTDIR\prism-gui.exe,0"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" "Publisher" "${PRODUCT_PUBLISHER}"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" "HelpLink" "${PRODUCT_WEB_SITE}"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" "UninstallString" '"$INSTDIR\uninstall.exe"'
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
    WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" "NoModify" 1
    WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" "NoRepair" 1
SectionEnd

Function .onInstSuccess
    ${GetOptions} $CMDLINE "/R" $R0
    ${IfNot} ${Errors}
        Exec '"$INSTDIR\prism-gui.exe"'
    ${EndIf}
FunctionEnd

Section "Uninstall"
    ; Remove shortcuts
    Delete "$DESKTOP\Prism.lnk"
    Delete "$SMPROGRAMS\Prism\Prism.lnk"
    Delete "$SMPROGRAMS\Prism\Uninstall Prism.lnk"
    RMDir "$SMPROGRAMS\Prism"

    ; Preserve associations if the user has already switched installations.
    ReadRegStr $0 HKCU "Software\Classes\prism\shell\open\command" ""
    ${If} $0 == '"$INSTDIR\prism-gui.exe" "%1"'
        DeleteRegKey HKCU "Software\Classes\prism"
    ${EndIf}
    ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Prism"
    ${If} $0 == '"$INSTDIR\prism-gui.exe"'
    ${OrIf} $0 == '"$INSTDIR\prism-gui.exe" --autostart'
        DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Prism"
    ${EndIf}
    DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}"
    DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\com.prism.client"
    DeleteRegKey HKCU "Software\Prism"

    ; Remove installed files
    Delete "$INSTDIR\prism-gui.exe"
    Delete "$INSTDIR\uninstall.exe"
    RMDir "$INSTDIR"
SectionEnd
