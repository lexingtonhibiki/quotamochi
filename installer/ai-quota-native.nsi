Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"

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
!ifndef BIN_DIR
  !define BIN_DIR "..\target\release"
!endif
!define APP_EXE "ai-quota-native.exe"
!define WEB_EXE "quotamochi-web-host.exe"
!define LEGACY_TUI_EXE "ai-quota-tui.exe"
!define CLI_EXE "aqd.exe"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_REG_ID}"
!define RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"

Var IsUpdate
Var RelaunchMode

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
!define MUI_LANGDLL_REGISTRY_ROOT HKCU
!define MUI_LANGDLL_REGISTRY_KEY "${UNINSTALL_KEY}"
!define MUI_LANGDLL_REGISTRY_VALUENAME "InstallerLanguage"
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"
!define MUI_FINISHPAGE_RUN_PARAMETERS "--web-dashboard"
!define MUI_FINISHPAGE_RUN_TEXT "$(StartClient)"

!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipOnUpdate
!insertmacro MUI_PAGE_WELCOME
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipOnUpdate
!insertmacro MUI_PAGE_COMPONENTS
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipOnUpdate
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE CheckInstallPath
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipOnUpdate
!insertmacro MUI_PAGE_FINISH

!define MUI_UNCONFIRMPAGE_TEXT_TOP "$(UninstallConfirm)"
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "TradChinese"
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Japanese"
!insertmacro MUI_LANGUAGE "Korean"
!insertmacro MUI_LANGUAGE "Russian"
!insertmacro MUI_LANGUAGE "German"
!insertmacro MUI_LANGUAGE "French"
!insertmacro MUI_LANGUAGE "Spanish"
!insertmacro MUI_LANGUAGE "PortugueseBR"

Function .onInit
  StrCpy $IsUpdate "0"
  StrCpy $RelaunchMode "dashboard"
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/UPDATE" $1
  IfErrors check_relaunch
    StrCpy $IsUpdate "1"
  check_relaunch:
  ClearErrors
  ${GetOptions} $0 "/RELAUNCH=" $1
  IfErrors parsed_args
    StrCmp $1 "widget" 0 check_dashboard
      StrCpy $RelaunchMode "widget"
      Goto parsed_args
    check_dashboard:
    StrCmp $1 "dashboard" 0 parsed_args
      StrCpy $RelaunchMode "dashboard"
  parsed_args:

  StrCmp $IsUpdate "1" 0 normal_init
    ReadRegStr $0 HKCU "${UNINSTALL_KEY}" "InstallerLanguage"
    StrCmp $0 "" +2
      StrCpy $LANGUAGE $0
    SetAutoClose true
    Goto init_done
  normal_init:
  IfSilent init_done
  !insertmacro MUI_LANGDLL_DISPLAY
  init_done:
FunctionEnd

Function SkipOnUpdate
  StrCmp $IsUpdate "1" 0 keep_page
    Abort
  keep_page:
FunctionEnd

Function .onInstSuccess
  StrCmp $IsUpdate "1" 0 success_done
  StrCmp $RelaunchMode "widget" 0 launch_dashboard
    Exec '"$INSTDIR\${APP_EXE}" --widget'
    Goto success_done
  launch_dashboard:
    Exec '"$INSTDIR\${APP_EXE}" --web-dashboard'
  success_done:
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
  StrCpy $2 $0 1 -1
  StrCmp $2 "\" 0 +2
    StrCpy $0 $0 -1
  StrCpy $2 $1 1 -1
  StrCmp $2 "\" 0 +2
    StrCpy $1 $1 -1
  StrCmp $0 $1 path_ok
    SetErrorLevel 1
    IfSilent +2
    MessageBox MB_OK|MB_ICONINFORMATION "$(KeepInstallPath)"
    Abort
  path_ok:
    SetErrorLevel 0
FunctionEnd

!macro CheckUnlocked FILE_PATH LOCKED_LABEL LABEL_ID
  IfFileExists "${FILE_PATH}" 0 _check_unlocked_next_${LABEL_ID}
    ClearErrors
    FileOpen $2 "${FILE_PATH}" a
    IfErrors ${LOCKED_LABEL}
    FileClose $2
  _check_unlocked_next_${LABEL_ID}:
