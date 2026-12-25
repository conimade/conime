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

; 先释放到 .new，再改名为目标文件。NSIS 的 Rename 在 Windows 上不会覆盖已存在
; 文件，因此仅在无法直接改名时才删除旧目标；目标仍被占用时用 /REBOOTOK 安排
; 下次重启替换，避免把目标删掉却只剩 .new 的中间态。
!macro InstallPayload SOURCE TARGET
  File "/oname=${TARGET}.new" "${SOURCE}"
  ClearErrors
  Rename "${TARGET}.new" "${TARGET}"
  ${If} ${Errors}
    Delete "${TARGET}"
    ClearErrors
    Rename "${TARGET}.new" "${TARGET}"
    ${If} ${Errors}
      Rename /REBOOTOK "${TARGET}.new" "${TARGET}"
    ${EndIf}
  ${EndIf}
!macroend

; 提权用户在 UAC “输入其他管理员凭据”场景下与交互桌面会话用户不同，此时
; HKCU（用户级 TSF 注册与托盘 Run 项）会写到错误账户。仅在明确检测到不一致
; 时中止；PowerShell 不可用或检测失败则不阻塞安装。
Function CheckElevatedUserMatchesSession
  nsExec::ExecToStack `"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "$$me=$$env:USERDOMAIN+'\'+$$env:USERNAME; $$e=(Get-Process explorer -IncludeUserName -ErrorAction SilentlyContinue | Where-Object UserName | Select-Object -First 1).UserName; if ($$e -and $$me -ine $$e) { exit 1 } else { exit 0 }"`
  Pop $0
  Pop $1
  ${If} $0 == 1
    MessageBox MB_ICONSTOP|MB_OK "当前提权账户与登录用户不同，Conime 的用户级输入法注册与托盘自启动会写入错误的 HKCU 账户。请以登录用户身份运行安装程序，并在 UAC 提示时选择“继续”而不是输入其他管理员凭据。" /SD IDOK
    Abort "提权账户与登录用户不一致"
  ${EndIf}
FunctionEnd

; 非破坏性调整 HKCU\Software\Microsoft\CTF\SortOrder\Language：
; 保留全部已有语言项，仅把 zh-Hans-CN (00000804) 提到首位，确保下次登录时
; 新启动的进程（如记事本）默认继承 Conime 输入语言而非英文。
Function EnsureChineseFirstInSortOrder
  Push $R0
  Push $R1
  Push $R2
  Push $R3
  Push $R4
  Push $R5
  ReadRegStr $R0 HKCU "Software\Microsoft\CTF\SortOrder\Language" "00000000"
  ${If} $R0 == "00000804"
    Goto done
  ${EndIf}
  ${If} $R0 == ""
    WriteRegStr HKCU "Software\Microsoft\CTF\SortOrder\Language" "00000000" "00000804"
    Goto done
  ${EndIf}

  StrCpy $R1 0 ; 现有语言项数量
  StrCpy $R2 0 ; 扫描索引
  count_loop:
    IntFmt $R3 "%08X" $R2
    ReadRegStr $R4 HKCU "Software\Microsoft\CTF\SortOrder\Language" "$R3"
    ${If} $R4 == ""
      Goto collected
    ${EndIf}
    IntOp $R1 $R1 + 1
    IntOp $R2 $R2 + 1
    Goto count_loop
  collected:
    ; 逆序压栈，使栈顶为原 00000000 项
    IntOp $R2 $R2 - 1
    push_loop:
      ${If} $R2 < 0
        Goto rewrite
      ${EndIf}
      IntFmt $R3 "%08X" $R2
      ReadRegStr $R4 HKCU "Software\Microsoft\CTF\SortOrder\Language" "$R3"
      Push $R4
      IntOp $R2 $R2 - 1
      Goto push_loop
  rewrite:
    WriteRegStr HKCU "Software\Microsoft\CTF\SortOrder\Language" "00000000" "00000804"
    StrCpy $R2 1 ; 已弹出的原项序号（1..R1）
    StrCpy $R5 1 ; 下一个写入索引
    rewrite_loop:
      ${If} $R2 > $R1
        Goto remove_trailing
      ${EndIf}
      Pop $R4
      ${If} $R4 != "00000804"
        IntFmt $R3 "%08X" $R5
        WriteRegStr HKCU "Software\Microsoft\CTF\SortOrder\Language" "$R3" "$R4"
        IntOp $R5 $R5 + 1
      ${EndIf}
      IntOp $R2 $R2 + 1
      Goto rewrite_loop
  remove_trailing:
    ${If} $R5 > $R1
      Goto done
    ${EndIf}
    IntFmt $R3 "%08X" $R5
    DeleteRegValue HKCU "Software\Microsoft\CTF\SortOrder\Language" "$R3"
    IntOp $R5 $R5 + 1
    Goto remove_trailing
  done:
  Pop $R5
  Pop $R4
  Pop $R3
  Pop $R2
  Pop $R1
  Pop $R0
FunctionEnd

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

  ; 0. 确认提权账户与登录用户一致，并清理上次中断留下的陈旧临时文件。
  Call CheckElevatedUserMatchesSession
  FindFirst $0 $1 "$INSTDIR\*.old-*"
  ${Do}
    ${If} $1 == ""
      ${Break}
    ${EndIf}
    Delete /REBOOTOK "$INSTDIR\$1"
    FindNext $0 $1
  ${Loop}
  FindClose $0
  Delete /REBOOTOK "$INSTDIR\*.new"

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

  ; 8. 先写卸载器、“应用和功能”条目、开始菜单快捷方式与登录自启动，
  ;    保证后续 TSF 注册即使失败也能在系统中正常卸载。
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
  CreateDirectory "$SMPROGRAMS"
  CreateShortCut "$SMPROGRAMS\Conime 设置.lnk" "$INSTDIR\conime_settings.exe" "" "$INSTDIR\conime_settings.exe" 0 SW_SHOWNORMAL "" "Conime 注音输入法设置"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "ConimeTray" '"$INSTDIR\conime_tray.exe" --autostart'

  ; 9. 以提权方式注册机器级 TSF，再以当前用户身份加入其输入法列表；
  ;    两次注册都必须成功，否则中止并保留可卸载状态。
  nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /s "$INSTDIR\conime_tsf.dll"'
  Pop $0
  ${If} $0 != 0
    MessageBox MB_ICONSTOP|MB_OK "注册 Conime TSF 输入法失败（regsvr32 退出码 $0）。" /SD IDOK
    Abort "TSF 注册失败"
  ${EndIf}
  nsExec::ExecToLog '"$SYSDIR\regsvr32.exe" /n /i:user /s "$INSTDIR\conime_tsf.dll"'
  Pop $0
  ${If} $0 != 0
    MessageBox MB_ICONSTOP|MB_OK "注册 Conime 当前用户输入法配置失败（regsvr32 退出码 $0）。请确认以登录用户身份运行安装程序。" /SD IDOK
    Abort "用户级 TSF 注册失败"
  ${EndIf}

  ; 10. 将中文(简体，中国)提到 TSF 语言顺序首位（保留全部已有语言项）。
  Call EnsureChineseFirstInSortOrder

  ; 11. 托盘不在提权安装器内直接启动（提权进程启动的托盘会以高完整性运行，
  ;     而借助 explorer.exe 代启又会弹出额外的文件资源管理器窗口）；
  ;     已写入 HKCU Run，下次登录时由用户会话自动以普通权限启动。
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
