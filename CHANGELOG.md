# 更新日志

## 未发布 — 2026-12-29

### 升级（双端离线语音识别主力模型）

- 定稿模型升级为 `sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2025-09-09`（约 228 MB），保持 C-API / JNI 接口与运行时代码零改动，提升中英混说、抗噪与标点断句准确率。
- 流式预览模型由 `small` 升级为标准版 `sherpa-onnx-streaming-zipformer-bilingual-zh-en-2023-02-20`（int8 量化），提升实时预览跟手准确率并完整支持 `hotwords_file` 热词增强。
- `tools/ensure_sherpa_models.ps1` 同步更新两套模型与 `silero_vad.onnx` 的下载归档、文件校验 SHA256 与解压映射路径，README 与 Windows 语音架构文档同步说明。

## 未发布 — 2026-12-27

### 调整（双端改回按住说话、松开结束）

- 按用户要求撤回此前“长按 1 秒进入免手持长录音、再短按一次结束”的交互：Windows 恢复为按住语音快捷键（右 Alt / 右 Ctrl / F2 / F3）说话、松开立即结束并提交最后一段；Android 恢复为长按空格（360 ms 触发）说话、松手结束并上屏。
- 保留 700 ms VAD 自然停顿 + 3 秒连续语音滑窗分段定稿、400 ms 强制切分 Overlap、文本去重、流式预览提示与胶囊累计已上屏字数等既有优化；两平台设置文案、提示语与语音架构文档同步更新。

## 未发布 — 2026-12-25

### 修复（长语音说话中途被自动停止录音）

- Android：移除 `VoiceInputController` 中 60 秒自动调用 `stop()` 的会话定时器，长按录音只由松键、失焦/隐藏键盘或取消结束；后台继续按 700 ms 自然停顿与 3 秒连续语音滑窗切片分批定稿上屏，不打断持续说话。
- 双端分段器（`AudioSegmenter.kt` / `conime-voice::segmenter`）：180 秒保护改为滚动窗口，到达上限时仅切分当前片段并保留 150 ms Overlap，随后继续接收音频，不再以粘性 `sessionLimitReached` 丢弃后续语音；补充越过熔断后仍持续切片输出的单元测试；连续说话切片间隔由 10 秒调整为 3 秒（2.7–3.0 秒能量谷底软切分、3.0 秒硬切分），自然停顿仍为 700 ms。
- 双端语音快捷键：Android 长按空格与 Windows 长按语音快捷键进入免手持长录音的阈值由 3 秒缩短为 1 秒；松手继续录音，再短按一次结束并提交剩余片段；分段定稿期间流式识别文本保留为提示且不被旧段定稿覆盖。
- 双端分段器（`AudioSegmenter.kt` / `conime-voice::segmenter`）：3 秒强制切分保留的尾音 Overlap 由 150 ms（2400 采样点）提升至 200 ms（3200 采样点），减少切分边界处的丢字；相关单测、真机自测与文档同步更新。
- 双端长语音切片丢字修复：强制切分（软/硬切与 180 秒滚动熔断）统一保留切分点前 **400 ms（6400 采样点）**音频作为下一段前缀重叠，重叠前缀不计入下一段 3 秒窗口以保持每 3 秒切分节奏，自然停顿切分重叠为 0；Silero VAD 仅用于判断片段是否含有效人声，不再裁剪片段首尾，避免弱声母/尾音在边界被二次吞掉；新增 `conime-core::merge_segment_overlap`（JNI `nativeMergeSegmentOverlap`）在 Windows 与 Android 定稿提交前按上一段末尾 6 字与当前段开头做最长 1–4 字前后缀去重（忽略标点/空白与英文大小写），防止 400 ms 音频重叠造成重复上屏。
- 双端语音转写（`conime-core::voice_clean`）：按用户要求改为“听到什么识别什么”，移除了语气词过滤（`嗯/额/um` 等）与重复词折叠（`我我我`、`like like` 等），仅保留中英混排空格、标点规范化、分段句末标点策略及简繁转换；Android 与 Windows 共用同一 Rust 核心，JNI 签名不变。

### 重构（双端长语音 VAD + 3 秒滑窗分段定稿）

