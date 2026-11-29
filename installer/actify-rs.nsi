; Actify-rs: per-user NSIS installer.
;
; Собирается вручную: см. docs/BUILD.md и scripts/build-installer.ps1.
; Определяемые извне переменные:
;   VERSION       — semver без префикса v (например, 0.2.0 или 0.2.0-beta.1)
;   VERSION_QUAD  — четыре числа для ресурса версии (0.2.0.0)
;   SOURCE_DIR    — каталог с actify-rs.exe и actify-updater.exe
;   PROJECT_ROOT  — корень репозитория (LICENSE, README.md, assets)
;   OUT_FILE      — полный путь к Setup.exe

Unicode true
SetCompressor /SOLID lzma
SetCompressorDictSize 32
RequestExecutionLevel user
XPStyle on

!include "MUI2.nsh"
!include "nsDialogs.nsh"
!include "LogicLib.nsh"

!ifndef VERSION
  !define VERSION "0.1.0"
!endif
!ifndef VERSION_QUAD
  !define VERSION_QUAD "0.1.0.0"
!endif
!ifndef SOURCE_DIR
  !define SOURCE_DIR "..\target\release"
!endif
!ifndef PROJECT_ROOT
  !define PROJECT_ROOT ".."
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..\dist\Actify-rs-${VERSION}-x64-Setup.exe"
!endif

!define APP_NAME "Actify-rs"
!define APP_EXE "actify-rs.exe"
!define UPDATER_EXE "actify-updater.exe"
!define PUBLISHER "peshk0v"
!define APP_KEY "Software\Actify-rs"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Actify-rs"
!define RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"

Name "${APP_NAME} ${VERSION}"
BrandingText "${APP_NAME} ${VERSION}"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\Actify-rs"
InstallDirRegKey HKCU "${APP_KEY}" "InstallDir"

VIProductVersion "${VERSION_QUAD}"
VIAddVersionKey "ProductName" "${APP_NAME}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "${PUBLISHER}"
VIAddVersionKey "FileDescription" "Actify-rs installer"
VIAddVersionKey "FileVersion" "${VERSION_QUAD}"
VIAddVersionKey "LegalCopyright" "MIT License; original Actify by goshkow"

!define MUI_ABORTWARNING
!define MUI_ICON "${PROJECT_ROOT}\assets\actify.ico"
!define MUI_UNICON "${PROJECT_ROOT}\assets\actify.ico"
!define MUI_WELCOMEPAGE_TITLE "${APP_NAME} ${VERSION}"
!define MUI_WELCOMEPAGE_TEXT "$(ActifyWelcomeText)"
!define MUI_FINISHPAGE_NOAUTOCLOSE

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "${PROJECT_ROOT}\LICENSE"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
Page custom FinishPageCreate FinishPageLeave
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Russian"

LangString ActifyWelcomeText ${LANG_ENGLISH} "Actify-rs is a native Rust rework of Actify by goshkow. Setup installs the app for the current user only and does not require administrator rights."
LangString ActifyWelcomeText ${LANG_RUSSIAN} "Actify-rs — нативная переработка Actify на Rust (оригинал: goshkow). Установка выполняется только для текущего пользователя и не требует прав администратора."

LangString ActifyFinishTitle ${LANG_ENGLISH} "Installation complete"
LangString ActifyFinishTitle ${LANG_RUSSIAN} "Установка завершена"
LangString ActifyFinishSubtitle ${LANG_ENGLISH} "Choose what to do next"
LangString ActifyFinishSubtitle ${LANG_RUSSIAN} "Выберите дополнительные действия"
LangString ActifyFinishText ${LANG_ENGLISH} "Actify-rs is installed. Select the actions to perform now:"
LangString ActifyFinishText ${LANG_RUSSIAN} "Actify-rs установлен. Отметьте действия, которые нужно выполнить:"
LangString ActifyFinishRun ${LANG_ENGLISH} "Launch Actify-rs now"
LangString ActifyFinishRun ${LANG_RUSSIAN} "Запустить Actify-rs сейчас"
LangString ActifyFinishStartup ${LANG_ENGLISH} "Launch Actify-rs when Windows starts (in the tray)"
LangString ActifyFinishStartup ${LANG_RUSSIAN} "Запускать Actify-rs при входе в Windows (в трее)"
LangString ActifyFinishDesktop ${LANG_ENGLISH} "Create a desktop shortcut"
LangString ActifyFinishDesktop ${LANG_RUSSIAN} "Создать ярлык на рабочем столе"
LangString ActifyFinishStartMenu ${LANG_ENGLISH} "Add a shortcut to the Start menu"
LangString ActifyFinishStartMenu ${LANG_RUSSIAN} "Добавить ярлык в меню «Пуск»"
LangString ActifyRemoveConfig ${LANG_ENGLISH} "Also remove Actify-rs settings and cache from your profile?$\r$\nSelect No to keep them for a future installation."
LangString ActifyRemoveConfig ${LANG_RUSSIAN} "Удалить также настройки и кэш Actify-rs из профиля?$\r$\nВыберите «Нет», чтобы сохранить их для будущей установки."
LangString ActifyUninstallRunning ${LANG_ENGLISH} "Please close Actify-rs before uninstalling."
LangString ActifyUninstallRunning ${LANG_RUSSIAN} "Закройте Actify-rs перед удалением."

