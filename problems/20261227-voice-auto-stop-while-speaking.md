# 问题记录：长语音说话过程中录音被自动终止

## 现象
- **环境**：Android 端（Conime IME 1.2.5）及 Windows 端长语音识别。
- **操作步骤**：长按空格 / 右 Alt 持续说话超过 1 分钟，期间不停顿或持续连续语音。
- **预期结果**：只要用户不松开按键，录音应持续进行；后台按 VAD 停顿（700 ms）或 3 秒滑窗自动切片并分批上屏，不打断当前录音。
- **实际结果**：Android 端在持续说话 60 秒时被自动送入 `Recognizing` 并结束录音；此外 Android/Windows 的分段器在累计 180 秒后会永久拒绝后续音频，导致继续说话不再切分/上屏。

## 根因
- **核心原因**：Android `VoiceInputController` 在 `start()` 中注册了 60 秒的 `sessionTimeout`，到时无条件调用 `local.stop()`，把“长按说话”错误地限制为最多 60 秒；分段器的 180 秒熔断 `sessionLimitReached` 被设计成粘性终止标志，触发后 `pushFrame` 直接丢弃后续所有音频。
- **代码定位**：
  - `app/src/main/java/com/conime/ime/voice/VoiceInputController.kt`：`sessionTimeout` Runnable。
  - `app/src/main/java/com/conime/ime/voice/AudioSegmenter.kt`：`sessionLimitReached` 的提前返回与 `maybeFlush` 终止条件。
  - `rust/conime-voice/src/segmenter.rs`：`ChunkedAudioAccumulator::push_frame` 与 `session_limit_reached` 的终止逻辑。
- **诊断佐证**：Android 端 `VoiceInputController.stop()` 只应因用户松键或失焦取消而被调用；定时器是唯一的非用户主动结束路径。分段器单测原先断言 180 秒后 `push_frame` 返回 `null`，确认了粘性停止行为。

## 修复
- **修改方案**：
  1. 移除 Android `VoiceInputController` 的 60 秒自动停止定时器，录音只由松键、失焦/隐藏键盘或取消结束；释放后的 8 秒排空保护保留。
  2. 将双端分段器的 180 秒保护改为滚动窗口：到达上限时仅强制切分当前窗口（保留 150 ms Overlap）并继续接收后续音频，不再丢弃用户语音。
- **代码变更**：
  - `VoiceInputController.kt`：删除 `sessionTimeout` 字段、`postDelayed` 与相关 `removeCallbacks`。
  - `AudioSegmenter.kt` / `segmenter.rs`：新增 `nextSessionFuseMs` 与 `fuseFlushPending`，达到滚动上限时切出当前片段并推进下一窗口；`sessionLimitReached` 仅作已触发标记，不再阻断输入。
  - 单元测试改为验证越过熔断后仍持续切片输出。
- **边界处理**：短按 200 ms 误触丢弃逻辑未改动；焦点丢失/键盘隐藏仍通过 `cancel()` 立即取消；每个片段内存仍受 3.0 秒窗口约束，长时间说话不会无限增长。

## 本机验证
- **自动化测试**：
  - `cargo test -p conime-voice --lib`：20 passed（含滚动熔断新用例）。
  - `.\gradlew.bat testDebugUnitTest --tests "com.conime.ime.voice.AudioSegmenterTest"`：BUILD SUCCESSFUL。
- **构建与部署**：
  - `.\gradlew.bat assembleDebug` 通过并安装到真机。
- **手动验证场景**：
  1. 长按空格持续说话超过 60 秒，确认录音面板保持“正在聆听…（已上屏 N 字）”，松手后才进入识别并结束。
  2. 长按后 200 ms 内松开，仍提示“说话时间太短”并取消。
  3. 分段上屏后点击其他应用使输入框失焦，确认录音取消且不向新窗口误上屏。

## 追加修复（2026-12-27）：改为“1 秒长按进入免手持长录音，再点空格结束”

