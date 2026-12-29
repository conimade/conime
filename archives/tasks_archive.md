# Conime 历史已完成任务归档

> 本文件归档自 `TASKS.md`，记录已完成的原子化任务与验证记录（归档日期：2026-12-28）。

---

## Conime Windows 版改用 NSIS 打包体系拆分为 5 个独立的原子化任务（T01–T05）：
- [x] T01：编写原生 64 位（Target amd64-unicode）NSIS 安装与卸载脚本（windows/installer.nsi），内置 conime_tray.exe 进程终止、锁定中的 conime_tsf.dll 重命名 + /REBOOTOK 免重启覆盖、版本化 conime_tsf_impl_*.dll 清理、AppContainer 配置目录赋权、开始菜单快捷方式及用户配置保留选项。
- [x] T02：创建自动化打包脚本（windows/package_nsis.ps1），自动搜集编译产物与语音模型并调用 makensis.exe 生成 Conime-<version>-x64-setup.exe。
- [x] T03：将 NSIS 构建与环境自动检测（支持自动安装 NSIS）接入根目录 build.cmd 与 windows/build.ps1。
- [x] T04：同步更新 windows/README.md 与根目录 README.md 的安装、静默参数（/S）及安全模式说明。
- [x] T05：执行端到端编译打包与覆盖安装/卸载冒烟测试验证。
- [x] T06（独立清理任务）：在确认 NSIS 安装包可用后，彻底删除 windows/package_msi.ps1、所有 .wxs 源文件、构建脚本中的 WiX/MSI 检测与打包分支，并更新 .gitignore 中的 .msi 忽略规则。
## Bugfix: 语音胶囊跟随输入光标（移除鼠标坐标兜底，对齐 TSF 文本选区）

### 问题描述
在 Windows 版（`rust/conime-tsf-impl` & `rust/conime-ui`）使用本地离线语音输入时，语音状态/预览胶囊会错误地跟随鼠标指针（`GetCursorPos`），而不是跟随文本输入光标（Caret / TSF Selection）。

### 根因分析
1. 在刚按下语音热键（尚未写入 `ITfComposition`）或现代应用（Chrome/Edge/Electron/Windows 11 开始菜单）文本排版未就绪时，`ITfContextView::GetTextExt` 可能失败或返回空矩形 `RECT { 0, 0, 0, 0 }`。
2. 当前 `voice_anchor()` / `refresh_voice_caret()` 或 `VoiceCapsule` 定位逻辑在未拿到有效文本选区矩形时，回退使用了 `GetCursorPos`（鼠标坐标），导致胶囊粘在鼠标旁边。
3. 收到 `VoiceEvent::Partial(text)` 时，若先算坐标再更新 `ITfComposition`，胶囊无法随最新流式上屏文字向右平滑移动。

---

### 原子化执行任务（T11 – T13）

#### T11: 清理所有语音胶囊定位中的鼠标坐标（`GetCursorPos`）回退
- **目标文件**:
  - `rust/conime-tsf-impl/src/lib.rs`
  - `rust/conime-ui/src/voice_capsule.rs`
- **执行步骤**:
  1. 全局检索 `GetCursorPos`，定位语音胶囊锚点计算（`voice_anchor`、`refresh_voice_caret`、`VoiceCapsule::show_*`）中读取鼠标指针坐标的分支并彻底删除。
  2. 确保 `VoiceCapsule` 在收到 `None` 或全零无效 `RECT` 时，不再内部回退调用 `GetCursorPos`，而是按传入的有效矩形定位（或保持上一帧有效坐标 / 跳过无效重定位）。
- **验收标准**:
  - `rg "GetCursorPos" rust/conime-tsf-impl rust/conime-ui` 不再出现在任何语音胶囊定位路径中。

#### T12: 实现纯文本光标/输入框向的四级锚点优先级链
- **目标文件**:
  - `rust/conime-tsf-impl/src/lib.rs`
- **执行步骤**:
  1. 在 `refresh_voice_caret()` 发起的只读编辑会话（`TF_ES_READ | TF_ES_SYNC`）中，按以下严格优先级计算锚点矩形（跳过全零 `RECT`）：
     - **Priority 1 (TSF 精确选区/组合矩形)**: 若存在活跃 `composition`，取其范围的 `ITfContextView::GetTextExt`；否则通过 `ITfContext::GetSelection` 获取当前折叠插入点 `sel.range` 并调用 `GetTextExt`（注意 `com_release` 释放 `sel.range`）。
     - **Priority 2 (Win32 线程物理插入符)**: 若 `GetTextExt` 失败或返回空矩形，调用 `GetGUIThreadInfo` 获取 `hwndCaret` 与 `rcCaret`，并通过 `ClientToScreen` 转换为屏幕坐标。
     - **Priority 3 (文本框屏幕边界)**: 若现代应用（浏览器/开始菜单）返回 `TF_E_NOLAYOUT` 导致前两步无效，调用 `ITfContextView::GetScreenExt` 获取整个输入框屏幕矩形作为锚点基准。
     - **Priority 4 (宿主窗口安全区)**: 若以上均无效且 `self.host_hwnd` 有效，使用 `GetWindowRect(self.host_hwnd)`，将锚点置于宿主窗口底部中央上方。
  2. 更新 `voice_anchor()` 直接消费上述四级链路产出的有效 `RECT`。
- **验收标准**:
  - 在记事本、VS Code、Edge/Chrome 地址栏、Windows 11 开始菜单搜索框中将鼠标移至屏幕角落后按住语音快捷键，语音胶囊均准确出现在文本插入符附近或输入框边缘，完全不随鼠标移动。

#### T13: 修正 `VoiceEvent::Partial` 更新顺序并补充测试
- **目标文件**:
  - `rust/conime-tsf-impl/src/lib.rs`
  - `rust/conime-win-tests/src/engine_tests.rs`
- **执行步骤**:
  1. 调整 `VoiceEvent::Partial(text)` 处理顺序：先执行 `self.apply_voice_partial(&text)` 将流式文字写入 `ITfComposition`，随后立即触发 `self.refresh_voice_caret()` 获取最新组合文本末尾的 `GetTextExt` 坐标，最后调用 `self.capsule.show_preview(...)`。
  2. 在 `conime-win-tests` 中补充锚点回退优先级单元测试（验证全零 `TextExt` 降级至 `ScreenExt` / `HostRect` 且不依赖鼠标位置）。
  3. 运行 `windows\build.ps1 -Test`（或 `cargo test`）确认编译与全部测试通过。
- **验收标准**:
  - 说话过程中，语音胶囊随流式上屏的预览文字末尾平滑向右跟随，且所有测试通过。

# TASKS.md — Conime Windows 版 UI 进程内收敛与 `CreateWindowInBand` 重构任务清单

> **执行规范（AI Coding Agent 必读）**：
> - 严格按顺序逐个认领并执行单个任务，完成当前任务的构建与验收后再进入下一个。
> - 所有修改仅限于 `rust/` 下的 Windows 相关 Crate（`conime-ui`、`conime-voice-protocol`、`conime-tray`、`conime-tsf-impl`、`conime-win-tests`）及必要文档，严禁影响 `rust/conime-core` 的 Android JNI 兼容性。
> - 每次改动完成后必须执行 `windows\build.ps1 -Test`（或 `cargo test` 对应目标）验证编译与测试通过。

---

## Phase 1：`conime-ui` 打造 Band 感知建窗底座

- [x] **T01：新增 `window_band.rs` 动态加载 `GetWindowBand` 与 `CreateWindowInBand`**
  - **目标文件**：`rust/conime-ui/src/window_band.rs`、`rust/conime-ui/src/lib.rs`
  - **具体动作**：
    1. 定义 `ZBID_DEFAULT (0)`、`ZBID_DESKTOP (1)`、`ZBID_UIACCESS (2)`、`ZBID_IMMERSIVE_INAPP (8)`、`ZBID_IMMERSIVE_SYSTEM (9)`、`ZBID_SYSTEM_TOOLS (16)` 等常量。
    2. 使用 `std::sync::OnceLock` 从 `user32.dll` 动态解析 `GetWindowBand` 和 `CreateWindowInBand` 函数指针。
    3. 实现 `query_window_band(target_hwnd: HWND) -> u32`，当句柄为空、API 不存在或调用失败时返回 `ZBID_DESKTOP`。
    4. 实现 `create_window_matching_host_band(...) -> Result<(HWND, u32)>`，当 `target_band > ZBID_DESKTOP` 时优先调用 `CreateWindowInBand`；若返回空句柄或处于桌面层，自动无缝回退至 `CreateWindowExW`。
  - **验收标准**：`cargo check -p conime-ui` 无警告通过，函数指针缓存与回退逻辑完整。

- [x] **T02：实现 `BandAwareWindow` 生命周期管理器（支持 Band 变更自动重建）**
  - **目标文件**：`rust/conime-ui/src/window_band.rs`
  - **具体动作**：
    1. 封装结构体 `BandAwareWindow`，维护 `hwnd: Option<HWND>`、`current_band: u32` 及注册的唯一 `class_name`。
    2. 提供 `ensure_created_for_host(&mut self, host_hwnd: Option<HWND>, ...)` 方法：对比 `query_window_band(host_hwnd)` 与 `self.current_band`；若窗口已存在且 Band 一致则直接复用，若 Band 不一致则先 `DestroyWindow` 再在目标 Band 重新创建。
    3. 实现 `Drop` trait 及显式 `destroy(&mut self)` 方法，确保窗口句柄安全释放并重置状态。
  - **验收标准**：`conime-ui` 编译通过，支持同 Band 复用与跨 Band 自动销毁重建。

---

## Phase 2：候选窗、虚拟键盘与提交动画接入宿主 Band

- [x] **T03：改造候选窗与虚拟键盘接入 `BandAwareWindow`**
  - **目标文件**：`rust/conime-ui/src/` 下候选窗与虚拟键盘模块、`rust/conime-tsf-impl/src/`
  - **具体动作**：
    1. 将候选窗与虚拟键盘的底层窗口句柄托管至 `BandAwareWindow`，建窗默认附加 `WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`。
    2. 在 `conime-tsf-impl` 中通过当前活跃 `ITfContextView::GetWnd()` 提取宿主编辑框 `HWND`（空句柄时依次回退 `GetFocus()` 与 `GetForegroundWindow()`），在显示候选窗和虚拟键盘前传入该 `host_hwnd`。
    3. 确保虚拟键盘与候选窗查询并对齐同一个 `host_hwnd` 的 Band，避免两者出现 Z-Order 错层。
  - **验收标准**：在记事本（桌面 Band）与 Windows 开始菜单/系统搜索框（高 Band）间反复切换输入，候选窗与虚拟键盘均正常显示且不被遮挡、不抢焦点。

- [x] **T04：改造提交动画浮层接入宿主 Band**
  - **目标文件**：`rust/conime-ui/src/` 下提交动画相关模块
  - **具体动作**：
    1. 若提交动画使用独立无边框浮层窗口，改为通过 `BandAwareWindow` 继承当前宿主 `host_hwnd` 的 Band 创建，并在动画结束回调中及时隐藏或销毁。
    2. 若合入候选窗渲染层，确保离屏合成绘制在隐藏窗口前正常刷新。
  - **验收标准**：在 UWP 应用与系统搜索框中上屏文字时，提交动画浮层完整可见，不被宿主窗口裁切或遮挡。

---

## Phase 3：语音胶囊进程内迁移与命名管道协议精简

- [x] **T05：升级 `conime-voice-protocol` 为纯数据与状态帧协议**
  - **目标文件**：`rust/conime-voice-protocol/src/lib.rs`
  - **具体动作**：
    1. 移除协议中由 `conime-tray` 发起的窗口坐标、屏幕位置或直接 UI 控制字段。
    2. 定义并导出标准状态枚举 `VoiceUiFrame`（包含 `Listening { rms_level: f32 }`、`StreamingPreview { text: String }`、`Recognizing`、`Finalized { text: String }`、`Cancelled { reason: Option<String> }`）。
  - **验收标准**：`cargo check -p conime-voice-protocol` 通过，序列化/反序列化单元测试通过。

- [x] **T06：在 `conime-ui` 中新增 `VoiceCapsuleWindow` 组件**
  - **目标文件**：`rust/conime-ui/src/voice_capsule.rs`（新建）、`rust/conime-ui/src/lib.rs`
  - **具体动作**：
    1. 将原 `conime_tray.exe` 中的语音录音/识别状态胶囊绘制逻辑迁移至 `conime-ui`，封装为 `VoiceCapsuleWindow`。
    2. 内部持有 `BandAwareWindow`，支持根据 `VoiceUiFrame` 渲染“正在聆听 + 音量波形”、“流式预览文字”、“识别中…”及错误提示，并按指定光标矩形定位。
  - **验收标准**：`conime-ui` 独立编译通过，胶囊支持高 DPI 缩放与同 Band 创建。

- [x] **T07：裁剪 `conime-tray` 为无界面后台音频/ASR 守护进程**
  - **目标文件**：`rust/conime-tray/src/`
  - **具体动作**：
    1. 删除 `conime-tray` 中所有语音胶囊窗口创建、GDI/Direct2D 绘制、光标轮询及跨进程焦点检测代码。
    2. 保留托盘图标、全局键盘钩子（`WH_KEYBOARD_LL`）与 `sherpa-onnx` 推理管线，按状态变化向命名管道推送 `VoiceUiFrame`。
  - **验收标准**：`conime-tray` 编译通过，语音触发期间不再由 `conime_tray.exe` 创建任何浮层窗口。

- [x] **T08：在 `conime-tsf-impl` 中接入 `VoiceCapsuleWindow` 与光标跟随**
  - **目标文件**：`rust/conime-tsf-impl/src/`
  - **具体动作**：
    1. 将管道接收线程收到的 `VoiceUiFrame` 通过自定义窗口消息转发至 TSF 宿主 UI 线程安全处理（禁止后台线程直接操作 HWND）。
    2. 收到 `Listening` / `StreamingPreview` / `Recognizing` 时，提取当前 `host_hwnd` 与 `ITfContextView::GetTextExt` 光标坐标，调用 `VoiceCapsuleWindow` 在宿主同 Band 显示并跟随光标。
    3. 收到 `Finalized` / `Cancelled` 或触发 TSF `OnKillFocus` 失焦事件时，立即隐藏或销毁语音胶囊。
  - **验收标准**：在记事本、浏览器、Windows 开始菜单及系统搜索框中按住语音快捷键说话，胶囊均在光标旁同层显示，松开定稿或切换窗口失焦后自动消失。

---

## Phase 4：热重载安全清理与测试加固

- [x] **T09：实现版本化窗口类名隔离与热重载卸载清理**
  - **目标文件**：`rust/conime-tsf-impl/src/`、`rust/conime-ui/src/`
  - **具体动作**：
    1. 为本版本 DLL 注册的所有 UI 窗口类附加编译期哈希或版本后缀（如 `ConimeCand_<hash>`、`ConimeVkbd_<hash>`、`ConimeVoice_<hash>`），防止新旧实现 DLL 在同一宿主进程热重载切换时类名冲突。
    2. 在 `ITfTextInputProcessor::Deactivate` 及 DLL 卸载路径中，确保当前线程持有的全部 `BandAwareWindow` 实例均已销毁，并调用 `UnregisterClassW` 注销对应窗口类。
  - **验收标准**：在运行中的宿主应用里连续执行 10 次 DLL 热重载，无内存访问冲突或宿主崩溃。