- 共用算法：`conime-core` 新增 `clean_voice_segment(text, chinese, is_forced_cut)`，自然停顿保留句末标点，强制切分剥离末尾 `。！？.!?` 且保留逗号，并暴露 JNI `nativeCleanVoiceSegment`；`conime-voice::segmenter` 实现 `FlushReason`、20 ms 短时 RMS 能量谷底查找、2.7–3.0 秒软切分、3.0 秒硬切分 150 ms（2400 采样点）Overlap、700 ms 自然停顿与 180 秒会话熔断。
- Windows：语音引擎改为「流式 Zipformer 预览 + 串行 SenseVoice bounded 队列」双通道，切段时重置流式状态并递增 `segment_id`；队列积压达到 2 段时自动降级为流式兜底文本，防止采集阻塞与内存上涨；松开热键仅发送 FlushAndStop，等待队列排空后依次发出 `SegmentCommit`、`Final` 与 `State(Idle)`。协议新增 `SegmentCommit { seq, text }` 与 `Partial.segment_id`（兼容旧无 id 的 `PARTIAL` 行）；TSF 按 `segment_id` 丢弃过期预览，收到 `SegmentCommit` 即替换并结束当前 `ITfComposition` 正式上屏，继续保持下一段组字；语音胶囊累计已上屏字数并触发 300 ms 绿色脉冲。
- Android：新增纯 Kotlin `AudioSegmenter.kt`（与 Rust 相同参数与 150 ms Overlap）及 JVM 单测；`LocalSpeechRecognizer` 将流式预览与单线程 `ExecutorService` SenseVoice 串行定稿解耦，按 `segmentId` 有序提交，队列积压 ≥2 段时降级为流式兜底；`VoiceInputController` 新增 `onPartialResult(segmentId, text)` / `onSegmentCommit(segmentId, text)` / `onFinalSessionComplete()` 并过滤过期 `segmentId`；`ConimeImeService` 通过 `commitText` 无缝替换 composing 文本分段上屏；`VoicePanel` 显示「正在聆听…（已上屏 N 字）」；`SelfTestActivity` 新增分段边界、强制切分去句号及简繁四模式分段输出一致性断言。

### 修复（`build.cmd` 图形进度窗口最小化后无法恢复）

- 构建图形界面（`tools/build_gui.ps1`）在手动 `Application.DoEvents()` 消息泵循环中改用 `[System.Threading.Thread]::Sleep` 替代 PowerShell `Start-Sleep`。Windows PowerShell 5.1 的 `Start-Sleep` 会运行自己的管道/消息循环并吞掉任务栏点击/Alt+Tab 发送的 `WM_SYSCOMMAND`（`SC_MINIMIZE` / `SC_RESTORE`）消息，导致最小化后的进度/完成窗口无法通过任务栏或 Alt+Tab 恢复；`Invoke-WithProgress` 与 `Wait-ProgressUiClosed` 均已修正。

### 修复（Windows 11 开始菜单 / 搜索框仍显示繁体候选）

- Windows：设置读取新增用户可读快照 `%APPDATA%\Conime\config\settings.ini`，`conime-config` 读取时快照优先、文件不存在时回退 `HKCU\Software\Conime\IME`；设置保存同时尽力写入注册表与快照，保持旧版兼容。Windows 11 开始菜单、任务栏搜索等 AppContainer/低完整性 TSF 宿主无法读取 `HKCU` 时，仍能读取到用户选择的简体模式与字体/动效等全部设置。
- Windows：快照以唯一临时文件 + `sync_all` + `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)` 原子替换，避免写入中途崩溃损坏配置；目录与文件 DACL 以非破坏性方式追加 `ALL APPLICATION PACKAGES`（`S-1-15-2-1`）与 `ALL RESTRICTED APPLICATION PACKAGES`（`S-1-15-2-2`）的只读/执行权限，不删除既有权限；托盘与设置程序启动时自动修复/补齐快照。

### 重构（Windows UI 进程内收敛与 Window Band 生命周期）

- Windows：新增 `conime-ui::window_band`，使用 `OnceLock` 缓存 `user32.dll` 的 `GetWindowBand` / `CreateWindowInBand`，提供 `ZBID_*` 常量、空/无效句柄归一化为 `ZBID_DESKTOP`、`CreateWindowInBand` 高 Band 建窗与 `CreateWindowExW` 自动回退；宿主 Band 通过 `host_window_band` 按 `ITfContextView::GetWnd` → `GetFocus` → `GetForegroundWindow` 解析。
- Windows：候选窗、提交动画浮层、虚拟键盘与语音胶囊全部托管到 `BandAwareWindow`，记录请求 Band 与唯一 `<Class>_<hash>` 窗口类名；Band 不一致时销毁旧 HWND 并在目标 Band 重建，回退创建的窗口保留请求 Band 以避免反复重建抖动。语音胶囊重建时保留可见阶段、锚点、提示与流式预览文本。
- Windows：`VoiceCapsuleWindow`（兼容别名 `VoiceCapsule`）新增流式预览状态，TSF 将管道 `Partial` 事件映射为胶囊预览与 `ITfComposition` 预览，并继续通过 `GetTextExt` 跟随光标；`conime-tray` 保持无语音胶囊窗口/绘制/光标轮询，仅托管托盘图标、低级键盘钩子与音频/ASR 链路；`conime-voice-protocol` 保持纯数据/状态帧并导出 `VoiceUiFrame` 状态投影（无坐标或显示命令）。
- Windows：热重载安全加固：所有实现 DLL 创建的窗口类带模块路径哈希后缀；`Deactivate` 与组件 `destroy` 销毁全部窗口并 `UnregisterClassW` 对应类；候选窗重建时重新安装运行时回调并把语音事件队列通知 HWND 原子重定向到新候选窗，避免消息投递到已销毁窗口。

