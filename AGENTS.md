# AGENTS.md — Conime 项目开发与安全通用宪章

本文件是所有 AI Coding Agents（OpenCode / Claude Code / Cursor 等）在 Conime 仓库工作的**最高优先级行为准则**。在编写、修改或删除任何代码、配置与脚本前，必须严格遵守以下条款。


## Windows Shell Rules
- Current OS is Windows , You can use ( `pwsh.exe`), if failed, then `powershell.exe`. Never generate Linux/POSIX commands (`grep`, `sed`, `awk`, `cat`, `head`, `tail`, `ls -la`, `rm -rf`, `export`, `which`).
- Prefer OpenCode built-in tools (`read`, `edit`, `write`, `glob`, `grep`) for file reading and searching instead of shell commands.
- When shell commands are needed, use native PowerShell cmdlets (`Get-Content`, `Select-String`, `Get-ChildItem`, `Remove-Item -Recurse -Force`, `$env:VAR=...`).
- all python code/script/file should using `uv` to run, if `uv` not install, install `uv` first

## PowerShell Environment Rules (`pwsh` 7+ vs. `powershell` 5.1)

1. **Check the Host Version First**
   - Always check `$PSVersionTable.PSVersion.Major` if environment behavior is uncertain.
   - `pwsh.exe` = PowerShell 7+ (.NET Core / .NET 8+).
   - `powershell.exe` = Windows PowerShell 5.1 (.NET Framework 4.x).

2. **Syntax & Operators (Do NOT use PS 7+ syntax in PS 5.1)**
   - **Ternary operator (`?:`)**: Supported in `pwsh` 7+, **syntax error** in 5.1. Use `if (...) { ... } else { ... }`.
   - **Pipeline chain operators (`&&` and `||`)**: Supported in `pwsh` 7+, **invalid** in 5.1. Use `; if ($LASTEXITCODE -eq 0) { ... }` or `-ErrorAction Stop` with `try/catch`.
   - **Null-coalescing (`??` and `??=`)**: Supported in `pwsh` 7+, **syntax error** in 5.1. Use `if ($null -eq $var) { ... }`.

3. **File Encoding (Crucial for UTF-8 & Non-ASCII Characters)**
   - **`pwsh` 7+**: Defaults to **UTF-8 without BOM** across `Out-File`, `Set-Content`, and `>`.
   - **`powershell` 5.1**: Defaults to **UTF-16 LE** (`>` / `Out-File`) or **Windows ANSI/GBK** (`Set-Content`), and reads UTF-8 files without BOM as ANSI (causing garbled text).
   - **Rule**: When writing scripts compatible with both, explicitly pass `-Encoding UTF8` (or use `[System.IO.File]::WriteAllText($path, $text, [System.Text.UTF8Encoding]::new($false))` for strict UTF-8 without BOM).

4. **Cmdlet Parameter & Behavior Differences**
   - **`Invoke-RestMethod` / `Invoke-WebRequest`**:
     - In `powershell` 5.1, `Invoke-WebRequest` uses Internet Explorer's DOM parser unless `-UseBasicParsing` is passed (which fails in headless/Server Core environments). Always include `-UseBasicParsing` if 5.1 compatibility is needed.
     - In `pwsh` 7+, HTTP errors throw an exception by default, and `-SkipHttpErrorCheck` is available (not in 5.1).
   - **`ConvertFrom-Json`**:
     - `-AsHashtable` exists in `pwsh` 7+ only; `powershell` 5.1 only outputs `PSCustomObject`.
   - **`Get-ChildItem` / `Remove-Item`**:
     - Symbolic links and junctions behave differently (`-FollowSymlink` and `-Depth` edge cases). In 5.1, `Remove-Item -Recurse` on directory junctions can traverse into target folders if not handled carefully.
   - **`Start-Process`**:
     - `-ArgumentList` in 5.1 struggles with empty strings or nested quotes compared to `pwsh` 7+.

