; Conime 注音输入法 NSIS 安装/卸载脚本（原生 64 位 amd64-unicode）
; 编译时由 windows/package_nsis.ps1 通过 /D 传入以下变量：
;   VERSION       版本号（x.y.z）
;   IMPL_FILE     当前实现 DLL 的版本化文件名（conime_tsf_impl_<hash>.dll）
;   SOURCE_DIR    windows\build\bin 的绝对路径
;   OUTFILE       输出安装包路径
;   LICENSE_FILE  License.rtf 绝对路径

!ifndef VERSION
  !define VERSION "1.2.5"
!endif
!ifndef IMPL_FILE
  !error "IMPL_FILE must be defined (conime_tsf_impl_<hash>.dll)"
!endif
!ifndef SOURCE_DIR
  !error "SOURCE_DIR must be defined"
!endif
!ifndef OUTFILE
  !define OUTFILE "${__FILEDIR__}\build\dist\Conime-${VERSION}-x64-setup.exe"
!endif
!ifndef LICENSE_FILE
  !define LICENSE_FILE "${__FILEDIR__}\installer\License.rtf"
!endif

Target amd64-unicode
Unicode True

Name "Conime 注音输入法"
Caption "Conime 注音输入法 ${VERSION} 安装程序"
OutFile "${OUTFILE}"
InstallDir "$PROGRAMFILES64\Conime"
InstallDirRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Conime" "InstallLocation"
RequestExecutionLevel admin
; 安装包内的文件按原始字节直接打包，不进行压缩。
SetCompress off
BrandingText "Conime ${VERSION}"
ShowInstDetails show
ShowUninstDetails show
CRCCheck on
XPStyle on

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"

!define MUI_ABORTWARNING
!define MUI_ICON "${NSISDIR}\Contrib\Graphics\Icons\modern-install.ico"
!define MUI_UNICON "${NSISDIR}\Contrib\Graphics\Icons\modern-uninstall.ico"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "${LICENSE_FILE}"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_UNPAGE_FINISH

!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "English"

Var PurgeConfig

; 将可能被进程占用的旧文件在 NTFS 上改名让位；改名后的旧文件立即删除，
; 若仍被映射则由 /REBOOTOK 在下次重启后清理，从而避免强制重启。
Function RenameForReplace
  Exch $R0
  Push $R1
  Push $R2
  IfFileExists "$R0" 0 done
    StrCpy $R2 1
  find_name:
    StrCpy $R1 "$R0.old-$R2"
    IfFileExists "$R1" 0 try_rename
    IntOp $R2 $R2 + 1
    Goto find_name
  try_rename:
    ClearErrors
    Rename "$R0" "$R1"
    IfErrors done
    Delete /REBOOTOK "$R1"
  done:
    Pop $R2
    Pop $R1
    Pop $R0
FunctionEnd

; 先释放到 .new，再原子改名为目标文件；目标仍被占用时用 /REBOOTOK 安排在下次
; 重启后替换，避免强制重启。
!macro InstallPayload SOURCE TARGET
  File "/oname=${TARGET}.new" "${SOURCE}"
  Delete "${TARGET}"
  ClearErrors
  Rename "${TARGET}.new" "${TARGET}"
  ${If} ${Errors}
    Rename /REBOOTOK "${TARGET}.new" "${TARGET}"
  ${EndIf}
!macroend

Function .onInit
  SetRegView 64
  SetShellVarContext all
FunctionEnd

Function un.onInit
  SetRegView 64
  SetShellVarContext all
FunctionEnd

; ---------------------------------------------------------------- 安装

