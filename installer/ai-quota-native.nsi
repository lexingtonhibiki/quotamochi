Unicode true
!include "MUI2.nsh"

!ifndef APP_NAME
  !define APP_NAME "QuotaMochi"
!endif
!ifndef APP_REG_ID
  !define APP_REG_ID "AIQuotaDashboardNative"
!endif
!searchparse /file "..\Cargo.toml" 'version = "' APP_VERSION '"'
!ifndef OUTPUT_FILE
  !define OUTPUT_FILE "..\dist\QuotaMochi-${APP_VERSION}-windows-x86_64-setup.exe"
!endif
!define APP_EXE "ai-quota-native.exe"
!define WEB_EXE "quotamochi-web-host.exe"
!define TUI_EXE "ai-quota-tui.exe"
!define CLI_EXE "aqd.exe"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_REG_ID}"
!define RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"

Name "${APP_NAME}"
OutFile "${OUTPUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\${APP_NAME}"
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma
SetCompressorDictSize 32

VIProductVersion "${APP_VERSION}.0"
VIAddVersionKey /LANG=1033 "ProductName" "${APP_NAME}"
VIAddVersionKey /LANG=1033 "ProductVersion" "${APP_VERSION}"
VIAddVersionKey /LANG=1033 "FileVersion" "${APP_VERSION}"
VIAddVersionKey /LANG=1033 "FileDescription" "${APP_NAME} Installer"
VIAddVersionKey /LANG=1033 "LegalCopyright" "QuotaMochi contributors"

!define MUI_ICON "..\assets\icon.ico"
!define MUI_UNICON "..\assets\icon.ico"
!define MUI_ABORTWARNING
!define MUI_LANGDLL_ALLLANGUAGES
!define MUI_LANGDLL_ALWAYSSHOW
!define MUI_LANGDLL_REGISTRY_ROOT HKCU
!define MUI_LANGDLL_REGISTRY_KEY "${UNINSTALL_KEY}"
!define MUI_LANGDLL_REGISTRY_VALUENAME "InstallerLanguage"
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"
!define MUI_FINISHPAGE_RUN_PARAMETERS "--web-dashboard"
!define MUI_FINISHPAGE_RUN_TEXT "$(StartClient)"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE CheckInstallPath
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!define MUI_UNCONFIRMPAGE_TEXT_TOP "$(UninstallConfirm)"
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "TradChinese"
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  IfSilent language_done
  !insertmacro MUI_LANGDLL_DISPLAY
  language_done:
FunctionEnd

Function un.onInit
  !insertmacro MUI_UNGETLANGUAGE
FunctionEnd

Function CheckInstallPath
  ReadRegStr $0 HKCU "${UNINSTALL_KEY}" "InstallLocation"
  StrCmp $0 "" path_ok
  IfFileExists "$0\Uninstall.exe" 0 path_ok
  GetFullPathName $0 "$0"
  GetFullPathName $1 "$INSTDIR"
  StrCmp $0 $1 path_ok
    SetErrorLevel 1
    IfSilent +2
    MessageBox MB_OK|MB_ICONINFORMATION "$(KeepInstallPath)"
    Abort
  path_ok:
    SetErrorLevel 0
FunctionEnd

!macro DeleteShortcuts PRODUCT TUI
  Delete "$DESKTOP\${PRODUCT}.lnk"
  Delete "$SMPROGRAMS\${PRODUCT}\${PRODUCT}.lnk"
  Delete "$SMPROGRAMS\${PRODUCT}\${PRODUCT} (悬浮窗).lnk"
  Delete "$SMPROGRAMS\${PRODUCT}\${TUI}.lnk"
  Delete "$SMPROGRAMS\${PRODUCT}\卸载 ${PRODUCT}.lnk"
  RMDir "$SMPROGRAMS\${PRODUCT}"
!macroend