5. **Module & Execution Policy**
   - `pwsh` 7+ and `powershell` 5.1 have **separate module paths** (`Documents\PowerShell\Modules` vs. `Documents\WindowsPowerShell\Modules`) and **separate `$PROFILE` paths**.
   - Windows-only legacy modules (like older WMI `Get-WmiObject`) are removed in `pwsh` 7+; always prefer CIM cmdlets (`Get-CimInstance`), which work in both.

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
   - 阅读 `./TASKS.md`，每次**仅领取 1 个未完成的 `[ ]` 任务**。完成编码并验证通过后，将其标记为 `[x]`，**执行 git commit**，再进入下一个任务。已经完成的任务移动到 archives 里面，然后从 TASKS.md 里面删除。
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

### 7.1 形式化验证维护硬约束（Formal Verification Gate）

以下为不可绕过的强制开发约束：

1. **修改 `verified/` 必须同步通过 Verus 证明**：任何改动 `rust/*/src/verified/**/*.rs` 的提交，必须同步更新对应的纯 Rust 生产镜像模块，并运行 `scripts\verify_formal.ps1 -Only verus`（macOS/Linux：`./scripts/verify_formal.sh --only verus`）确认全部证明文件通过；证明模型与生产镜像语义不一致时禁止提交。
2. **修改语音状态机必须同步更新 Quint 模型**：改动 Android 语音状态机（`VoiceInputController` 的 `VoiceState`/`VoiceEvent`/`VoiceEffect`/`reduce`、`AudioSegmenter` 分段流水线）或 Windows 语音/热重载状态机（TSF 分段提交、Tray 管道会话生命周期、实现 DLL 热重载）时，必须同步修改 `formal/*.qnt` 中的状态转移与不变式，并运行 `scripts\verify_formal.ps1 -Only quint`（或 `quint verify --max-steps=10 formal/android_voice_ime.qnt`、`formal/windows_tsf_voice.qnt`、`formal/windows_hot_reload.qnt`）全部通过。
3. **纯逻辑改动必须有属性测试兜底**：修改 `conime-core` 文本清洗、注音查找、排序、容器解析等纯逻辑时，必须运行 `cargo test -p conime-core`；`tests/proptest_fuzz.rs` 覆盖 CJK 扩展区汉字、超长注音串（>256 字符）与随机损坏字节流，共 10,000 个生成用例，必须保持零 Panic 全通过。
4. **调试契约断言不可弱化**：`VoiceText.debugContract`、`VoiceText.shouldLearn`（密码框零学习）、`NativeCore` 销毁后 JNI 调用拦截等 `BuildConfig.DEBUG` 契约断言不得为了绕过测试而删除或放宽。
5. **目录职责与命令**：
   - `formal/*.qnt`：Quint 状态机模型与不变式（Android 语音输入、Windows TSF 语音同步、Windows 热重载）。
   - `rust/conime-core/src/verified/`、`rust/conime-voice-protocol/src/verified/`、`rust/conime-config/src/verified/`：Verus 证明模型，通过 `verus_keep_ghost` 特性与生产构建隔离。
   - `scripts/verify_formal.ps1` / `scripts/verify_formal.sh`：统一验证入口，支持 `-Only verus|quint` 与 `-Strict`（工具缺失时视为失败）。
   - 生产镜像模块（如 `learning_rank.rs`、`overlap_merge.rs`、`bin_bounds.rs`、`bopomofo_search.rs`、`script_filter.rs`、`conime-voice-protocol/src/frame.rs`、`conime-config/src/settings_norm.rs`）必须与 `verified/` 语义一致并由 `cargo test` 覆盖。
   - 完整回归门禁：按影响面运行 `cargo test -p conime-core`、`.\gradlew.bat :app:testDebugUnitTest --tests "com.conime.ime.voice.*"`、`windows\build.ps1 -Test`，并在连接设备时运行真机 `SelfTestActivity`（74,394 项差分测试须 0 差异）与 `BenchmarkActivity`。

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



# Conime 双端长语音「VAD + 10秒滑窗分段定稿」架构重构任务清单

