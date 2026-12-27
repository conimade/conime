Windows 版（TSF）本地离线语音识别架构设计

• 适用版本：Conime v1.2.5+
• 关联模块：rust/conime-core、rust/conime-config、rust/conime-voice、rust/conime-tray、rust/conime-tsf-impl、rust/conime-ui、rust/conime-settings、windows/
• 默认交互：长按右 Alt（VK_RMENU）1 秒进入免手持长录音，松手继续录音，实时展示流式预览并由 VAD/3 秒滑窗分段定稿上屏；再短按一次同一快捷键结束并提交最后一段，随后执行口语顺滑与简繁转换。

一、 进程隔离与总体架构

Windows TSF 输入法实现 DLL（conime_tsf_impl_<hash>.dll）会被直接注入到各个目标宿主应用进程（如记事本、浏览器、微信、编辑器等）中运行。严禁在 TSF DLL 内部直接加载约 270 MB 的 sherpa-onnx 推理模型，否则会导致每个打开的宿主应用都额外占用数百兆内存，并破坏实现 DLL 的热重载机制。

最佳实践：守护进程 + 命名管道（IPC）解耦

• 语音守护进程（conime-tray）：复用项目现有的后台单实例通知区域托盘进程，嵌入 conime-voice 模块，统一负责麦克风采集、前后 300ms 环形缓冲管理、Silero VAD 有效人声检测、模型生命周期管理（启动预加载、静音预热与常驻内存，关闭语音输入时释放）、流式/离线双阶段推理以及文本后处理。托盘不创建、绘制或轮询任何语音胶囊/输入法浮层窗口，仅通过命名管道发送纯数据与状态帧。
• TSF 宿主端（conime-tsf-impl + conime-ui）：负责通过命名管道同步焦点、保留热键兜底判定，并在宿主进程内通过 `BandAwareWindow` 创建候选窗、提交动画浮层、虚拟键盘与语音状态胶囊，使其始终与宿主窗口处于同一 Window Band；语音胶囊通过只读 `ITfEditSession` 定时读取 `ITfContextView::GetTextExt` 跟随输入光标，并将接收到的临时预览/定稿文本写入 TSF 编辑上下文（ITfContext）；全局热键钩子（`WH_KEYBOARD_LL`）由 `conime-tray` 统一持有。

数据流向

显示安全码
下载 SVG 格式图表

二、 分模块开发规范


1. 配置层（rust/conime-config）与原生设置界面（rust/conime-settings）

• 配置结构扩展：在 conime-config 中新增以下持久化配置字段：
	• voice_enabled: bool：默认 false（与 Android 端保持一致，关闭时不加载模型、不拦截热键、不开启预热采集）。
	• voice_hotkey_vk: u32：默认 0xA5（VK_RMENU，右 Alt 键），支持在设置中切换为右 Ctrl（0xA3，VK_RCONTROL）或功能键（如 VK_F2）等。
• 配置快照与受限宿主兼容（未发布）：`conime-config` 读取设置时优先读取 `%APPDATA%\Conime\config\settings.ini`，文件不存在时回退 `HKCU\Software\Conime\IME`；保存时同时尽力写入注册表与快照，快照采用同目录临时文件 + `sync_all` + `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)` 原子替换，并以非破坏性 DACL 追加 `ALL APPLICATION PACKAGES` / `ALL RESTRICTED APPLICATION PACKAGES` 只读/执行权限。托盘与设置程序启动时调用 `ensure_settings_snapshot()` 修复/补齐快照，解决 Windows 11 开始菜单/搜索等 AppContainer TSF 宿主无法读取 `HKCU` 而回退默认繁体设置的问题。
• Win32 设置界面扩展：
	• 在 rust/conime-settings 的原生 Win32 设置窗口中增加「启用本地离线语音输入」复选框及「语音输入快捷键」下拉选择框。
	• 用户点击保存后，通过现有的设置广播机制通知所有已加载的 TSF 实例及 conime-tray 进程更新状态。

2. 热键拦截归属与上屏控制（rust/conime-tsf-impl & rust/conime-tray）