### 进一步定位
- 真机安装诊断日志版本后再次复现，`adb logcat` 显示 `onLongPressEnd` 与系统触摸 `ACTION_UP` 同一毫秒发生（`NoBackGesture: End gesture ACTION_UP ... x=591 y=2074`，录音仅持续 6.78 秒），并非应用定时器或识别线程主动停止。
- 原设计是“按住空格说话、松手结束”，录音生命周期完全绑定在单指持续触摸上；手指轻微滑离/抬起、系统手势或多点触摸抖动都会立刻触发 `ACTION_UP`/`ACTION_CANCEL`，导致用户感觉“说着就自动停了”。

### 修改方案
1. `KeyboardView.kt`：`LongPressAction.VOICE` 的长按触发阈值从 360 ms 调整为 **1 秒**；触发后 `voiceCaptured` 状态下松手不再调用 `onLongPressEnd`，`ACTION_CANCEL` 也不再结束录音。
2. `ConimeImeService.kt`：`onLongPressEnd` 不再停止语音；录音中（`voiceBusy && voiceListening`）短按空格通过 `onKey` 调用 `endVoice("toggleTap")` 正常收尾并上屏全部剩余片段。
3. 仍保留 `VoicePanel` 麦克风按钮的按住说话回调，以及失焦/隐藏键盘时的取消逻辑。

### 验证
- `.\gradlew.bat assembleDebug`：BUILD SUCCESSFUL，已 `adb install -r` 安装到真机（保留数据）。
- 预期交互：按住空格 1 秒听到触感/浮层出现后即可松手，之后可一直说话（后台按 700 ms 自然停顿 / 3 秒滑窗持续分段上屏）；再短按一次空格即可结束并提交最后一段。

## 追加修复（2026-12-27）：长录音模式下流式识别预览消失
### 根因
1. `LocalSpeechRecognizer.runSession` 每切出一个片段后调用 `engine.reset(onlineStream)` 复用同一个 `OnlineStream`；真机日志大量出现 `fallback=0`，说明 reset 后 Zipformer 流式预览基本不再产出文本，所以气泡和输入框里的流式提示从第二段起消失。
2. 旧片段 SenseVoice 定稿晚于新片段流式 partial 到达时，`onSegmentCommit` 会无条件清空 `voicePartial` 并把 composing 重置，新片段的实时预览被旧定稿覆盖且不会再次发出。
### 修复
- `LocalSpeechRecognizer.kt`：每次切段后创建全新的 `OnlineStream` 并释放旧流（创建失败时才退回 `engine.reset`），保证每个片段的流式预览都能持续输出。
- `VoiceInputController.kt`：旧片段 `onSegmentCommit` 不再清除已到达的新片段 `partial`。
- `ConimeImeService.kt`：新增 `voiceStreamHint` 在分段定稿间保留最近一次流式文本作为气泡提示；旧片段 `commitText` 完成后若存在更新片段的预览则立即 `setComposingText` 恢复，最终上屏仍以 SenseVoice 定稿文本为准。
### 验证
- `.\gradlew.bat assembleDebug`：BUILD SUCCESSFUL，已 `adb install -r` 安装真机。

## Windows 端同步修复（2026-12-27）：免手持长录音与持续流式提示
### 交互与问题
- Windows 原本按住语音快捷键开始、松开立即结束，不符合 Android 的免手持长录音交互；且分段 `SegmentCommit` 会清空流式预览，旧段定稿可能覆盖已经到达的新段预览，导致流式识别文本消失。
### 修复
- `conime-tray` 全局键盘钩子：按下热键进入 1 秒等待，未满 1 秒松开则取消；满 1 秒发送 Start 进入免手持录音并忽略后续松开与自动连发；录音中再次短按发送 FlushAndStop 排空剩余片段并结束。
- `conime-tsf-impl` 兜底键盘路径：同样实现 1 秒长按计时、未满 1 秒松开取消、满 1 秒开始后松开不停止、再次短按结束；新增 `voice_stream_hint` 在分段定稿间保留最近一次流式文本作为胶囊提示，旧段提交时若更新段 `Partial` 已到达则提交后立即恢复其虚线 Composition 预览，最终上屏仍以 SenseVoice 定稿为准。
- `conime-settings` 与文档同步更新为长按 1 秒开始、再按一次结束的描述。
### 验证
- `cargo build -p conime-tsf-impl -p conime-tray -p conime-settings`：编译通过无警告。