> **目标**：解决长语音持续说话导致 SenseVoice 整段重识别卡顿的问题。改为「自然停顿（600–800ms）优先 + 10 秒软切分兜底」的分段定稿（Chunked Commit）异步流水线，实现边说边上屏、零阻塞收尾。
> **约束**：每完成一个任务必须确保对应模块编译通过且单元测试全绿，严禁破坏现有简繁转换与键盘输入逻辑。

---

## 阶段一：Rust 核心层文本清洗与切分算法（双端共用基础设施）

- [ ] **V01：扩展 `conime-core` 语音后处理支持“强制切分尾部去句号”**
  - **目标文件**：`rust/conime-core/src/`（语音文本清洗模块）及 `rust/conime-jni/src/lib.rs`
  - **具体动作**：
    1. 新增参数或函数 `clean_voice_segment(text: &str, is_forced_cut: bool) -> String`。
    2. 当 `is_forced_cut == true`（由 10 秒硬上限触发切分，而非自然停顿触发）时，额外剥离文本末尾的句末终止标点（`。`、`！`、`？`、`.`、`!`、`?`），保留逗号或无标点，防止一句话说到一半被强行句读割裂。
    3. 同步暴露 JNI 接口供 Android 端调用。
  - **验收标准**：`cargo test -p conime-core` 新增单元测试覆盖自然停顿保留句号、10 秒强制切分剥离句号的场景。

- [ ] **V02：实现纯 Rust 音频能量谷底查找与切分点计算器**
  - **目标文件**：`rust/conime-voice/src/segmenter.rs`（新建模块）
  - **具体动作**：
    1. 定义 `FlushReason` 枚举：`VadPause`（自然停顿）、`MaxDurationSoftCut`（9.0s–10.5s 能量最低点软切分）、`MaxDurationHardCut`（10.5s 强制硬切分）、`SessionStop`（用户松开按键）。
    2. 实现 `find_energy_valley(pcm: &[f32], sample_rate: usize, search_start_ms: usize, search_end_ms: usize) -> usize`：按 20ms 帧长计算短时 RMS 能量，返回搜索窗口内能量最低帧的采样点索引。
    3. 当触发 `MaxDurationHardCut` 时，保留末尾 **150ms**（2400 个采样点 @16kHz）作为 Overlap 供下一段拼接，避免劈字吞音。
  - **验收标准**：编写 `segmenter` 单元测试，构造含静音谷底和纯连续正弦波的模拟 PCM 数组，验证切分索引与 150ms Overlap 长度精确无误。

- [ ] **V03：实现双端一致的 `ChunkedAudioAccumulator` 状态机**
  - **目标文件**：`rust/conime-voice/src/segmenter.rs`
  - **具体动作**：
    1. 封装状态机结构，接收 16kHz 单声道 PCM 帧及当前帧的 VAD 语音概率（或静音帧计数）。
    2. 维护 `pending_pcm: Vec<f32>` 与 `silence_duration_ms: u32`。
    3. 切分判定逻辑：
       - 若已有效发声且 `silence_duration_ms >= 700`（原 1200ms 缩短为 700ms），触发 `VadPause` 并弹出片段。
       - 若 `pending_pcm` 总时长达到 `9000ms`，开启能量谷底扫描；一旦发现能量低于静音阈值或时长达到 `10500ms`，立即弹出片段（标记 `is_forced_cut = true`）并将尾部 150ms 留作下一段前缀。
    4. 增加单次会话总时长熔断保护（默认上限 **180 秒**）。
  - **验收标准**：模拟 25 秒连续语音流输入状态机，验证其自动输出 3 个片段（约 10s + 10s + 5s）且无内存泄漏。

---

## 阶段二：Windows 端通信协议与 `conime_tray` 后台流水线改造