热键拦截由 conime-tray 的全局低级键盘钩子（WH_KEYBOARD_LL）统一执行，仅在 voice_enabled == true 且存在已聚焦的 Conime TSF 上下文（TSF 通过管道上报 Command::Focus）时生效，从而覆盖 Windows 11 记事本等不会把右 Alt 送入 ITfKeyEventSink 的现代宿主，同时不影响普通菜单 Alt 与其他应用。TSF 文本服务的 ITfKeyEventSink 仍保留同样的热键兜底处理与焦点同步：
• 托盘 WH_KEYBOARD_LL 钩子（主路径）：
	• 匹配配置的右 Alt / 右 Ctrl / F2 / F3；右 Alt 同时兼容 VK_RMENU 与带扩展位（bit 24）的 VK_MENU，并吞掉可能伴随合成的 VK_LCONTROL，防止 AltGr 激活宿主菜单。
	• 吞掉热键按下、自动连发（重复 keydown）与松开事件；首次按下进入 1 秒等待，保持按下满 1 秒才向 conime-voice 发送 Start 进入免手持长录音，未满 1 秒松开则取消等待；录音期间松开不停止，之后再次短按才发送 FlushAndStop（Command::Stop），等待引擎排空串行 SenseVoice 队列中剩余片段并发出 `SegmentCommit` 与 `Final`、回到空闲状态后再切回托盘空闲态，焦点切换或设置变更时发送 Cancel。
	• 钩子回调运行在 conime-tray 的消息循环线程，通过 KBDLLHOOKSTRUCT 的 LLKHF_UP / LLKHF_EXTENDED 标志区分按下、松开与扩展键，非热键事件始终 CallNextHookEx 透传。
• TSF OnTestKeyDown / OnKeyDown / OnTestKeyUp / OnKeyUp（兜底与状态同步）：
	• OnTestKeyDown / OnTestKeyUp 只判定并设置 *pfEaten = TRUE，不在测试回调中改变录音状态；真正的状态转换在 OnKeyDown / OnKeyUp 中完成。
	• 校验 voice_enabled == true 且当前处于空闲状态。
	• 精确匹配配置的热键（默认 wParam == VK_RMENU 时，必须在 lParam 中校验扩展键标志位 bit 24 == 1，以严格区分左 Alt 与右 Alt）。
	• 拦截自动连发（Auto-Repeat）：长按按键期间 Windows 会持续触发重复的 WM_KEYDOWN（lParam 的 bit 30 == 1），必须过滤掉重复按下事件，仅在首次按下时触发录音。
	• 返回 *pfEaten = TRUE 吞掉该按键事件，防止触发宿主窗口菜单栏焦点激活；首次按下启动 1 秒长按计时，满 1 秒才向 conime-tray 发送 StartVoice 指令并显示录音状态浮层，松开继续录音，再次短按结束并发送 FlushAndStop。
• 分段预览与定稿更新：
	• 收到 `Partial { segment_id, text }` 后，丢弃 `segment_id` 小于当前活跃段号的过期包，记录最新非空流式文本作为胶囊持续提示，并通过 TSF EditSession 创建或更新当前 ITfComposition 范围，在光标处展示正在组字的虚线预览文本。
	• 收到 `SegmentCommit { seq, text }` 后，将活跃段号推进到 `seq + 1`，用 EditSession 将当前 ITfComposition 内容替换为定稿文本并调用 EndComposition 完成正式上屏；胶囊在分段定稿后继续保留最近一次流式文本提示，若更新段的 `Partial` 已先到达则在提交旧段后立即恢复其 Composition 预览，随后保持录音态等待下一段 `Partial`。
	• 管道事件在后台线程接收后通过 PostMessageW 投递到 TSF UI 线程，再在 UI 线程中执行 RequestEditSession，避免跨线程调用 TSF 编辑接口。
• OnTestKeyUp / OnKeyUp：
	• 未满 1 秒时检测到热键抬起仅取消等待；免手持录音期间抬起不结束录音。录音中再次短按热键时立即将浮层切换为「识别中…」，并向 conime-tray 发送 FlushAndStop 指令（后台会自动补采 300ms 尾音、切出最后一段并由串行队列定稿）。
	• 收到 `Final(text)` 后，通过 EditSession 将最后一段定稿文本替换当前 Composition 内容并调用 EndComposition 完成正式上屏（若无激活的 Composition，则通过 ITfInsertAtSelection 直接插入光标处；若该文本已作为最后一个 `SegmentCommit` 上屏则只结束会话），随后隐藏录音浮层。