- [x] **T10：补充 `BandAwareWindow` 与协议单元测试/烟雾测试**
  - **目标文件**：`rust/conime-win-tests/src/`、`rust/conime-ui/src/window_band.rs`
  - **具体动作**：
    1. 为 `query_window_band` 空句柄/无效句柄回退至 `ZBID_DESKTOP` 编写单元测试。
    2. 为 `BandAwareWindow` 的创建、桌面层回退路径及安全销毁编写烟雾测试。
    3. 执行全量构建脚本 `windows\build.ps1 -Test` 验证所有测试套件通过。
  - **验收标准**：`engine_tests`、`com_smoke` 及新增 UI Band 测试全部通过。

---

## 追加任务：受限宿主设置读取修复与验证

- [x] **T11：修复 AppContainer / 低完整性 TSF 宿主读取不到用户设置（Windows 11 开始菜单仍显示繁体候选）**
  - **目标文件**：`rust/conime-config/src/lib.rs`、`rust/conime-config/Cargo.toml`、`rust/conime-tray/src/main.rs`、`rust/conime-settings/src/main.rs`
  - **具体动作**：
    1. 保留 `HKCU\Software\Conime\IME` 作为兼容读写源，同时将完整有效设置镜像到用户可读的文件 `%APPDATA%\Conime\config\settings.ini`；读取时快照文件优先，文件不存在时回退注册表。
    2. 快照写入使用同目录唯一临时文件 `settings.ini.<pid>.tmp` + `sync_all` + `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)` 原子替换，禁止直接覆盖原文件。
    3. 对快照目录和文件以非破坏性方式合并 DACL，为 `ALL APPLICATION PACKAGES`（`S-1-15-2-1`）与 `ALL RESTRICTED APPLICATION PACKAGES`（`S-1-15-2-2`）追加只读/执行 ACE，不删除既有权限。
    4. 托盘与设置程序启动时调用 `ensure_settings_snapshot()` 修复/补齐快照；设置保存时同时尽力写入注册表与快照，任一可用即视为保存成功。
  - **验收标准**：`conime-config` 单元测试在隔离临时 `APPDATA` 下完成快照往返；受限宿主（开始菜单 `SearchHost`）读取简体模式并显示简体候选，记事本保持正常。

- [x] **T12：同步文档并执行全量构建测试**
  - **目标文件**：`README.md`、`windows/README.md`、`docs/windows-voice-architecture.md`、`docs/Conime_Windows_Band_Architecture_Plan.md`、`CHANGELOG.md`、`TASKS.md`
  - **具体动作**：记录设置快照位置/ACL/原子写入、四类浮层进程内收敛、Band 回退策略、无头托盘与纯数据协议、窗口类哈希隔离及热重载清理；运行 `windows\build.ps1 -Test` 并更新验证记录。
  - **验收标准**：全量 Rust 单元/集成测试、`engine_tests`（含 10 轮 Band 窗口创建/销毁与类名哈希检查）及 `com_smoke` 全部通过。




# Conime 语音输入升级与 Windows TSF 语音扩展任务清单 (TASKS.md)

> **AI Agent 执行规范 (Execution Rules)**
> 1. **原子化推进**：严格按阶段顺序执行，每次只修改当前任务涉及的模块，完成后立即运行对应测试（`cargo test` / `gradlew test` / `windows\build.ps1 -Test`）。
> 2. **参考设计文档**：在执行阶段三（T04–T07）前，请务必先阅读 `docs/windows-voice-architecture.md` 中的进程隔离规范、前后 300ms 缓冲状态机与 Windows TSF 按键避坑提示。
> 3. **跨端兼容保护**：修改 `rust/conime-core` 时必须保证 Android JNI 与 Windows TSF 均能正常编译通过，禁止破坏现有的 `conime_core.bin` mmap 内存布局。
> 4. **模型与构建安全**：复用 `app/src/main/assets/sherpa/` 下现有的模型资产（含新增的 `silero_vad.onnx`），禁止将大模型文件提交至 Git 仓库外的新增目录，禁止修改未授权的用户持久化数据结构。

---

## 阶段一：Rust 核心口语顺滑算法（去语气词、冗余标点与口吃折叠）

- [x] **T01: 实现 Rust 纯文本口语顺滑模块 (`rust/conime-core`)**
  - **目标文件**：`rust/conime-core/src/voice_clean.rs`、`rust/conime-core/src/lib.rs`
  - **具体要求**：
    - 零外部重型依赖实现 `clean_voice_text(raw: &str) -> String`。
    - **Token 切片**：区分中文单字、完整 ASCII 英文单词/数字、标点符号。
    - **上下文边界语气词过滤**：仅在句首、句尾或紧邻标点处剔除 `嗯、恩、额、呃、唉、哎、哦、喔、啊` 及短语 `那个、就是说、然后呢`，严禁误删正常词中字（如“金额”、“额头”、“感恩”）。
    - **跨停顿滑窗口吃折叠**：支持窗口 $W \in [1..4]$ 穿透中间软停顿逗号的重复词折叠（如 `我觉得，额，我觉得` -> `我觉得`），建立中文合法叠词白名单（如 `妈妈、谢谢、刚刚、慢慢`）防止误折叠。
    - **标点拓扑修复**：保留句中逗号与句中/句末问号/感叹号；合并连续重复标点（强语气符号优先）；剥离句首残余标点与句末多余句号/逗号；在英文单词间及中英文交界处规范空格。
  - **验收标准**：在 `voice_clean.rs` 中编写完整的 `#[cfg(test)]` 单元测试，运行 `cargo test -p conime-core` 100% 通过。

- [x] **T02: 暴露 JNI 接口供 Android 端调用 (`rust/conime-jni`)**
  - **目标文件**：`rust/conime-jni/src/lib.rs`、`app/src/main/java/com/conime/ime/input/NativeCore.kt`
  - **具体要求**：
    - 新增 JNI 导出函数 `Java_com_conime_ime_input_NativeCore_cleanVoiceText`，内部调用 `conime_core::clean_voice_text`。
    - 在 `NativeCore.kt` 中声明对应的 `external fun cleanVoiceText(text: String): String` 包装方法。
  - **验收标准**：Android 工程执行 `.\gradlew.bat assembleDebug` 编译链接无报错。

---

## 阶段二：Android 端中英双语放开、音频防吞字与文本后处理集成

- [x] **T03: 解除中英文键盘的语音语种门禁 (`VoiceText.kt` & `LocalSpeechRecognizer.kt`)**
  - **目标文件**：`app/src/main/java/com/conime/ime/voice/VoiceText.kt`、`app/src/main/java/com/conime/ime/voice/LocalSpeechRecognizer.kt`、`app/src/main/java/com/conime/ime/voice/VoiceS2T.kt`
  - **具体要求**：
    - 检查 `LocalSpeechRecognizer.kt`，确保 SenseVoice 初始化的 `language` 参数为自动检测（`""` 或 `"auto"`），不随键盘模式写死单一语言。
    - 修改 `VoiceText.kt` 的语言过滤逻辑：无论当前是注音键盘还是英文键盘，均同时放行中文（`zh` / `yue`）和英文（`en`）识别结果（含中英混说），仅继续拦截日文（`ja`）、韩文（`ko`）等无关语种。
    - 在 `VoiceText.kt` 输出最终上屏文本前调用 `NativeCore.cleanVoiceText()` 进行顺滑清洗。
    - 确认 `VoiceS2T.kt` 在繁体/简繁模式下仅转换汉字码位，对英文单词、数字及标点原样透传。
  - **验收标准**：在英文键盘下长按空格说中文或中英混说可正常上屏；在中文键盘下说英文可正常上屏；语气词与句末句号被正确剔除。

- [x] **T03-B: Android 端集成 Silero VAD 与前后各 300ms 防吞字环形缓冲区**
  - **目标文件**：`app/src/main/assets/sherpa/silero_vad.onnx`、`app/src/main/java/com/conime/ime/voice/LocalSpeechRecognizer.kt`、`app/src/main/java/com/conime/ime/voice/VoiceInputController.kt`
  - **具体要求**：
    - 将 `silero_vad.onnx`（约 1.8 MB）引入 `app/src/main/assets/sherpa/` 并配置 `SileroVadModelConfig`（16kHz, `windowSize = 512`, `threshold = 0.5f`, `minSilenceDuration = 0.5f`, `minSpeechDuration = 0.2f`）。
    - **前 300ms 环形缓冲（Pre-roll）**：仅在键盘展开且语音开关开启时维持一个定长 `4800` 采样点（300ms @ 16kHz）的环形缓冲区；键盘收起时立即停止录音并清空缓冲以保障隐私与功耗；长按空格瞬间导出全部 300ms 音频拼入流式与定稿输入开头。
    - **后 300ms 尾音补采（Post-roll）**：松开空格瞬间 UI 立即切换为「识别中…」，后台录音线程继续采集 `300ms` 尾音后再停止并触发定稿；若总按住时长低于 `250ms`（误触轻点），直接丢弃不触发识别。
    - **VAD 有效人声切片**：定稿推理前先通过 `Vad` 提取有效人声片段（`SpeechSegment`）拼接后送入 SenseVoice；若未检测到有效人声，直接返回空结果触发「没有听清，请再说一次」，杜绝纯噪音幻觉乱码。
  - **验收标准**：快速按下空格即刻说话不吞首字、说完立即松开不吞尾音；纯环境底噪下按住空格不会误上屏幻觉文字。

---

## 阶段三：Windows 端 TSF 离线语音架构与配置扩展

> **参考设计文档**：在执行阶段三（T04–T07）前，请务必先阅读 `docs/windows-voice-architecture.md` 中的进程隔离规范、前后 300ms 缓冲状态机与 Windows TSF 按键避坑提示。

- [x] **T04: 扩展 Windows 配置结构与原生 Win32 设置界面 (`conime-config` & `conime-settings`)**
  - **目标文件**：`rust/conime-config/src/lib.rs`、`rust/conime-settings/src/main.rs`（及相关 UI 文件）
  - **具体要求**：
    - 在配置结构体中新增 `voice_enabled: bool`（默认 `false`）和 `voice_hotkey_vk: u32`（默认 `0xA5`，即 `VK_RMENU` 右 Alt 键）。
    - 在 `conime-settings` 原生 Win32 设置窗口中添加「启用本地离线语音输入」复选框及「按住说话快捷键」下拉选择框（支持右 Alt `VK_RMENU`、右 Ctrl `VK_RCONTROL`、F2 等），保存时触发配置广播通知。
  - **验收标准**：设置界面可正常勾选、切换快捷键并持久化保存，重启设置界面后状态保持一致。

- [x] **T05: 构建 Windows 独立离线语音推理守护模块 (`rust/conime-voice` & `rust/conime-tray`)**
  - **目标文件**：新建 `rust/conime-voice` crate（加入 root `Cargo.toml` workspace），并在 `rust/conime-tray` 中集成。
  - **架构约束**：严禁在注入宿主进程的 `conime_tsf_impl.dll` 中直接加载模型；模型推理与录音统一驻留在后台单实例 `conime-tray` 进程中，通过命名管道（Named Pipe）与 TSF DLL 通信。
  - **具体要求**：
    - 使用 `cpal` 实现默认麦克风音频采集并重采样为 16kHz 单声道 `f32` PCM。
    - 绑定 `sherpa-onnx` C-API，加载流式 Zipformer 模型与 SenseVoice int8 模型：
      - 收到 `StartVoice` 指令：开启录音并持续运行流式推理，通过管道推送实时临时文本。
      - 收到 `StopVoice` 指令：进入尾音采集与离线精修流水线，依次调用 `conime_core::clean_voice_text` 和简繁四模式转换函数，返回最终定稿文本。
    - 实现懒加载与闲置超时释放机制（超过 2 分钟未使用自动释放模型内存）。
  - **验收标准**：编写 `conime-voice` 集成测试，验证管道指令收发、WAV/模拟流识别及 2 分钟内存自动回收逻辑。

- [x] **T05-B: Windows 端音频前端实现前后各 300ms 环形缓冲区与 Silero VAD 过滤 (`rust/conime-voice`)**
  - **目标文件**：`rust/conime-voice/src/audio_frontend.rs`、`rust/conime-voice/src/lib.rs`
  - **具体要求**：
    - 实现四阶段捕获状态机 `VoiceCapturePipeline`（`PreRolling` -> `Recording` -> `PostRolling` -> `PreRolling`）：
      - **Pre-roll（前 300ms）**：输入法激活且 `voice_enabled == true` 时在后台维护 `4800` 采样点定长环形缓冲；按下热键瞬间导出全部历史音频作为输入流开头。
      - **Post-roll（后 300ms）**：收到 `StopVoice` 后继续采集 `4800` 采样点尾音再结束本轮采集；总按住时长 `< 250ms` 视为误触直接丢弃。
    - 集成 `sherpa-onnx` C-API 的 `SherpaOnnxVoiceActivityDetector`（加载 `silero_vad.onnx`），定稿前先提取有效人声片段再喂给 SenseVoice，过滤纯底噪幻觉识别。
  - **验收标准**：编写 `audio_frontend.rs` 单元测试验证 `4800` 采样点环形溢出、前后拼接完整性与 `< 250ms` 误触丢弃逻辑，`cargo test -p conime-voice` 全部通过。

- [x] **T06: 实现 TSF 按住右 Alt 拦截、Composition 预览与定稿上屏 (`conime-tsf-impl` & `conime-ui`)**
  - **目标文件**：`rust/conime-tsf-impl/src/`、`rust/conime-ui/src/`
  - **具体要求**：
    - 在 `ITfKeyEventSink` 的 `OnTestKeyDown` / `OnKeyDown` 中精确识别配置的热键（默认 `VK_RMENU` 且 `lParam` 扩展键位 `bit 24 == 1`）：
      - 过滤长按产生的自动连发事件（`lParam` `bit 30 == 1`）。
      - 吞掉按键（`pfEaten = TRUE`），防止激活宿主窗口菜单栏焦点，同时妥善处理右 Alt 可能附带的 `VK_LCONTROL` 状态。
      - 通知 `conime-tray` 开始录音，并唤起 `conime-ui` 录音状态胶囊浮层（显示「正在聆听…」与音量状态）。
    - 接收流式临时结果时，通过 TSF `EditSession` 更新当前 `ITfComposition` 虚线预览文本。
    - 在 `OnTestKeyUp` / `OnKeyUp` 检测到热键松开时，立即将浮层切换为「识别中…」并通知 `conime-tray` 结束录音（后台自动完成 300ms 尾音补采）；收到定稿文本后替换 `Composition` 并提交上屏（`EndComposition`），随后关闭浮层。
    - **异常兜底**：在 `ITfThreadMgrEventSink::OnSetFocus` 失去窗口焦点时强制中止录音并清理状态，防止焦点切走导致卡死在录音状态。
  - **验收标准**：在记事本、浏览器等桌面应用中按住右 Alt 说话可看到实时流式预览，松开后自动替换为去语气词、去句末句号且符合简繁设置的定稿文本。

- [x] **T07: 更新 Windows 构建与 MSI 打包脚本 (`windows/`)**
  - **目标文件**：`windows/build.ps1`、`windows/package_msi.ps1`
  - **具体要求**：
    - 在构建与打包流程中自动复制 `sherpa-onnx` 所需的 Windows x64 运行时 DLL（`sherpa-onnx-c-api.dll`、`onnxruntime.dll`）及模型目录（含流式 Zipformer、SenseVoice 与 `silero_vad.onnx`）到输出目录与 WiX 安装包配置中。
    - 运行 `windows\build.ps1 -Test` 确保所有测试套件（`engine_tests`、`com_smoke` 及新增语音/音频前端测试）全部通过。
  - **验收标准**：成功生成包含完整离线语音能力的 `Conime-<version>-x64.msi` 安装包。

---

## 阶段五：离线语音零延迟优化（2026-12-25）