- [ ] **V04：扩充 `conime-voice-protocol` 命名管道消息协议**
  - **目标文件**：`rust/conime-voice-protocol/src/lib.rs`
  - **具体动作**：
    1. 在服务端发往 TSF 客户端的协议消息枚举中新增变体：`SegmentCommit { seq: u64, text: String }`（表示中途分段定稿，**不关闭**录音状态与浮层）。
    2. 为 `Partial` 消息增加 `segment_id: u64` 字段，确保切分瞬间旧片段的延迟流式包不会覆盖新片段的预览。
    3. 保持向后兼容或同步更新版本号校验。
  - **验收标准**：`cargo test -p conime-voice-protocol` 序列化/反序列化往返测试全绿。

- [ ] **V05：重构 `conime-voice` 识别引擎为“流式预览 + 串行 SenseVoice 队列”双通道**
  - **目标文件**：`rust/conime-voice/src/engine.rs`（或对应识别调度文件）
  - **具体动作**：
    1. 音频采集回调将 PCM 同时分发给：
       - **通道 A（流式 Zipformer）**：实时产生 `Partial { segment_id, text }`。
       - **通道 B（`ChunkedAudioAccumulator`）**：一旦弹出 `AudioChunk`，立即递减/递增 `current_segment_id`，调用流式 Zipformer 的 `reset()` 清空当前流式状态，并将 `AudioChunk` 推入 bounded channel（容量上限设为 3）。
    2. 启动独立工作线程消费 bounded channel，严格按 FIFO 顺序调用 SenseVoice 推理 -> 简繁转换 -> `clean_voice_segment`，输出 `SegmentCommit`。
  - **验收标准**：编译通过，确认工作线程在收到 `Stop` 信号时会排空队列中剩余片段后再发送最终结束信号。

- [ ] **V06：实现 Windows 端队列积压自适应降级保护**
  - **目标文件**：`rust/conime-voice/src/engine.rs`
  - **具体动作**：
    1. 每次切出 `AudioChunk` 时，同时快照保存该片段在通道 A 中已生成的 `fallback_streaming_text`。
    2. 若 SenseVoice 工作线程通道已满（积压 >= 2 段，说明当前 CPU 推理过慢），跳过 SenseVoice 模型推理，直接对 `fallback_streaming_text` 执行简繁转换并作为 `SegmentCommit` 发出，防止音频丢帧或内存暴涨。
  - **验收标准**：单元测试模拟阻塞 SenseVoice 推理 2 秒，验证降级路径能正常吐出流式兜底文本而不阻塞采集线程。

- [ ] **V07：更新 `conime_tray` 管道广播与会话生命周期管理**
  - **目标文件**：`rust/conime-tray/src/`（语音守护进程相关模块）
  - **具体动作**：
    1. 将 `conime-voice` 引擎产生的 `SegmentCommit` 事件通过命名管道实时转发给当前活跃的 TSF 宿主。
    2. 修改松开快捷键（右 Alt / 右 Ctrl / F2 / F3）的处理逻辑：仅向引擎发送 `FlushAndStop` 指令，等待引擎排空最后一段（<=10s，耗时 <300ms）并发出 `SessionEnd` 后，再切换托盘语音状态为空闲。
  - **验收标准**：运行 `cargo build -p conime-tray` 无警告编译通过。

---

## 阶段三：Windows 端 TSF 宿主上屏状态机与语音胶囊 UI 升级

- [ ] **V08：改造 `conime-tsf-impl` 组合文本（Composition）分段提交逻辑**
  - **目标文件**：`rust/conime-tsf-impl/src/`（TSF 语音接收与 `ITfComposition` 管理模块）
  - **具体动作**：
    1. 记录当前活跃的 `active_segment_id: u64`。
    2. 收到 `Partial { segment_id, text }` 时：若 `segment_id < active_segment_id` 则直接丢弃（防过期包闪回）；否则更新当前 `ITfComposition` 虚线预览文本。
    3. 收到 `SegmentCommit { seq, text }` 时：
       - 更新 `active_segment_id = seq + 1`。
       - 在 TSF EditSession 中，将当前 `ITfComposition` 内容替换为 `text` 并调用 `EndComposition` 完成正式上屏。
       - 紧接着保持录音态，等待下一段 `Partial` 到来时自动创建新的 `ITfComposition`。
  - **验收标准**：在记事本、浏览器、VS Code 中连续说话 30 秒，验证每隔约 10 秒文本自动去掉虚线变为正式上屏文字，且后续说话无缝衔接。