!macroend

!macro RmRegisterFile SESSION_REG FILE_PATH LABEL_ID
  IfFileExists "${FILE_PATH}" 0 _rm_reg_next_${LABEL_ID}
    StrCpy $3 "${FILE_PATH}"
    System::Call '*(&t1024 r3) p .r3'
    StrCmp $3 0 _rm_reg_next_${LABEL_ID}
    System::Call '*(p r3) p .r4'
    StrCmp $4 0 _rm_free3_${LABEL_ID}
    System::Call 'rstrtmgr::RmRegisterResources(i ${SESSION_REG}, i 1, p r4, i 0, p 0, i 0, p 0) i .r2'
    System::Free $4
    _rm_free3_${LABEL_ID}:
    System::Free $3
  _rm_reg_next_${LABEL_ID}:
!macroend

!macro DefineStopRunning PREFIX
Function ${PREFIX}StopRunningInInstDir
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4

  ; Tier 1: Graceful IPC quit when the app binary is present
  IfFileExists "$INSTDIR\${APP_EXE}" 0 _tier2_start_${PREFIX}
    ExecWait '"$INSTDIR\${APP_EXE}" --quit'

  ; Tier 2: Pure NSIS write-lock poll (up to 5s in 200ms steps = 25 tries)
  _tier2_start_${PREFIX}:
  StrCpy $1 0
  _tier2_loop_${PREFIX}:
    !insertmacro CheckUnlocked "$INSTDIR\${APP_EXE}" _tier2_locked_${PREFIX} t2_app_${PREFIX}
    !insertmacro CheckUnlocked "$INSTDIR\${WEB_EXE}" _tier2_locked_${PREFIX} t2_web_${PREFIX}
    !insertmacro CheckUnlocked "$INSTDIR\${CLI_EXE}" _tier2_locked_${PREFIX} t2_cli_${PREFIX}
    !insertmacro CheckUnlocked "$INSTDIR\${LEGACY_TUI_EXE}" _tier2_locked_${PREFIX} t2_tui_${PREFIX}
    Goto _stop_done_${PREFIX}
  _tier2_locked_${PREFIX}:
    IntOp $1 $1 + 1
    IntCmp $1 25 _tier3_start_${PREFIX} 0 _tier3_start_${PREFIX}
    Sleep 200
    Goto _tier2_loop_${PREFIX}

  ; Tier 3: Windows Restart Manager (rstrtmgr.dll) — official OS file-unlock API,
  ; 64-bit & Unicode safe from 32-bit NSIS, zero hidden PowerShell, targets ONLY processes locking these exact files.
  _tier3_start_${PREFIX}:
  System::Call 'rstrtmgr::RmStartSession(*i .r0, i 0, t .r3) i .r2'
  StrCmp $2 0 0 _tier3_poll_${PREFIX}
    !insertmacro RmRegisterFile r0 "$INSTDIR\${APP_EXE}" rm_app_${PREFIX}
    !insertmacro RmRegisterFile r0 "$INSTDIR\${WEB_EXE}" rm_web_${PREFIX}
    !insertmacro RmRegisterFile r0 "$INSTDIR\${CLI_EXE}" rm_cli_${PREFIX}
    !insertmacro RmRegisterFile r0 "$INSTDIR\${LEGACY_TUI_EXE}" rm_tui_${PREFIX}
    ; 0x1 = RmForceShutdown (only after Tier 1 graceful IPC + Tier 2 5s wait)
    System::Call 'rstrtmgr::RmShutdown(i r0, i 1, p 0) i .r2'
    System::Call 'rstrtmgr::RmEndSession(i r0) i .r2'

  ; Tier 3 re-poll (up to 3s in 200ms steps = 15 tries)
  _tier3_poll_${PREFIX}:
  StrCpy $1 0
  _tier3_loop_${PREFIX}:
    !insertmacro CheckUnlocked "$INSTDIR\${APP_EXE}" _tier3_locked_${PREFIX} t3_app_${PREFIX}
    !insertmacro CheckUnlocked "$INSTDIR\${WEB_EXE}" _tier3_locked_${PREFIX} t3_web_${PREFIX}
    !insertmacro CheckUnlocked "$INSTDIR\${CLI_EXE}" _tier3_locked_${PREFIX} t3_cli_${PREFIX}
    !insertmacro CheckUnlocked "$INSTDIR\${LEGACY_TUI_EXE}" _tier3_locked_${PREFIX} t3_tui_${PREFIX}
    Goto _stop_done_${PREFIX}
  _tier3_locked_${PREFIX}:
    IntOp $1 $1 + 1
    IntCmp $1 15 _stop_done_${PREFIX} 0 _stop_done_${PREFIX}
    Sleep 200
    Goto _tier3_loop_${PREFIX}

  _stop_done_${PREFIX}:
  ClearErrors
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
FunctionEnd
!macroend