Section "$(CoreTitle)" SecCore
  SectionIn RO
  Call CheckInstallPath
  IfFileExists "$INSTDIR\${APP_EXE}" 0 copy_files
    ExecWait '"$INSTDIR\${APP_EXE}" --quit'
  copy_files:
  SetOutPath "$INSTDIR"
  File "..\target\release\${APP_EXE}"
  File "..\target\release\${WEB_EXE}"
  File "..\target\release\${CLI_EXE}"
  File "..\assets\icon.ico"
  File "..\LICENSE"
  File "..\NOTICE"
  File "..\THIRD-PARTY-NOTICES.txt"

  WriteUninstaller "$INSTDIR\Uninstall.exe"

  ReadRegStr $0 HKCU "${UNINSTALL_KEY}" "DisplayName"
  StrCmp $0 "AI Quota Dashboard (Native)" 0 shortcuts
    !insertmacro DeleteShortcuts "AI Quota Dashboard" "AI Quota TUI"
  shortcuts:
  CreateDirectory "$SMPROGRAMS\${APP_NAME}"
  CreateShortCut "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "--web-dashboard" "$INSTDIR\icon.ico"
  CreateShortCut "$SMPROGRAMS\${APP_NAME}\${APP_NAME} (悬浮窗).lnk" "$INSTDIR\${APP_EXE}" "--widget" "$INSTDIR\icon.ico"
  CreateShortCut "$SMPROGRAMS\${APP_NAME}\卸载 ${APP_NAME}.lnk" "$INSTDIR\Uninstall.exe"

  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${APP_NAME} (Native)"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\icon.ico"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" "$\"$INSTDIR\Uninstall.exe$\""
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Section "$(TuiTitle)" SecTui
  SetOutPath "$INSTDIR"
  File "..\target\release\${TUI_EXE}"
  CreateShortCut "$SMPROGRAMS\${APP_NAME}\QuotaMochi TUI.lnk" "$INSTDIR\${TUI_EXE}" "" "$INSTDIR\icon.ico"
SectionEnd

Section "$(DesktopTitle)" SecDesktop
  CreateShortCut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "--web-dashboard" "$INSTDIR\icon.ico"
SectionEnd

Section /o "$(AutostartTitle)" SecAutostart
  WriteRegStr HKCU "${RUN_KEY}" "${APP_REG_ID}" "$\"$INSTDIR\${APP_EXE}$\" --tray"
SectionEnd

LangString DESC_SecCore ${LANG_SIMPCHINESE} "原生 Windows 桌面程序与系统托盘。首次启动会检测本机账号，也可浏览演示用量。"
LangString DESC_SecTui ${LANG_SIMPCHINESE} "可选独立 Ratatui 终端看板，共享同一份本地 SQLite 配置。"
LangString DESC_SecDesktop ${LANG_SIMPCHINESE} "在桌面创建 QuotaMochi 快捷方式。"
LangString DESC_SecAutostart ${LANG_SIMPCHINESE} "登录 Windows 时以低内存托盘模式后台启动（--tray）。"
LangString CoreTitle ${LANG_SIMPCHINESE} "QuotaMochi 桌面版"
LangString TuiTitle ${LANG_SIMPCHINESE} "QuotaMochi TUI 终端看板"
LangString DesktopTitle ${LANG_SIMPCHINESE} "创建桌面快捷方式"
LangString AutostartTitle ${LANG_SIMPCHINESE} "登录 Windows 后启动到托盘"
LangString StartClient ${LANG_SIMPCHINESE} "启动 QuotaMochi"
LangString UninstallConfirm ${LANG_SIMPCHINESE} "卸载将删除本应用的账号配置、额度缓存、外观设置和应用保存的凭据。服务商原有登录与用户文件保留。"
LangString CleanupFailed ${LANG_SIMPCHINESE} "未能完成卸载。请关闭 QuotaMochi 和终端看板，然后重试。"
LangString KeepInstallPath ${LANG_SIMPCHINESE} "检测到已安装的 QuotaMochi。请使用现有安装目录进行升级。"