- [ ] **V09：升级 Windows 语音状态胶囊（BandAwareWindow）分段反馈提示**
  - **目标文件**：`rust/conime-ui/src/`（语音胶囊绘制模块）
  - **具体动作**：
    1. 在胶囊状态中新增累计已上屏字数统计 `committed_char_count: usize`。
    2. 每次收到 `SegmentCommit` 时累加字数，胶囊底部或右侧显示轻量状态标签（例如：`正在聆听… · 已上屏 28 字`），并触发 300ms 绿色微光脉冲动画，给用户明确的“阶段性上屏成功”正反馈。
    3. 会话彻底结束（`SessionEnd`）时隐藏胶囊并重置计数器。
  - **验收标准**：高 DPI（100% / 150% / 200%）下胶囊文字排版不截断、不闪烁。

- [ ] **V10：Windows 端编译构建与热重载集成测试**
  - **目标文件**：`windows/build.ps1` 及 `rust/conime-win-tests/`
  - **具体动作**：
    1. 运行 `windows\build.ps1 -Test` 执行全套 `engine_tests` 与 `com_smoke`。
    2. 针对长句（>25s）、快语速无停顿（触发 10s 软切分）、说完立刻松开按键（尾音完整性）进行端到端验证。
  - **验收标准**：所有自动化测试通过，松开按键后 0.4 秒内完成最后一段上屏并关闭胶囊。

---

## 阶段四：Android 端流式分段定稿架构重构

- [ ] **V11：抽取 Android 端音频切分accumulator `AudioSegmenter.kt`**
  - **目标文件**：`app/src/main/java/com/conime/ime/voice/AudioSegmenter.kt`（新建）
  - **具体动作**：
    1. 将原先散落在 `LocalSpeechRecognizer.kt` 中的停顿计时逻辑抽离为独立类，对齐阶段一的切分参数：
       - 自然停顿阈值从 `1200ms` 调整为 `700ms`。
       - 单段最大采样点阈值设为 `160_000`（10 秒 @16kHz），在 `144_000 ~ 168_000`（9.0s–10.5s）窗口内扫描 20ms 帧能量谷底切分，硬切分保留 `2_400` 采样点（150ms）Overlap。
       - 明确区分 `FlushReason.VAD_PAUSE` 与 `FlushReason.MAX_DURATION`。
  - **验收标准**：编写 JUnit 本地单元测试，验证 10 秒切片边界与 Overlap 缓冲逻辑。

- [ ] **V12：重构 `LocalSpeechRecognizer.kt` 为双协程异步推理管线**
  - **目标文件**：`app/src/main/java/com/conime/ime/voice/LocalSpeechRecognizer.kt`
  - **具体动作**：
    1. 维护单线程 `ExecutorService`（或 `Dispatchers.Default.limitedParallelism(1)`）作为 SenseVoice 串行定稿队列。
    2. 当 `AudioSegmenter` 切出片段 `N` 时：
       - 递增 `currentSegmentId`。
       - 立即重置流式 Zipformer 解码器（`streamingRecognizer.reset(stream)`），清空流式临时文本，确保第 11 秒起的预览从空开始。
       - 将片段 `N`（含 `isForcedCut` 标记及流式兜底文本）投递至 SenseVoice 串行队列。
    3. 若队列待处理任务超过 `2` 个，触发降级保护，直接使用流式兜底文本触发定稿回调，防止低端机 OOM 或卡顿。
  - **验收标准**：Android Studio / Gradle 编译通过，Logcat 无并发操作同一 `OnlineStream` 的原生崩溃。