!insertmacro DefineStopRunning ""
!insertmacro DefineStopRunning "un."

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
  Call StopRunningInInstDir
  SetOutPath "$INSTDIR"
  File "${BIN_DIR}\${APP_EXE}"
  File "${BIN_DIR}\${WEB_EXE}"
  File "${BIN_DIR}\${CLI_EXE}"
  File "..\assets\icon.ico"
  File "..\LICENSE"
  File "..\NOTICE"
  File "..\THIRD-PARTY-NOTICES.txt"

  ; Remove retired legacy TUI binary and shortcut on upgrade from v1.x
  Delete "$INSTDIR\${LEGACY_TUI_EXE}"
  Delete "$SMPROGRAMS\${APP_NAME}\${APP_NAME} TUI.lnk"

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

Section "$(DesktopTitle)" SecDesktop
  CreateShortCut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "--web-dashboard" "$INSTDIR\icon.ico"
SectionEnd

Section /o "$(AutostartTitle)" SecAutostart
  WriteRegStr HKCU "${RUN_KEY}" "${APP_REG_ID}" "$\"$INSTDIR\${APP_EXE}$\" --tray"
SectionEnd

LangString DESC_SecCore ${LANG_SIMPCHINESE} "原生 Windows 桌面程序、悬浮窗与系统托盘。首次启动会检测本机账号，也可浏览演示用量。"
LangString DESC_SecDesktop ${LANG_SIMPCHINESE} "在桌面创建 QuotaMochi 快捷方式。"
LangString DESC_SecAutostart ${LANG_SIMPCHINESE} "登录 Windows 时以低内存托盘模式后台启动（--tray）。"
LangString CoreTitle ${LANG_SIMPCHINESE} "QuotaMochi 桌面版"
LangString DesktopTitle ${LANG_SIMPCHINESE} "创建桌面快捷方式"
LangString AutostartTitle ${LANG_SIMPCHINESE} "登录 Windows 后启动到托盘"
LangString StartClient ${LANG_SIMPCHINESE} "启动 QuotaMochi"
LangString UninstallConfirm ${LANG_SIMPCHINESE} "卸载将删除本应用的账号配置、额度缓存、外观设置和应用保存的凭据。服务商原有登录与用户文件保留。"
LangString CleanupFailed ${LANG_SIMPCHINESE} "未能完成卸载。请关闭 QuotaMochi，然后重试。"
LangString KeepInstallPath ${LANG_SIMPCHINESE} "检测到已安装的 QuotaMochi。请使用现有安装目录进行升级。"

LangString DESC_SecCore ${LANG_TRADCHINESE} "原生 Windows 桌面程式、系統匣與浮動視窗。"
LangString DESC_SecDesktop ${LANG_TRADCHINESE} "在桌面建立 QuotaMochi 捷徑。"
LangString DESC_SecAutostart ${LANG_TRADCHINESE} "登入 Windows 時啟動至系統匣。"
LangString CoreTitle ${LANG_TRADCHINESE} "QuotaMochi 桌面版"
LangString DesktopTitle ${LANG_TRADCHINESE} "建立桌面捷徑"
LangString AutostartTitle ${LANG_TRADCHINESE} "登入 Windows 後啟動至系統匣"
LangString StartClient ${LANG_TRADCHINESE} "啟動 QuotaMochi"
LangString UninstallConfirm ${LANG_TRADCHINESE} "解除安裝將刪除此應用程式的帳號設定、額度快取、外觀設定與儲存的憑證。保留服務商原有登入與使用者檔案。"
LangString CleanupFailed ${LANG_TRADCHINESE} "無法完成解除安裝。請關閉 QuotaMochi 後重試。"
LangString KeepInstallPath ${LANG_TRADCHINESE} "偵測到已安裝的 QuotaMochi。請使用現有安裝目錄升級。"

