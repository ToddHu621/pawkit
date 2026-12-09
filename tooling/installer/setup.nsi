; -*- coding: utf-8 -*-
Unicode true
!include "MUI2.nsh"
!include "nsDialogs.nsh"
!include "x64.nsh"
!include "WinVer.nsh"
!include "FileFunc.nsh"

!ifndef APP_ID
  !define APP_ID "Peeko"
!endif
!ifndef APP_NAME
  !define APP_NAME "小兜"
!endif
!define APP_NAME_EN "Pawkit"
!define APP_DISPLAY_NAME "${APP_NAME} · ${APP_NAME_EN}"
!define APP_EXE "pawkit.exe"
; Retain the old installation ID and executable slot for in-place upgrades.
!define LEGACY_EXE "peeko.exe"
!define LEGACY_NAME "皮可"
!define PREV_NAME "爪兜"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_ID}"
Name "${APP_DISPLAY_NAME}"
OutFile "${OUTPUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\${APP_NAME_EN}"
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"
RequestExecutionLevel user
ManifestDPIAware true
SetCompressor /SOLID lzma
VIProductVersion "${APP_VERSION}.0"
VIAddVersionKey /LANG=2052 "ProductName" "${APP_DISPLAY_NAME}"
VIAddVersionKey /LANG=2052 "FileDescription" "${APP_DISPLAY_NAME} 安装程序"
VIAddVersionKey /LANG=2052 "FileVersion" "${APP_VERSION}"
VIAddVersionKey /LANG=2052 "LegalCopyright" "Pawkit Contributors"
!define MUI_ICON "${PROJECT_DIR}\resources\pawkit.ico"
!define MUI_UNICON "${PROJECT_DIR}\resources\pawkit.ico"
!define MUI_ABORTWARNING
Var BrandIcon
Var PathInput
Var DesktopCheckbox
Var AutoStartCheckbox
Var DesktopChoice
Var AutoStartChoice
Var PreviousInstallDir
Var AppExe
Page custom InstallPage InstallPageLeave
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_TITLE "${APP_DISPLAY_NAME} 已安装"
!define MUI_FINISHPAGE_TEXT "你的桌面陪伴小窝已经准备好啦（内置默认伙伴：进宝）。有事轻探头，无事静相伴。"
!define MUI_FINISHPAGE_RUN "$INSTDIR\$AppExe"
!define MUI_FINISHPAGE_RUN_TEXT "打开${APP_DISPLAY_NAME}"
!insertmacro MUI_PAGE_FINISH
!define MUI_UNCONFIRMPAGE_TEXT_TOP "将卸载${APP_DISPLAY_NAME}。陪伴天数、待办、饮水与设置记录会保留，重新安装后仍可继续使用。"
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"
BrandingText "${APP_DISPLAY_NAME}"
SetFont "Microsoft YaHei UI" 9

!macro GracefulClose Prefix
Function ${Prefix}RequestGracefulClose
  System::Call 'kernel32::OpenMutexW(i 0x100000, i 0, w "Local\${APP_ID}.SingleInstance") p .r0'
  ${If} $0 == 0
    Return
  ${EndIf}
  System::Call 'kernel32::CloseHandle(p r0)'
  FindWindow $1 "PawkitTray" ""
  ${If} $1 == 0
    FindWindow $1 "PeekoTray" ""
  ${EndIf}
  ${If} $1 == 0
    Return
  ${EndIf}
  System::Call 'user32::PostMessageW(p r1, i 0x8006, p 0, p 0)'
  StrCpy $2 0
  ${DoWhile} $2 < 30
    Sleep 100
    System::Call 'kernel32::OpenMutexW(i 0x100000, i 0, w "Local\${APP_ID}.SingleInstance") p .r0'
    ${If} $0 == 0
      ${ExitDo}
    ${EndIf}
    System::Call 'kernel32::CloseHandle(p r0)'
    IntOp $2 $2 + 1
  ${Loop}