- [ ] **V13：新增分段定稿回调接口与 `VoiceInputController.kt` 状态机适配**
  - **目标文件**：`app/src/main/java/com/conime/ime/voice/VoiceInputController.kt`
  - **具体动作**：
    1. 在语音监听器接口中区分：
       - `onPartialResult(segmentId: Int, text: String)`
       - `onSegmentCommit(segmentId: Int, text: String)`（中途上屏，保持 `LISTENING` 状态）
       - `onFinalSessionComplete()`（松开空格且队列排空后真正退出 `RECOGNIZING` 回到 `IDLE`）
    2. 过滤过期 `segmentId` 的 `onPartialResult`，杜绝异步竞态导致已上屏文字被流式预览覆写。
    3. 引入 `VoiceText.kt` 与 `VoiceS2T.kt` 处理每个分段定稿的语言门禁、强制切分去句号及简繁转换。
  - **验收标准**：状态机在 `LISTENING -> 中途多次 SegmentCommit -> 松开空格 -> RECOGNIZING -> IDLE` 路径下无死锁。

- [ ] **V14：适配 `ConimeImeService.kt` 的 `InputConnection` 无缝分段上屏**
  - **目标文件**：`app/src/main/java/com/conime/ime/ConimeImeService.kt`
  - **具体动作**：
    1. 收到 `onPartialResult` 时，调用 `currentInputConnection?.setComposingText(text, 1)`。
    2. 收到 `onSegmentCommit` 时，先调用 `currentInputConnection?.commitText(text, 1)`（自动替换当前 composing 文本为定稿），随后立即将本地记录的 composing 状态置空，准备承接下一段 `onPartialResult`。
    3. 检查微信、QQ、Chrome、系统备忘录等输入框在连续多次 `commitText` 时的光标位置是否正确停留在文本末尾。
  - **验收标准**：在主流 App 中长按空格连续说话 40 秒，文字分批稳步上屏，无重复上屏、无光标乱跳。

- [ ] **V15：升级 Android 端 `VoicePanel.kt` 录音浮层分段视觉反馈**
  - **目标文件**：`app/src/main/java/com/conime/ime/voice/VoicePanel.kt`
  - **具体动作**：
    1. 统计本次长按会话累计已上屏字数。
    2. 当收到首个 `onSegmentCommit` 后，浮层副标题动态更新为「正在聆听…（已上屏 N 字）」，让用户在长按空格不松手的情况下清晰知道前文已经安全上屏。
  - **验收标准**：深色模式与浅色模式下浮层高度稳定，不引起键盘整体高度跳动。

---

## 阶段五：双端全量回归测试与文档同步

- [ ] **V16：补充 Android 端调试自测用例（`SelfTestActivity`）**
  - **目标文件**：`app/src/debug/java/com/conime/ime/SelfTestActivity.kt`
  - **具体动作**：
    1. 新增分段切分边界、强制切分去句号、简繁四模式下分段输出一致性的自动化断言测试。
  - **验收标准**：`adb shell am start -n com.conime.ime/.SelfTestActivity` 执行全部通过（0 差异）。

- [ ] **V17：双端极限场景真机压测**
  - **具体动作**：
    1. **场景 1（长演讲模式）**：连续朗读文章 60 秒不停顿，观察内存 PSS 波动与每 10 秒上屏延迟。
    2. **场景 2（碎句停顿模式）**：每说 3 秒停顿 0.8 秒，连续 5 句，验证自然停顿切分与标点完整性。
    3. **场景 3（快速点按误触）**：长按后 200ms 内松开，验证误触丢弃机制未被破坏。
    4. **场景 4（中途切走焦点）**：分段上屏 1 次后突然点击其他应用使输入框失焦，验证胶囊关闭、队列安全取消、不向新窗口误上屏。
  - **验收标准**：双端 4 个场景全部符合预期，无崩溃、无 ANR、无后台线程残留。

- [ ] **V18：同步更新项目文档与版本说明**
  - **目标文件**：`README.md`、`docs/windows-voice-architecture.md`、`CHANGELOG.md`
  - **具体动作**：
    1. 更新语音输入章节描述，注明已支持「VAD 自然停顿 + 10 秒滑窗自动分段上屏」，消除长语音识别延迟。
    2. 在 `CHANGELOG.md` 中记录本次架构改进详情。
  - **验收标准**：文档描述与实际代码行为 100% 一致。