LangString DESC_SecCore ${LANG_ENGLISH} "Native Windows desktop app, system tray, and floating widget."
LangString DESC_SecDesktop ${LANG_ENGLISH} "Create a QuotaMochi desktop shortcut."
LangString DESC_SecAutostart ${LANG_ENGLISH} "Start minimized to the system tray when you sign in to Windows."
LangString CoreTitle ${LANG_ENGLISH} "QuotaMochi desktop app"
LangString DesktopTitle ${LANG_ENGLISH} "Create desktop shortcut"
LangString AutostartTitle ${LANG_ENGLISH} "Start in the tray at sign-in"
LangString StartClient ${LANG_ENGLISH} "Start QuotaMochi"
LangString UninstallConfirm ${LANG_ENGLISH} "Uninstall removes the app's accounts, quota cache, settings, and stored credentials. Existing provider logins and user files are kept."
LangString CleanupFailed ${LANG_ENGLISH} "Uninstall could not finish. Close QuotaMochi and try again."
LangString KeepInstallPath ${LANG_ENGLISH} "QuotaMochi is already installed. Select the existing installation directory to upgrade."

LangString DESC_SecCore ${LANG_JAPANESE} "ネイティブ Windows デスクトップアプリ、システムトレイ、フローティングウィジェット。"
LangString DESC_SecDesktop ${LANG_JAPANESE} "デスクトップに QuotaMochi のショートカットを作成します。"
LangString DESC_SecAutostart ${LANG_JAPANESE} "Windows サインイン時にシステムトレイへ最小化して起動します。"
LangString CoreTitle ${LANG_JAPANESE} "QuotaMochi デスクトップアプリ"
LangString DesktopTitle ${LANG_JAPANESE} "デスクトップショートカットを作成"
LangString AutostartTitle ${LANG_JAPANESE} "サインイン時にトレイで自動起動"
LangString StartClient ${LANG_JAPANESE} "QuotaMochi を起動"
LangString UninstallConfirm ${LANG_JAPANESE} "アンインストールすると、アプリのアカウント設定、クォータキャッシュ、外観設定、保存された資格情報が削除されます。各プロバイダーの既存ログインやユーザーファイルは保持されます。"
LangString CleanupFailed ${LANG_JAPANESE} "アンインストールを完了できませんでした。QuotaMochi を終了してから再試行してください。"
LangString KeepInstallPath ${LANG_JAPANESE} "QuotaMochi はすでにインストールされています。アップグレードするには既存のインストール先フォルダーを選択してください。"

LangString DESC_SecCore ${LANG_KOREAN} "네이티브 Windows 데스크톱 앱, 시스템 트레이 및 플로팅 위젯입니다."
LangString DESC_SecDesktop ${LANG_KOREAN} "바탕 화면에 QuotaMochi 바로 가기를 만듭니다."
LangString DESC_SecAutostart ${LANG_KOREAN} "Windows 로그인 시 시스템 트레이로 최소화하여 시작합니다."
LangString CoreTitle ${LANG_KOREAN} "QuotaMochi 데스크톱 앱"
LangString DesktopTitle ${LANG_KOREAN} "바탕 화면 바로 가기 만들기"
LangString AutostartTitle ${LANG_KOREAN} "로그인 시 트레이에서 자동 시작"
LangString StartClient ${LANG_KOREAN} "QuotaMochi 실행"
LangString UninstallConfirm ${LANG_KOREAN} "제거하면 앱의 계정 구성, 할당량 캐시, 설정 및 저장된 자격 증명이 삭제됩니다. 기존 공급자 로그인과 사용자 파일은 유지됩니다."
LangString CleanupFailed ${LANG_KOREAN} "제거를 완료하지 못했습니다. QuotaMochi를 닫은 뒤 다시 시도하세요."
LangString KeepInstallPath ${LANG_KOREAN} "QuotaMochi가 이미 설치되어 있습니다. 업그레이드하려면 기존 설치 폴더를 선택하세요."