LangString DESC_SecCore ${LANG_TRADCHINESE} "原生 Windows 桌面程式、系統匣與浮動視窗。"
LangString DESC_SecTui ${LANG_TRADCHINESE} "選用的終端機看板，共用本機 SQLite 設定。"
LangString DESC_SecDesktop ${LANG_TRADCHINESE} "在桌面建立 QuotaMochi 捷徑。"
LangString DESC_SecAutostart ${LANG_TRADCHINESE} "登入 Windows 時啟動至系統匣。"
LangString CoreTitle ${LANG_TRADCHINESE} "QuotaMochi 桌面版"
LangString TuiTitle ${LANG_TRADCHINESE} "QuotaMochi TUI 終端機看板"
LangString DesktopTitle ${LANG_TRADCHINESE} "建立桌面捷徑"
LangString AutostartTitle ${LANG_TRADCHINESE} "登入 Windows 後啟動至系統匣"
LangString StartClient ${LANG_TRADCHINESE} "啟動 QuotaMochi"
LangString UninstallConfirm ${LANG_TRADCHINESE} "解除安裝將刪除此應用程式的帳號設定、額度快取、外觀設定與儲存的憑證。保留服務商原有登入與使用者檔案。"
LangString CleanupFailed ${LANG_TRADCHINESE} "無法完成解除安裝。請關閉 QuotaMochi 和終端機看板後重試。"
LangString KeepInstallPath ${LANG_TRADCHINESE} "偵測到已安裝的 QuotaMochi。請使用現有安裝目錄升級。"

LangString DESC_SecCore ${LANG_ENGLISH} "Native Windows desktop app, system tray, and floating ledger."
LangString DESC_SecTui ${LANG_ENGLISH} "Optional terminal dashboard that shares your local SQLite profile."
LangString DESC_SecDesktop ${LANG_ENGLISH} "Create a QuotaMochi desktop shortcut."
LangString DESC_SecAutostart ${LANG_ENGLISH} "Start minimized to the system tray when you sign in to Windows."
LangString CoreTitle ${LANG_ENGLISH} "QuotaMochi desktop app"
LangString TuiTitle ${LANG_ENGLISH} "QuotaMochi TUI terminal dashboard"
LangString DesktopTitle ${LANG_ENGLISH} "Create desktop shortcut"
LangString AutostartTitle ${LANG_ENGLISH} "Start in the tray at sign-in"
LangString StartClient ${LANG_ENGLISH} "Start QuotaMochi"
LangString UninstallConfirm ${LANG_ENGLISH} "Uninstall removes the app's accounts, quota cache, settings, and stored credentials. Existing provider logins and user files are kept."
LangString CleanupFailed ${LANG_ENGLISH} "Uninstall could not finish. Close QuotaMochi and its terminal dashboard, then try again."
LangString KeepInstallPath ${LANG_ENGLISH} "QuotaMochi is already installed. Select the existing installation directory to upgrade."

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecCore} $(DESC_SecCore)
  !insertmacro MUI_DESCRIPTION_TEXT ${SecTui} $(DESC_SecTui)
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} $(DESC_SecDesktop)
  !insertmacro MUI_DESCRIPTION_TEXT ${SecAutostart} $(DESC_SecAutostart)
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  ClearErrors
  ExecWait '"$INSTDIR\${CLI_EXE}" --uninstall-cleanup' $0
  IfErrors cleanup_failed
  StrCmp $0 0 0 cleanup_failed

  SetOutPath "$TEMP"
  ClearErrors
  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\${WEB_EXE}"
  Delete "$INSTDIR\${TUI_EXE}"
  Delete "$INSTDIR\icon.ico"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\NOTICE"
  Delete "$INSTDIR\THIRD-PARTY-NOTICES.txt"
  IfErrors cleanup_failed
  Delete "$INSTDIR\${CLI_EXE}"
  IfErrors cleanup_failed

  !insertmacro DeleteShortcuts "${APP_NAME}" "QuotaMochi TUI"

  DeleteRegValue HKCU "${RUN_KEY}" "${APP_REG_ID}"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Goto cleanup_done
  cleanup_failed:
    SetErrorLevel 1
    IfSilent +2
    MessageBox MB_OK|MB_ICONEXCLAMATION "$(CleanupFailed)"
    Abort
  cleanup_done:
SectionEnd