### 新增（Windows 中英文输入模式切换）

- Windows：注音模式下单击 `Shift` 切换到英文直输模式，英文模式下再次单击 `Shift` 切回注音；仅无其他按键配合的独立 `Shift` 按下/松开触发切换，原有 `Shift+经纬数字` 选字、`Shift+Tab` 符号/候选、`Shift` 标点及长按行为保持不变。英文模式 26 个字母直接提交半角 ASCII（`Shift` 大写、`CapsLock` 生效），数字/标点/空格/退格/方向键与 `Ctrl`/`Alt` 快捷键透传，不进入组字、候选窗、虚拟键盘或长按面板。
- Windows 语音：英文键盘模式下离线语音输入与中文模式保持一致，均固定按 `StartOptions.chinese=true` 进行中英文混说识别、中文标点风格清洗与简繁转换，定稿直接提交当前输入上下文；TSF 与托盘不再按输入模式切换语音语言或标点风格。

### 修复（Windows 开始菜单 / 搜索框无法输入中文）

- Windows：候选窗、提交动画浮层、虚拟键盘与语音胶囊改用 `GetWindowBand` / `CreateWindowInBand` 在宿主进程前台窗口相同的窗口 Band 中创建（不可用或普通桌面窗口时回退 `CreateWindowExW`），解决 Windows 11 开始菜单、任务栏搜索等高 Band 系统界面遮挡候选窗导致“无法输入中文”的问题；UI 仍在宿主进程内创建，无需额外后台渲染或提权。
- Windows：当受限宿主（如开始菜单/搜索宿主）主动终止 TSF 组合时，保留引擎内的注音缓冲与候选状态，定稿时改用 `ITfInsertAtSelection` 直接插入文本，避免每次按键被重置导致中文无法累积上屏。

### 修复（Windows 系统托盘输入语言图标）

- Windows：`conime_tsf.dll` 内嵌包含 16/20/24/32/40/48 像素的 `注` 品牌图标资源（构建时通过 Windows SDK `rc.exe` 编译进资源），TSF 注册补充 `GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT` 与 `GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT` 能力分类并在反注册时同步清理。修复系统仅保留简体中文、且仅安装 Conime 一个输入法时，Windows 托盘输入指示器不显示当前输入语言图标的问题；升级或重新运行安装脚本完成 TSF 注册后生效。

### 改进（Windows 系统托盘输入指示器同步中英文模式）

- Windows：实现 DLL 内嵌中文（蓝底 `中`）与英文（橙底 `A`）两套 16/20/24/32/40/48 像素状态图标，TSF 注册补充 `GUID_TFCAT_TIPCAP_INPUTMODECOMPARTMENT` 能力分类；激活时通过 `ITfLangBarItemMgr::AddItem` 注册 `GUID_LBI_INPUTMODE` 语言栏按钮项，并实现 `ITfLangBarItemButton`、`ITfSource`（`ITfLangBarItemSink::OnUpdate`）。单击 `Shift` 或点击输入指示器切换模式时，同步写入 `GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION`（中文 `TF_CONVERSIONMODE_NATIVE` / 英文 `TF_CONVERSIONMODE_ALPHANUMERIC`）、刷新图标/文本/工具提示，并保持 `GUID_COMPARTMENT_KEYBOARD_OPENCLOSE` 开启；停用时移除语言栏项并释放 sink。原有 `Shift` 组合与语音策略不变，不修改任何持久化用户数据。

### 改进（离线语音零延迟优化）

- Windows：语音守护进程默认常驻模型（`unload_after_idle: None`），仅在关闭语音输入或托盘退出时释放；托盘启动与设置重新启用时立即后台预加载，加载后对 Silero VAD、流式 Zipformer 与 SenseVoice 执行 0.5 秒静音全链路预热，避免首次真实按键承担模型加载与 ORT 首次执行开销；托盘进程最佳努力调用 `SetProcessWorkingSetSize(512 MB, 1 GB)` 提升工作集配额，降低后台闲置被系统裁剪的概率（非 `VirtualLock` 硬锁页）。
- Android：移除键盘收起后的 2 分钟闲置释放定时器；IME 服务创建或语音开关开启时即后台预加载模型，键盘展开时才启动 300 ms 麦克风预卷（保持隐私边界），加载后执行 0.5 秒静音在线/离线/VAD 预热；关闭语音开关或 IME 销毁时在后台等待在途推理线程结束，再释放模型，避免主线程阻塞或与原生推理竞态。
- Android 模型加载：`.onnx` 资源设为 `noCompress`；首次启用或版本升级时将模型释放到 `filesDir/asr_models`（临时文件 + fsync + 原子重命名 + 版本标记，失败自动回退 AssetManager），以绝对路径加载触发 ONNX Runtime 文件 mmap，减少 AssetManager 流式读取与堆内存峰值。
- 文档：同步更新 `README.md`、`windows/README.md`、`docs/windows-voice-architecture.md` 与 `docs/Conime_Voice_Zero_Latency_Optimization.md` 的模型生命周期与落地状态。

