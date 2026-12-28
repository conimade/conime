# Conime 待办任务清单 (TASKS.md)

# Conime 双端形式化验证与状态机契约 TASKS.md

> **技术栈约束**：
> - **Rust 核心与协议层**：仅使用 **Verus**（放弃 Kani），通过 `#[cfg(verus_keep_ghost)]` 与生产交叉编译（`aarch64-linux-android` / `x86_64-pc-windows-msvc`）完全隔离。
> - **异步并发与生命周期层**：使用 **Quint** 对 Android（Kotlin）与 Windows（TSF/Tray）的跨线程/跨进程状态机进行模型检测。
> - **边界与胶水层**：使用 Kotlin `sealed interface` 强类型状态机 + `proptest` 属性模糊测试，严禁将 Verus 引入 JNI/COM 裸指针胶水代码。
> - **执行规范**：每次仅执行一个原子任务；修改 `rust/conime-core` 后必须确保现有 Android 差分测试（74,394 项）与 Windows `windows\build.ps1 -Test` 全部通过。

---

## 第一阶段：基础环境与条件编译隔离（Foundation）

- [ ] **T-FV-01：搭建仓库形式化验证目录与 CI/本地验证脚本**
  - **目标**：创建 `formal/`（存放 Quint 规约文件）与 `scripts/verify_formal.ps1` / `scripts/verify_formal.sh` 统一入口脚本。
  - **验收标准**：脚本可自动检测本地 `verus` 与 `quint` 可执行文件；未安装时输出清晰安装指引而不破坏正常 `build.cmd`。

- [ ] **T-FV-02：配置 `rust/conime-core` 的 Verus 条件编译隔离骨架**
  - **目标**：在 `rust/conime-core/Cargo.toml` 中配置 `verus_keep_ghost` 特性开关与 `vstd` 可选依赖，创建 `rust/conime-core/src/verified/mod.rs` 占位模块。
  - **验收标准**：执行 `.\gradlew.bat assembleDebug`（Android）与 `windows\build.ps1 -Test`（Windows）均能正常编译，零新增警告；运行 `verus` 检查 `src/verified/mod.rs` 通过。

- [ ] **T-FV-03：配置 `rust/conime-voice-protocol` 与 `conime-config` 的 Verus 隔离骨架**
  - **目标**：为 Windows 独占的管道协议与配置解析 crate 添加同样的 `verus_keep_ghost` 隔离配置。
  - **验收标准**：Windows 构建链路不受任何影响，两个 crate 均可独立接受 `verus` 命令行校验。

---

## 第二阶段：Rust 共享核心算法 Verus 证明（`rust/conime-core`）

- [ ] **T-FV-04：抽离并证明 `conime_core.bin` 头部与 Section 偏移边界计算**
  - **目标**：将二进制字典的 header 魔数校验、15 个 section 的 `(offset, len)` 边界计算抽离为 `verified::bin_bounds` 纯算术函数。
  - **Verus 证明性质**：在任意 `u64`/`usize` 切片长度和任意损坏字节输入下，计算出的切片区间 `[start..end]` 严格满足 `start <= end <= buf.len()`，且加法无整数溢出（`checked_add` 数学等价证明）。

- [ ] **T-FV-05：抽离并证明注音前缀二分查找索引算法**
  - **目标**：将注音前缀表的二分查找（Binary Search）索引定位逻辑抽离至 `verified::bopomofo_search`。
  - **Verus 证明性质**：在已排序前缀数组前置条件（`requires`）下，证明循环必然终止（`decreases`），且返回的区间 `[low, high)` 满足：区间内所有元素均匹配目标前缀，区间外均不匹配。

- [ ] **T-FV-06：抽离并证明简繁四模式（简体/繁体/繁简/简繁）集合不变式**
  - **目标**：将 `ScriptMode` 的候选集过滤（`is_allowed`）与上屏转换（`to_output`）核心逻辑抽离至 `verified::script_filter`。
  - **Verus 证明性质**：
    1. 「繁体」模式下过滤结果中数学上绝不包含任何纯简体字符（`!is_strictly_simplified`）。
    2. 「简体」模式下过滤结果中数学上绝不包含任何纯繁体字符（`!is_strictly_traditional`）。
    3. 相同模式与相同字符下转换函数具有严格确定性。

- [ ] **T-FV-07：证明 3 秒强制切分 400ms Overlap 文本去重合并算法**
  - **目标**：将双端共用的流式分段定稿重叠去重逻辑（suffix-prefix overlap deduplication）抽离至 `verified::overlap_merge`。
  - **Verus 证明性质**：证明任意两段字符串 `prev` 与 `next` 合并后，输出长度严格满足 `max(prev.len(), next.len()) <= out.len() <= prev.len() + next.len()`，绝不发生索引越界切片。

- [ ] **T-FV-08：证明学习词频排序权重更新的单调性与防溢出不变式**
  - **目标**：将用户选字后的词频自增与重排优先级计算逻辑抽离至 `verified::learning_rank`。
  - **Verus 证明性质**：高频使用字的新权重严格大于或等于旧权重（饱和加法 `saturating_add`），且不会因长期使用发生 `u32` 回绕归零导致常用字跌落至末尾。

---

## 第三阶段：Windows 独占核心 crate Verus 证明（`conime-voice-protocol` & `conime-config`）