LangString DESC_SecCore ${LANG_RUSSIAN} "Нативное приложение для Windows с системным треем и плавающим виджетом."
LangString DESC_SecDesktop ${LANG_RUSSIAN} "Создать ярлык QuotaMochi на рабочем столе."
LangString DESC_SecAutostart ${LANG_RUSSIAN} "Запускать свёрнутым в системный трей при входе в Windows."
LangString CoreTitle ${LANG_RUSSIAN} "Настольное приложение QuotaMochi"
LangString DesktopTitle ${LANG_RUSSIAN} "Создать ярлык на рабочем столе"
LangString AutostartTitle ${LANG_RUSSIAN} "Запускать в трее при входе в систему"
LangString StartClient ${LANG_RUSSIAN} "Запустить QuotaMochi"
LangString UninstallConfirm ${LANG_RUSSIAN} "Удаление сотрёт аккаунты приложения, кэш квот, настройки и сохранённые учётные данные. Существующие входы провайдеров и пользовательские файлы сохранятся."
LangString CleanupFailed ${LANG_RUSSIAN} "Не удалось завершить удаление. Закройте QuotaMochi, затем повторите попытку."
LangString KeepInstallPath ${LANG_RUSSIAN} "QuotaMochi уже установлен. Для обновления выберите существующую папку установки."

LangString DESC_SecCore ${LANG_GERMAN} "Native Windows-Desktop-App mit Systemtray und schwebendem Widget."
LangString DESC_SecDesktop ${LANG_GERMAN} "Eine Desktop-Verknüpfung für QuotaMochi erstellen."
LangString DESC_SecAutostart ${LANG_GERMAN} "Bei der Windows-Anmeldung minimiert im Systemtray starten."
LangString CoreTitle ${LANG_GERMAN} "QuotaMochi Desktop-App"
LangString DesktopTitle ${LANG_GERMAN} "Desktop-Verknüpfung erstellen"
LangString AutostartTitle ${LANG_GERMAN} "Beim Anmelden im Tray starten"
LangString StartClient ${LANG_GERMAN} "QuotaMochi starten"
LangString UninstallConfirm ${LANG_GERMAN} "Bei der Deinstallation werden Konten, Kontingent-Cache, Einstellungen und gespeicherte Zugangsdaten der App entfernt. Bestehende Anbieter-Anmeldungen und Benutzerdateien bleiben erhalten."
LangString CleanupFailed ${LANG_GERMAN} "Die Deinstallation konnte nicht abgeschlossen werden. Schließen Sie QuotaMochi und versuchen Sie es erneut."
LangString KeepInstallPath ${LANG_GERMAN} "QuotaMochi ist bereits installiert. Wählen Sie zum Aktualisieren das vorhandene Installationsverzeichnis aus."

LangString DESC_SecCore ${LANG_FRENCH} "Application de bureau Windows native, barre d'état système et widget flottant."
LangString DESC_SecDesktop ${LANG_FRENCH} "Créer un raccourci QuotaMochi sur le bureau."
LangString DESC_SecAutostart ${LANG_FRENCH} "Démarrer réduit dans la barre d'état système à l'ouverture de session Windows."
LangString CoreTitle ${LANG_FRENCH} "Application de bureau QuotaMochi"
LangString DesktopTitle ${LANG_FRENCH} "Créer un raccourci sur le bureau"
LangString AutostartTitle ${LANG_FRENCH} "Démarrer dans la barre d'état à la connexion"
LangString StartClient ${LANG_FRENCH} "Lancer QuotaMochi"
LangString UninstallConfirm ${LANG_FRENCH} "La désinstallation supprime les comptes, le cache de quotas, les paramètres et les identifiants enregistrés par l'application. Les connexions existantes des fournisseurs et vos fichiers sont conservés."
LangString CleanupFailed ${LANG_FRENCH} "Impossible de terminer la désinstallation. Fermez QuotaMochi, puis réessayez."
LangString KeepInstallPath ${LANG_FRENCH} "QuotaMochi est déjà installé. Sélectionnez le dossier d'installation existant pour mettre à niveau."