### 改进（Windows 语音冷启动初始化与后台预加载）

- Windows：`conime-voice-protocol` 新增 `VoiceState::Initializing` 与 `VoiceUiFrame::Initializing`；语音守护进程把模型加载移到独立后台线程，热键在加载期间到达时不再阻塞消息循环或直接返回「语音模型不可用」，而是进入初始化态并继续缓冲麦克风音频（含预卷），模型就绪后自动回放缓冲并转入聆听/识别；真实加载失败才上报 `ModelUnavailable`。
- Windows：模型加载改为先初始化 Silero VAD，再并行加载流式 Zipformer 与离线 SenseVoice，随后并行执行 0.5 秒静音全链路预热；预加载与首次 `Start` 共享同一加载任务，避免重复加载。
- Windows：语音胶囊新增「语音引擎加载中，请稍候…」初始化状态（不触发失败提示、不自动隐藏），TSF 在初始化期间松手同样可进入识别并等待定稿；失焦/取消/设置关闭仍会清理会话。
- Windows：托盘支持 `--autostart` 参数，登录自启项与 `ensure_tray_running()` 以 `--autostart` 启动；自启动且启用语音时先以降于正常优先级后台预加载模型，加载完成（或 60 秒兜底）后恢复普通优先级，避免影响登录与前台响应。

### 已知限制 / 后续项

- Android `mlock` 未实施：模型 mmap 由 sherpa-onnx 内部持有，公开 API 无法取得映射地址，且普通应用 `RLIMIT_MEMLOCK` 通常不足以锁定 43 MB 流式模型，留待设备实测后处理。
- ONNX Runtime `.opt.onnx` 预优化图缓存未实施：sherpa-onnx 2.0.4 的 C-API / Rust / Kotlin 配置均未暴露 `optimized_model_filepath` 或 SessionOptions，留待上游支持或构建期离线导出方案。
- 存储代价：`.onnx` 不压缩会增大 APK，首次启用/升级还会在应用私有目录保存约 290 MB 模型副本用于 mmap。

### 验证

- `cargo test -p conime-core`：16 项通过（含自然停顿保留句号、强制切分去句号/保留逗号）；`cargo test -p conime-voice-protocol`：5 项通过（含 `SegmentCommit` 与带 `segment_id` 的 `Partial` 往返）；`cargo test -p conime-voice --lib`：20 项通过（含 25 秒连续流九段切分、3 秒硬切 150 ms Overlap、700 ms 自然停顿与队列饱和降级）；`cargo build -p conime-tray` 无警告通过；`windows\build.ps1 -Test` 通过。
- Android：`gradlew testDebugUnitTest --tests "com.conime.ime.voice.AudioSegmenterTest"` 通过（含 60 秒连续流与 5×2 秒+1 秒停顿用例）；`gradlew assembleDebug` 通过；真机 `adb shell am start -n com.conime.ime/.SelfTestActivity` 输出 `done checks=74391 failures=0`。
- `cargo test --manifest-path Cargo.toml -p conime-voice`：12 项单元测试 + 6 项集成测试全部通过（含 `preload_keeps_models_resident_and_first_start_reuses_them` 与新增 `start_while_models_load_emits_initializing_and_buffers_audio`，覆盖启动预加载、常驻复用与禁用释放、加载期 `Initializing` 状态及缓冲音频在模型就绪后的完整识别）。
- `windows\build.ps1 -Test`：Rust x64 Release 构建通过，全部工作区单元/集成测试、`engine_tests`（含 Shift 单击模式切换状态机与英文模式 26 字母大小写/透传/长按禁用用例）与 `com_smoke`（含 `conime_tsf.dll` 内嵌品牌图标与实现 DLL 中/英文状态图标资源加载及差异检查）通过；本次开始菜单修复后重新构建并复跑全部测试通过。
- Android `gradlew :app:compileDebugKotlin --offline` 与 `:app:assembleRelease --offline` 均通过（仅既有弃用警告）；Release APK 318,791,933 字节（约 304 MiB），检查确认 `assets/sherpa/*.onnx` 与 `conime_core.bin` 均以 stored（未压缩）方式打包。

## v1.2.5 — 2026-12-24

### 新增