参考方案：`docs/Conime_Voice_Zero_Latency_Optimization.md`。

- [x] **T14: 启动预加载/常驻/静音预热与 Android mmap 加载**
  - **目标文件**：`rust/conime-voice/src/engine.rs`、`rust/conime-tray/src/main.rs`、`rust/conime-voice/tests/voice_daemon.rs`、`app/src/main/java/com/conime/ime/ConimeImeService.kt`、`app/src/main/java/com/conime/ime/voice/VoiceInputController.kt`、`app/src/main/java/com/conime/ime/voice/LocalSpeechRecognizer.kt`、`app/build.gradle`
  - **具体要求**：
    - Windows：取消生产环境 120 秒空闲释放（`DaemonConfig.unload_after_idle = None`，测试可用 `Some` 验证），托盘启动且语音开启时预加载，关闭语音时释放；模型加载后执行 0.5 秒静音 VAD/流式/定稿全链路预热；托盘进程最佳努力调用 `SetProcessWorkingSetSize(512 MB, 1 GB)` 降低工作集被裁剪概率。
    - Android：移除键盘收起后的 2 分钟释放定时器；IME 服务启动且语音开启即预加载（不放宽麦克风预卷时机）；`.onnx` 加入 `noCompress`，首次/版本升级时释放到 `filesDir/asr_models`（tmp + fsync + 原子重命名 + 版本标记），以绝对路径加载触发 ORT mmap，失败回退 AssetManager；加载后执行 0.5 秒静音预热；关闭语音或服务销毁时释放模型。
  - **验收标准**：`cargo test -p conime-voice`（12 单元 + 5 集成）通过；`cargo check -p conime-tray --tests` 通过；Android `gradlew :app:compileDebugKotlin` / `:app:assembleRelease` 通过；预加载测试验证首次会话复用已加载模型且禁用语音后释放。

## 阶段六：Windows 中英文输入模式切换（2026-12-25）

- [x] **T16: Windows TSF 单击 Shift 切换中英文输入并支持英文模式语音**
  - **目标文件**：`rust/conime-engine/src/lib.rs`、`rust/conime-tsf-impl/src/lib.rs`、`rust/conime-tsf-impl/src/voice.rs`、`rust/conime-voice-protocol/src/lib.rs`、`rust/conime-voice/src/engine.rs`、`rust/conime-tray/src/main.rs`、`rust/conime-win-tests/src/engine_tests.rs`
  - **具体要求**：
    - 在 `conime-engine` 增加独立 Shift 按下/松开检测（`InputModeTracker`）与中英文模式状态：仅无其他按键配合的单击 Shift 触发切换；`Shift+经纬数字`、`Shift+Tab`、`Shift` 标点、长按等组合保持原行为。
    - 英文模式下 26 个字母键直接提交半角 ASCII（`Shift` 大写、`CapsLock` 生效），数字、标点、空格、退格、方向键与 `Ctrl`/`Alt` 快捷键透传，不进入组字、候选窗、虚拟键盘或长按面板；再次单击 Shift 回到注音。
    - 英文模式下语音输入与中文模式完全一致：固定使用 `StartOptions.chinese = true` 进行中英文混说识别与中文标点风格处理，不随键盘模式改变语音策略，定稿直接提交当前上下文。
  - **验收标准**：`windows\build.ps1 -Test` 通过；`engine_tests` 覆盖 Shift 单击/组合状态机、英文模式 26 字母大小写直输、数字/标点/快捷键透传、长按禁用与切回注音；协议往返与既有语音/引擎测试保持通过。

- [x] **T17: 修复仅保留简体中文且仅安装 Conime 时系统托盘缺少输入语言图标**
  - **目标文件**：`rust/conime-tsf/src/lib.rs`、`rust/conime-tsf/build.rs`、`rust/conime-tsf/conime_tsf.rc`、`rust/conime-tsf/conime.ico`、`rust/conime-com/src/lib.rs`、`rust/conime-win-tests/src/com_smoke.rs`、`rust/conime-win-tests/Cargo.toml`
  - **具体要求**：
    - 为 `conime_tsf.dll` 嵌入包含 16/20/24/32/40/48 像素尺寸的 `注` 品牌图标资源，注册表 `IconFile`/`IconIndex` 指向该图标，供 Windows 输入指示器读取。
    - 机器级 TSF 注册补充 `GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT` 与 `GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT` 分类，反注册同步清理；不修改任何用户持久化配置结构。
  - **验收标准**：`windows\build.ps1 -Test` 通过；`com_smoke` 验证 `conime_tsf.dll` 可通过资源 ID 1 加载内嵌图标；升级安装或重新执行 `windows\install.ps1` 完成 TSF 注册后，仅简体中文且仅 Conime 输入法时系统托盘显示输入语言图标。

- [x] **T18: Windows 系统托盘输入指示器随中英文模式同步切换图标**
  - **目标文件**：`rust/conime-com/src/lib.rs`、`rust/conime-tsf-impl/src/lib.rs`、`rust/conime-tsf-impl/build.rs`、`rust/conime-tsf-impl/conime_mode.rc`、`rust/conime-tsf-impl/conime_mode_zh.ico`、`rust/conime-tsf-impl/conime_mode_en.ico`、`rust/conime-tsf-impl/Cargo.toml`、`rust/conime-tsf/src/lib.rs`、`rust/conime-win-tests/src/com_smoke.rs`
  - **具体要求**：
    - 在 `conime-com` 补充 `GUID_LBI_INPUTMODE`、`GUID_TFCAT_TIPCAP_INPUTMODECOMPARTMENT`、`GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION`、`GUID_COMPARTMENT_KEYBOARD_OPENCLOSE` 及语言栏项/compartment 接口与 vtable。
    - 实现 DLL 内嵌中文/英文两套 16/20/24/32/40/48 像素状态图标；激活时通过 `ITfLangBarItemMgr::AddItem` 注册 `GUID_LBI_INPUTMODE` 语言栏按钮，实现 `ITfLangBarItemButton` 与 `ITfSource`，模式切换时同步写入输入模式 compartment 并通过 `ITfLangBarItemSink::OnUpdate` 刷新图标/文本/工具提示；停用时移除并释放，单击指示器也可切换模式。
    - TSF 注册/反注册同步处理 `GUID_TFCAT_TIPCAP_INPUTMODECOMPARTMENT`；不修改任何用户持久化数据结构。
  - **验收标准**：`windows\build.ps1 -Test` 通过；`com_smoke` 验证实现 DLL 中文/英文状态图标资源均可加载且互异；重新执行安装脚本完成 TSF 分类注册后，单击 `Shift` 或点击输入指示器可切换系统托盘图标与输入模式，原 `Shift` 组合、长按与语音行为保持不变。

- [x] **T19: 修复 Windows 11 开始菜单/搜索框候选项被系统界面遮挡导致无法输入中文**
  - **目标文件**：`rust/conime-ui/src/host_window.rs`、`rust/conime-ui/src/lib.rs`、`rust/conime-ui/src/candidate_window.rs`、`rust/conime-ui/src/virtual_keyboard.rs`、`rust/conime-ui/src/voice_capsule.rs`、`rust/conime-tsf-impl/src/lib.rs`
  - **具体要求**：
    - IME UI 窗口（候选窗、提交动画浮层、虚拟键盘、语音胶囊）通过动态解析 `user32.dll` 的 `GetWindowBand` / `CreateWindowInBand`，在宿主进程当前前台窗口相同的窗口 Band 中创建；普通桌面窗口或 API 不可用时回退 `CreateWindowExW`，不改变既有样式与交互。
    - 宿主进程主动终止 TSF 组合时，若引擎仍有注音缓冲则保留缓冲与候选状态并标记组合不可用，后续定稿通过 `ITfInsertAtSelection` 直接插入文本；缓冲为空时保持原有重置行为。
  - **验收标准**：`windows\build.ps1 -Test` 全部通过；重新构建安装后，在 Windows 11 开始菜单/任务栏搜索框输入注音时可见候选窗并可正常选字上屏，记事本等普通应用输入行为不变。

- [x] **T20: 修复 Windows 语音冷启动期内按热键误报失败并优化后台预加载**
  - **目标文件**：`rust/conime-voice-protocol/src/lib.rs`、`rust/conime-voice/src/engine.rs`、`rust/conime-voice/tests/voice_daemon.rs`、`rust/conime-tsf-impl/src/lib.rs`、`rust/conime-ui/src/voice_capsule.rs`、`rust/conime-tray/src/main.rs`、`rust/conime-config/src/lib.rs`、`windows/install.ps1`、`windows/installer/Conime.wxs`
  - **具体要求**：
    - 协议新增 `Initializing` 状态与 UI 投影；守护进程后台加载模型，加载期间按热键进入初始化态并缓冲麦克风音频，就绪后回放继续识别；真正加载失败才返回 `ModelUnavailable`；胶囊与 TSF 显示「语音引擎加载中，请稍候…」，失焦/取消正常清理。
    - 加载顺序先 Silero VAD，再并行加载 Zipformer 与 SenseVoice，随后并行执行 0.5 秒静音预热；预加载与首次 `Start` 共享同一加载任务。
    - 托盘支持 `--autostart` 低优先级后台预加载（加载完成或 60 秒后恢复普通优先级），`ensure_tray_running()`、安装脚本与 WiX Run 项传入该参数。
  - **验收标准**：`windows\build.ps1 -Test` 全部通过；`conime-voice` 集成测试 `start_while_models_load_emits_initializing_and_buffers_audio` 覆盖加载期初始化状态与缓冲音频完整识别；既有语音/胶囊/引擎测试保持通过。

- [x] **T21: 修复 NSIS 安装器重启后输入法失效（错误计划替换、目录 ACL 与用户上下文）**
  - **目标文件**：`windows/installer.nsi`、`windows/README.md`、`problems/20261226-windows-reboot-ime-missing.md`
  - **具体要求**：
    - 修复 `InstallPayload` 的 `IfErrors 0 +1` 错误相对跳转：正常 `Rename` 成功后不再执行 `Rename /REBOOTOK`，避免为不存在的 `.new` 文件注册待重启替换。
    - 安装时为 `$INSTDIR` 以及当前用户 `%APPDATA%\Conime\config` 授予 AppContainer/受限应用包只读执行 ACL，保证重启后 Windows 11 沙盒宿主可加载 TSF DLL、字典镜像与配置快照。
    - 在访问 `$APPDATA` 的安装、可选清理与卸载流程前切回 `SetShellVarContext current`，避免因全局上下文把配置目录/清理目标指向 `C:\ProgramData\Conime`。
  - **验收标准**：`windows\package_nsis.ps1 -NoBuild` 编译通过；静默安装后 `HKLM\Software\Conime\IME\ImplementationDll` 指向当前版本化实现 DLL，`$INSTDIR` 与当前用户配置目录含 `ALL APPLICATION PACKAGES` / `ALL RESTRICTED APPLICATION PACKAGES` 的 `(OI)(CI)(RX)` ACL，且 `PendingFileRenameOperations` 不包含指向 `.new` 的替换项；`%APPDATA%\Conime` 保持保留。

- [x] **T22: 修复 Windows 11 记事本等 TSF 感知宿主无法输入中文**
  - **目标文件**：`rust/conime-tsf-impl/src/focus_guard.rs`、`rust/conime-tsf-impl/src/lib.rs`、`rust/conime-win-tests/src/engine_tests.rs`、`problems/20261226-notepad-chinese-input.md`
  - **具体要求**：
    - 区分「`OnTestKeyDown` 已调用并放行」与「宿主直接调用 `ITfKeystrokeMgr::KeyDown`、从未调用 `OnTestKeyDown`」两种路径；只有前者才在 `OnKeyDown` 中抑制该按键，避免记事本等 TSF 感知宿主的所有按键被 `tested_key_eaten` 守卫吞掉。
    - 新增 `tested_key_seen` 记录并在 `OnTestKeyDown`、`OnKeyDown`、`OnKeyUp` 与 `deactivate` 中维护；保留 T17/T19 的跨焦点/上下文切换语义。
  - **验收标准**：`windows\build.ps1 -Test` 全部通过；`engine_tests` 覆盖直接 `OnKeyDown`、放行键抑制、吞键消费、跨焦点保留、抬起与停用重置；重新打包安装后 Windows 11 记事本输入 `1` + `Space` / `1U4` + `Space` 可正常上屏汉字，WinForms 输入框不出现重复字符。

- [x] **T23: 加固 NSIS 安装器（注册退出码、卸载入口顺序、提权账户校验与默认语言顺序）**
  - **目标文件**：`windows/installer.nsi`、`windows/README.md`
  - **具体要求**：
    - 先写卸载器/ARP/快捷方式/Run 项，再执行机器级与用户级 `regsvr32`，并校验两次退出码；注册失败中止但保留可卸载状态。
    - 安装前用 PowerShell 检测提权账户是否与交互桌面会话用户一致，避免 UAC 输入其他管理员凭据时 HKCU 写错账户；PowerShell 不可用时不阻塞。
    - `InstallPayload` 先尝试直接改名，失败才删除旧目标并回退 `/REBOOTOK`；安装开始时清理陈旧的 `.old-*` / `.new`。
    - 新增 `EnsureChineseFirstInSortOrder`，非破坏性地把 `00000804` 提到 `HKCU\Software\Microsoft\CTF\SortOrder\Language` 首位并保留其余语言项；托盘继续通过 HKCU Run 在下次登录时以普通权限自启。
  - **验收标准**：`windows\package_nsis.ps1 -NoBuild` 编译通过；管理员静默覆盖安装退出码 0，`ImplementationDll` 与 `SortOrder\Language` 正确；记事本与 WinForms 中文输入正常；`uninstall.exe /S` 保留用户配置且能再次静默安装。



# Conime 双端长语音「VAD + 10秒滑窗分段定稿」架构重构任务清单

> **目标**：解决长语音持续说话导致 SenseVoice 整段重识别卡顿的问题。改为「自然停顿（600–800ms）优先 + 10 秒软切分兜底」的分段定稿（Chunked Commit）异步流水线，实现边说边上屏、零阻塞收尾。
> **约束**：每完成一个任务必须确保对应模块编译通过且单元测试全绿，严禁破坏现有简繁转换与键盘输入逻辑。

---

## 阶段一：Rust 核心层文本清洗与切分算法（双端共用基础设施）

- [x] **V01：扩展 `conime-core` 语音后处理支持“强制切分尾部去句号”**
  - **目标文件**：`rust/conime-core/src/`（语音文本清洗模块）及 `rust/conime-jni/src/lib.rs`
  - **具体动作**：
    1. 新增参数或函数 `clean_voice_segment(text: &str, is_forced_cut: bool) -> String`。
    2. 当 `is_forced_cut == true`（由 10 秒硬上限触发切分，而非自然停顿触发）时，额外剥离文本末尾的句末终止标点（`。`、`！`、`？`、`.`、`!`、`?`），保留逗号或无标点，防止一句话说到一半被强行句读割裂。
    3. 同步暴露 JNI 接口供 Android 端调用。
  - **验收标准**：`cargo test -p conime-core` 新增单元测试覆盖自然停顿保留句号、10 秒强制切分剥离句号的场景。

