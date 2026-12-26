# AGENTS.md — Conime 项目开发与安全通用宪章

本文件是所有 AI Coding Agents（OpenCode / Claude Code / Cursor 等）在 Conime 仓库工作的**最高优先级行为准则**。在编写、修改或删除任何代码、配置与脚本前，必须严格遵守以下条款。


## Windows Shell Rules
- Current OS is Windows , You can use ( `pwsh.exe`), if failed, then `powershell.exe`. Never generate Linux/POSIX commands (`grep`, `sed`, `awk`, `cat`, `head`, `tail`, `ls -la`, `rm -rf`, `export`, `which`).
- Prefer OpenCode built-in tools (`read`, `edit`, `write`, `glob`, `grep`) for file reading and searching instead of shell commands.
- When shell commands are needed, use native PowerShell cmdlets (`Get-Content`, `Select-String`, `Get-ChildItem`, `Remove-Item -Recurse -Force`, `$env:VAR=...`).


---

## 1. 执行纪律与防死循环规范（Execution Rules）
- **行动优先（Action Over Deliberation）**：在调用工具前，分析思考不超过 3 句话。立即通过读取文件、运行命令或局部修改来验证假设，禁止空想。
- **拒绝分析瘫痪（No Analysis Paralysis）**：遇到存在多种实现方式的细节问题时，选择最简单、可工作的方案直接落地，通过编译器和测试结果来验证，而不是在思考中反复权衡。
- **严格循环限制（Strict Loop Limit）**：在没有产生实质性的状态变更（如修改代码、运行新测试、切换排查方向）之前，严禁重复相同的推理步骤或反复重读同一份文件。

---

## 2. 工作区导航与必读顺序（Context Navigation）
在修改任何代码前，必须按顺序检查以下项目文档（若文件存在）：
1. **需求与架构设计**：阅读 `./README.md` 及 `./docs/` 下的相关架构文档（如 `windows-voice-architecture.md`），确认业务边界与核心架构，将其作为唯一真实来源（Source of Truth）。
2. **开发与安全宪章**：阅读本文件（`./AGENTS.md`），确认数据安全红线与技术栈约束。
3. **原子化任务清单**：
   - 阅读 `./TASKS.md`，每次**仅领取 1 个未完成的 `[ ]` 任务**。完成编码并验证通过后，将其标记为 `[x]`，**执行 git commit**，再进入下一个任务。
   - 在修复代码库中的问题后，阅读根目录下的 **[`PROBLEMS_REPORTS_SPEC.md`](./PROBLEMS_REPORTS_SPEC.md)**, 标准化地记录问题分析与修复过程。所有修复的问题都必须在 `problems/` 目录下生成对应的分析报告，以便于知识沉淀、代码审查和后续回溯。

---

## 3. 数据安全与持久化红线（最高优先级）
保障用户数据（数据库、本地文件、工程存档、配置项）的完整性与向后兼容性是最高原则：

1. **严禁破坏性数据结构变更**：
   - 严禁使用自动清空重建的配置（如 Android Room 的 `fallbackToDestructiveMigration()`、`DROP TABLE`、`TRUNCATE` 或直接删除旧表/旧文件重建）。
   - 任何数据库表结构、序列化协议（Struct/Data Class）、JSON/二进制存档结构（如 `conime_core.bin` 格式）的变更，必须编写**显式的无损增量迁移脚本（Migration）**，并为新增字段提供安全默认值。
2. **逻辑删除优先（Soft Delete）**：
   - 涉及核心业务实体的删除操作，默认采用逻辑删除（如 `is_deleted` 标记或移入回收站），严禁直接物理 `DELETE`，除非需求明确要求物理清理且具备二次确认机制。
3. **强制原子写入（Atomic Write）**：
   - 保存或更新任何用户文件（如工程文件、配置、导出缓存）时，**严禁直接打开原文件覆盖写入**（防止写入中途崩溃或断电导致文件损坏清空）。
   - 必须遵循标准原子写入流程：`写入临时文件 (.tmp) -> 刷盘校验 (fsync) -> 备份旧文件 (.bak，可选) -> 原子重命名覆盖原文件 (rename)`。
4. **并发与主线程安全**：
   - 文件 I/O、网络请求、大批量数据解析与重计算必须在后台线程或异步运行时执行，严禁阻塞 UI 主线程或核心渲染/事件循环。

---