- Windows 离线语音输入完整接入 TSF：`conime-tray` 维护单实例离线语音守护进程（音频前端、Silero VAD、流式 Zipformer 与 SenseVoice 定稿推理、前后各 300ms 环形缓冲与 2 分钟空闲释放），通过命名管道与输入法通信；管道安全描述符同时允许当前用户与 AppContainer（`S-1-15-2-1`）。
- Windows 全局低级键盘钩子（`WH_KEYBOARD_LL`）接管右 Alt / 右 Ctrl / F2 / F3 语音热键，过滤自动连发与右 Alt 伴随的 `VK_LCONTROL`；TSF 通过管道同步焦点状态，仅在 Conime 拥有焦点时触发录音。
- TSF 流式组合预览：后台线程接收临时识别文本，经 UI 线程编辑 `ITfComposition` 展示虚线预览，松开热键后替换并提交定稿，失焦或取消时清理组合与录音状态。
- Windows 语音状态胶囊浮层：显示「正在聆听…」「识别中…」及无结果/失败提示，实时跟随当前输入光标位置，失焦立即取消。
- Android 端集成 Silero VAD 与前后各 300ms 防吞字环形缓冲，过滤纯底噪幻觉并改善首尾字被吞问题。
- Windows 构建与 MSI 打包复制 `sherpa-onnx` 运行库 DLL 及全部离线语音模型（Zipformer、SenseVoice、`silero_vad.onnx`）。

### 改进

- Windows 与 Android 设置页显示版本号 `v1.2.5`；版本升至 `1.2.5`（Android `versionCode 16`）。
- `build.cmd` 修复仓库根路径末尾反斜杠导致的 PowerShell 参数解析失败，并修正错误分支退出码。

### 其他

- 新增 MIT `LICENSE`。
- 更新 `docs/windows-voice-architecture.md`，记录托盘低级键盘钩子、TSF 焦点同步与光标追踪方案。

### 验证

- `windows\build.ps1 -Test`：完整构建与全部 Rust/Windows 测试通过（`engine_tests`、`com_smoke` 及语音管道、音频前端、模型推理等测试）。
- `build.cmd 2`：Windows Release、测试与 MSI 打包全流程通过，生成 `Conime-1.2.5-x64.msi`。
- Android `gradlew :app:processDebugResources` 通过；设置页版本显示与 Windows 11 记事本语音输入已实测。

## v1.2.4 — 2026-12-24

### 性能改进（Windows）

- 候选查词改为后台流式：新增独立只读 mmap 查询线程，按音节分批生成部分排序快照；UI 线程先显示组合标题与空候选网格，再通过自定义窗口消息逐批填充候选。新按键会使旧查询批次失效；提交、翻页、方向键、角标与符号操作需要完整候选时自动同步补全，保持原有行为。
- 冷启动优化：虚拟键盘改为首次启用时才创建；激活阶段不再同步拉起托盘进程或等待字体预热，托盘确保与 GDI 字体缓存预热移到后台线程并在停用时 join 后卸载实现 DLL；候选窗按窗口真实 DPI 直接创建字体，避免 96 DPI 初始化后按实际 DPI 二次重建；字典 rank 表延迟到首次计算候选时初始化，`symbols.txt` 延迟到首次打开符号面板时加载。
- 流式查询线程自行映射只读字典并在关闭时释放，不再每次激活泄漏字典映射；停用顺序调整为先关闭引擎并 join 后台线程，再销毁候选窗/虚拟键盘。
- 候选窗与虚拟键盘继续优化动效：淡入/淡出与选字高亮时长进一步缩短（候选窗显示约 55 ms、隐藏约 40 ms，键盘显示约 55 ms、隐藏约 40 ms），动画计时器帧间隔改为 4 ms。
- 仓库版本升级为 `1.2.4`（Android `versionCode 15`）。

### 文档

- 新增 [windows/NEXT_OPTIMIZATION.md](windows/NEXT_OPTIMIZATION.md)，记录下一阶段 Windows 性能优化方案、测量指标与实施顺序。

### 验证

- `cargo test --release -p conime-core`：5 项测试通过。
- `windows\build.ps1 -Test`：Release 构建通过，`engine_tests` 与 `com_smoke` 全部通过；新增流式候选部分批次、过期批次拒绝、完整结果与同步查询顺序一致、pending 期间立即提交等测试。
- `windows\package_msi.ps1 -NoBuild -Version 1.2.4`：生成 `Conime-1.2.4-x64.msi`，`ProductVersion=1.2.4`，并通过管理安装解包校验文件完整性与版本化实现 DLL 哈希。

## v1.2.3 — 2026-12-22

### 改进

- Android 展开「全部候选」面板高度改为屏幕高度的 50%（原约 80%）。
- Android 候选面板每页数量改为动态计算：按面板实际可见高度计算可容纳行数，结合候选长度自适应的 6 / 4 列得出每页数量，面板高度变化时自动重新分页，一页正好铺满无需滚动。
- 版本升级为 `1.2.3`（Android `versionCode 14`）。

## v1.2.2 — 未发布

### 改进