FunctionEnd
!macroend
!insertmacro GracefulClose ""
!insertmacro GracefulClose "un."

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "${APP_DISPLAY_NAME} 需要 64 位 Windows 10 或 Windows 11。"
    Abort
  ${EndIf}
  ${IfNot} ${AtLeastWin10}
    MessageBox MB_OK|MB_ICONSTOP "${APP_DISPLAY_NAME} 需要 Windows 10 或更高版本。"
    Abort
  ${EndIf}
  SetShellVarContext current
  SetRegView 64
  Call RequestGracefulClose
  StrCpy $DesktopChoice 1
  StrCpy $AutoStartChoice 0
  ReadRegStr $PreviousInstallDir HKCU "${UNINSTALL_KEY}" "InstallLocation"
  ${If} $PreviousInstallDir != ""
  ${AndIfNot} ${FileExists} "$DESKTOP\${APP_NAME}.lnk"
  ${AndIfNot} ${FileExists} "$DESKTOP\${PREV_NAME}.lnk"
  ${AndIfNot} ${FileExists} "$DESKTOP\${LEGACY_NAME}.lnk"
    StrCpy $DesktopChoice 0
  ${EndIf}
  ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APP_ID}"
  ${If} $0 != ""
    StrCpy $AutoStartChoice 1
  ${EndIf}
  ${GetParameters} $0
  ${GetOptions} $0 "/DESKTOP=" $1
  ${If} $1 == "0"
  ${OrIf} $1 == "1"
    StrCpy $DesktopChoice $1
  ${EndIf}
  ${GetOptions} $0 "/AUTOSTART=" $1
  ${If} $1 == "0"
  ${OrIf} $1 == "1"
    StrCpy $AutoStartChoice $1
  ${EndIf}
FunctionEnd

Function InstallPage
  !insertmacro MUI_HEADER_TEXT "欢迎使用${APP_DISPLAY_NAME}" "真宠桌面陪伴与轻提醒客户端"
  nsDialogs::Create 1018
  Pop $0
  InitPluginsDir
  File /oname=$PLUGINSDIR\brand.ico "${PROJECT_DIR}\resources\pawkit.ico"
  ${NSD_CreateIcon} 0 6u 44u 44u ""
  Pop $0
  System::Call 'user32::LoadImageW(p 0, w "$PLUGINSDIR\brand.ico", i 1, i 64, i 64, i 0x10) p .r1'
  StrCpy $BrandIcon $1
  SendMessage $0 0x170 $1 0
  ${NSD_CreateLabel} 58u 4u 240u 22u "${APP_DISPLAY_NAME}"
  Pop $0
  CreateFont $1 "Microsoft YaHei UI" 18 700
  SendMessage $0 ${WM_SETFONT} $1 0
  ${NSD_CreateLabel} 58u 27u 240u 12u "v${APP_VERSION} · 升级保留陪伴记录"
  Pop $0
  ${NSD_CreateLabel} 58u 40u 240u 16u "把家里的毛孩子带到工位陪班，有事轻探头、无事静相伴。"
  Pop $0
  ${NSD_CreateLabel} 0 58u 300u 16u "无点击顺毛陪伴 · 饮水番茄专注 · 养宠管家 · 验证码与文件暂存"
  Pop $0
  ${NSD_CreateLabel} 0 80u 300u 12u "安装位置"
  Pop $0
  ${NSD_CreateDirRequest} 0 96u 245u 16u "$INSTDIR"
  Pop $PathInput
  ${NSD_CreateBrowseButton} 250u 96u 50u 16u "浏览…"
  Pop $0
  ${NSD_OnClick} $0 BrowseDirectory
  ${NSD_CreateCheckbox} 0 122u 150u 14u "创建桌面快捷方式"
  Pop $DesktopCheckbox
  ${NSD_SetState} $DesktopCheckbox $DesktopChoice
  ${NSD_CreateCheckbox} 165u 122u 135u 14u "开机自启"
  Pop $AutoStartCheckbox
  ${NSD_SetState} $AutoStartCheckbox $AutoStartChoice
  GetDlgItem $0 $HWNDPARENT 1
  SendMessage $0 ${WM_SETTEXT} 0 "STR:一键安装"
  nsDialogs::Show
FunctionEnd

Function CheckFolderPath
  ${GetRoot} "$INSTDIR" $0
  ${If} $0 != ""
    StrLen $1 $0
    StrCpy $2 "$INSTDIR" "" $1
    StrCpy $1 $2 1
    ${If} $1 == "\"
    ${AndIf} $2 != "\"
      System::Call 'kernel32::GetFullPathNameW(w "$INSTDIR", i ${NSIS_MAX_STRLEN}, w .r2, p 0) i .r0'
      ${If} $0 == 0
      ${OrIf} $0 >= ${NSIS_MAX_STRLEN}
        Goto invalid_path
      ${EndIf}
      System::Call 'shlwapi::PathIsRootW(w "$2") i .r0'
      ${If} $0 == 0
        StrCpy $INSTDIR $2
        StrCpy $0 1
        Return
      ${EndIf}
    ${EndIf}
  ${EndIf}
  invalid_path:
  StrCpy $0 0
FunctionEnd

