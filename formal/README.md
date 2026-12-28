# formal/

本目录存放 Conime 双端异步状态机的 **Quint** 形式化规约（`*.qnt`），以及后续形式化验证相关说明。

## 目录职责

- `*.qnt`：Android 语音分段流水线、Windows TSF/Tray 命名管道同步、TSF 热重载等状态机模型与不变式。
- 对应的 Rust 纯逻辑证明（**Verus**）位于各 crate 的 `src/verified/` 下，通过 `verus_keep_ghost` 特性与生产构建隔离。

## 统一验证入口

- Windows (PowerShell 5.1 / 7+)：`.\scripts\verify_formal.ps1`
- macOS / Linux：`./scripts/verify_formal.sh`

脚本会自动检测本机 `verus` 与 `quint` 可执行文件；未安装时输出安装指引并跳过对应检查，不会影响 `build.cmd` 的正常构建。

可选参数：

- `-Strict` / `--strict`：工具缺失时视为失败（适合已配置好工具链的 CI）。
- `-Only verus|quint`：只运行指定工具链的验证。

## 工具安装参考

### Verus

- 官方仓库：<https://github.com/verus-lang/verus>
- 下载对应平台的 release，解压后将 `verus` 可执行文件所在目录加入 `PATH`。
- 使用 `verus --version` 验证安装。

### Quint

- 官方仓库：<https://github.com/informalsystems/quint>
- 需要 Node.js 18+，安装：`npm install -g @informalsystems/quint`
- 使用 `quint --version` 验证安装。