- [ ] **T-FV-09：证明命名管道 IPC 帧头解析与序列化零崩溃**
  - **目标**：在 `rust/conime-voice-protocol` 中抽离帧长、帧类型（流式预览帧 / `SegmentCommit` 定稿帧 / 状态控制帧）的解码边界函数。
  - **Verus 证明性质**：证明面对半包、粘包、超大伪造长度帧头时，解码器仅返回 `Incomplete` 或 `InvalidFrame` 错误，绝不触发 `panic!` 或越界分配。

- [ ] **T-FV-10：证明 `settings.ini` 镜像配置解析器的安全降级不变式**
  - **目标**：在 `rust/conime-config` 中抽离键值解析与数值范围钳制（Clamp，如候选字大小 `14..=30`、经纬角标 `1..=8`）函数。
  - **Verus 证明性质**：证明无论配置文件被截断、包含乱码或越界数值，输出的配置结构体始终满足所有 UI 渲染与 TSF 状态机的合法值域不变式。

---

## 第四阶段：双端异步状态机 Quint 模型检测（`formal/`）

- [ ] **T-FV-11：建立 Android 端语音分段流水线与焦点切换 Quint 模型（`formal/android_voice_ime.qnt`）**
  - **目标**：建模 `VoiceInputController` 状态（`Idle`, `Listening`, `Finalizing`, `Canceled`）、`session_id`、300ms 预卷/尾音、700ms VAD 停顿、3 秒强制切分队列与 `InputConnection` 提交动作。
  - **Quint 验证不变式**：
    1. `NoCrossSessionCommit`：一旦 `session_id` 变更（焦点切换或收起键盘），迟到的 SenseVoice 后台定稿绝不执行 `commitText`。
    2. `NoStuckFinalizing`：任意组合的松开按键、取消或超时事件后，系统必能回到 `Idle` 状态（无死锁）。

- [ ] **T-FV-12：建立 Windows 端 `conime_tray` 与 TSF 命名管道状态同步 Quint 模型（`formal/windows_tsf_voice.qnt`）**
  - **目标**：建模 `conime_tray.exe`（右 Alt 按住/松开、VAD/3s 滑窗）与 `conime_tsf_impl.dll`（`ITfComposition` 生命周期、失焦自动取消、管道断连）的跨进程交互。
  - **Quint 验证不变式**：
    1. `CleanCompositionOnFocusLost`：宿主窗口失焦或管道断开后，TSF 组合文本状态必归零，不留残留未提交预览。
    2. `MonotonicCommittedCount`：分段提交（`SegmentCommit`）累计字数单调递增且不重复提交。

- [ ] **T-FV-13：建立 Windows TSF 实现 DLL 热重载（Hot-Reload）安全 Quint 模型（`formal/windows_hot_reload.qnt`）**
  - **目标**：建模稳定壳 `conime_tsf.dll` 在收到配置变更广播时卸载旧 `conime_tsf_impl_<hash>.dll` 并加载新版本的并发时序。
  - **Quint 验证不变式**：证明在正在输入注音或语音定稿过程中触发热重载，不会出现状态机双重激活或组件引用悬空。

---

## 第五阶段：Kotlin 强类型状态机重构与边界模糊测试（Hardening & Fuzzing）

- [ ] **T-FV-14：将 Android `VoiceInputController.kt` 重构为 `sealed interface` 强类型状态机**
  - **目标**：依据 `T-FV-11` 通过验证的 Quint 模型，用 Kotlin `sealed interface VoiceState` 与纯函数 `reduce(state, event)` 替换分散的布尔标志位，严格绑定 `sessionId` 令牌校验。
  - **验收标准**：代码状态转移与 `formal/android_voice_ime.qnt` 一一对应；真机测试长按空格说话期间快速切换输入框，零串框上屏。

- [ ] **T-FV-15：为 Android `VoiceText.kt` 与 `NativeCore.kt` 添加 Kotlin 契约与生命周期防线**
  - **目标**：在 `NativeCore.kt` 中使用原子状态与 `check(!closed)` 阻断销毁后的 JNI 调用；在 `VoiceText.kt` 中为语言门禁（丢弃非当前键盘语言结果）与密码框零学习规则添加后置契约断言。
  - **验收标准**：调试构建下触发非法状态转移立即抛出明确 `IllegalStateException` 而非 Native Crash。

- [ ] **T-FV-16：为 `rust/conime-jni` 句柄管理添加并发销毁安全性防护与 `proptest` 测试**
  - **目标**：确保 JNI 侧引擎句柄使用安全的引用计数/槽位表管理，并在 `rust/conime-core` 中引入 `proptest` 针对 CJK 扩展区汉字、超长注音串（>256 字符）与随机损坏字节流进行属性模糊测试。
  - **验收标准**：`cargo test` 运行 10,000 次随机生成属性用例全通过，零 Panic。

- [ ] **T-FV-17：全量回归验证（Android 差分测试 + Windows 测试套件）**
  - **目标**：运行 Android `SelfTestActivity` 全部 74,394 项差分测试与 `BenchmarkActivity` 性能基准，运行 Windows `windows\build.ps1 -Test`（`engine_tests` + `com_smoke`）。
  - **验收标准**：差分测试 0 差异；冷启动与四模式候选耗时无显著退化；双端构建与测试 100% 通过。

- [ ] **T-FV-18：更新 `AGENTS.md` 与 `README.md` 形式化验证维护规范**
  - **目标**：在 `AGENTS.md` 中写入“修改 `verified/` 模块必须同步通过 Verus 证明、修改语音状态机必须同步更新 `formal/*.qnt`”的硬性开发约束。
  - **验收标准**：文档清晰记录验证命令与目录职责，形成长期工程闭环。
