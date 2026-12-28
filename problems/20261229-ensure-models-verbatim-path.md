# 问题记录：Windows PowerShell 5.1 下 ensure_sherpa_models.ps1 无法处理 Rust 传入的 `\\?\` 路径

## 作者
  - DeepSeek（opencode）

## 现象
- **环境**：Windows 11 + Windows PowerShell 5.1 + Rust `cargo test`（`conime-voice` 集成测试）。
- **操作步骤**：执行 `windows\build.ps1 -Test`，`voice_daemon` 测试内部调用 `tools\ensure_sherpa_models.ps1 -Root <canonical repo root>`。
- **预期结果**：模型校验脚本返回 0，测试继续执行。
- **实际结果**：脚本在 `[System.IO.File]::OpenRead($Path)` 抛出“路径中具有非法字符”，6 个 `voice_daemon` 集成测试全部失败。

## 根因
- **核心原因**：Rust `std::fs::canonicalize()` 在 Windows 返回 `\\?\D:\...` 逐字路径；Windows PowerShell 5.1 的 `Resolve-Path` 还会输出 `Microsoft.PowerShell.Core\FileSystem::\\?\...` provider 前缀，.NET Framework 文件 API 不接受该形式。
- **代码定位**：`rust/conime-voice/tests/voice_daemon.rs` 的 `repo_root()` 与 `tools/ensure_sherpa_models.ps1` 的根路径解析。
- **诊断佐证**：直接以 `-Root '\\?\D:\workspace\private\conime'` 调用脚本可稳定复现 `File.OpenRead` 非法字符异常；普通路径调用通过。

## 修复
- **修改方案**：在 `ensure_sherpa_models.ps1` 解析仓库根目录后，剥离 PowerShell provider 前缀并规范化 `\\?\UNC\` / `\\?\` 前缀。
- **代码变更**：
```powershell
$Root = (Resolve-Path -LiteralPath $Root).Path
$Root = $Root -replace '^Microsoft\.PowerShell\.Core\\FileSystem::', ''
if ($Root.StartsWith('\\?\UNC\')) {
    $Root = '\\' + $Root.Substring(8)
} elseif ($Root.StartsWith('\\?\')) {
    $Root = $Root.Substring(4)
}
```
- **边界处理**：普通盘符路径与 UNC 路径不受影响；Pwsh 7 路径仍按原逻辑工作。

## 本机验证
- **自动化测试**：`powershell -NoProfile -ExecutionPolicy Bypass -File tools\ensure_sherpa_models.ps1 -Root '\\?\D:\workspace\private\conime'` 输出 `[models] all sherpa model assets are ready.`；`windows\build.ps1 -Test` 全绿。
- **构建与部署**：脚本修正无需打包，Windows 与 Android 测试链路复用。
- **手动验证场景**：
  1. 以普通路径执行脚本：通过。
  2. 以 `\\?\` 逐字路径执行脚本：通过。
  3. `cargo test -p conime-voice --test voice_daemon`：模型校验阶段不再失败。