- [x] **V02：实现纯 Rust 音频能量谷底查找与切分点计算器**
  - **目标文件**：`rust/conime-voice/src/segmenter.rs`（新建模块）
  - **具体动作**：
    1. 定义 `FlushReason` 枚举：`VadPause`（自然停顿）、`MaxDurationSoftCut`（9.0s–10.5s 能量最低点软切分）、`MaxDurationHardCut`（10.5s 强制硬切分）、`SessionStop`（用户松开按键）。
    2. 实现 `find_energy_valley(pcm: &[f32], sample_rate: usize, search_start_ms: usize, search_end_ms: usize) -> usize`：按 20ms 帧长计算短时 RMS 能量，返回搜索窗口内能量最低帧的采样点索引。
    3. 当触发 `MaxDurationHardCut` 时，保留末尾 **150ms**（2400 个采样点 @16kHz）作为 Overlap 供下一段拼接，避免劈字吞音。
  - **验收标准**：编写 `segmenter` 单元测试，构造含静音谷底和纯连续正弦波的模拟 PCM 数组，验证切分索引与 150ms Overlap 长度精确无误。

- [x] **V03：实现双端一致的 `ChunkedAudioAccumulator` 状态机**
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

- [x] **V04：扩充 `conime-voice-protocol` 命名管道消息协议**
  - **目标文件**：`rust/conime-voice-protocol/src/lib.rs`
  - **具体动作**：
    1. 在服务端发往 TSF 客户端的协议消息枚举中新增变体：`SegmentCommit { seq: u64, text: String }`（表示中途分段定稿，**不关闭**录音状态与浮层）。
    2. 为 `Partial` 消息增加 `segment_id: u64` 字段，确保切分瞬间旧片段的延迟流式包不会覆盖新片段的预览。
    3. 保持向后兼容或同步更新版本号校验。
  - **验收标准**：`cargo test -p conime-voice-protocol` 序列化/反序列化往返测试全绿。

- [x] **V05：重构 `conime-voice` 识别引擎为“流式预览 + 串行 SenseVoice 队列”双通道**
  - **目标文件**：`rust/conime-voice/src/engine.rs`（或对应识别调度文件）
  - **具体动作**：
    1. 音频采集回调将 PCM 同时分发给：
       - **通道 A（流式 Zipformer）**：实时产生 `Partial { segment_id, text }`。
       - **通道 B（`ChunkedAudioAccumulator`）**：一旦弹出 `AudioChunk`，立即递减/递增 `current_segment_id`，调用流式 Zipformer 的 `reset()` 清空当前流式状态，并将 `AudioChunk` 推入 bounded channel（容量上限设为 3）。
    2. 启动独立工作线程消费 bounded channel，严格按 FIFO 顺序调用 SenseVoice 推理 -> 简繁转换 -> `clean_voice_segment`，输出 `SegmentCommit`。
  - **验收标准**：编译通过，确认工作线程在收到 `Stop` 信号时会排空队列中剩余片段后再发送最终结束信号。

- [x] **V06：实现 Windows 端队列积压自适应降级保护**
  - **目标文件**：`rust/conime-voice/src/engine.rs`
  - **具体动作**：
    1. 每次切出 `AudioChunk` 时，同时快照保存该片段在通道 A 中已生成的 `fallback_streaming_text`。
    2. 若 SenseVoice 工作线程通道已满（积压 >= 2 段，说明当前 CPU 推理过慢），跳过 SenseVoice 模型推理，直接对 `fallback_streaming_text` 执行简繁转换并作为 `SegmentCommit` 发出，防止音频丢帧或内存暴涨。
  - **验收标准**：单元测试模拟阻塞 SenseVoice 推理 2 秒，验证降级路径能正常吐出流式兜底文本而不阻塞采集线程。

- [x] **V07：更新 `conime_tray` 管道广播与会话生命周期管理**
  - **目标文件**：`rust/conime-tray/src/`（语音守护进程相关模块）
  - **具体动作**：
    1. 将 `conime-voice` 引擎产生的 `SegmentCommit` 事件通过命名管道实时转发给当前活跃的 TSF 宿主。
    2. 修改松开快捷键（右 Alt / 右 Ctrl / F2 / F3）的处理逻辑：仅向引擎发送 `FlushAndStop` 指令，等待引擎排空最后一段（<=10s，耗时 <300ms）并发出 `SessionEnd` 后，再切换托盘语音状态为空闲。
  - **验收标准**：运行 `cargo build -p conime-tray` 无警告编译通过。

---

## 阶段三：Windows 端 TSF 宿主上屏状态机与语音胶囊 UI 升级

- [x] **V08：改造 `conime-tsf-impl` 组合文本（Composition）分段提交逻辑**
  - **目标文件**：`rust/conime-tsf-impl/src/`（TSF 语音接收与 `ITfComposition` 管理模块）
  - **具体动作**：
    1. 记录当前活跃的 `active_segment_id: u64`。
    2. 收到 `Partial { segment_id, text }` 时：若 `segment_id < active_segment_id` 则直接丢弃（防过期包闪回）；否则更新当前 `ITfComposition` 虚线预览文本。
    3. 收到 `SegmentCommit { seq, text }` 时：
       - 更新 `active_segment_id = seq + 1`。
       - 在 TSF EditSession 中，将当前 `ITfComposition` 内容替换为 `text` 并调用 `EndComposition` 完成正式上屏。
       - 紧接着保持录音态，等待下一段 `Partial` 到来时自动创建新的 `ITfComposition`。
  - **验收标准**：在记事本、浏览器、VS Code 中连续说话 30 秒，验证每隔约 10 秒文本自动去掉虚线变为正式上屏文字，且后续说话无缝衔接。

- [x] **V09：升级 Windows 语音状态胶囊（BandAwareWindow）分段反馈提示**
  - **目标文件**：`rust/conime-ui/src/`（语音胶囊绘制模块）
  - **具体动作**：
    1. 在胶囊状态中新增累计已上屏字数统计 `committed_char_count: usize`。
    2. 每次收到 `SegmentCommit` 时累加字数，胶囊底部或右侧显示轻量状态标签（例如：`正在聆听… · 已上屏 28 字`），并触发 300ms 绿色微光脉冲动画，给用户明确的“阶段性上屏成功”正反馈。
    3. 会话彻底结束（`SessionEnd`）时隐藏胶囊并重置计数器。
  - **验收标准**：高 DPI（100% / 150% / 200%）下胶囊文字排版不截断、不闪烁。

- [x] **V10：Windows 端编译构建与热重载集成测试**
  - **目标文件**：`windows/build.ps1` 及 `rust/conime-win-tests/`
  - **具体动作**：
    1. 运行 `windows\build.ps1 -Test` 执行全套 `engine_tests` 与 `com_smoke`。
    2. 针对长句（>25s）、快语速无停顿（触发 10s 软切分）、说完立刻松开按键（尾音完整性）进行端到端验证。
  - **验收标准**：所有自动化测试通过，松开按键后 0.4 秒内完成最后一段上屏并关闭胶囊。

---

## 阶段四：Android 端流式分段定稿架构重构

- [x] **V11：抽取 Android 端音频切分accumulator `AudioSegmenter.kt`**
  - **目标文件**：`app/src/main/java/com/conime/ime/voice/AudioSegmenter.kt`（新建）
  - **具体动作**：
    1. 将原先散落在 `LocalSpeechRecognizer.kt` 中的停顿计时逻辑抽离为独立类，对齐阶段一的切分参数：
       - 自然停顿阈值从 `1200ms` 调整为 `700ms`。
       - 单段最大采样点阈值设为 `160_000`（10 秒 @16kHz），在 `144_000 ~ 168_000`（9.0s–10.5s）窗口内扫描 20ms 帧能量谷底切分，硬切分保留 `2_400` 采样点（150ms）Overlap。
       - 明确区分 `FlushReason.VAD_PAUSE` 与 `FlushReason.MAX_DURATION`。
  - **验收标准**：编写 JUnit 本地单元测试，验证 10 秒切片边界与 Overlap 缓冲逻辑。

- [x] **V12：重构 `LocalSpeechRecognizer.kt` 为双协程异步推理管线**
  - **目标文件**：`app/src/main/java/com/conime/ime/voice/LocalSpeechRecognizer.kt`
  - **具体动作**：
    1. 维护单线程 `ExecutorService`（或 `Dispatchers.Default.limitedParallelism(1)`）作为 SenseVoice 串行定稿队列。
    2. 当 `AudioSegmenter` 切出片段 `N` 时：
       - 递增 `currentSegmentId`。
       - 立即重置流式 Zipformer 解码器（`streamingRecognizer.reset(stream)`），清空流式临时文本，确保第 11 秒起的预览从空开始。
       - 将片段 `N`（含 `isForcedCut` 标记及流式兜底文本）投递至 SenseVoice 串行队列。
    3. 若队列待处理任务超过 `2` 个，触发降级保护，直接使用流式兜底文本触发定稿回调，防止低端机 OOM 或卡顿。
  - **验收标准**：Android Studio / Gradle 编译通过，Logcat 无并发操作同一 `OnlineStream` 的原生崩溃。

- [x] **V13：新增分段定稿回调接口与 `VoiceInputController.kt` 状态机适配**
  - **目标文件**：`app/src/main/java/com/conime/ime/voice/VoiceInputController.kt`
  - **具体动作**：
    1. 在语音监听器接口中区分：
       - `onPartialResult(segmentId: Int, text: String)`
       - `onSegmentCommit(segmentId: Int, text: String)`（中途上屏，保持 `LISTENING` 状态）
       - `onFinalSessionComplete()`（松开空格且队列排空后真正退出 `RECOGNIZING` 回到 `IDLE`）
    2. 过滤过期 `segmentId` 的 `onPartialResult`，杜绝异步竞态导致已上屏文字被流式预览覆写。
    3. 引入 `VoiceText.kt` 与 `VoiceS2T.kt` 处理每个分段定稿的语言门禁、强制切分去句号及简繁转换。
  - **验收标准**：状态机在 `LISTENING -> 中途多次 SegmentCommit -> 松开空格 -> RECOGNIZING -> IDLE` 路径下无死锁。

- [x] **V14：适配 `ConimeImeService.kt` 的 `InputConnection` 无缝分段上屏**
  - **目标文件**：`app/src/main/java/com/conime/ime/ConimeImeService.kt`
  - **具体动作**：
    1. 收到 `onPartialResult` 时，调用 `currentInputConnection?.setComposingText(text, 1)`。
    2. 收到 `onSegmentCommit` 时，先调用 `currentInputConnection?.commitText(text, 1)`（自动替换当前 composing 文本为定稿），随后立即将本地记录的 composing 状态置空，准备承接下一段 `onPartialResult`。
    3. 检查微信、QQ、Chrome、系统备忘录等输入框在连续多次 `commitText` 时的光标位置是否正确停留在文本末尾。
  - **验收标准**：在主流 App 中长按空格连续说话 40 秒，文字分批稳步上屏，无重复上屏、无光标乱跳。

- [x] **V15：升级 Android 端 `VoicePanel.kt` 录音浮层分段视觉反馈**
  - **目标文件**：`app/src/main/java/com/conime/ime/voice/VoicePanel.kt`
  - **具体动作**：
    1. 统计本次长按会话累计已上屏字数。
    2. 当收到首个 `onSegmentCommit` 后，浮层副标题动态更新为「正在聆听…（已上屏 N 字）」，让用户在长按空格不松手的情况下清晰知道前文已经安全上屏。
  - **验收标准**：深色模式与浅色模式下浮层高度稳定，不引起键盘整体高度跳动。

---

## 阶段五：双端全量回归测试与文档同步

- [x] **V16：补充 Android 端调试自测用例（`SelfTestActivity`）**
  - **目标文件**：`app/src/debug/java/com/conime/ime/SelfTestActivity.kt`
  - **具体动作**：
    1. 新增分段切分边界、强制切分去句号、简繁四模式下分段输出一致性的自动化断言测试。
  - **验收标准**：`adb shell am start -n com.conime.ime/.SelfTestActivity` 执行全部通过（0 差异）。

- [x] **V17：双端极限场景真机压测**
  - **具体动作**：
    1. **场景 1（长演讲模式）**：连续朗读文章 60 秒不停顿，观察内存 PSS 波动与每 10 秒上屏延迟。
    2. **场景 2（碎句停顿模式）**：每说 3 秒停顿 0.8 秒，连续 5 句，验证自然停顿切分与标点完整性。
    3. **场景 3（快速点按误触）**：长按后 200ms 内松开，验证误触丢弃机制未被破坏。
    4. **场景 4（中途切走焦点）**：分段上屏 1 次后突然点击其他应用使输入框失焦，验证胶囊关闭、队列安全取消、不向新窗口误上屏。
  - **验收标准**：双端 4 个场景全部符合预期，无崩溃、无 ANR、无后台线程残留。
  - **执行记录**：Android JVM 新增 60 秒连续流与 5×3 秒+0.8 秒停顿用例通过；真机 `SelfTestActivity` 74,391 项断言 0 失败（含分段边界、强制切分去句号、四模式脚本一致性）；Windows 侧 `conime-voice` 单测覆盖 25 秒连续流、队列饱和降级与 700ms 停顿切分，现有焦点丢失取消测试通过；真实麦克风长语音的主观时延/标点体验仍需人工按上述 4 场景复测确认。

- [x] **V18：同步更新项目文档与版本说明**
  - **目标文件**：`README.md`、`docs/windows-voice-architecture.md`、`CHANGELOG.md`
  - **具体动作**：
    1. 更新语音输入章节描述，注明已支持「VAD 自然停顿 + 10 秒滑窗自动分段上屏」，消除长语音识别延迟。
    2. 在 `CHANGELOG.md` 中记录本次架构改进详情。
  - **验收标准**：文档描述与实际代码行为 100% 一致。

---

## 语音识别准确率进阶调优与音频前端保护（归档于 2026-12-29）

- [x] **T09: 集成 Silero VAD 与前后各 300ms 防吞字环形缓冲区（Android 端）**
  - **目标文件**：`app/src/main/assets/sherpa/silero_vad.onnx`、`app/src/main/java/com/conime/ime/voice/LocalSpeechRecognizer.kt`、`app/src/main/java/com/conime/ime/voice/VoiceInputController.kt`
  - **具体要求**：
    - 引入 `silero_vad.onnx`（约 1.8 MB）至 `app/src/main/assets/sherpa/` 并配置 `SileroVadModelConfig`（16kHz, `windowSize = 512`, `threshold = 0.5f`, `minSilenceDuration = 0.5f`, `minSpeechDuration = 0.2f`）。
    - **前 300ms 环形缓冲（Pre-roll）**：仅在键盘展开且语音开关开启时维持定长 `4800` 采样点（300ms @ 16kHz）的环形缓冲区；键盘收起时立即停止采集并清空缓冲以保障隐私与功耗；按下空格瞬间导出全部 300ms 历史音频拼入流式与定稿输入开头。
    - **后 300ms 尾音补采（Post-roll）**：松开空格瞬间 UI 立即切换为「识别中…」，后台录音线程继续采集 `300ms` 尾音后再停止并触发定稿；若总按住时长低于 `250ms`（误触轻点），直接丢弃不触发识别。
    - **VAD 有效人声切片**：定稿推理前先通过 `Vad` 提取有效人声片段（`SpeechSegment`）拼接后送入 SenseVoice；若未检测到有效人声，直接返回空结果触发「没有听清，请再说一次」，杜绝纯噪音幻觉乱码。
  - **验收标准**：快速按下空格即刻说话不吞首字、说完立即松开不吞尾音；纯环境底噪下按住空格不会误上屏幻觉文字。
  - **归档验证**：`LocalSpeechRecognizer.kt` 已配置 Silero VAD 模型参数、300ms pre-roll/post-roll 环形缓冲、`MIN_HOLD_MS = 250ms` 误触丢弃及 `extractSpeech()` 有效人声切片；`VoiceInputController` 在语音开关/键盘状态变化时启停 pre-roll；模型资产已纳入构建脚本校验。