## 追加修复（2026-12-27）：连续说话切片间隔改为 3 秒
### 需求与调整
- 用户明确要求：连续讲话过程中每 3 秒切出一个片段送识别，而不是把自然停顿延长到 3 秒。
- 双端分段器（`AudioSegmenter.kt` / `conime-voice::segmenter`）：自然停顿恢复/保持 700 ms；连续说话软切窗口由 9.0–10.5 秒调整为 2.7–3.0 秒，硬切上限由 10.5 秒调整为 3.0 秒；`MAX_SEGMENT_SAMPLES` 由 160,000 调整为 48,000，仍保留 150 ms（2,400 采样点）Overlap。
- 同步更新 `AudioSegmenterTest`、`SelfTestActivity`、`conime-voice::segmenter` 单测及 README/Windows 文档/CHANGELOG 中的切片参数描述。

## 追加修复（2026-12-27）：语音转写改为原样保留语气词与重复词
### 需求与调整
- 用户要求“听到什么就识别什么”，不再自动剔除口水词（“嗯、额、um”）及类似 `like like` / `我我我` 的重复词。
- `rust/conime-core/src/voice_clean.rs`：移除 `remove_fillers`、`fold_stutters` 及相关词表/辅助函数；保留中英混排空格规范化、标点规范化、自然停顿/强制切分句末标点策略与简繁转换；Android JNI `cleanVoiceText` / `cleanVoiceSegment` 签名保持不变。
- 同步更新 `conime-core` 单测、`voice_daemon` 集成测试预期（3 秒强制切分不保留句末句号）及 README/Windows 语音架构文档/CHANGELOG。
### 验证
- `cargo test -p conime-core`：16 passed。
- `cargo test -p conime-voice --test voice_daemon`：6 passed。

## 追加修复（2026-12-27）：3 秒强制切分 Overlap 提升到 200 ms
### 现象与原因
- 用户反馈 3 秒切片本身正常，但切分边界处仍偶发丢字；原硬切只保留末尾 150 ms（2400 采样点）Overlap，且 150 ms 与 20 ms 帧长不对齐，下一段前缀会在 150/160 ms 间摆动，部分边界字在 SenseVoice/VAD 前处理中被裁掉。
### 修复
- 双端 `AudioSegmenter` / `conime-voice::segmenter` 将 `OVERLAP_MS` 由 150 提升为 **200**、`OVERLAP_SAMPLES` 由 2400 提升为 **3200**；硬切与 180 秒滚动熔断切分均保留末尾 200 ms 供下一段拼接，20 ms 帧对齐后每段前缀稳定为 200 ms。
- 同步更新 `AudioSegmenterTest`、`SelfTestActivity`、`segmenter` 单测的 Overlap 常量与 25 秒连续流预期（8 段约 3 s + 尾段约 2.6 s，总时长约 26.6 s）。
- 更新 README、`docs/windows-voice-architecture.md` 与 CHANGELOG 中的当前 Overlap 描述。
### 验证
- `.\gradlew.bat testDebugUnitTest --tests "com.conime.ime.voice.AudioSegmenterTest"`：BUILD SUCCESSFUL。
- `cargo test -p conime-voice --lib`：20 passed（含 `hard_cut_keeps_exact_200ms_overlap` 与 25 秒九段切分断言）。
- Android `assembleDebug` 通过并覆盖安装真机；`SelfTestActivity` 74392 项检查 0 失败。
- Windows `windows\build.ps1 -Test` 全部通过（Rust 单测、`voice_daemon`、`engine_tests`、`com_smoke`）。