- Windows 选字/上屏动效消除闪烁并提升流畅度：抛射精灵改为小型分层窗口并通过 `UpdateLayeredWindow` 原子更新位置与内容（不再用整片抛射区域透明窗逐帧失效重绘）；候选窗与虚拟键盘每帧绘制到 32 位 DIB 双缓冲后，通过 `UpdateLayeredWindow(ULW_ALPHA)` 原子提交像素、位置、尺寸与整窗透明度，首次显示/移动前同步合成首帧，圆角改由像素 Alpha 通道定义（不再依赖 `SetWindowRgn` 与逐帧 `WM_PAINT` 提交），避免空白、旧帧或半绘制表面参与 DWM 合成；候选窗与虚拟键盘在动效期间保持显示直到抛射开始，选字停留延迟阶段不再重复重绘静态网格；动画计时器临时启用 1 ms 高精度分辨率、约 8 ms 一帧，改善高刷新率屏幕上的帧间隔抖动。
- Windows 其它动效流畅化：候选窗与虚拟键盘通过整窗透明度关键帧淡入/淡出（约 140 ms / 100 ms，抛射开始时约 110 ms 淡出），快速重新输入可从当前透明度平滑反向；候选窗与键盘在位置与尺寸未变化时跳过重复 `SetWindowPos` 与冗余重绘，减少连续按键抖动，关闭动效开关时直接切换。
- Windows 动效全面改为共享关键帧轨道（`rust/conime-ui/src/animation.rs`）：淡入/淡出、列/行扫过、行填充完成后的选中揭示与旧填充淡出、`Tab`/方向键/长按循环时的选中高亮交叉过渡、放大到 200% 的缓动与轻微回弹、抛物线抛射路径的缓入缓出及末段加速缩小、虚拟键高亮颜色交叉过渡/缩放回弹和连接箭头生长动画；相邻阶段使用端点速度平滑的缓动衔接，消除生硬突变，关闭动效开关时仍即时切换。
- Windows 长按按键输入模式调整候选顺序：把注音/声调放到最后一个候选，优先列出未按 Shift 与按 Shift 的字符。例如长按 `,` 键的候选依次为 `，`、`＜`、`ㄝ`（半角符号模式为 `,`、`<`、`ㄝ`），长按 `Q` 键为 `q`、`Q`、`ㄆ`。
- 清理残留的 `app/src/main/cpp/jni.cpp` 与旧 CMake/Ninja 构建缓存，仓库中已无项目自有 C++ 源码。
- 版本升级为 `1.2.2`（Android `versionCode 13`）。

### 验证