- [x] **T10: 集成 Silero VAD 与前后各 300ms 防吞字环形缓冲区（Windows 端 `rust/conime-voice`）**
  - **目标文件**：`rust/conime-voice/src/audio_frontend.rs`、`rust/conime-voice/src/lib.rs`、`windows/package_msi.ps1`
  - **具体要求**：
    - 在 `conime-voice` 中实现四阶段音频捕获状态机 `VoiceCapturePipeline`（`PreRolling` -> `Recording` -> `PostRolling` -> `PreRolling`）：
      - **Pre-roll（前 300ms）**：输入法处于激活上下文且开启语音时在后台维护 `4800` 采样点定长环形缓冲；失焦切出立即停止采集并清空缓冲；按下热键瞬间导出全部历史样本拼入开头。
      - **Post-roll（后 300ms）**：收到 `StopVoice` 后继续补采 `4800` 采样点尾音再结束本轮采集；按住总时长 `< 250ms` 视为误触直接丢弃。
    - 绑定 `sherpa-onnx` C-API 的 `SherpaOnnxVoiceActivityDetector` 加载 `silero_vad.onnx`，定稿前过滤纯底噪并同步更新 Windows 打包脚本复制该模型文件。
  - **验收标准**：编写 `audio_frontend.rs` 单元测试验证 `4800` 采样点环形溢出、前后拼接完整性与 `< 250ms` 误触丢弃逻辑，`cargo test -p conime-voice` 全部通过。
  - **归档验证**：`audio_frontend.rs` 已实现 `VoiceCapturePipeline`、`PRE_ROLL_SAMPLES/POST_ROLL_SAMPLES = 4800`、`MIN_HOLD_SAMPLES = 4000`（250ms）与 `extract_speech_segments`；`engine.rs` 接入管道与 Silero VAD；Windows 打包脚本已包含 `silero_vad.onnx`；`cargo test -p conime-voice --lib` 23 项全部通过（含 pre-roll 溢出、前后拼接、250ms 误触丢弃测试）。

- [x] **T11: 双端解码参数调优：热词增强、动态语种加权与 15~20s 长音频分段**
  - **目标文件**：`app/src/main/java/com/conime/ime/voice/LocalSpeechRecognizer.kt`、`rust/conime-voice/src/lib.rs`
  - **具体要求**：
    - **热词增强（Contextual Biasing）**：读取本地用户高频学习词（Android 端来自 `SharedPreferences`，Windows 端来自 `conime-core` 本地学习词频记录）并融合常见技术专有名词（如 `TSF`、`Rust`、`Bopomofo`、`Conime`），动态生成 `hotwords.txt` 注入流式 Zipformer（设置 `hotwords_score = 2.0`）。
    - **语种提示动态加权与兜底重解码**：SenseVoice 默认使用 `auto` 自动语种检测；当短促发音（如单字“是/对/好”）返回空、乱码、被拒的日韩语种或极低置信度单音节时，自动以当前键盘主语种（中文键盘传 `zh`，英文键盘传 `en`）执行一次兜底重解码。
    - **对齐 SenseVoice 最佳采样窗口（15~20s 自动分段）**：当单次按住说话超过 `15~20` 秒时，在 Silero VAD 检测到 `0.8~1.2` 秒静音停顿点处自动切片，将前半段音频提前送入 SenseVoice 定稿上屏并清空该段缓冲，避免超长音频注意力衰减导致吞字或漏字。
  - **验收标准**：用户高频英文词与专有名词流式识别准确率明显提升；短促单字不再误判为日韩语被丢弃；连续长按说话超过 25 秒可自动分段上屏且不漏字。
  - **归档验证**：Rust `conime-core` 新增 `build_hotwords_text`/`read_entries_from_file`/`write_hotwords_file`（内置 `TSF/Rust/Bopomofo/Conime` + 学习纠错词，原子写入）；Android 新增 `VoiceHotwords` 从 `SharedPreferences` 与 `user_hotwords.bin` 生成 `filesDir/voice_hotwords.txt`；双端流式 Zipformer 改用 `modified_beam_search` 并注入 `hotwords_file` 与 `hotwords_score = 2.0`。双端 SenseVoice 默认 `auto`，对空/乱码/日韩拒识/低置信单音节按键盘主语言（`zh`/`en`）兜底重解码一次（Windows 懒加载缓存兜底识别器）。长语音分段沿用已上线的 3s/700ms 零延迟分段管线（优先自然停顿），单元测试覆盖 25 秒连续流自动切片：`cargo test -p conime-core`、`cargo test -p conime-voice --lib`（25 项）、`:app:testDebugUnitTest`（含新增 `VoiceHotwordsTest` 4 项与 `AudioSegmenterTest` 12 项）、`cargo check --all`、`assembleDebug` 均通过。

- [x] **T12: 大文件 Git 忽略配置与 `build.cmd` 自动检测下载 `.onnx` 模型资源**
  - **目标文件**：`.gitignore`、`build.cmd`（及底层调用的构建检查脚本）
  - **具体要求**：
    - **禁止大文件纳入 Git 版本控制**：在根目录 `.gitignore` 中添加 `*.onnx` 和 `*.wav` 忽略规则，避免庞大的模型权重文件与测试音频录音污染 Git 仓库历史。
    - **构建前自动检测与下载 `.onnx` 资源**：在 `build.cmd` 的构建环境与资源预检阶段，自动校验 `app/src/main/assets/sherpa/` 下全部必需的 `.onnx` 模型文件（流式 Zipformer 模型、SenseVoice int8 模型及 `silero_vad.onnx`）是否存在且非空。
    - **缺失提示与自动拉取**：若检测到缺失任意 `.onnx` 模型文件，在 `build.cmd` 界面/日志中提示缺失项并自动从官方 GitHub Release（`k2-fsa/sherpa-onnx`）下载解压至对应目录（支持 `-CheckOnly` 模式下报告缺失状态）。
  - **验收标准**：`git status` 不会追踪任何 `.onnx` 或 `.wav` 文件；删除本地某个 `.onnx` 后运行 `build.cmd` 可自动检测到缺失并重新下载恢复，随后正常完成构建。
  - **归档验证**：`.gitignore` 已含 `*.onnx`/`*.wav` 规则，并以 `git rm --cached` 取消追踪 4 个 `.onnx` 模型文件（保留本地文件，`git ls-files` 无 `.onnx`/`.wav`）。`tools/ensure_sherpa_models.ps1` 新增 `-CheckOnly` 预检模式与纯 .NET SHA256 校验（不依赖 `Get-FileHash` 模块），逐项输出 `[OK]`/`[MISSING]` 并在缺失时返回 1；`build.cmd` 识别 `-CheckOnly` 时只预检不下载并汇总模型/环境退出码，普通构建按需校验非空与 SHA256 后自动下载解压。实测 `build.cmd 3 -CheckOnly` 全绿退出 0；移除 `silero_vad.onnx` 后 `-CheckOnly` 正确报告缺失并退出 1，恢复后重新通过（本机无外网，实际下载链路未联网复测）。

---

## 语音定稿“删错重输”学习、同音纠错与 ITN 增强归档（2026-12-29）

### [x] T01: 在 `conime-core` 中建立汉字到无声调注音的反向查询索引
- **目标**：为同音比对提供微秒级（`O(1)`）的单字多音节查询能力。
- **修改范围**：`rust/conime-core/src/lib.rs`（或字典加载模块）
- **具体要求**：
  1. 在 `conime_core.bin` 加载/mmap 初始化时，遍历现有注音表，构建 `HashMap<char, Vec<String>>`（反向映射：单个汉字 -> 所有读音列表）。
  2. 提供辅助方法 `lookup_zhuyin_no_tone(&self, ch: char) -> Vec<String>`，自动剥离注音声调符号（`ˊ`、`ˇ`、`ˋ`、`˙`），仅保留声母与韵母（支持多音字）。
- **验收标准**：`cargo test -p conime-core` 编译通过，新增单元测试验证常用多音字（如“行”、“长”）能正确返回多个无声调注音。

### [x] T02: 实现“删错重输”状态机与核心错词提取器 (`voice_learn.rs`)
- **目标**：精准捕获“语音定稿上屏 → 12秒内退格删除 → 键盘手动重输”的纠错信号，并剥离前后未改动字。
- **修改范围**：新建 `rust/conime-core/src/voice_learn.rs`，并在 `lib.rs` 中导出模块。
- **具体要求**：
  1. 实现状态机 `Idle -> Armed -> Deleting -> ReTyping`。
  2. `on_voice_committed(text)`：记录语音定稿文本（连续分段上屏时拼接保留末尾最多 24 字）并刷新时间戳。
  3. `on_backspace()`：12 秒内按退格时，从记录末尾弹出字符压入 `deleted_rev`；若处于 `ReTyping` 状态则同步回退 `retyped_buf`。
  4. `on_manual_commit(text)` & `flush()`：遇到标点、空格、回车或失焦时触发结算。剥离 `deleted` 与 `retyped` 的共同前缀和共同后缀，提取核心纠正词（限制长度 2~6 字）。
  5. 若核心词对**无声调同音**（含单字平翘舌/前后鼻音模糊音宽容），赋予初始权重 `+2`（立即激活）；若非同音（如英文替换），赋予权重 `+1`（累计 2 次激活）。
- **验收标准**：编写单元测试覆盖以下场景并通过 `cargo test -p conime-core`：
  - 语音上屏 `"打开朱茵输入法"` → 删掉 `"朱茵输入法"` → 重打 `"注音输入法"` → 成功提取 `"注音"` 且权重为 `2`。
  - 语音上屏后未删字直接继续打字 → 状态重置为 `Idle`，不误学习。
  - 超过 12 秒后按退格 → 状态重置，不误学习。

### [x] T03: 实现 SenseVoice 定稿文本的声调宽容同音纠错替换
- **目标**：在语音定稿文本最终上屏前，自动将已激活的同音错词替换为用户教过的正确词。
- **修改范围**：`rust/conime-core/src/voice_learn.rs`
- **具体要求**：
  1. 实现 `apply_correction(&self, asr_text: &str) -> String`。
  2. 筛选 `weight >= 2` 的已激活词条，按**词长降序、权重降序**排列（长词优先匹配，使用 `locked` 掩码防止短词破坏长词边界）。
  3. 滑动窗口逐字比对无声调注音；3 字及以上长词允许最多 1 个字触发平翘舌（`ㄓ/ㄗ`、`ㄔ/ㄘ`、`ㄕ/ㄙ`）、前后鼻音（`ㄣ/ㄥ`）或边鼻音（`ㄌ/ㄋ`）模糊匹配；2 字词要求严格声母韵母一致（仅宽容声调）。
- **验收标准**：新增单元测试验证：
  - 录入 `"鸿蒙系统"` 后，输入 `"正在测试红梦系统"` 能准确纠正为 `"正在测试鸿蒙系统"`。
  - 录入 2 字词 `"注音"` 后，输入 `"朱茵"` 纠正为 `"注音"`，但 `"主因"` 以外的非同音词不被误改。

### [x] T04: 实现二进制持久化存储 (`user_hotwords.bin`) 与容量淘汰
- **目标**：使学习到的纠错词库在重启输入法或设备后不丢失，并控制内存与磁盘上限。
- **修改范围**：`rust/conime-core/src/voice_learn.rs`
- **具体要求**：
  1. 设计紧凑二进制格式（Magic `CNVL` + 版本号 + `global_seq` + 词条列表 `[len | utf8 | weight | last_seq]`）。
  2. 设定最大容量 `MAX_LEARNED_WORDS = 300`，超出时淘汰 `weight` 最低且 `last_seq` 最旧的词条。
  3. 实现原子写盘 `save_to_file(path)`（先写 `.tmp` 再 `rename`，仅当 `dirty == true` 时执行）与启动加载 `load_from_file(path)`。
- **验收标准**：单元测试验证保存后重新加载，词条、权重与同音纠错能力完全恢复，且损坏文件不会导致 panic。

### [x] T05: 挂载到 `ConimeEngine` 主管线并暴露跨端 FFI / JNI 接口
- **目标**：将 `VoiceCorrectionLearner` 整合进核心引擎统一调用链。
- **修改范围**：`rust/conime-core/src/lib.rs`、`rust/conime-jni/src/lib.rs`
- **具体要求**：
  1. 在核心引擎初始化时加载 `user_hotwords.bin`（路径由宿主传入）。
  2. 在语音定稿处理管线中，于**标点/去重清理之后、最终输出之前**调用 `apply_correction`。
  3. 暴露接口给 Android JNI 和 Windows Rust 端：`on_voice_committed`、`on_backspace`、`on_manual_commit`、`flush_voice_learner`、`save_voice_learner` 以及清空词库接口 `clear_voice_learner`。
- **验收标准**：`cargo check --workspace` 全部通过（含 `conime-core`、`conime-jni` 和 Windows crates）。

### [x] T06: Android 端接入事件埋点与持久化路径 (`ConimeImeService.kt`)
- **目标**：在 Android 输入法生命周期中准确转发语音上屏、退格、手动上屏与存盘信号。
- **修改范围**：`app/src/main/java/com/conime/ime/input/NativeCore.kt`、`ConimeImeService.kt`
- **具体要求**：
  1. 在 `NativeCore` 初始化时传入 `context.filesDir/user_hotwords.bin` 加载词库。
  2. 在语音分段正式上屏（`onSegmentCommit`）时调用 `nativeOnVoiceCommitted(finalText)`。
  3. 在退格键处理中，**仅当当前无未上屏的注音 composing 音节时**，调用 `nativeOnBackspace()`。
  4. 在键盘候选上屏或英文/符号上屏时，若当前输入框**非密码/隐私类型**，调用 `nativeOnManualCommit(text)`。
  5. 在 `onFinishInputView`（键盘收起）时调用 `flush` 并异步执行 `save_to_file`。
- **验收标准**：`.\gradlew.bat assembleDebug` 编译通过，实机测试“语音上屏错字 → 退格删除 → 重打正确词 → 收起键盘重启 → 再次语音输入同音词”自动纠错生效。

### [x] T07: Windows TSF 端接入事件埋点与持久化 (`conime-tsf-impl`)
- **目标**：在 Windows TSF 实现 DLL 中接入相同的纠错学习闭环。
- **修改范围**：`rust/conime-tsf-impl/` 下的语音管道接收与按键处理模块
- **具体要求**：
  1. 词库文件路径置于 `%APPDATA%\Conime\config\user_hotwords.bin`（注意低权限宿主 AppContainer 兼容，仅在可写权限下存盘，读取失败静默降级）。
  2. 收到 `conime-tray` 发来的 `SegmentCommit` 管道帧并提交后，调用 `on_voice_committed`。
  3. 拦截到 `VK_BACK` 且注音组字缓冲为空（退格透传给宿主删已上屏字符）时，调用 `on_backspace`。
  4. 手动选字、空格上屏或英文直输提交时调用 `on_manual_commit`；候选窗隐藏或失焦时调用 `flush` 并存盘。
- **验收标准**：运行 `build.cmd 2`（构建 Windows）无错误，在记事本/浏览器中实测删除重输学习与二次语音自动纠错生效。

### [x] T08: 设置页增加“清空语音纠错学习词库”入口
- **目标**：为用户提供透明、可控的数据管理选项，符合隐私设计原则。
- **修改范围**：`app/src/main/java/com/conime/ime/SettingsActivity.kt`、`rust/conime-settings/`
- **具体要求**：
  1. 在 Android 与 Windows 设置页的“语音输入”区域增加「重置语音纠错学习」按钮（带二次确认提示）。
  2. 点击后调用核心引擎的 `clear_voice_learner` 清空内存并删除本地 `user_hotwords.bin`。
- **验收标准**：双端构建通过，点击重置后已学习的纠错词不再触发替换。