LangString DESC_SecCore ${LANG_SPANISH} "Aplicación de escritorio nativa para Windows, bandeja del sistema y widget flotante."
LangString DESC_SecDesktop ${LANG_SPANISH} "Crear un acceso directo de QuotaMochi en el escritorio."
LangString DESC_SecAutostart ${LANG_SPANISH} "Iniciar minimizado en la bandeja del sistema al iniciar sesión en Windows."
LangString CoreTitle ${LANG_SPANISH} "Aplicación de escritorio QuotaMochi"
LangString DesktopTitle ${LANG_SPANISH} "Crear acceso directo en el escritorio"
LangString AutostartTitle ${LANG_SPANISH} "Iniciar en la bandeja al iniciar sesión"
LangString StartClient ${LANG_SPANISH} "Iniciar QuotaMochi"
LangString UninstallConfirm ${LANG_SPANISH} "La desinstalación elimina las cuentas, la caché de cuotas, los ajustes y las credenciales guardadas por la aplicación. Se conservan los inicios de sesión de los proveedores y los archivos de usuario."
LangString CleanupFailed ${LANG_SPANISH} "No se pudo completar la desinstalación. Cierra QuotaMochi y vuelve a intentarlo."
LangString KeepInstallPath ${LANG_SPANISH} "QuotaMochi ya está instalado. Selecciona la carpeta de instalación existente para actualizar."

LangString DESC_SecCore ${LANG_PORTUGUESEBR} "Aplicativo nativo para Windows, bandeja do sistema e widget flutuante."
LangString DESC_SecDesktop ${LANG_PORTUGUESEBR} "Criar um atalho do QuotaMochi na área de trabalho."
LangString DESC_SecAutostart ${LANG_PORTUGUESEBR} "Iniciar minimizado na bandeja do sistema ao entrar no Windows."
LangString CoreTitle ${LANG_PORTUGUESEBR} "Aplicativo de desktop QuotaMochi"
LangString DesktopTitle ${LANG_PORTUGUESEBR} "Criar atalho na área de trabalho"
LangString AutostartTitle ${LANG_PORTUGUESEBR} "Iniciar na bandeja ao entrar no Windows"
LangString StartClient ${LANG_PORTUGUESEBR} "Iniciar QuotaMochi"
LangString UninstallConfirm ${LANG_PORTUGUESEBR} "A desinstalação remove as contas, o cache de cotas, as configurações e as credenciais salvas pelo aplicativo. Logins existentes dos provedores e arquivos do usuário são mantidos."
LangString CleanupFailed ${LANG_PORTUGUESEBR} "Não foi possível concluir a desinstalação. Feche o QuotaMochi e tente novamente."
LangString KeepInstallPath ${LANG_PORTUGUESEBR} "O QuotaMochi já está instalado. Selecione a pasta de instalação existente para atualizar."

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecCore} $(DESC_SecCore)
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} $(DESC_SecDesktop)
  !insertmacro MUI_DESCRIPTION_TEXT ${SecAutostart} $(DESC_SecAutostart)
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  Call un.StopRunningInInstDir

  ClearErrors
  ExecWait '"$INSTDIR\${CLI_EXE}" --uninstall-cleanup' $0
  IfErrors cleanup_failed
  StrCmp $0 0 0 cleanup_failed

  SetOutPath "$TEMP"
  ClearErrors
  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\${WEB_EXE}"
  Delete "$INSTDIR\${LEGACY_TUI_EXE}"
  Delete "$INSTDIR\icon.ico"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\NOTICE"
  Delete "$INSTDIR\THIRD-PARTY-NOTICES.txt"
  IfErrors cleanup_failed
  Delete "$INSTDIR\${CLI_EXE}"
  IfErrors cleanup_failed

  !insertmacro DeleteShortcuts "${APP_NAME}" "${APP_NAME} TUI"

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
