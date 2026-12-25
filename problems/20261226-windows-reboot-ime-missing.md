# 问题记录：Conime 安装后重启系统输入法不可用

## 现象

安装 Conime 1.2.5（NSIS 安装包）并重启 Windows 11 后，系统输入法不可用/无法正常输入。

## 根因（安装脚本 `windows/installer.nsi`）

1. **`InstallPayload` 相对跳转写错**
   - `IfErrors 0 +1` 在 NSIS 中表示无错误时跳到紧邻的下一条指令，而该指令正是 `Rename /REBOOTOK "${TARGET}.new" "${TARGET}"`。
   - 正常原子改名已经成功后仍会执行 `/REBOOTOK`，此时 `.new` 已不存在，却可能注册无效的待重启替换或留下异常安装状态。
   - 修复：改用 LogicLib `${If} ${Errors}`，仅在原子改名失败时执行 `/REBOOTOK`。

2. **安装目录缺少显式 AppContainer 只读执行 ACL**
   - 第 7 步只给 `$APPDATA\Conime\config` 运行 `icacls`，没有给 `$INSTDIR`（默认 `C:\Program Files\Conime`）授权。
   - 自定义安装目录或复制/改名后的文件可能不包含 `ALL APPLICATION PACKAGES` / `ALL RESTRICTED APPLICATION PACKAGES` 的读取执行权限，重启后开始菜单、搜索、Edge、Windows Terminal 等 AppContainer/受限宿主无法加载 `conime_tsf.dll`、`conime_tsf_impl_<hash>.dll` 或 `conime_core.bin`。
   - 修复：安装时为 `$INSTDIR` 递归授予 `*S-1-15-2-1` 与 `*S-1-15-2-2` 的 `(OI)(CI)RX` 权限。

3. **`SetShellVarContext all` 导致 `$APPDATA` 指向 `C:\ProgramData`**
   - `.onInit` 与安装区段调用 `SetShellVarContext all` 后，`$APPDATA` 解析为 `C:\ProgramData` 而非当前用户的 `%APPDATA%`。
   - 结果 AppContainer ACL 被加到 `C:\ProgramData\Conime\config`，当前用户真实配置目录未获授权；可选“清除已有用户配置与学习数据”及卸载 `/PURGEDATA` 也作用到错误目录。
   - 修复：所有访问 `$APPDATA` 的步骤前切回 `SetShellVarContext current`；开始菜单快捷方式仍使用 `all` 上下文。

## 本机验证

- `windows\package_nsis.ps1 -NoBuild` 编译通过（NSIS 3.13.7507.353，`amd64-unicode`）。
- 使用修复后的 `Conime-1.2.5-x64-setup.exe /S` 覆盖安装：
  - 退出码 0；
  - `HKLM\Software\Conime\IME\ImplementationDll` 指向 `conime_tsf_impl_d0b5986a8d2a.dll`；
  - `C:\Program Files\Conime` 与 `%APPDATA%\Conime\config` 均包含 `ALL APPLICATION PACKAGES` / `ALL RESTRICTED APPLICATION PACKAGES` 的 `(OI)(CI)(RX)` ACL；
  - `PendingFileRenameOperations` 仅包含旧 `*.old-*` 文件的延迟删除项，不再包含指向 `.new` 的替换项；
  - `%APPDATA%\Conime` 用户配置与学习数据保留。