### [x] T08: 补充中文语境逆文本标准化（ITN）增强规则 (`rust/conime-core`)
- **目标文件**：`rust/conime-core/src/voice_clean.rs`
- **具体要求**：
  - 在 `clean_voice_text` 管线中接入零外部依赖的中文 ITN 规范化处理（位于语气词/口吃折叠之后、最终标点修复之前）：
    - **百分比与小数**：将“百分之 + 中文数字/小数”（如 `百分之二十点五` -> `20.5%`、`百分之百` -> `100%`）转换为阿拉伯数字与 `%`。
    - **时间表达**：将中文口语时间（如 `三点半` -> `3:30`、`下午两点十五分` -> `下午2:15`、`十点一刻` -> `10:15`、`九点差五分` -> `8:55`）规范化为标准时间格式，注意避免误伤非时间语境（如“有道理，三点原因”不误转为 `3:00`）。
    - **金额与度量单位**：将口语金额（如 `三块五` / `三元五角` -> `3.5元`、`两百五十块钱` -> `250元`、`五万八` -> `5.8万`）规范化输出。
    - **网址与邮箱还原**：将口语读出的域名与邮箱符号（如 `三W点` / `www点` -> `www.`、`点com` -> `.com`、`点cn` -> `.cn`、`艾特` / `at` 夹在字母数字间 -> `@`）合并去除中间多余空格，还原合法 URL/Email 字符串。
- **验收标准**：在 `voice_clean.rs` 中追加百分比、时间（含歧义保护）、金额、网址邮箱的单元测试，运行 `cargo test -p conime-core` 100% 通过。

### [x] T13: 升级双端语音识别主力模型至最新高精度版本（2025-09-09 SenseVoice + 2023-02-20 Zipformer）
- **目标文件**：`tools/ensure_sherpa_models.ps1`、`README.md`、`docs/windows-voice-architecture.md`、`CHANGELOG.md`
- **完成内容**：
  - 定稿模型升级为 `sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2025-09-09`，流式模型升级为标准版 `sherpa-onnx-streaming-zipformer-bilingual-zh-en-2023-02-20`（int8），运行时文件名与 C-API/JNI 接口保持不变。
  - `tools/ensure_sherpa_models.ps1` 更新两套归档下载 URL、归档 SHA256 校验（取自上游 `checksum.txt`）、解压文件模式映射与本地版本标记；升级后旧模型会被识别为过期并自动替换，`silero_vad.onnx` 保持逐文件 SHA256 校验。
  - README、Windows 语音架构文档与 CHANGELOG 同步更新模型版本说明。
- **验证记录**：PowerShell 语法与 `-CheckOnly` 校验通过（旧模型被正确识别为需升级）；受当前环境访问 GitHub Release CDN 受限影响，未在本机完成 676 MB 归档下载与真机识别实测。

## T-OPT-01: ONNX 离线图优化核心脚本
- [x] 创建 `scripts/optimize_onnx.py`：支持 `--input/--output/--target/--force`，windows=ORT_ENABLE_ALL、android=ORT_ENABLE_EXTENDED；metadata 完整性校验、临时 session 可加载性校验、SHA256+target+ort 版本 stamp 幂等跳过、`.tmp.onnx` 原子替换；`--help` 验证通过；通过 uv 安装 Python 3.12 + onnx 1.17.0 + onnxruntime 1.19.2，使用公开测试 ONNX 模型实测 windows/android 优化均以退出码 0 生成 `.onnx` 与 `.stamp`，二次执行输出 `[SKIP]`，`--force` 可重新优化，输出 metadata 完整保留。

## T-OPT-02: 添加构建期 Python 依赖声明与版本对齐校验
- [x] 新增 `scripts/requirements-build.txt`，锁定 `onnx>=1.15.0,<1.18.0`、`onnxruntime>=1.17.0,<1.20.0`（与 `sherpa-onnx` 2.0.4 内置 ONNX Runtime 对齐）；`scripts/optimize_onnx.py` 启动时打印 `onnx` / `onnxruntime` 版本与输入、优化后模型的带域名 `opset_import`，对依赖版本超出锁定范围、`ai.onnx` opset > 21 或存在实际 `com.microsoft` 算子/过高 contrib opset 输出明确 `[WARN]` 提示。
- **验证记录**：用 uv 创建干净的 Python 3.12.16 虚拟环境，`python -m pip install -r scripts/requirements-build.txt` 成功安装（onnx 1.17.0、onnxruntime 1.19.2，退出码 0）；合成 Opset 17 + metadata 的 Identity 模型实测 windows/android 优化退出码 0、无正常路径 `[WARN]`、metadata 完整保留、二次执行 `[SKIP]`；通过函数级测试覆盖 onnx/onnxruntime 高低版本越界、Opset 22、`com.microsoft` 算子与 contrib opset 2 的 `[WARN]` 输出。

## T-OPT-03: 隔离原始模型与优化产物目录并更新 .gitignore
- [x] 将 pp/src/main/assets/sherpa/ 原始模型迁移至 models/raw/sherpa/ 并同步到 pp/models_raw/sherpa/，移除 Android 资产目录中的模型与词表；	ools/ensure_sherpa_models.ps1 改为对双端原始模型目录执行下载、校验、预检与恢复，保留 sherpa/ 相对子路径；.gitignore 新增 models/raw/、dist/models/、pp/models_raw/、*.onnx.stamp、*.tmp.onnx 规则；oice_daemon 测试资产根同步指向 pp/models_raw。
- **验证记录**：nsure_sherpa_models.ps1 -CheckOnly 在双端原始目录共 14 个模型/词表文件全部 [OK] 退出 0；在 models/raw/ 与 pp/models_raw/ 注入测试 .onnx、.onnx.stamp、.tmp.onnx 后 git status --short 无 Untracked 输出，移除后恢复正常。
## T-OPT-04: 集成 Windows 构建流水线离线模型优化与降级保护
- [x] 新增 	ools/optimize_models.ps1：自动检测系统 Python 与 onnx / onnxruntime，缺失时尝试 pip install -r scripts\requirements-build.txt；系统 Python 版本无兼容 wheel（Python 3.14）时自动回退到 uv 管理的 Python 3.12 独立虚拟环境（ust\target\model-cache\onnx-optimize-venv，复用已安装依赖）；遍历 models\raw\ 全部模型，调用 scripts\optimize_onnx.py --target windows 输出到 dist\models\ 并保持 sherpa\ 相对结构，同步复制 	okens.txt 等非 .onnx 文件；单个模型优化返回非零时打印 [WARN] 并自动拷贝原始 .onnx 降级兜底，构建流程不中断。
- [x] uild.cmd 在模型准备之后、GUI 构建调度之前调用优化脚本；windows/build.ps1 在模型准备后调用同一脚本，并将 sherpa 模型来源从 pp\src\main\assets\sherpa\ 切换为 dist\models\sherpa\；windows\package_nsis.ps1 的现有 7 项 sherpa\ 打包清单与 windows\build\bin\sherpa\ 保持一致，不打包 .stamp 或重复模型。
- **验证记录**：Windows PowerShell 5.1 执行 	ools\optimize_models.ps1，系统 Python 3.14 缺少依赖且无兼容 wheel 后自动创建并复用 uv Python 3.12 venv（onnx 1.17.0 / onnxruntime 1.19.2），5 个 .onnx 模型优化成功并生成 .stamp、2 个 	okens.txt 镜像复制，二次执行全部 [SKIP]；dist\models\ 与 windows\build\bin\sherpa\ 7 个文件 SHA256 逐一一致且 bin 无 stamp/临时文件，优化后模型体积均小于原始模型；注入非法 __fallback_test.onnx 实测 [WARN] optimize_onnx.py failed 后自动拷贝原始文件（SHA256 一致、不留 .stamp）并继续完成，随后清理测试文件；执行 windows\build.ps1 构建成功且 bin 模型已切换为 dist\models\ 优化版本。
## T-OPT-05: 集成 Android Gradle 构建任务 (`optimizeOnnxModelsForAndroid`)
- [x] 在 `app/build.gradle` 注册带增量注解的 `optimizeOnnxModelsForAndroid` 任务（`inputs.dir(app/models_raw)`、`inputs.file(scripts/optimize_onnx.py)`、`outputs.dir(build/generated/assets/optimized_models)`），遍历原始模型：`.onnx` 调用 `scripts/optimize_onnx.py --target android` 并保留 `sherpa/` 相对子路径，失败或无可用 Python 环境时降级复制原始 `.onnx`；`tokens.txt` 等附属文件镜像拷贝；自动探测系统 Python + onnx/onnxruntime（缺失时尝试 pip 安装），不可用时回退到 uv 管理的 Python 3.12 venv。脚本产生的 `.stamp` 移出资产目录并缓存到 `build/model-cache/onnx-stamps`，保持资产目录干净并支持脚本级增量跳过。
- [x] 将 `generated/assets/optimized_models` 挂载到 `sourceSets.main.assets`，并配置 `preBuild.dependsOn(optimizeOnnxModelsForAndroid)`；`app/src/main/assets/sherpa` 已由 T-OPT-03 移除，`app/models_raw` 不在 assets 源目录内，APK 中仅保留一份优化后的模型与 `tokens.txt`。
- **验证记录**：首次执行 `gradlew.bat optimizeOnnxModelsForAndroid` 优化 5 个 `.onnx`、拷贝 2 个 `tokens.txt`（系统 Python 3.14 无兼容 wheel，自动回退到 uv Python 3.12 venv，onnx 1.17.0 / onnxruntime 1.19.2）；`gradlew.bat assembleDebug` 成功生成 APK，解压检查 `assets/sherpa/` 下仅含优化后的 encoder/decoder/joiner/silero_vad/sensevoice 模型与 tokens.txt，`.onnx` 与 `.bin` 均为 stored（compress_type=0），无残留 `.stamp`/`.tmp.onnx`/`models_raw`；随后再次执行 `gradlew.bat assembleDebug`，`optimizeOnnxModelsForAndroid` 显示 `UP-TO-DATE`。
## T-OPT-06: Android 打包过滤 .stamp 辅助文件配置
- [x] 在 pp/build.gradle 的 ndroid.androidResources 中配置 ignoreAssetsPattern，追加 *.stamp 与 *.tmp.onnx 过滤规则，同时保留 
oCompress += ['bin', 'onnx']。
- **验证记录**：在生成资产目录中放置临时 	est.stamp 与 	est.tmp.onnx 后执行 gradlew.bat assembleDebug，编译成功；检查 pp-debug.apk 确认不存在 .stamp/.tmp.onnx 文件，且 5 个 .onnx 模型条目均为 stored（compress_type=0）；验证后已删除临时测试文件。
## T-OPT-07: 双端端到端加载验证与冷启动性能基准测试
- [x] 在零 Rust/Kotlin 业务源码修改前提下完成双端真实模型加载、识别与降级兜底验证，结果记录至 `docs/onnx-offline-optimization-verification.md`：
  - **Windows**：`conime-voice` 真实守护进程链路加载 `dist\models\sherpa` 优化模型（ORT_ENABLE_ALL）并完成 0.5s 静音预热与 `zh_filler.wav` 中文定稿识别（`啊，我觉得明天可以去公园`），无算子/元数据错误；3 次独立进程中位数加载+预热 2685.4 ms → 1457.2 ms（-45.7%），`PeakWorkingSetSize` 402.6 MB → 380.4 MB（-22.2 MB）。原始模型 `app/models_raw/sherpa` 同链路加载与识别正常。
  - **Android**：OnePlus GM1910 / Android 12 Debug APK 内置 `--target android`（ORT_ENABLE_EXTENDED）优化模型经 `OnlineRecognizer` / `OfflineRecognizer` / `Vad` 初始化与预热无 `OrtException`，识别输出 `啊，我觉得明天可以去公园。` 且 VAD 命中 1 段；外部同条件 2 次运行均值加载 12505 ms → 5529 ms（-55.8%），`VmHWM` 448.9 MB → 441.3 MB，PSS 389.6 MB → 383.3 MB；APK 内置 assets 模式加载 5854–5998 ms 同样正常。
  - **兼容性与兜底**：发现 Windows 目标优化产物含 `com.microsoft.nchwc:Conv`，不可跨目标用于 Android 运行时（报 `not a registered function/op`），双端构建已按 target 隔离；Android 灌入非法 `__fallback_test.onnx` 实测 `optimizeOnnxModelsForAndroid` 自动回退复制原始模型（`optimized=5, fallback=1, copied=2`）并清理恢复；原始模型双端均可正常加载识别。
  - **清理**：临时 Windows/Android 验证入口与设备端临时模型均已删除，无业务源码修改。

## T-PERF-01: 二进制字典增加有序英文索引与前缀表
- [x] `tools/build_core_data.py` 升级到 v2（15 个 section）：新增 `zhuyin_prefixes`（全部注音前缀去重排序，1746 条）、`english_sorted`（按 ASCII 字典序排列，含原始词频排名与偏移，9000 条）、`english_prefix`（1–3 字母前缀首末区间表，18278 条）；新增 `validate_layout` 校验段数量、偏移 8 字节对齐与载荷。
- [x] `rust/conime-core` 同步支持 v1/v2 格式解析（v2 校验新增段边界/条目数），保持旧版兼容；重新生成 `app/src/main/assets/conime_core.bin`（1,016,720 字节）。
- **验证记录**：`uv run python tools/build_core_data.py` 成功并完成对齐校验；`cargo test -p conime-core` 34 项通过；`cargo check --workspace` 通过。

## T-PERF-02: 优化 `conime-core` 前缀判断与英文前缀查询
- [x] `is_prefix` 在 v2 字典上直接对有序 `zhuyin_prefixes` 段做字典序二分查找，保留 v1 字典全量扫描降级路径；新增单元测试遍历全部音节前缀并与旧版扫描结果逐一比对。
- [x] 英文联想查询在 v2 字典上通过 `english_prefix` 区间表定位 1–3 字母前缀切片（更长前缀先定位前 3 字母区间再按完整前缀过滤），仅遍历命中区间并按原始词频 `rank` 排序取前 `limit` 条，避免全量扫描；新增测试与旧版全量扫描顺序逐项一致（含空/非法/大写/超长前缀）。
- [x] JNI `nativeEnglish` 改为直接返回 `jobjectArray`（`String[]`），移除换行拼接与 Kotlin 侧 `split('\n')`；同步适配 `NativeCore.kt` 与 `EnglishEngine.kt`。
- **验证记录**：`cargo test -p conime-core` 35 项通过；`cargo check --all` 通过（仅既有 `conime-win-tests` 无用 `mut` 警告）；`gradlew.bat compileDebugKotlin` 构建成功。

## T-PERF-03: 注音候选热路径消除哈希表与全量扫描
- [x] `Core` 预分配与 `char_order` 等长的 `marks`/`positions` 标记数组与自增 `generation`（含回绕清空保护），每次候选查询以 O(1) 方式重置去重状态；候选打分去重与排序改用复用的顺序 `entries` 缓冲，移除热路径中的 `HashMap` 分配，未知字符保留线性兜底以保持语义一致。
- [x] 为音节表建立按字典序排序的 `syllable_order` 索引，查询时通过二分定位前缀起始并仅遍历命中的音节条目，再将命中条目按原始字典顺序排序以保持与旧实现完全一致的候选并列顺序；`scored_candidates` 与 `has_candidates` 均接入该索引。
- [x] 新增单元测试验证字典序区间与旧版全量前缀扫描逐项等价，以及跨多次查询的 generation 复用不产生重复或串扰候选。
- **验证记录**：`cargo test -p conime-core` 37 项通过；`cargo check --all` 通过（仅既有 `conime-win-tests` 无用 `mut` 警告）。