## 追加修复（2026-12-27）：切片边界丢字升级为 400 ms Overlap + 文本去重 + 免 VAD 二次裁剪
### 现象与原因
- 3 秒切片后中间仍偶发丢字，原因为三者叠加：切分点劈在音节中间；定稿片段再经 Silero VAD 提取人声时裁剪掉边缘弱起音/尾音；仅加长音频重叠又会造成边界重字，因而不敢给足重叠。
### 修复
- 双端分段器将强制切分（2.7–3.0 s 软切分、3.0 s 硬切分、180 s 滚动熔断）的 Overlap 提升为切分点前 **400 ms（6400 采样点）**并拼到下一段开头；重叠前缀单独计数、不计入下一段 3 秒窗口，保持每 3 秒切一次；自然停顿切分不重叠。
- 定稿链路中 Silero VAD 仅判断片段是否含有效人声，命中后把完整 PCM（含重叠前缀）送入 SenseVoice，不再做首尾裁剪。
- `conime-core` 新增 `merge_segment_overlap(prev_tail, curr_text)` 并通过 JNI `nativeMergeSegmentOverlap` 暴露；Windows `engine.rs` 与 Android `CommitSequencer` 在上一段为强制切分时对当前段做最长 1–4 字前后缀去重（忽略标点/空白/英文大小写，避免把 `likes` 截成 `s`），无重叠时原样保留。由于 `conime-core` 不暴露汉字反查读音表，暂不做同音残字替换，只做字面重叠去重。
- 补充边界保护：强制切分后的自然停顿/松键如果只剩重放的 400 ms Overlap 而没有新语音，不再产出重复空片段；Windows 降级收尾时若兜底文本为空，改用最近一次已提交文本，避免 `Final("")` 导致整段结果丢失。
### 验证
- `cargo test -p conime-core`：17 passed（新增 `merge_segment_overlap_strips_boundary_duplicate`）。
- `cargo test -p conime-voice --lib`：21 passed（含 400 ms Overlap、Overlap-only 尾段丢弃与 25 秒九段切分断言）。
- `cargo test --workspace`：全部通过（含 `voice_daemon` 6 passed）。
- `.\gradlew.bat testDebugUnitTest`：BUILD SUCCESSFUL（`AudioSegmenterTest` 12 passed）；`assembleDebug` 通过并覆盖安装真机。
- `windows\build.ps1 -Test`：全部通过（Rust 单测、`voice_daemon` 6 passed、`engine_tests`、`com_smoke`）。
- Android 真机分段定稿实测通过（用户确认）。

## 追加调整（2026-12-27）：双端改回「按住说话、松开结束」
### 需求与原因
- 用户明确要求改回经典长按说话交互：Windows 按住语音快捷键说话、松开结束；Android 长按空格说话、松开结束，不再使用「长按 1 秒进入免手持录音、再短按一次结束」的切换模式。
### 修改方案
1. `KeyboardView.kt`：移除 `VOICE_LONG_PRESS_DELAY_MS` 特化，语音长按阈值恢复与其他长按一致的 360 ms；`ACTION_UP` / `ACTION_CANCEL` 恢复调用 `onLongPressEnd`。
2. `ConimeImeService.kt`：移除 `onKey` 中的 `toggleTap` 结束分支，`onLongPressEnd` 恢复调用 `endVoice()`；保留 `voiceStreamHint` 与分段定稿预览恢复逻辑。
3. `rust/conime-tray/src/main.rs`：移除 1 秒等待定时器与 `pending`/`recording`/`key_down` 状态，恢复 `held` 标志：按下即 `Start`，松开即 `FlushAndStop`。
4. `rust/conime-tsf-impl/src/lib.rs`：移除 `VOICE_HOTKEY_HOLD_TIMER_ID` 与 `voice_hotkey_pending`，恢复按下即 `start_voice_session`、松开即 `release_voice_hotkey`；保留 `voice_stream_hint` 与旧段提交时恢复新段 Composition 预览的处理。
5. `conime-settings` 与 `strings.xml`、`README.md`、`windows/README.md`、`docs/windows-voice-architecture.md`、`CHANGELOG.md` 同步回「按住说话、松开上屏」文案。
### 验证
- 分段器、VAD 门禁、400 ms Overlap、边界去重、`SegmentCommit` 分段上屏与流式预览保持逻辑均不变。