- Windows：`cargo test --manifest-path rust/Cargo.toml --target x86_64-pc-windows-msvc -p conime-ui --lib` 通过（分层窗口圆角透明通道单元测试 2 项），`windows\build.ps1 -Test` 通过（`engine_tests` 已覆盖长按 `,`/`Q`/`1`/`/`/`;`/`-`/`\` 键的全角与半角候选顺序及循环选择，并校验各关键帧轨道的端点、单调时间戳与缓动取值，`com_smoke` 通过），无编译警告。
- Windows：`windows\package_msi.ps1 -NoBuild -Version 1.2.2` 生成 `Conime-1.2.2-x64.msi`，`ProductVersion=1.2.2`，`msiexec /a` 解包文件完整。
- Android：`cargo test -p conime-core` 与 `gradlew :app:cargoBuild` 通过。

## v1.2.1 — 未发布

### 重构

- Android 注音核心改用 Rust：新增 `rust/conime-core`（安全解析 mmap 紧凑字典、候选排序、简繁过滤/转换、英文联想、学习调频与 `conime_core.bin` 校验）与 `rust/conime-jni`（cdylib `libconime_core.so`，直接使用 JNI UTF-16 接口保留扩展区汉字与未配对代理项语义）。
- Gradle 通过 `cargoBuild` 自动交叉编译 `aarch64-linux-android`（API 26），移除 `app/src/main/cpp`、CMake/NDK C++ 构建与 C++ JNI 桥；构建不再需要 CMake。
- Windows 版全部改用 Rust：新增 `rust/conime-com`（原始 COM/TSF vtable）、`conime-config`（设置读写/广播）、`conime-engine`（输入状态机）、`conime-ui`（候选窗与虚拟键盘）、`conime-tsf-impl`（可热重载实现 DLL）、`conime-tsf`（稳定壳 DLL 与 TSF 注册）、`conime-settings`（Win32 设置界面）、`conime-tray`（托盘）与 `conime-win-tests`（`engine_tests` / `com_smoke`）；Windows 与 Android 共用 `rust/conime-core` 和 `conime_core.bin`，保留 `IConimeImpl` ABI v1、产物名称、热重载行为与静态 CRT 链接。
- Windows 构建与测试改由 `windows/build.ps1` 调用 Cargo 完成（无需 CMake/Ninja），移除 `windows/src`、`windows/tests`、`windows/CMakeLists.txt` 中的全部 C++ 源码；MSI 打包仍生成 `Conime-1.2.1-x64.msi`。
- Android 版本升级为 `1.2.1`（`versionCode 12`）。

### 验证

- `cargo test -p conime-core` 通过；debug APK 在 OnePlus 7 Pro 上 `SelfTestActivity` 差分测试 74,372 项（注音前缀 11,647、简繁转换 73,571、英文 801）全部通过，0 差异。
- 同一设备基准：引擎冷启动约 51 ms，四种模式候选平均 1.5 / 1.0 / 0.85 / 0.59 ms，`toOutput` 20,000 次约 56 ms，关闭语音时进程 PSS 约 48 MB。
- Windows：`windows\build.ps1 -Test`（Cargo x64 Release）通过且无编译警告，`engine_tests.exe` 与 `com_smoke.exe` 全部通过；产物不依赖 VC Redistributable。
- Windows：`windows\package_msi.ps1 -NoBuild -Version 1.2.1` 生成 `Conime-1.2.1-x64.msi`，`msiexec /a` 解包文件完整且 `ProductVersion=1.2.1`。

## v1.2.0 — 2026-12-17

### 重构

- 注音候选、简繁过滤/转换与英文联想迁移到 C++17 native 核心，通过 JNI 返回 Unicode 码位；前缀匹配在 arm64 上使用 NEON 加速。
- 新增 `tools/build_core_data.py`，把仓库内文本 assets 打包为 `app/src/main/assets/conime_core.bin`（784,477 字节，12 个 section），运行时通过 `AssetFileDescriptor` 直接 mmap；打包时保持 `.bin` 不压缩，损坏或缺失资产安全降级为空结果。
- 新增 `GlyphCache`：系统字体 `Paint.hasGlyph` 结果存入本机 `glyph_cache_v2.bin` 并在后台低优先级预热，保留隐藏缺字候选的行为，同时消除首次输入的字形探测卡顿。
- 键盘改用 `KeyboardView` 单 View 直接 Canvas 绘制全部按键并处理触摸、长按语音、连发与翻页；候选条改为自绘 `CandidateStripView`，全部候选面板改为自绘 `CandidateGridView`，移除每键 `KeyView` 和每次输入创建的候选 `TextView`。
- 新增 debug-only `SelfTestActivity` / `BenchmarkActivity` / `InputTestActivity` 与冻结的旧引擎副本，用于差分测试与基准测量；release 不包含这些代码。

### 性能（OnePlus 7 Pro GM1910，Android 12）

- 引擎冷启动 339.0 ms → 34.2 ms；简体候选平均 37.1 ms → 1.2 ms、最坏 114.0 ms → 3.6 ms（首次无字形缓存 13.6 / 61.1 ms）。
- 繁体候选平均 5.2 ms → 1.1 ms；繁简/简繁候选平均 3.0 / 2.5 ms → 0.8 / 0.8 ms；`toOutput` 20,000 次 152.4 ms → 约 55 ms。
- 候选栏更新 200 次 856.3 ms → 1.2 ms；键盘重排绘制 200 次 254.3 ms → 160 ms；展开候选面板 100 次 2,486.3 ms → 384 ms。
- 关闭语音时进程 PSS 108,976 KB → 约 54–59 MB（首次生成字形缓存时约 84 MB）。
- 差分测试 74,372 项检查（注音前缀 11,647、简繁转换 73,571、英文 801）全部通过，0 差异。

## v1.1.0 — 2026-12-17

### 新增

- 中文简繁模式改为四选一：简体（候选只显示简体、上屏简体）、繁体（候选只显示繁体、上屏繁体）、繁简（显示繁体、上屏转简体）、简繁（显示简体、上屏转繁体）。设置页提供四按钮单选，默认繁体；旧偏好值 `sc` / `tc` 继续兼容。
- 新增 `script_chars.txt`、`script_s2t.txt`、`script_t2s.txt`：按 OpenCC 与 CC-CEDICT 证据把字典内 44,390 个汉字分为简体 41,195 字、繁体 40,703 字（交集 37,508 字），并生成单字转换映射。
- 新增 `tools/build_script_data.py` 生成上述数据，映射与字符解析支持扩展区非 BMP 汉字（如 𬭶 ↔ 𨭆）。

### 改进

- 候选栏与上屏文字统一按模式处理：学习记录保存显示候选文本，上屏时按需转换；切换模式清空候选缓存并保留学习记录。
- 语音输入输出字形跟随模式的上屏脚本：简体 / 繁简使用 `zh-CN`，繁体 / 简繁使用 `zh-TW` 并做简→繁转换；流式与定稿结果均按码位安全转换。
- 移除旧的 `voice_s2t.txt`，语音与候选共用 `script_s2t.txt`（3,881 条，覆盖 1,141 个非 BMP 字）。

### 修复

- 简繁转换与显示集查找改为按 Unicode 码位处理，扩展 B 区及以后的汉字不再被拆成代理项。
- 修正「苧」「緼」「藴」「輼」「醖」「麽」等同时出现在 OpenCC 简→繁与繁→简表中的异体字被误归入简体集的问题；「薴」繁→简现在归一到「苎」。

## v1.0.9 — 2026-12-16

### 修复

- 修复生僻字在候选面板显示成「?」的问题：引擎此前按 UTF-16 单元切字，扩展 B 区汉字（如 𢖛、𥕙）被拆成两个孤立代理项，ㄏㄟ 的候选因此显示为 18 个且其中 12 个是「?」；现按 Unicode 码位处理，恢复为正确的 12 个。
- 候选会跳过系统字体没有字形的字：这些字即使显示出来也只是空心方框，无法辨认。ㄏㄟ 在本机上现在只列出可以正常显示的黑、嘿、嗨、黒、潶、㱄 等 8 个候选。

## v1.0.8 — 2026-12-16

### 修复

- 修复「鸡」「鸟」等常用字打不出来：候选字库的排序数据与生成脚本不一致（生成时简繁共享字频，成品里却没有），现按现代汉语字频重排 44,390 个汉字，字集与音节完全不变。
- 输入已组成完整音节时，候选只取该音节：此前 `key.startsWith(buffer)` 会把 ㄐㄧㄚ / ㄐㄧㄡ / ㄐㄧㄝ 等更长音节一起并入，输入 ㄐㄧ 得到 2,754 个候选且常用字被挤到后面；现在 ㄐㄧ 只列 jī/jí/jǐ/jì 共 760 字，「鸡」进入全部候选第 1 页。

### 改进

- 展开「全部候选」面板时，键盘容器自动加高到屏幕的约 80%，收起后恢复原键盘高度，一屏可看更多候选。
- 候选面板翻页后回到第一行，不再继承上一页的滚动位置。
- `tools/build_zhuyin_dict.py` 支持传入「现代汉语汉字频率表」，生成结果与打包的 assets 完全一致。

## v1.0.7 — 2026-12-16

### 修复

- 修复 Android 14+（API 34+）设备打开设置页立即崩溃的问题：`targetSdk 36` 下读取 `Settings.Secure.ENABLED_INPUT_METHODS` 会抛出 `SecurityException`，现改用 `InputMethodManager.enabledInputMethodList` 与 `currentInputMethodInfo` 判断启用 / 当前输入法。
- 在 Android 16 平板（Lenovo TB375FC）上验证：设置页可正常启动，状态显示「已启用 · 当前正在使用」，「选择输入法」可弹出系统输入法选择框。

## v1.0.6 — 2026-12-16

### 新增

- 设置页新增「启用语音输入」开关，**默认关闭**。关闭时不创建语音控制器、不加载 sherpa-onnx 模型，输入法启动后就是一个纯注音/英文键盘。
- 关闭语音时，长按空格提示「语音输入已关闭，可在设置中开启」，候选栏提示改为「点注音符号输入中文」。
- 开启语音后仍在键盘出现时后台预热模型；关闭开关会立即取消会话、销毁控制器并释放模型内存。

### 改进

- 麦克风权限卡片随开关联动：语音关闭时显示「无需麦克风权限」并隐藏授权按钮；开启且未授权时自动弹出授权请求。
- 实测语音关闭时进程 PSS 约 117 MB，且日志中不再出现模型加载记录。

## v1.0.5 — 2026-12-16

### 新增

- 汉字覆盖从约 1.2 万字扩展到 44,390 字：GB2312 6763 字全部可用，GBK 覆盖 20,892 / 20,902，Big5 覆盖 13,058 / 13,061（缺的 10 个是没有普通话音节的度量衡用字）。
- 「全部候选」面板支持分页：每页 48 个，`‹ ›` 翻页，标题旁显示「共 N 个 · x/y」，单音节几百个同音字都能翻到。
- 符号页左右滑动增加侧移动画与页码胶囊（如「▶ 中文 3/4」），分类标签下方常驻「当前/总数」。

### 改进

- 候选栏只显示前 10 个高频候选，去掉左右翻页箭头，改用右侧向下箭头打开分页面板。
- 移除候选栏右侧的麦克风按钮，语音输入统一为长按空格。
- 候选排序：字频优先，同频时简体排在繁体之前。

### 修复

- 修复 `ü` 音节（ㄌㄩ、ㄋㄩ 等）解析失败导致 258 条读音无法输入的问题。
- 修复每个读音只保留 48 个字造成的缺字：此前「计」「劃」等高频音节里的字会被截断丢失。
- 修复候选展开面板与键盘高度调节的相关问题。

## v1.0.0 — 2026-12-14

- 首个版本：注音中文 + 英文 26 键 + 长按空格本地离线语音输入，候选栏位于键盘上方。