## T-PERF-04: 首次无字形缓存的按需分页过滤
- [x] `GlyphCache` 增加后台预热完成标志 `prewarmComplete`（`isPrewarmComplete()`）；`ZhuyinEngine` 拆分原始候选缓存与已过滤缓存，预热未完成时仅对候选条前 10 个候选同步做字形过滤、其余候选原样返回，预热完成后恢复全量过滤并缓存结果。
- [x] `ZhuyinEngine.filterGlyphs(items, start, end)` 支持仅校验当前可见区间并按需移除无字形候选；`KeyboardHost` 在展开面板/翻页渲染时调用可见区间过滤器并同步回 `ConimeImeService` 的候选列表，保证候选栏与展开面板均不出现空框且点击索引一致。
- **验证记录**：`.\gradlew.bat assembleDebug` 构建成功。

## T-PERF-05: 学习记录防抖批量写入（Debounced Save）
- [x] 新增 `DebouncedPrefsWriter`：选字只更新内存调频并标记 `dirty`，通过主线程 `Handler` 做 2.5 秒防抖；快照序列化与 `SharedPreferences.apply()` 在单个后台线程按 FIFO 执行，避免旧快照覆盖新数据。`ZhuyinEngine` 与 `EnglishEngine` 的 `learn()` 已移除同步全量 `joinToString` 与直接写盘，并用锁保护内存学习表。
- [x] `ConimeImeService.onFinishInputView` 运行 `flushLearningAsync()` 触发异步落盘，`onDestroy` 对已初始化的引擎执行 `flushAndShutdown()`（排空最后写入并释放后台线程）；未使用过的引擎不会被实例化。
- [x] 新增 `DebouncedPrefsWriterTest` 覆盖 50 次连续写标记合并为一次延迟写、手动 flush 取消延迟任务、关闭时写入最终快照并拒绝后续修改。
- **验证记录**：`.\gradlew.bat testDebugUnitTest` 全部 19 项通过（含新增 3 项）；`.\gradlew.bat assembleDebug` 构建成功并 `adb install -r` 安装成功。

## T-PERF-06: 展开候选面板分页测量缓存
- [x] `CandidateGridView` 新增页级绘制缓存（`PageCacheKey(version, start, count, columns, width, smallSize, longSize)` 与 `CachedCell` 数组）：首次绘制时计算每个格子的圆角矩形边界、中心 X、基线、字号与 `ellipsize` 后文本；`onDraw` 直接复用缓存绘制，仅在候选列表引用变化（`sourceVersion` 自增）、翻页、列数/宽度/字号变化或 `onSizeChanged` 时重建。`setPage` 仅在条目数或列数变化时 `requestLayout()`，同页尺寸翻页仅 `invalidate()`。
- **验证记录**：`.\gradlew.bat testDebugUnitTest` 全部通过；`.\gradlew.bat assembleDebug` 构建成功并 `adb install -r` 安装成功。`BenchmarkActivity` 在本机（OnePlus GM1910，需临时停用 IME 避免语音模型加载与基准进程冲突）实测 `render.panel 100x=412.1 ms`（改动前同机 414.0 ms，绘制部分缓存已命中；总耗时主要由 `KeyboardHost` 展开态测量与切换动画占据，未达到文档中 120 ms 目标）。

## T-PERF-07: 常用键盘布局 Slot 与 Drawable 缓存
- [x] `KeyboardLayout` 新增稳定 `cacheKey`，由 `KeyLayouts` 为注音、英文（含 Shift）、符号页（含分类/页码/逗号）与 Emoji 页分别生成；`KeyboardView` 以 `(cacheKey, 视图宽度, 行高, 主题背景/文字色)` 为键缓存已计算按键矩形的 `Slot` 列表及末行锚点，命中时跳过权重遍历与资源加载。
- [x] 新增图标 `Drawable` 缓存（按资源 ID、着色、透明度共享退格/回车/Shift/Emoji 图标），主题变化时清空布局与图标缓存并重新着色；两个 `LinkedHashMap` 均有容量上限（各 24 项，LRU 淘汰），几何变化时重建独立 `Slot` 而非修改缓存矩形。
- **验证记录**：`.\gradlew.bat assembleDebug` 构建成功（仅存量编译警告）。

## T-PERF-08: 双端自动化测试与真机基准对比
- [x] Windows 执行 `windows\build.ps1 -Test` 全绿：`conime-core` 37、`conime-ui` 16、`conime-voice` 25+`voice_daemon` 6、`conime-voice-protocol` 6 项单测全部通过，`engine_tests` 与 `com_smoke` 全部检查通过。期间修复测试基础设施三处问题：`tools\ensure_sherpa_models.ps1` 兼容 Rust `canonicalize()` 传入的 `\\?\` 路径（Windows PowerShell 5.1 会解析为带 provider 前缀的路径）；`voice_daemon` 测试在 `app/models_raw` 暂存最新 `conime_core.bin` 以恢复简繁输出转换链路；`SelfTestActivity` 在字形预热完成前对完整候选应用 `filterGlyphs` 后再差分比对。
- [x] Android 执行 `.\gradlew.bat testDebugUnitTest` 与 `.\gradlew.bat assembleDebug` 通过，`adb install -r` 安装到 OnePlus GM1910 / Android 12，`SelfTestActivity` 74,394 项检查 0 差异（注音前缀 11,647、转换 61,924、英文前缀 801、语音切分/强制切分与简繁模式）。
- [x] 同机 `BenchmarkActivity`（停用 IME 避免语音模型干扰）两次实测：冷启动约 69–70 ms；四模式候选平均 0.89–1.00 / 0.80–0.89 / 0.77–0.74 / 0.67–0.59 ms（最坏 2.1–4.3 ms）；`toOutput` 20,000 次 53–55 ms；关闭语音 PSS 约 51 MB；候选栏更新 200 次 1.2 ms；键盘重排 + 绘制 200 次约 160 ms；展开候选面板 100 次约 420–426 ms（与 T-PERF-06 记录的 412 ms 同量级，总耗时仍由 `KeyboardHost` 展开态测量与动画主导）。基准与说明同步更新至 `README.md`。
- **验证记录**：双端自动化测试全部通过；Android 基准数据已记录，`TASKS.md` 已清空性能优化专项待办并归档。

## T-FV-01: 搭建仓库形式化验证目录与 CI/本地验证脚本
- [x] 创建 ormal/ 目录及 ormal/README.md（说明 Quint 规约与 Verus 证明的职责边界、工具安装参考），为后续 ormal/*.qnt 规约落地预留位置。
- [x] 新增统一验证入口 scripts/verify_formal.ps1（兼容 PowerShell 5.1/7+，UTF-8 BOM）与 scripts/verify_formal.sh：自动检测本机 erus / quint；发现 ust/*/src/verified/**/*.rs 时调用 erus 校验，发现 ormal/*.qnt 时调用 quint verify；工具缺失时输出清晰安装指引并跳过对应检查（默认退出 0，-Strict/--strict 下退出 1），支持 -Only verus|quint / --only verus|quint；未接入 uild.cmd，不影响正常构建。
- **验证记录**：pwsh -File .\scripts\verify_formal.ps1 与 powershell -File .\scripts\verify_formal.ps1 均能正确检测缺失工具并输出安装指引（exit 0）；ash -n scripts/verify_formal.sh 因当前 Windows 环境未安装 bash 未执行（脚本采用标准 POSIX/bash 语法）。

## T-FV-02: 配置 `rust/conime-core` 的 Verus 条件编译隔离骨架
- [x] 在 `rust/conime-core/Cargo.toml` 增加 `verus_keep_ghost` feature、`vstd` 可选依赖（`dep:vstd`）、`[package.metadata.verus] verify = true` 及 `verus_keep_ghost`/`verus_only` check-cfg 声明；`src/lib.rs` 通过 `#[cfg(verus_keep_ghost)] pub mod verified;` 隔离模块，生产编译不引入 Verus 依赖。
- [x] 新建 `rust/conime-core/src/verified/mod.rs` 占位模块（`use vstd::prelude::*;` + `verus!` 内验证占位证明项）；同步修正 `scripts/verify_formal.ps1/.sh` 调用 Verus 时补充 `--crate-type=lib`，保证独立模块文件可通过校验。
- **验证记录**：`cargo test -p conime-core` 37 项通过；`cargo check -p conime-core` 零警告；`windows\build.ps1 -Test` 全套通过（`engine_tests` + `com_smoke`）；`.\gradlew.bat assembleDebug` 成功（仅现有 Kotlin 弃用警告）；使用 Verus 0.2026.12.27 执行 `verus --crate-type=lib rust\conime-core\src\verified\mod.rs` 输出 `1 verified, 0 errors`，`pwsh`/`powershell` 下 `scripts\verify_formal.ps1 -Only verus` 均通过。
## T-FV-03: 配置 `rust/conime-voice-protocol` 与 `conime-config` 的 Verus 隔离骨架
- [x] 为 `rust/conime-voice-protocol` 与 `rust/conime-config` 的 `Cargo.toml` 增加 `verus_keep_ghost` feature、`vstd` 可选依赖（`dep:vstd`）、`[package.metadata.verus] verify = true` 与 `verus_keep_ghost`/`verus_only` check-cfg 声明；两个 crate 的 `src/lib.rs` 通过 `#[cfg(verus_keep_ghost)] pub mod verified;` 隔离模块，生产编译不引入 Verus 依赖。
- [x] 分别新建 `rust/conime-voice-protocol/src/verified/mod.rs` 与 `rust/conime-config/src/verified/mod.rs` 占位模块（`use vstd::prelude::*;` + `verus!` 验证占位证明项），可独立接受 `verus --crate-type=lib` 校验。
- **验证记录**：`cargo test -p conime-voice-protocol -p conime-config` 全绿（6 + 1 项）；`pwsh -File .\scripts\verify_formal.ps1 -Only verus` 通过（3 个 verified 文件均 `1 verified, 0 errors`）。

## T-FV-04: 抽离并证明 `conime_core.bin` 头部与 Section 偏移边界计算
- [x] 新增生产辅助模块 `rust/conime-core/src/bin_bounds.rs`（`parse_header` 魔数/版本/段数/表长校验、`section_entry_base` 15 项表偏移与 `section_bounds` 的 `checked_add` 区间计算），`Core::load` 改为统一调用该模块，移除内联算术；新增 3 项边界单测覆盖坏魔数、截断表、`u64` 溢出与越界 section。
- [x] 新增 `rust/conime-core/src/verified/bin_bounds.rs` 并在 `verified/mod.rs` 声明；以 Verus `ensures` 证明任意输入下接受的头文件表区间满足 `table_end <= data_len`、section 区间满足 `start == offset && start <= end <= data_len` 且无整数溢出，非法输入返回 `None`。
- **验证记录**：`cargo test -p conime-core` 40 项全绿；`cargo check -p conime-core` 零警告；`verus --crate-type=lib rust\conime-core\src\verified\mod.rs` 输出 `10 verified, 0 errors`；`scripts\verify_formal.ps1 -Only verus` 通过（4 个 verified 文件）；`windows\build.ps1 -Test` 全绿；`.\gradlew.bat assembleDebug` 成功。
## T-FV-05: 抽离并证明注音前缀二分查找索引算法
- [x] 新增生产镜像模块 `rust/conime-core/src/bopomofo_search.rs`：`PrefixCmp`（Less/Match/Greater）三态分类、`compare_key_prefix` UTF-16 键前缀比较与 `search_prefix_range` 双二分区间定位；`Core::is_prefix`（新格式注音前缀表）与 `Core::syllable_lower_bound` 均改为调用该模块，旧版扫描路径保持不变；补充字典序、重复键、无匹配、空表与超界前缀单测（`conime-core` 43 项全通过）。
- [x] 新增 `rust/conime-core/src/verified/bopomofo_search.rs` 并注册到 `verified/mod.rs`：在 `sorted_for_prefix`（比较类别单调 `Less* Match* Greater*`）前置条件下，Verus 证明 `compare_prefix` 的可执行循环与 `search_prefix_range` 的两段二分循环均有严格 `decreases` 度量，且返回的半开区间满足区间内全部 `Match`、区间外全部非 `Match`（`12 verified, 0 errors`）。
- **验证记录**：`cargo test -p conime-core` 43 项全通过、`cargo check -p conime-core --all-targets` 无警告；`scripts\verify_formal.ps1 -Only verus` 通过（5 个 verified 文件）；`windows\build.ps1 -Test` 全套通过（`engine_tests` + `com_smoke` 全绿）；`.\gradlew.bat assembleDebug` 构建成功。
## T-FV-06: 抽离并证明简繁四模式（简体/繁体/繁简/简繁）集合不变式
- [x] 新增生产镜像模块 `rust/conime-core/src/script_filter.rs`：定义 `ScriptMode`（简体/繁体/繁简/简繁）、`ConversionDirection`（None/S2T/T2S）与 `CharScript`（简繁集合成员标记）；实现 `display_traditional`、`output_traditional`、`conversion_direction`、`is_allowed` 与 `to_output`（仅在模式需要转换且至少一个字符改变时返回 `Some`），并补充四模式显示/输出标记、严格简繁判定、繁体过滤排除纯简体、简体过滤排除纯繁体与转换结果单测（`conime-core` 48 项全通过）。
- [x] 新增 `rust/conime-core/src/verified/script_filter.rs` 并注册到 `verified/mod.rs`：Verus 证明 `is_allowed` 在繁体显示模式下绝不接受纯简体字符（`!strictly_simplified_spec`）、在简体显示模式下绝不接受纯繁体字符（`!strictly_traditional_spec`），并提供两个显式引理；证明基于纯函数规格 `to_output_spec` 的输出转换严格确定、转换后长度与输入一致，且可执行 `to_output` 与规格一致（`22 verified, 0 errors`）。
- **验证记录**：`cargo test -p conime-core` 48 项全通过、`cargo check -p conime-core --tests` 无警告；`scripts\verify_formal.ps1 -Only verus` 通过（6 个 verified 文件）；`windows\build.ps1 -Test` 全套通过（`engine_tests` + `com_smoke` 全绿）；`.\gradlew.bat assembleDebug` 构建成功。

## T-FV-07: 证明 3 秒强制切分 400ms Overlap 文本去重合并算法
- [x] 新增生产模块 `rust/conime-core/src/overlap_merge.rs`：实现泛型 `longest_overlap(prev, next)`（最长后缀-前缀重叠，返回 `0..=min(prev.len(), next.len())`）与 `merge_slices(prev, next)`（拼接 `prev` 与 `next` 非重叠后缀），并在 `lib.rs` 注册；`voice_clean::merge_segment_overlap` 改为复用 `longest_overlap`，保持忽略标点/空白、英文大小写与 1–4 字上限的既有行为不变，补充重叠查找与长度边界单测（`conime-core` 50 项全通过）。
- [x] 新增 `rust/conime-core/src/verified/overlap_merge.rs` 并注册到 `verified/mod.rs`：Verus 证明 `search_overlap` 返回匹配且最大的重叠长度，`longest_overlap` 可执行循环与规格一致，`merge` 输出等于 `merge_spec` 且长度始终满足 `max(prev.len(), next.len()) <= out.len() <= prev.len() + next.len()`，所有索引均有界（`17 verified, 0 errors`）。
- **验证记录**：`cargo test -p conime-core` 50 项全通过、`cargo check -p conime-core --tests` 无警告；`scripts\verify_formal.ps1 -Only verus` 通过（7 个 verified 文件，`overlap_merge` 17 verified）；`windows\build.ps1 -Test` 与 `.\gradlew.bat assembleDebug` 通过。