Section "Conime 注音输入法（必需）" SecMain
  SectionIn RO
  SetRegView 64
  SetShellVarContext all
  SetOutPath "$INSTDIR"
  SetOverwrite on

  ; 1. 终止正在运行的托盘进程，避免占用托盘 EXE 与语音运行库。
  nsExec::ExecToLog '"$SYSDIR\taskkill.exe" /f /im conime_tray.exe'
  Pop $0
  Sleep 200

  ; 2. 旧壳/被映射的数据与程序文件先改名让位；改名成功后不再锁定原路径，
  ;    新文件可直接就位；若改名失败，则后续 File /REBOOTOK 安排重启后替换。
  Push "$INSTDIR\conime_tsf.dll"
  Call RenameForReplace
  Push "$INSTDIR\${IMPL_FILE}"
  Call RenameForReplace
  Push "$INSTDIR\conime_core.bin"
  Call RenameForReplace
  Push "$INSTDIR\conime_settings.exe"
  Call RenameForReplace
  Push "$INSTDIR\conime_tray.exe"
  Call RenameForReplace
  Push "$INSTDIR\sherpa-onnx-c-api.dll"
  Call RenameForReplace
  Push "$INSTDIR\sherpa-onnx-cxx-api.dll"
  Call RenameForReplace
  Push "$INSTDIR\onnxruntime.dll"
  Call RenameForReplace
  Push "$INSTDIR\onnxruntime_providers_shared.dll"
  Call RenameForReplace

  ; 3. 安装主体文件。Shell DLL 已被改名的旧副本仍可被已启动宿主继续使用，
  ;    新启动的宿主会加载这里的新 conime_tsf.dll。
  !insertmacro InstallPayload "${SOURCE_DIR}\conime_tsf.dll" "$INSTDIR\conime_tsf.dll"
  !insertmacro InstallPayload "${SOURCE_DIR}\conime_tsf_impl.dll" "$INSTDIR\${IMPL_FILE}"
  !insertmacro InstallPayload "${SOURCE_DIR}\conime_core.bin" "$INSTDIR\conime_core.bin"
  !insertmacro InstallPayload "${SOURCE_DIR}\symbols.txt" "$INSTDIR\symbols.txt"
  !insertmacro InstallPayload "${SOURCE_DIR}\conime_settings.exe" "$INSTDIR\conime_settings.exe"
  !insertmacro InstallPayload "${SOURCE_DIR}\conime_tray.exe" "$INSTDIR\conime_tray.exe"

  ; 4. 离线语音运行库与模型。
  !insertmacro InstallPayload "${SOURCE_DIR}\sherpa-onnx-c-api.dll" "$INSTDIR\sherpa-onnx-c-api.dll"
  !insertmacro InstallPayload "${SOURCE_DIR}\onnxruntime.dll" "$INSTDIR\onnxruntime.dll"
  !insertmacro InstallPayload "${SOURCE_DIR}\onnxruntime_providers_shared.dll" "$INSTDIR\onnxruntime_providers_shared.dll"
  !insertmacro InstallPayload "${SOURCE_DIR}\sherpa-onnx-cxx-api.dll" "$INSTDIR\sherpa-onnx-cxx-api.dll"

  SetOutPath "$INSTDIR\sherpa"
  !insertmacro InstallPayload "${SOURCE_DIR}\sherpa\encoder.int8.onnx" "$INSTDIR\sherpa\encoder.int8.onnx"
  !insertmacro InstallPayload "${SOURCE_DIR}\sherpa\decoder.int8.onnx" "$INSTDIR\sherpa\decoder.int8.onnx"
  !insertmacro InstallPayload "${SOURCE_DIR}\sherpa\joiner.int8.onnx" "$INSTDIR\sherpa\joiner.int8.onnx"
  !insertmacro InstallPayload "${SOURCE_DIR}\sherpa\tokens.txt" "$INSTDIR\sherpa\tokens.txt"
  !insertmacro InstallPayload "${SOURCE_DIR}\sherpa\silero_vad.onnx" "$INSTDIR\sherpa\silero_vad.onnx"

  SetOutPath "$INSTDIR\sherpa\sensevoice"
  !insertmacro InstallPayload "${SOURCE_DIR}\sherpa\sensevoice\model.int8.onnx" "$INSTDIR\sherpa\sensevoice\model.int8.onnx"
  !insertmacro InstallPayload "${SOURCE_DIR}\sherpa\sensevoice\tokens.txt" "$INSTDIR\sherpa\sensevoice\tokens.txt"
  SetOutPath "$INSTDIR"

  ; 5. 清理旧版本化实现 DLL（保留本次安装的 IMPL_FILE）。
  FindFirst $0 $1 "$INSTDIR\conime_tsf_impl_*.dll"
  ${Do}
    ${If} $1 == ""
      ${Break}
    ${EndIf}
    ${If} $1 != "${IMPL_FILE}"
      Delete /REBOOTOK "$INSTDIR\$1"
    ${EndIf}
    FindNext $0 $1
  ${Loop}
  FindClose $0

  ; 6. 更新实现 DLL 指针。壳运行时只读取该指针，旧进程无需立即重启。
  WriteRegStr HKLM "Software\Conime\IME" "ImplementationDll" "${IMPL_FILE}"
  WriteRegStr HKLM "Software\Conime\Installer" "InstallDir" "$INSTDIR"

  ; 7. 为 AppContainer/受限宿主补齐安装目录与当前用户配置目录只读执行权限。
  nsExec::ExecToLog '"$SYSDIR\icacls.exe" "$INSTDIR" /grant "*S-1-15-2-1:(OI)(CI)RX" /grant "*S-1-15-2-2:(OI)(CI)RX" /T /C /Q'
  Pop $0
  SetShellVarContext current
  CreateDirectory "$APPDATA\Conime\config"
  nsExec::ExecToLog '"$SYSDIR\icacls.exe" "$APPDATA\Conime\config" /grant "*S-1-15-2-1:(OI)(CI)RX" /grant "*S-1-15-2-2:(OI)(CI)RX" /T /C /Q'
  Pop $0
  SetShellVarContext all

  ; 8. 以提权方式注册机器级 TSF，再以当前用户身份加入其输入法列表。
  nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /s "$INSTDIR\conime_tsf.dll"'
  Pop $0
  ${If} $0 != 0
    MessageBox MB_ICONSTOP|MB_OK "注册 Conime TSF 输入法失败（regsvr32 退出码 $0）。" /SD IDOK
    Abort "TSF 注册失败"
  ${EndIf}
  nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /n /i:user /s "$INSTDIR\conime_tsf.dll"'
  Pop $0

  ; 9. 开始菜单快捷方式（所有用户）与当前用户登录自启动。
  CreateDirectory "$SMPROGRAMS"
  CreateShortCut "$SMPROGRAMS\Conime 设置.lnk" "$INSTDIR\conime_settings.exe" "" "$INSTDIR\conime_settings.exe" 0 SW_SHOWNORMAL "" "Conime 注音输入法设置"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "ConimeTray" '"$INSTDIR\conime_tray.exe" --autostart'

  ; 10. 卸载程序与“应用和功能”条目。
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Conime" "DisplayName" "Conime 注音输入法"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Conime" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Conime" "Publisher" "Conime"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Conime" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Conime" "DisplayIcon" "$INSTDIR\conime_settings.exe"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Conime" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Conime" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Conime" "NoModify" 1
  WriteRegDWORD HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Conime" "NoRepair" 1