3. 音频前端（前后 300ms 缓冲 + Silero VAD）与推理引擎（rust/conime-voice & rust/conime-tray）

在 Rust workspace 中新增 rust/conime-voice crate，并集成进 rust/conime-tray：
• 麦克风采集与前后 300ms 环形缓冲区（audio_frontend.rs）：
	• 引入 cpal crate 采集系统默认输入设备音频流，实时重采样并归一化为 16kHz、单声道、f32 PCM 格式（300ms 对应 4800 个采样点，约 19.2 KB）。
	• 前 300ms 预卷缓冲（Pre-roll Ring Buffer）：仅在输入法处于激活上下文且 voice_enabled == true 时维持定长 4800 采样点的环形缓冲区；按下热键瞬间导出全部历史样本拼接到音频开头，消除按键延迟与麦克风唤醒导致的吞首字问题；一旦输入法失焦或切出，立即停止采集并清空缓冲，避免常驻占用系统麦克风指示灯。
	• 后 300ms 尾音补采（Post-roll Tail）：收到 StopVoice 后进入 PostRolling 状态，继续采集 4800 采样点尾音后再关闭本轮采集，防止松手过快截断句尾韵母。
	• 误触保护：若从按下到松开的总按住时长低于 250ms，直接丢弃本次缓冲并回复空定稿，避免轻触热键误触发识别。
• Silero VAD 有效人声切片：
	• 加载 sherpa-onnx 轻量级 silero_vad.onnx（约 1.8 MB，推荐参数：threshold = 0.5、min_silence_duration = 0.5s、min_speech_duration = 0.2s、window_size = 512、max_speech_duration = 20.0s）。
	• 定稿阶段将包含前后 300ms 保护的完整音频送入 SherpaOnnxVoiceActivityDetector 判断是否含有效人声；若 VAD 未检测到有效人声，直接返回空字符串（触发「没有听清，请再说一次」），彻底消除空调声、键盘敲击声等纯环境噪音产生的幻觉乱码。VAD 只做人声门禁，不再裁剪片段首尾，识别输入保持完整片段 PCM。
• 双模型推理与文本后处理管线：
	• 复用 app/src/main/assets/sherpa/ 目录下的流式双语模型（zipformer-small-bilingual-zh-en int8）与定稿模型（sense-voice-zh-en-ja-ko-yue int8），SenseVoice 初始化 language 参数保持自动检测（"" / "auto"），支持纯中文、纯英文及中英混说。
	• 分段定稿流水线（`conime-voice/src/segmenter.rs` 与 `engine.rs`）：音频同时送入流式 Zipformer（实时 `Partial { segment_id, text }`）与 `ChunkedAudioAccumulator`。自然停顿达到 700 ms 触发 `VadPause`；连续语音进入 2.7–3.0 秒窗口后扫描 20 ms 短时 RMS 能量谷底触发 `MaxDurationSoftCut`，到达 3.0 秒触发 `MaxDurationHardCut` 并保留切分点前 400 ms（6400 采样点）音频作为下一段前缀 Overlap（重叠前缀不计入下一段 3 秒窗口，自然停顿无重叠）；每 180 秒滚动熔断（只切分当前窗口并继续录音，不终止会话，Android 端同样对齐且移除了 60 秒自动停止定时器）。切段后递增 `segment_id`、重置流式解码器，把音频推入容量 3 的 bounded 队列由独立串行 SenseVoice worker 按 FIFO 定稿；当积压达到 2 段时跳过 SenseVoice 推理，直接以已保存的流式兜底文本定稿，防止 CPU 推理过慢阻塞采集。
	• Silero VAD 在定稿阶段只作为有效人声门禁，命中后送入完整片段 PCM（含 400 ms 重叠前缀）而不再二次裁剪头尾，避免边界弱声母/尾音被吞。上一段为强制切分时，定稿文本先经过 `conime_core::merge_segment_overlap(prev_tail, curr_text)` 去掉 1–4 字的边界重复前缀（忽略标点空白与英文大小写，保留非重叠原文），再发出 `SegmentCommit`；Android 端 `CommitSequencer` 通过 JNI `nativeMergeSegmentOverlap` 执行相同去重。定稿结果随后传入 `conime_core::clean_voice_segment(raw, chinese, is_forced_cut)`（按识别内容原样保留“嗯、额、like like”等语气词与重复词，仅规范化标点与混排空格；自然停顿保留句末标点，3 秒强制切分剥离 `。！？.!?` 但保留逗号）以及 conime-core 的简繁转换接口（跟随 Windows 设置中的「简繁四模式」），随后以 `SegmentCommit { seq, text }` 实时转发给 TSF。Android 端 `AudioSegmenter.kt` 对齐同一组切分参数并在独立单线程 Executor 上串行执行 SenseVoice 定稿，通过 `onSegmentCommit` 分段 `commitText` 上屏。