Function EnsureOwnFolder
  Call CheckFolderPath
  ${If} $0 == 0
    Return
  ${EndIf}
  StrCpy $0 $INSTDIR 1 -1
  ${If} $0 == "\"
    StrCpy $INSTDIR $INSTDIR -1
  ${EndIf}
  ${GetFileName} "$INSTDIR" $0
  ${If} $0 == "${APP_NAME_EN}"
  ${OrIf} $INSTDIR == $PreviousInstallDir
  ${OrIf} ${FileExists} "$INSTDIR\${APP_EXE}"
    Return
  ${EndIf}
  ClearErrors
  FindFirst $1 $2 "$INSTDIR\*.*"
  ${DoWhile} $2 != ""
    ${If} $2 != "."
    ${AndIf} $2 != ".."
      FindClose $1
      StrCpy $INSTDIR "$INSTDIR\${APP_NAME_EN}"
      Return
    ${EndIf}
    FindNext $1 $2
  ${Loop}
  FindClose $1
  ClearErrors
FunctionEnd

Function BrowseDirectory
  Pop $0
  ${NSD_GetText} $PathInput $0
  nsDialogs::SelectFolderDialog "选择${APP_NAME}安装文件夹" "$0"
  Pop $0
  ${If} $0 != "error"
    StrCpy $INSTDIR $0
    Call EnsureOwnFolder
    ${NSD_SetText} $PathInput "$INSTDIR"
  ${EndIf}
FunctionEnd

Function ValidateDirectory
  Call CheckFolderPath
  ${If} $0 == 0
    Goto invalid
  ${EndIf}
  ClearErrors
  CreateDirectory "$INSTDIR"
  IfErrors invalid
  GetFullPathName $INSTDIR "$INSTDIR"
  IfErrors invalid
  GetTempFileName $0 "$INSTDIR"
  IfErrors invalid
  Delete "$0"
  SetErrorLevel 0
  Return
  invalid:
    MessageBox MB_OK|MB_ICONEXCLAMATION "请选择可写入的完整安装文件夹，例如 D:\Apps\Pawkit。不要选择磁盘根目录或需要管理员权限的文件夹。" /SD IDOK
    SetErrorLevel 1
    Abort
FunctionEnd

Function InstallPageLeave
  ${NSD_GetText} $PathInput $INSTDIR
  ${NSD_GetState} $DesktopCheckbox $DesktopChoice
  ${NSD_GetState} $AutoStartCheckbox $AutoStartChoice
  Call EnsureOwnFolder
  ${NSD_SetText} $PathInput "$INSTDIR"
  Call ValidateDirectory
FunctionEnd

Function .onGUIEnd
  System::Call 'user32::DestroyIcon(p $BrandIcon)'
FunctionEnd

!macro ClosedCheck Prefix
Function ${Prefix}CheckClosed
  retry:
  Call ${Prefix}RequestGracefulClose
  System::Call 'kernel32::OpenMutexW(i 0x100000, i 0, w "Local\${APP_ID}.SingleInstance") p .r0'
  ${If} $0 != 0
    System::Call 'kernel32::CloseHandle(p r0)'
    MessageBox MB_RETRYCANCEL|MB_ICONINFORMATION "请先从右下角系统托盘退出${APP_NAME}，然后点击重试。" /SD IDCANCEL IDRETRY retry
    SetErrorLevel 2
    Abort
  ${EndIf}
FunctionEnd
!macroend
!insertmacro ClosedCheck ""
!insertmacro ClosedCheck "un."