## 4. 变更前强制确认机制（Stop-and-Ask Gate）
在执行以下高风险操作前，**必须停止编码，向开发者列出影响范围与迁移/回滚方案，获得明确批准后再动手**：
1. **核心契约与 Schema 变更**：修改数据库表结构、公共 API 接口签名、跨模块/跨语言通信契约（如 JNI 接口）或持久化文件格式。
2. **底层存储与迁移逻辑变更**：修改数据保存、读取、序列化/反序列化及版本升级的底层核心代码。
3. **批量数据操作**：编写涉及全表更新（`UPDATE`）或批量删除/清理文件（`DELETE` / 文件清理）的逻辑。
4. **核心工程配置变更**：修改受保护的核心目录或配置（如 `app/build.gradle`, `rust/*/Cargo.toml`, `windows/package_nsis.ps1`, `CI/CD 配置` 等）。

---

## 5. 架构边界与技术栈约束
- **技术栈锁定**：严格遵循 **Android (Kotlin/Java + JNI)** 与 **Rust (跨平台核心)** 架构。严禁擅自引入未经批准的重型框架、外部引擎或冲突依赖。
- **职责解耦**：
  - **Rust 核心** (`rust/conime-core` + `rust/conime-jni`)：负责注音候选、英文联想、简繁过滤与转换、字典 mmap 加载。
  - **Android 表现层** (`app/src/main/java/`)：仅负责 IME 主逻辑、UI 绘制（Canvas/Compose）、JNI 桥接与状态管理。
  - **禁止越界**：严禁在 Kotlin 视图层或胶水层掺杂核心业务逻辑、字典解析或繁重的计算任务。

---

## 6. 调试隔离与命令行操作禁令
1. **严禁污染真实数据**：
   - 编写测试代码、Mock 脚本或使用 CLI/ADB 调试时，必须使用独立的临时目录（如 `TempDir`）或内存数据库，严禁读写开发机或模拟器上的真实用户业务目录。
2. **禁止破坏现场式调试**：
   - 排查 Bug 时，**严禁建议或执行清除全部应用数据（如 `pm clear`）、卸载重装等破坏现场的操作**，必须通过日志分析与无损修复解决问题。
3. **高危 Git 与代码操作禁令**：
   - **严禁执行** `git reset --hard`、`git clean -fd`、`rm -rf` 或 `git push --force`。
   - **严禁**为了绕过编译或 CI 报错而删除已有单元测试、注释断言、关闭静态检查或吞掉异常/错误。

---

## 7. 单任务原子化验证门禁（Verification Gate）
每次仅完成 1 个任务，修改完成后必须运行项目对应的自动化校验命令，全部通过后方可结束当前任务并 commit：
- **Rust 核心检查与测试**：`cd rust && cargo check --all` / `cargo test`
- **Android 构建验证**：`.\gradlew.bat assembleDebug` (或 `assembleRelease`)
- **全局构建（推荐）**：`.\build.cmd` (带相应参数，如 `.\build.cmd 1` 仅构建 Windows，`.\build.cmd 2` 仅构建 Android)

---

## 8. 版本发布与文档同步规范（Conime 特有）
每次将项目版本升级到新版本（例如 `v1.2.5` -> `v1.2.6`）时，必须同步更新所有版本号与相关文档，保持仓库信息一致，**禁止只改代码或只改单一文档**：

1. **版本号来源统一**：
   - Android：`app/build.gradle` 的 `versionCode` / `versionName`。
   - Rust：`rust/*/Cargo.toml` 各 crate 版本及 `rust/Cargo.lock`。
   - Windows 脚本：`windows/package_nsis.ps1` 的默认回退版本、`tools/build_gui.ps1` 的 `ConimeBuild/<version>` UserAgent。
   - 设置页版本号应读取运行时/包版本（Android `versionName`、Windows `CARGO_PKG_VERSION`），显示格式为 `vX.Y.Z`。
2. **文档同步更新**：
   - `CHANGELOG.md`：在顶部新增当前版本章节，记录功能变更、修复与验证结果。
   - `README.md`：更新“当前版本 / versionCode”、功能说明、设置页说明、架构与性能标题及版本演进摘要。
   - `windows/README.md`：更新当前版本、安装/卸载示例版本号、构建/打包说明、功能与验证状态。
   - `docs/` 架构/技术文档：更新适用版本及受本次版本影响的流程、模块或配置说明。
   - `TASKS.md`：按完成情况更新任务复选框。
   - *注：历史版本的 `CHANGELOG.md` 条目与既有验证记录保留，不要回改历史事实。*
3. **提交前检查**：
   - 用 `git grep` 检查所有文档/脚本中是否仍残留旧版本号需要更新的位置（历史章节除外）。
   - 完成对应构建与测试后再提交，Git Commit 信息需明确标明版本号与“文档同步”。