• 启动预加载与常驻：`conime_tray.exe` 启动时若已启用语音输入，立即在独立后台线程加载模型（先初始化 Silero VAD，再并行加载流式 Zipformer 与离线 SenseVoice，随后并行执行 0.5 秒静音的 VAD / 流式 / 定稿全链路预热），并最佳努力调用 `SetProcessWorkingSetSize` 将工作集最小/最大配额设为 512 MB / 1 GB，降低后台闲置被裁剪的概率（该 API 设置工作集配额，并非 `VirtualLock` 硬锁页）。启用期间模型常驻内存、不设闲置卸载；仅在用户关闭语音输入或托盘进程退出时释放。登录自启项与 `ensure_tray_running()` 传入 `--autostart`：启用语音时托盘先降为低于正常优先级预加载，加载完成（或 60 秒兜底）后恢复普通优先级。
• 冷启动初始化态：模型加载期间按热键不再阻塞守护循环或返回模型错误；`conime-voice-protocol` 的 `VoiceState::Initializing` 通知 TSF 与胶囊显示「语音引擎加载中，请稍候…」，守护进程同时从麦克风缓冲预卷与本次说话音频，模型就绪后自动回放缓冲并切换到「正在聆听…」/「识别中…」；仅真正加载失败才上报 `ModelUnavailable`。
• 中英文输入模式与语音协同（未发布）：TSF 以独立的 `Shift` 按下/松开检测切换注音/英文直输（组合键不切换），英文模式字母键直接提交 ASCII，不进入组字。离线语音输入不随键盘模式改变策略，TSF 兜底与托盘全局热键均固定构造 `StartOptions { chinese: true, ... }`，英文模式下同样支持中英文混说并保持与中文模式一致的标点清洗与简繁转换，定稿直接提交当前上下文。输入法实现 DLL 同时注册 `GUID_LBI_INPUTMODE` 语言栏按钮项并实现 `ITfLangBarItemButton` / `ITfSource`，内嵌中文 `中` / 英文 `A` 状态图标；模式切换时写入线程 manager 的 `GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION`（`TF_CONVERSIONMODE_NATIVE` / `TF_CONVERSIONMODE_ALPHANUMERIC`）并调用 `ITfLangBarItemSink::OnUpdate(TF_LBI_ICON | TF_LBI_TEXT | TF_LBI_TOOLTIP)`，使 Windows 系统托盘输入指示器与 `Shift` 单击同步更新，`GUID_COMPARTMENT_KEYBOARD_OPENCLOSE` 保持开启。

4. 录音状态浮层 UI（rust/conime-ui，进程内创建）