Var FinishRunCheckbox
Var FinishStartupCheckbox
Var FinishDesktopCheckbox
Var FinishStartMenuCheckbox

Function .onInit
  ; Второй экземпляр установщика не нужен (ERROR_ALREADY_EXISTS = 183).
  System::Call 'kernel32::CreateMutex(p 0, i 0, t "ActifyRsSetup") p .r1 ?e'
  Pop $R0
  ${If} $R0 == 183
    MessageBox MB_ICONEXCLAMATION|MB_OK "${APP_NAME} setup is already running."
    Abort
  ${EndIf}
FunctionEnd

Section "Install"
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  File "${SOURCE_DIR}\${APP_EXE}"
  File "${SOURCE_DIR}\${UPDATER_EXE}"
  File "${PROJECT_ROOT}\LICENSE"
  File "${PROJECT_ROOT}\README.md"

  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKCU "${APP_KEY}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "${PUBLISHER}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE}"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
  WriteRegStr HKCU "${UNINST_KEY}" "URLInfoAbout" "https://github.com/peshk0v/Actify-rs"
SectionEnd

Function FinishPageCreate
  !insertmacro MUI_HEADER_TEXT "$(ActifyFinishTitle)" "$(ActifyFinishSubtitle)"
  nsDialogs::Create 1018
  Pop $0
  ${If} $0 == error
    Abort
  ${EndIf}

  ${NSD_CreateLabel} 0 0 100% 28u "$(ActifyFinishText)"
  Pop $0

  ${NSD_CreateCheckbox} 0 38u 100% 14u "$(ActifyFinishRun)"
  Pop $FinishRunCheckbox
  ${NSD_SetState} $FinishRunCheckbox ${BST_CHECKED}

  ${NSD_CreateCheckbox} 0 58u 100% 14u "$(ActifyFinishStartup)"
  Pop $FinishStartupCheckbox
  ${NSD_SetState} $FinishStartupCheckbox ${BST_CHECKED}

  ${NSD_CreateCheckbox} 0 78u 100% 14u "$(ActifyFinishDesktop)"
  Pop $FinishDesktopCheckbox
  ${NSD_SetState} $FinishDesktopCheckbox ${BST_CHECKED}

  ${NSD_CreateCheckbox} 0 98u 100% 14u "$(ActifyFinishStartMenu)"
  Pop $FinishStartMenuCheckbox
  ${NSD_SetState} $FinishStartMenuCheckbox ${BST_CHECKED}

  nsDialogs::Show
FunctionEnd

Function FinishPageLeave
  SetShellVarContext current

  ; Автозапуск пишет сам Actify-rs: так настройка попадает и в config.json,
  ; и в HKCU\...\Run со значением Actify-rs и флагом --hidden.
  ${NSD_GetState} $FinishStartupCheckbox $0
  ${If} $0 == ${BST_CHECKED}
    ExecWait '"$INSTDIR\${APP_EXE}" --enable-autostart' $1
  ${Else}
    ExecWait '"$INSTDIR\${APP_EXE}" --disable-autostart' $1
  ${EndIf}

  ${NSD_GetState} $FinishDesktopCheckbox $0
  ${If} $0 == ${BST_CHECKED}
    CreateShortCut "$DESKTOP\Actify-rs.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0
  ${Else}
    Delete "$DESKTOP\Actify-rs.lnk"
  ${EndIf}

  ${NSD_GetState} $FinishStartMenuCheckbox $0
  ${If} $0 == ${BST_CHECKED}
    CreateShortCut "$SMPROGRAMS\Actify-rs.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0
  ${Else}
    Delete "$SMPROGRAMS\Actify-rs.lnk"
  ${EndIf}

  ${NSD_GetState} $FinishRunCheckbox $0
  ${If} $0 == ${BST_CHECKED}
    ExecShell "open" "$INSTDIR\${APP_EXE}"
  ${EndIf}
FunctionEnd

Section "Uninstall"
  SetShellVarContext current

  Delete "$DESKTOP\Actify-rs.lnk"
  Delete "$SMPROGRAMS\Actify-rs.lnk"

  ; Своя запись и legacy-записи Electron: после удаления Windows не должен
  ; пытаться запускать несуществующий exe.
  DeleteRegValue HKCU "${RUN_KEY}" "Actify-rs"
  DeleteRegValue HKCU "${RUN_KEY}" "Actify"
  DeleteRegValue HKCU "${RUN_KEY}" "electron.app.Actify"
  DeleteRegValue HKCU "${RUN_KEY}" "electron.app.Electron"

  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "${APP_KEY}"

  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\${UPDATER_EXE}"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"

  ; Конфиг и кэш удаляются только после явного подтверждения.
  ; В тихом режиме (/S) диалог не показываем и настройки сохраняем.
  IfSilent done
  IfFileExists "$APPDATA\Actify-rs\*.*" 0 done
  MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "$(ActifyRemoveConfig)" IDNO done
  RMDir /r "$APPDATA\Actify-rs"
done:
SectionEnd

Function un.onInit
  ; Окно Actify-rs существует и когда приложение скрыто в трее: просим закрыть.
  FindWindow $0 "" "${APP_NAME}"
  ${If} $0 != 0
    MessageBox MB_ICONEXCLAMATION|MB_OK "$(ActifyUninstallRunning)"
  ${EndIf}
FunctionEnd