SectionEnd

; 默认不勾选：升级/覆盖安装时保留现有用户配置与学习数据。
Section /o "清除已有用户配置与学习数据" SecPurge
  SetShellVarContext current
  RMDir /r "$APPDATA\Conime"
  DeleteRegKey HKCU "Software\Conime"
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecMain} "安装 Conime 注音输入法、设置程序、托盘程序及本地离线语音模型。"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecPurge} "默认不勾选，保留 %APPDATA%\Conime 与 HKCU\Software\Conime 中的配置和学习记录。仅在明确需要重置用户数据时勾选。"
!insertmacro MUI_FUNCTION_DESCRIPTION_END

; ---------------------------------------------------------------- 卸载

Section "Uninstall"
  SetRegView 64
  SetShellVarContext all
  SetOutPath "$TEMP"

  ; 1. 终止托盘并反注册当前用户与机器级 TSF。
  nsExec::ExecToLog '"$SYSDIR\taskkill.exe" /f /im conime_tray.exe'
  Pop $0
  Sleep 200
  nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /u /n /i:user /s "$INSTDIR\conime_tsf.dll"'
  Pop $0
  nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /s /u "$INSTDIR\conime_tsf.dll"'
  Pop $0

  ; 2. 清理注册表项。
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "ConimeTray"
  DeleteRegValue HKLM "Software\Conime\IME" "ImplementationDll"
  DeleteRegKey /ifempty HKLM "Software\Conime\IME"
  DeleteRegValue HKLM "Software\Conime\Installer" "InstallDir"
  DeleteRegKey /ifempty HKLM "Software\Conime\Installer"
  DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Conime"

  ; 3. 开始菜单快捷方式。
  Delete "$SMPROGRAMS\Conime 设置.lnk"

  ; 4. 卸载文件；被占用的文件由 /REBOOTOK 在下次重启后清理，不强制重启。
  Delete /REBOOTOK "$INSTDIR\conime_tsf.dll"
  Delete /REBOOTOK "$INSTDIR\conime_core.bin"
  Delete /REBOOTOK "$INSTDIR\symbols.txt"
  Delete /REBOOTOK "$INSTDIR\conime_settings.exe"
  Delete /REBOOTOK "$INSTDIR\conime_tray.exe"
  Delete /REBOOTOK "$INSTDIR\sherpa-onnx-c-api.dll"
  Delete /REBOOTOK "$INSTDIR\onnxruntime.dll"
  Delete /REBOOTOK "$INSTDIR\onnxruntime_providers_shared.dll"
  Delete /REBOOTOK "$INSTDIR\sherpa-onnx-cxx-api.dll"

  Delete /REBOOTOK "$INSTDIR\sherpa\sensevoice\model.int8.onnx"
  Delete /REBOOTOK "$INSTDIR\sherpa\sensevoice\tokens.txt"
  Delete /REBOOTOK "$INSTDIR\sherpa\encoder.int8.onnx"
  Delete /REBOOTOK "$INSTDIR\sherpa\decoder.int8.onnx"
  Delete /REBOOTOK "$INSTDIR\sherpa\joiner.int8.onnx"
  Delete /REBOOTOK "$INSTDIR\sherpa\tokens.txt"
  Delete /REBOOTOK "$INSTDIR\sherpa\silero_vad.onnx"

  FindFirst $0 $1 "$INSTDIR\conime_tsf_impl_*.dll"
  ${Do}
    ${If} $1 == ""
      ${Break}
    ${EndIf}
    Delete /REBOOTOK "$INSTDIR\$1"
    FindNext $0 $1
  ${Loop}
  FindClose $0

  Delete /REBOOTOK "$INSTDIR\*.old-*"
  Delete /REBOOTOK "$INSTDIR\*.new"
  RMDir /REBOOTOK "$INSTDIR\sherpa\sensevoice"
  RMDir /REBOOTOK "$INSTDIR\sherpa"
  Delete "$INSTDIR\uninstall.exe"
  RMDir /REBOOTOK "$INSTDIR"

  ; 5. 默认保留用户配置与学习数据；仅交互确认或 /PURGEDATA 时清除。
  SetShellVarContext current
  StrCpy $PurgeConfig "0"
  ${If} ${Silent}
    ${GetParameters} $R0
    ClearErrors
    ${GetOptions} $R0 "/PURGEDATA" $R1
    ${IfNot} ${Errors}
      StrCpy $PurgeConfig "1"
    ${EndIf}
  ${Else}
    MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "是否同时删除 Conime 的用户配置与学习数据？$\n$\n选择“否”（推荐）将保留 %APPDATA%\Conime 与 HKCU\Software\Conime 中的设置和学习记录。" /SD IDNO IDNO keepConfig IDYES purgeConfig
    keepConfig:
      StrCpy $PurgeConfig "0"
      Goto purgeAsked
    purgeConfig:
      StrCpy $PurgeConfig "1"
    purgeAsked:
  ${EndIf}

  ${If} $PurgeConfig == "1"
    RMDir /r "$APPDATA\Conime"
    DeleteRegKey HKCU "Software\Conime"
  ${EndIf}
SectionEnd