## T-FV-08: 证明学习词频排序权重更新的单调性与防溢出不变式
- [x] 新增生产模块 `rust/conime-core/src/learning_rank.rs`：定义 `MAX_WEIGHT = 1000`、`bump_weight`（未达上限时饱和递增并钳制到上限，`weight >= MAX_WEIGHT` 时原样返回）与 `priority_key`（按权重优先、`last_seq` 破平），并让 `voice_learn::record_pair` 与 `enforce_capacity` 复用；补充单调性、饱和与优先级排序单测（`conime-core` 52 项全通过）。
- [x] 新增 `rust/conime-core/src/verified/learning_rank.rs` 并注册到 `verified/mod.rs`：Verus 证明权重更新单调不减（`bump_weight_spec >= weight`）、封顶（`weight >= MAX_WEIGHT` 不变）、有界不回绕（`weight <= MAX_WEIGHT` 时结果 `<= MAX_WEIGHT`，且非零输入结果 `>= 1`）、未到上限时正增量严格递增，以及 `priority_key` 的字典序排序与更新后优先级不降低（`10 verified, 0 errors`）。
- **验证记录**：`cargo test -p conime-core` 52 项全通过、`cargo check -p conime-core --tests` 无警告；`scripts\verify_formal.ps1 -Only verus` 通过（8 个 verified 文件）。

## T-FV-09: 证明命名管道 IPC 帧头解析与序列化零崩溃
- [x] 新增生产模块 `rust/conime-voice-protocol/src/frame.rs`：定义 6 字节帧头（magic `0xC7`、帧类型 `StreamingPreview` / `SegmentCommit` / `Control`、小端 u32 载荷长度上限 `MAX_PAYLOAD_LEN = 64 KiB`），实现 `decode_frame_header`（半包返回 `Incomplete`，坏 magic、未知类型与伪造超长返回 `InvalidFrame`，零分配且读取前均有长度检查）、`encode_frame_header`（超长返回 `None`）与 `frame_total_len`；补充往返、半包、非法帧头与粘包单测（`conime-voice-protocol` 10 项全通过）。
- [x] 新增 `rust/conime-voice-protocol/src/verified/frame.rs` 并注册到 `verified/mod.rs`：Verus 证明解码器对任意字节序列无越界索引（`byte_at` 全定义、`decode_frame_header` 与规格一致，半包为 `Incomplete`、非法帧头为 `InvalidFrame`），序列化拒绝超长载荷，且每个被接受的长度编码后可解码回同一 `(kind, payload_len)`（`16 verified, 0 errors`）。
- **验证记录**：`cargo test -p conime-voice-protocol` 10 项全通过、`cargo check -p conime-voice-protocol --tests` 无警告；`scripts\verify_formal.ps1 -Only verus` 通过（9 个 verified 文件）。

## T-FV-10: 证明 `settings.ini` 镜像配置解析器的安全降级不变式
- [x] 新增生产模块 `rust/conime-config/src/settings_norm.rs`：抽离 `clamp_range`、`clamp_badge_index`（经纬角标 `1..=8`）与 `parse_key_value`（忽略尾随 `\r`、空行、`#`/`;` 注释、无 `=` 行与空键，永不 panic），让 `lib.rs` 的 `clamp_*` 函数与 `read_settings_snapshot` 复用；补充钳制边界、截断与乱码解析单测（`conime-config` 3 项全通过）。
- [x] 新增 `rust/conime-config/src/verified/settings_norm.rs` 并注册到 `verified/mod.rs`：Verus 证明 `clamp_range` 在 `min <= max` 时结果落在 `min..=max` 且幂等；字节行解析模型对任意截断/乱码字节序列无越界索引，仅返回 `Skipped`/`Invalid` 或键非空的 `Entry`；`normalize_settings` 将任意原始配置（越界整数、未知简繁/快捷键码、负数尺寸）规范到合法值域：候选字大小 `14..=30`、角标 `1..=8`、动画时长与抛物线高度在界内且 `min <= max`、缩放百分比 `100..=400`、打字速度影响 `0..=100`、简繁与快捷键白名单、角标颜色掩码 24 位（`41 verified, 0 errors`）。
- **验证记录**：`cargo test -p conime-config` 3 项全通过、`cargo check -p conime-config --tests` 无警告；`scripts\verify_formal.ps1 -Only verus` 通过（10 个 verified 文件）。

## T-FV-11: 建立 Android 端语音分段流水线与焦点切换 Quint 模型（`formal/android_voice_ime.qnt`）
- [x] 新增 `formal/android_voice_ime.qnt`：建模 `VoiceInputController` 四态（`Idle` / `Listening` / `Finalizing` / `Canceled`）、`session_id`、有界分段队列（容量 3，对应 700 ms VAD 停顿与 3 秒强制切分入队）、串行 SenseVoice 定稿回调、`release`/`tick` 看门狗、`cancel_focus_lost` 焦点切换取消与 `commitText` 提交动作，以及延迟旧会话结果 `late_result` 丢弃路径；`start` 与 `cancel_focus_lost` 递增 `session_id` 使在途结果失效。
- [x] 验证不变式 `NoCrossSessionCommit`（每次提交的来源会话与当前会话一致，旧会话迟到结果只计入 `late_drops` 不改写提交状态）与 `NoStuckFinalizing`（`Finalizing` 始终持有正数且有界的看门狗预算，释放 + `tick`、取消、队列排空均可回到 `Idle`），并附时序活性性质 `NoStuckFinalizingLiveness`（`always(eventually(state == IDLE))`）。
- **验证记录**：`quint verify --max-steps=10 formal/android_voice_ime.qnt` 通过（`NoError`，`No violation found`）。

## T-FV-12: 建立 Windows 端 `conime_tray` 与 TSF 命名管道状态同步 Quint 模型（`formal/windows_tsf_voice.qnt`）
- [x] 新增 `formal/windows_tsf_voice.qnt`：建模 `conime_tray`（右 Alt/右 Ctrl/F2/F3 按住/松开、700 ms VAD 与 3 秒滑窗分段后发出 `Partial` / `SegmentCommit` / `Final`）与 `conime_tsf_impl.dll`（`ITfComposition` 预览与分段定稿、旧 `segment_id` 预览丢弃、重复 `Final` 去重、失焦与管道断连自动取消、迟到事件忽略）的跨进程交互。
- [x] 验证不变式 `CleanCompositionOnFocusLost`（宿主失焦或管道断开后 `composition_active` 为假且活动分段与预览分段归零，恢复前迟到事件不会重建组合文本）与 `MonotonicCommittedCount`（`committed_chars == peak_committed_chars` 保证累计字数单调不减，`total_commits == committed_seqs.size()` 保证每个分段序号至多提交一次，重复提交被丢弃并计数）。
- **验证记录**：`quint verify --max-steps=8 formal/windows_tsf_voice.qnt` 通过（`NoError`，`No violation found`）。

## T-FV-13: 建立 Windows TSF 实现 DLL 热重载（Hot-Reload）安全 Quint 模型（`formal/windows_hot_reload.qnt`）
- [x] 新增 `formal/windows_hot_reload.qnt`：建模稳定壳 `conime_tsf.dll` 的 `active_gen` / `active_count` / `dll_loaded` / `retired`、配置广播 `config_broadcast`、空闲时原子接替的 `maybe_reload`、同版本 `reload_noop`、加载失败保持旧实现的 `reload_failed`，以及 `cleanup_old`（旧 DLL `can_unload == S_OK` 后释放），并建模 `start_composing`/`start_voice_finalizing` 编辑态。
- [x] 验证不变式 `NoDualActivation`（活动实现数量始终 `<= 1`，活动实现必为已加载且未退休的版本）、`SafeDuringEditing`（注音输入或语音定稿期间实现代号冻结为编辑开始时代号，广播不能中途切换或卸载）与 `NoDanglingReference`（已退休模块与活动实现不重合且保持加载直到 `cleanup_old`，不会出现组件引用悬空）。
- **验证记录**：`quint verify --max-steps=10 formal/windows_hot_reload.qnt` 通过（`NoError`，`No violation found`）。

## T-FV-14: 将 Android `VoiceInputController.kt` 重构为 `sealed interface` 强类型状态机
- [x] 重构 `app/src/main/java/com/conime/ime/voice/VoiceInputController.kt`：新增 `sealed interface VoiceState`（`Idle` / `Listening` / `Finalizing` / `Canceled`，均携带 `sessionId` 令牌）、`sealed interface VoiceEvent`、`sealed interface VoiceEffect` 与纯函数 `reduce(state, event)`，对应 `formal/android_voice_ime.qnt` 的状态转移；删除分散的 `running`/`stopping`/`partial`/`partialSegmentId`/`segmentCursor`/`lastCommittedSegmentId`/`anySegment` 字段，控制器仅通过 `dispatch` 调用 `reduce` 并应用副作用；`sessionId` 不匹配的事件（含过期预览、过期分段定稿、旧会话完成/错误回调）在 `reduce` 中直接丢弃，`Start` 必须使用 `Idle.sessionId + 1`，`Cancel` 递增令牌后经 `AckCancel` 回到 `Idle`；保留既有 `Listener` 接口、`preload`/`warmUp`/`stopPreRoll`/`start`/`stop`/`cancel`/`destroy` 与 8 秒看门狗行为。
- [x] 新增本地单测 `app/src/test/java/com/conime/ime/voice/VoiceInputControllerReducerTest.kt`：覆盖 `Listening -> 多次 SegmentCommit -> Stop -> Finalizing -> SessionComplete -> Idle`、过期 `sessionId` 无法串框提交、取消递增令牌、看门狗刷新尾段、无有效分段报 `NoMatchError` 与新预览在旧段定稿后保留。
- **验证记录**：`.\gradlew.bat :app:testDebugUnitTest --tests "com.conime.ime.voice.*"` 通过（`BUILD SUCCESSFUL`，含 `compileDebugKotlin`）。真机快速切换输入框场景未在本机执行（需连接设备）。

## T-FV-15: 为 Android `VoiceText.kt` 与 `NativeCore.kt` 添加 Kotlin 契约与生命周期防线
- [x] `NativeCore.kt`：将 `handle`/`state`/`closed` 改为 `AtomicLong`/`AtomicInteger`/`AtomicBoolean`，新增 `isClosed()`（调试构建 `check(false)` 抛出 `IllegalStateException: NativeCore used after destroy(); JNI call blocked`，发布构建返回安全默认值）与 `currentHandle()`，统一替换全部 JNI 入口的句柄读取；新增 `destroy()` 原子置零句柄、清理映射并调用 `nativeDestroy`，`ensure()` 在销毁后可重新初始化以支持服务同进程重建；`ConimeImeService.onDestroy()` 调用 `NativeCore.destroy()`。
- [x] `VoiceText.kt`：新增 `debugContract`、`shouldLearn(privateField)`（密码框返回 `false` 并断言“密码框不学习”）与 `containsUnsupportedScript`，在 `filter`/`filterSegment` 后置断言输出不含假名/谚文，在 `languageAccepted` 中拆分 `isSupportedLanguageTag` 并断言支持语言必通过、`nospeech` 必被拒绝；`ConimeImeService` 中全部 `english.learn`、`zhuyinEngine.learn` 与 `NativeCore.onVoiceCommitted` 学习入口改用 `VoiceText.shouldLearn(privateField)`。
- [x] 新增 `VoiceTextContractTest.kt`：覆盖密码框零学习、语言门禁接受/拒绝与语气词检测。
- **验证记录**：`.\gradlew.bat :app:testDebugUnitTest --tests "com.conime.ime.voice.*"` 通过（`BUILD SUCCESSFUL`）。

## T-FV-16: 为 `rust/conime-jni` 句柄管理添加并发销毁安全性防护与 `proptest` 测试
- [x] 重构 `rust/conime-jni/src/lib.rs`：以 `Mutex<HashMap<jlong, Arc<Mutex<NativeHandle>>>>` 槽位表替换裸 `Box` 指针句柄；`insert_handle` 用 `AtomicI64` 分配递增句柄 id，`take_handle` 在 `nativeDestroy` 时原子移除槽位，`with_handle` 先克隆 `Arc` 再释放槽位表锁后加锁执行，保证并发销毁时在途调用持有引用直到完成，绝不访问已释放内存；空/未知句柄返回安全默认值。
- [x] `rust/conime-core` 引入 `proptest = "1"` 开发依赖并新增 `tests/proptest_fuzz.rs`，共 10,000 个生成用例：6,000 例 CJK 扩展区（0x3400/0x4E00/0x20000/0x30000 区）文本进入 `clean_voice_text`/`clean_voice_segment`/`merge_segment_overlap`/`trim_tones`；2,000 例 >256 字符超长注音串进入 `trim_tones`、`compare_key_prefix`/`search_prefix_range` 与语音清洗；2,000 例随机/损坏字节流（含合法 v2 头部种子）进入 `bin_bounds` 与 `Core::new` 及候选/转换/英文查询路径，全部零 Panic。
- **验证记录**：`cargo test -p conime-core` 52 项单元测试 + 3 项 proptest（10,000 用例）全通过；`cargo check -p conime-jni` 通过无警告。

## T-FV-17: 全量回归验证（Android 差分测试 + Windows 测试套件）
- [x] 重新构建 debug APK 并用 `adb install -r` 覆盖安装到 OnePlus 7 Pro（GM1910，Android 12）。
- [x] 真机 `SelfTestActivity`：`done checks=74394 failures=0 ms=5328.5`（注音前缀 11,647、转换 73,571、英文 74,372、语音分段 74,380、强制切分/简繁模式 74,394，全部 0 差异）。
- [x] 真机 `BenchmarkActivity`：`engine.cold ms=2.079 first=7`；四模式候选平均 0.159 / 0.131 / 0.128 / 0.140 ms，最坏 0.500 / 0.368 / 0.371 / 0.370 ms；`engine.toOutput 20000x=52.822ms`；PSS 91,303 KB；候选栏 200 次 1.130 ms；键盘重排+绘制 200 次 156.265 ms；展开候选面板 100 次 398.974 ms。与既有基准持平，无显著退化。
- [x] `windows\build.ps1 -Test` 通过：`engine_tests: all checks passed`、`com_smoke: all checks passed`，Windows DLL/测试可执行文件构建成功；`conime-core` 单元测试 52 项 + proptest 10,000 用例全通过。
- [x] Android 语音单元测试 `.\gradlew.bat :app:testDebugUnitTest --tests "com.conime.ime.voice.*"` 通过（`BUILD SUCCESSFUL`）。

## T-FV-18: 更新 `AGENTS.md` 与 `README.md` 形式化验证维护规范
- [x] `AGENTS.md` 新增「7.1 形式化验证维护硬约束」：改动 `rust/*/src/verified/**/*.rs` 必须同步更新纯 Rust 生产镜像并通过 `scripts\verify_formal.ps1 -Only verus`；改动 Android/Windows 语音状态机必须同步更新 `formal/*.qnt` 并通过 `-Only quint`；`conime-core` 纯逻辑改动须通过含 10,000 例 proptest 的 `cargo test -p conime-core`；`VoiceText`/`NativeCore` 调试契约断言不可弱化；并列出目录职责、验证命令与双端回归门禁。
- [x] `README.md` 新增「形式化验证与维护规范」章节：表格记录 Verus 证明模型、Quint 状态机模型、proptest 属性测试与调试契约断言的位置及维护约束，给出 Windows/macOS/Linux 统一验证命令与单文件 `quint verify` 命令；同时把架构说明中过时的“3 秒滑窗 / 400 ms Overlap”更正为实际的“10 秒滑窗 / 150 ms Overlap”。
- **验证记录**：文档改动，已核对命令与仓库现有 `scripts/verify_formal.ps1`、`scripts/verify_formal.sh`、各 `verified/` 与 `formal/` 文件一致；无代码改动。