• 语音胶囊由 `conime-ui` 的 `VoiceCapsuleWindow`（兼容别名 `VoiceCapsule`）实现，内部持有 `BandAwareWindow`；候选窗、提交动画浮层、虚拟键盘与语音胶囊统一通过 `window_band.rs` 创建，宿主 Band 变化时销毁旧 HWND 并在目标 Band 重建，语音胶囊重建期间保留当前可见阶段、锚点、音量与提示/预览文本。
• `conime-ui/src/window_band.rs` 用 `OnceLock` 缓存 `user32.dll` 的 `GetWindowBand` / `CreateWindowInBand`：高 Band 优先调用 `CreateWindowInBand`，API 不存在、返回空句柄/被系统放到桌面层或 `ZBID_DESKTOP` 时回退 `CreateWindowExW`；空/无效宿主句柄与原始 Band 0 归一化为 `ZBID_DESKTOP`。TSF 通过活跃 `ITfContextView::GetWnd()` 获取宿主 HWND，空时依次回退 `GetFocus()`、`GetForegroundWindow()`。`BandAwareWindow` 记录请求 Band，回退创建后不会因实际仍在桌面层而反复销毁重建。
• 浮层位置跟随当前输入光标：录音/识别/提示期间 TSF 以只读 EditSession 定时读取 `ITfContext::GetSelection` 与 `ITfContextView::GetTextExt` 更新锚点并同步重绘胶囊（无法取得时使用最近一次锚点），不再只在组合文本变化时才更新。
• 浮层清晰反馈五种视觉状态：「语音引擎加载中，请稍候…」（非错误提示，持续显示至模型就绪或被取消）、「正在聆听…」（附带基于实时 PCM 振幅计算的音量条）、流式预览文本、「识别中…」、以及无有效语音/错误提示（短暂提示后自动隐藏）；流式 `Partial` 事件同时更新 TSF 组合文本与胶囊预览。收到 `SegmentCommit` 时累计已上屏字数（如「正在聆听… · 已上屏 28 字」）并触发约 300 ms 绿色微光脉冲反馈，会话结束（`Final`/取消）时隐藏胶囊并重置计数。
• `conime-voice-protocol` 仅传纯数据/状态帧（`State`、`Level`、`Partial { segment_id, text }`、`SegmentCommit { seq, text }`、`Final`、`Error`）并导出 `VoiceUiFrame` 状态投影枚举（`Initializing`、`Listening { rms_level }`、`StreamingPreview { text }`、`Recognizing`、`SegmentCommitted { seq, text }`、`Finalized { text }`、`Cancelled { reason }`），不携带窗口坐标或显示指令。TSF 在 UI 线程消费事件并驱动胶囊，后台管道线程不直接操作 HWND。

5. 热重载窗口类隔离与清理（未发布）

• 实现 DLL 创建的所有窗口类名带模块路径哈希后缀（如 `ConimeCandidateWindowClass_<hash>`、`ConimeCommitOverlayWindowClass_<hash>`、`ConimeVirtualKeyboardWindowClass_<hash>`、`ConimeVoiceCapsuleWindowClass_<hash>`），避免新旧实现 DLL 在同一宿主进程短暂共存时类名冲突。
• `Deactivate`、组件 `destroy`、失败回滚路径与 `Drop` 均销毁所属 HWND 并 `UnregisterClassW` 对应窗口类；候选窗重建时重新安装消息/流式/提交回调，并把语音管道的通知 HWND 原子重定向至新候选窗，避免向已销毁窗口投递消息。

6. 构建与安装包打包（windows/）

• 更新 windows/build.ps1（`-Package` 可接续打包）与 NSIS 打包脚本 windows/package_nsis.ps1（生成 `Conime-<version>-x64-setup.exe`）。
• 构建与打包时自动将 sherpa-onnx 所需的 Windows x64 动态库（sherpa-onnx-c-api.dll、onnxruntime.dll 等）及 sherpa 模型目录（含流式 Zipformer、SenseVoice 与 silero_vad.onnx）输出至 windows/build/bin，并一并纳入 NSIS 安装包随安装部署到安装目录。

三、 Windows TSF 关键避坑指南

1. 右 Alt（VK_RMENU）的 AltGr 伴随按键干扰
	• 在部分 Windows 键盘布局下，按下右 Alt 键时系统会同时合成发送一个左 Ctrl（VK_LCONTROL，无扩展键标志位）按下事件，再发送 VK_RMENU（有扩展键标志位 bit 24 == 1）。
	• 在 ITfKeyEventSink 处理热键时，必须同时识别并清理该伴随的 VK_LCONTROL 状态，避免将其误判为 Ctrl 组合快捷键，从而污染后续的输入状态机。
2. 窗口失焦（Focus Loss）时的录音状态兜底
	• 若用户在按住右 Alt 录音过程中使用鼠标点击了其他应用窗口，或通过 Alt+Tab 切换焦点，当前宿主进程将无法收到对应的 OnKeyUp 事件。
	• 必须在 ITfThreadMgrEventSink::OnSetFocus 失去焦点回调以及 ITfCompositionSink::OnCompositionTerminated 回调中增加兜底逻辑：一旦检测到正在录音或预热采集时发生失焦或组合被外部终止，立即向 conime-tray 发送取消/停止预热指令、清理 Composition 并关闭浮层，防止界面卡死在录音状态或后台持续占用麦克风。