Section "安装"
  Call CheckClosed
  Call EnsureOwnFolder
  Call ValidateDirectory
  StrCpy $AppExe "${APP_EXE}"
  ${If} $PreviousInstallDir == $INSTDIR
  ${AndIfNot} ${FileExists} "$INSTDIR\${APP_EXE}"
  ${AndIf} ${FileExists} "$INSTDIR\${LEGACY_EXE}"
    StrCpy $AppExe "${LEGACY_EXE}"
  ${EndIf}
  SetOutPath "$INSTDIR"
  SetOverwrite on
  File /oname=$INSTDIR\$AppExe "${SOURCE_EXE}"
  !ifdef SOURCE_CTL_EXE
    File /oname=$INSTDIR\pawkit-ctl.exe "${SOURCE_CTL_EXE}"
  !endif
  File "${PROJECT_DIR}\LICENSE"
  File "${PROJECT_DIR}\THIRD_PARTY_NOTICES.md"

  SetOutPath "$INSTDIR\assets"
  Delete "$INSTDIR\assets\motion.jb6"
  Delete "$INSTDIR\assets\props.png"
  Delete "$INSTDIR\assets\props.webp"
  File "${PROJECT_DIR}\resources\pawkit.ico"
  File "${PROJECT_DIR}\resources\pawkit-logo.png"
  File "${PROJECT_DIR}\resources\landmarks.json"
  File "${PROJECT_DIR}\resources\water_bowl.png"
  !if /FileExists "${ASSETS_SRC_DIR}\props.webp"
    File "${ASSETS_SRC_DIR}\props.webp"
  !else
    File "${ASSETS_SRC_DIR}\props.png"
  !endif
  SetOutPath "$INSTDIR\assets\keys"
  Delete "$INSTDIR\assets\keys\*.png"
  Delete "$INSTDIR\assets\keys\*.webp"
  File "${ASSETS_SRC_DIR}\keys\*"
  SetOutPath "$INSTDIR\assets\actions"
  File "${PROJECT_DIR}\resources\actions\*.gif"
  ; Clean up legacy bundled fonts on upgrade; Pawkit uses pure Windows native system fonts.
  Delete "$INSTDIR\assets\fonts\*.ttf"
  RMDir "$INSTDIR\assets\fonts"

  SetOutPath "$INSTDIR\petpacks"
  RMDir /r "$INSTDIR\petpacks\orange-tabby-real-walk.petpack"
  File /r "${PETPACKS_SRC_DIR}\*"

  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  ${If} $PreviousInstallDir == $INSTDIR
    Delete "$DESKTOP\${LEGACY_NAME}.lnk"
    Delete "$SMPROGRAMS\${LEGACY_NAME}.lnk"
    Delete "$SMPROGRAMS\${LEGACY_NAME}设置.lnk"
    Delete "$DESKTOP\${PREV_NAME}.lnk"
    Delete "$SMPROGRAMS\${PREV_NAME}.lnk"
    Delete "$SMPROGRAMS\${PREV_NAME}设置.lnk"
  ${EndIf}
  ${If} $DesktopChoice == 1
    CreateShortcut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\$AppExe"
  ${Else}
    Delete "$DESKTOP\${APP_NAME}.lnk"
  ${EndIf}
  ${If} $AutoStartChoice == 1
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APP_ID}" '"$INSTDIR\$AppExe"'
  ${Else}
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APP_ID}"
  ${EndIf}
  CreateShortcut "$SMPROGRAMS\${APP_NAME}.lnk" "$INSTDIR\$AppExe"
  CreateShortcut "$SMPROGRAMS\${APP_NAME}设置.lnk" "$INSTDIR\$AppExe" "--settings"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${APP_DISPLAY_NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "${APP_NAME_EN}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\$AppExe,0"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" $0
  Delete "$INSTDIR\uninstall.ps1"
  Delete "$INSTDIR\petpacks.ps1"
SectionEnd

Function un.onInit
  SetShellVarContext current
  SetRegView 64
  Call un.RequestGracefulClose
FunctionEnd

Section "Uninstall"
  Call un.CheckClosed
  Delete "$INSTDIR\assets\fonts\*.ttf"
  RMDir "$INSTDIR\assets\fonts"
  RMDir /r "$INSTDIR\assets"
  RMDir /r "$INSTDIR\petpacks\orange-tabby-real-walk.petpack"
  RMDir /r "$INSTDIR\petpacks\siamese-seal-point.petpack"
  RMDir /r "$INSTDIR\petpacks\shiba-light-tan.petpack"
  RMDir "$INSTDIR\petpacks"
  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\${LEGACY_EXE}"
  Delete "$INSTDIR\peeko-previous.exe"
  Delete "$INSTDIR\pawkit-previous.exe"
  Delete "$INSTDIR\assets_path.txt"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\THIRD_PARTY_NOTICES.md"
  Delete "$INSTDIR\uninstall.ps1"
  Delete "$INSTDIR\Uninstall.exe"
  Delete "$DESKTOP\${APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}设置.lnk"
  Delete "$DESKTOP\${PREV_NAME}.lnk"
  Delete "$SMPROGRAMS\${PREV_NAME}.lnk"
  Delete "$SMPROGRAMS\${PREV_NAME}设置.lnk"
  Delete "$DESKTOP\${LEGACY_NAME}.lnk"
  Delete "$SMPROGRAMS\${LEGACY_NAME}.lnk"
  Delete "$SMPROGRAMS\${LEGACY_NAME}设置.lnk"
  ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APP_ID}"
  ${If} $0 == '"$INSTDIR\${APP_EXE}"'
  ${OrIf} $0 == '"$INSTDIR\${LEGACY_EXE}"'
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APP_ID}"
  ${EndIf}
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  RMDir "$INSTDIR"
SectionEnd
