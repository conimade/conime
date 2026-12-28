# 问题记录：Android 语音识别大量输出“嗯”/无法识别且句尾 2–3 个字被吞

## 作者
- DeepSeek V4.1 Flash

## 现象
- **环境**：Android 输入法（Conime IME）本地语音输入（Streaming Zipformer + SenseVoice + Silero VAD）。
- **操作步骤**：长按空格持续说话，或说完一句话后松开空格结束录音。
- **预期结果**：正常识别整句语音，句尾完整上屏，不应出现大量无意义“嗯”。
- **实际结果**：
  1. 经常识别不出内容（“听不清”/空结果），或反复出现单独的“嗯”“额”等语气词；
  2. 一句话最后 2–3 个字经常被截断吞掉。

## 根因
- **核心原因**：
  1. **用固定能量阈值冒充 VAD**：`LocalSpeechRecognizer.runSession` 把 `frameRms >= 0.00316`（约 -50 dBFS）直接当作 `speechProbability = 1`。手机麦克风底噪/环境噪声普遍高于 -50 dBFS，导致所有帧都被判为“说话”，`AudioSegmenter` 永远无法通过 700 ms 静音触发自然停顿；结果只能每 3 秒在低谷处强制切分。噪声片段和切在半句话中间的碎片送入 SenseVoice 后，要么识别为空（无法识别），要么产生“嗯/额”等短语气词幻觉；同时 `clean_voice_segment` 按设计保留语气词，于是单独语气词被正式上屏。
  2. **SenseVoice 空结果回退到流式预览**：`finalizeSegment` 在 SenseVoice 已返回但结果为空时执行 `.ifEmpty { fallback }`，把流式 Zipformer 的噪声/幻觉文本当作定稿，进一步放大错误识别。
  3. **片段尾部按 `lastVoiceEnd` 硬截断**：`AudioSegmenter` 在自然停顿 flush 与 `flushSessionStop` 时只保留到最后一个超过阈值的“voiced”采样点。句尾弱读字/轻声（最后 2–3 个字）能量较低，被判为静音后会直接从 PCM 中裁掉，SenseVoice 根本没有收到这部分音频。
- **代码定位**：
  - `app/src/main/java/com/conime/ime/voice/LocalSpeechRecognizer.kt`：`runSession` 中 `SPEECH_RMS_THRESHOLD` 概率计算、`finalizeSegment` 的 `.ifEmpty { fallback }`。
  - `app/src/main/java/com/conime/ime/voice/AudioSegmenter.kt`：`maybeFlush`、`flushSessionStop` 使用 `lastVoiceEnd` 作为片段终点。
  - `app/src/main/java/com/conime/ime/voice/VoiceText.kt`：仅过滤假名/韩文，不剔除纯语气词片段。
- **诊断佐证**：
  - 真实 Silero VAD 模型已随包加载且 `Vad` API 提供 `acceptWaveform` / `isSpeechDetected`，但实时分段完全没有使用它，只有离线 `extractSpeech` 用作整段门禁。
  - 新增单测复现：1 秒有效语音后接 3 个低于阈值的尾音帧，修复前 `flushSessionStop` 只返回 1 秒音频，尾音帧全部丢失；修复后完整保留 1060 ms。

## 修复
- **修改方案**：
  1. **实时分段改用真实 Silero VAD**：新增独立的 `liveVad` 实例（避免与 `extractSpeech` 的 reset/clear 相互破坏状态），音频循环中逐帧 `acceptWaveform` + `isSpeechDetected` 提供语音概率；仅当 VAD 不可用时回退能量阈值。背景噪声不再被当成连续语音，自然停顿可正常触发，3 秒碎片切分大幅减少。
  2. **尾部保留 400 ms hangover**：`AudioSegmenter` 新增 `TAIL_HANGOVER_MS = 400`，自然停顿和松键收尾都取 `min(pendingLength, lastVoiceEnd + 400ms)`，把低于 VAD 阈值的句尾弱读字一并送入 SenseVoice；同时保留“强制切分后仅剩 overlap 不重复上屏”的判断。
  3. **不再用流式幻觉兜底空 SenseVoice 结果**：只有 `refine == null`（离线引擎不可用）才回退流式文本；SenseVoice 正常返回但为空时保持空。
  4. **丢弃纯语气词片段**：`VoiceText.isFillerOnly()` 识别仅由“嗯/恩/额/呃/啊/哦/唔/噢/诶/唉/呣/吖”和标点组成的片段，在定稿路径中置空；句子内部的语气词仍原样保留。
- **代码变更**：
  - `LocalSpeechRecognizer.kt`：新增 `liveVad`/`liveVadLock`/`ensureLiveVad()`，在 `prepare`/`ensureReadyForSession` 预加载，`releaseModelsNow` 释放；`runSession` 使用 live VAD 概率；`finalizeSegment`、`finalizeFallbackText` 接入纯语气词过滤与空结果策略。
  - `AudioSegmenter.kt`：新增 `voiceEndWithHangover()`、`TAIL_HANGOVER_MS`，调整 `maybeFlush` 与 `flushSessionStop` 的结束位置和 overlap 判定。
  - `VoiceText.kt`：新增 `isFillerOnly()`。
  - `AudioSegmenterTest.kt`：新增 `trailingWeakSpeechAfterLastVoicedFrameIsKept`，更新自然停顿片段时长期望以覆盖 400 ms hangover。
- **边界处理**：
  - 强切后无新语音（仅 overlap + 静音）仍不会产生重复尾部片段，原测试继续通过。
  - 语气词过滤只作用于“整段只有语气词”，不影响“嗯，我想问一下……”这类真实句内语气词（Rust 核心 `clean_voice_text` 行为未改动）。
  - 未修改任何持久化数据、协议或用户配置。

## 追加修复：松键后最后一句仍被吞

### 现象与日志
- 真机复测（`adb logcat`）出现：
  - `refine(auto) 2700ms ... 我看到最后几秒...` 后，松键尾部日志为
    `segment speech=1720ms forced=false fallback=1 -> 0`，且没有 SenseVoice `refine` 日志。
- 说明 `finalizeSegment` 中离线 `extractSpeech(pcm)` 的 Silero VAD 门禁把包含真实尾音的片段误判为“无语音”，直接返回空串，整个最后一句被丢弃。

### 修复
- `LocalSpeechRecognizer.finalizeSegment`：移除离线 VAD 的硬门禁，不再因为 `extractSpeech` 空结果直接丢弃片段；改为始终把完整片段送入 SenseVoice，由 SenseVoice 的 `<|nospeech|>` 语言标签、`languageAccepted` 与纯语气词过滤完成噪声门禁。
- `AudioSegmenter.flushSessionStop`：松键收尾不再按 `lastVoiceEnd + 400ms` 截断，保留完整 `pendingLength`（含 300 ms post-roll 与 VAD 未标记的弱尾音），同时保留“仅 overlap + 静音不重复上屏”的判断。
- 新增单测 `sessionStopKeepsLongWeakTailBeyondHangover`。

### 追加验证
- `.\gradlew.bat testDebugUnitTest --tests "com.conime.ime.voice.*" assembleDebug`：全部通过，APK 构建成功。
- `adb install -r app\build\outputs\apk\debug\app-debug.apk`：真机覆盖安装成功（未清除应用数据）。

## 追加修复（二）：偶发吞尾、尾部重叠与崩溃加固

### 根因补充
1. **松键尾段仍可能被丢弃**：
   - `AudioSegmenter.flushSessionStop` 仍要求 `hasSpeech`（或 `lastVoiceEnd > overlap`）才输出尾段。若最后一句轻声/短句全程未被 Silero VAD 标记为 voiced，或强切后新说的弱尾音未被标记，`hasSpeech`/`lastVoiceEnd` 条件会直接返回 `null`，整段尾音被吞。
   - `LocalSpeechRecognizer.refine` 对 `<333 ms` 的短尾段直接返回 `null`，若流式预览尚未追上（180 ms 节流）也会导致最后音节缺失。
2. **尾部大量重叠**：
   - 旧版每 3 秒强制切分并重放 400 ms 音频，`mergeSegmentOverlap` 最多只能去掉 1–4 字；400 ms 快语速可包含更多音节，且重放片段被 SenseVoice 重新识别后容易整段重复上屏。
   - 已按任务规范恢复为 9.0–10.5 秒滑窗、150 ms overlap，重放音频大幅缩短。
3. **崩溃退出风险**：
   - 历史 `exit-info` 中 `EXIT_SELF status=255` 来自 `modeling_unit` 为空的热词解析原生 `exit(-1)`（已由 `29255b3` 修复）。
   - `sherpa-onnx` 原生 VAD 配置 `minSilenceDuration/minSpeechDuration = 0f` 属于非法/边界配置，改为 0.1 s；离线 VAD 实例已移除，只保留一个带锁的实时 VAD 实例，避免并发 release/推理风险。
   - `ConimeImeService.commitVoiceText` 直接调用 `ic?.commitText` 未捕获异常，输入框在 SenseVoice 定稿期间失焦/销毁时可能抛异常导致输入法进程崩溃，已加 try/catch 保护。

### 修复（二）
- `AudioSegmenter.flushSessionStop`：仅在“超出 overlap 的新音频”为纯静音（RMS < -60 dBFS）时丢弃；其余情况无论 VAD 是否标记 voiced 都保留完整尾段（含 overlap、post-roll 与弱读字），并继续由强制切分后的 overlap 文本去重避免重复上屏。
- `LocalSpeechRecognizer.refine`：短于 300 ms 的尾段用静音补齐到 300 ms 后送入 SenseVoice，不再直接跳过。
- `LocalSpeechRecognizer.ensureLiveVad`：`minSilenceDuration = 0.1f`、`minSpeechDuration = 0.1f`，并改为按 512 采样点完整窗口喂入 Silero VAD。
- `ConimeImeService.commitVoiceText`：捕获 `commitText` 异常，避免定稿期间输入框失焦导致崩溃。
- 新增单测：`sessionStopKeepsWeakTailEvenWhenVadNeverDetectedSpeech`、`sessionStopKeepsWeakTailAfterForcedCut`，覆盖全程弱读与强切后弱尾音保留；既有 `overlapOnlyTailAfterForcedCutIsDiscarded` 继续验证纯 overlap+静音不重复提交。

### 验证（二）
- `.\gradlew.bat testDebugUnitTest --tests "com.conime.ime.voice.*" assembleDebug`：全部通过，APK 构建成功。
- `adb install -r app\build\outputs\apk\debug\app-debug.apk`：真机覆盖安装成功（未清除应用数据）。

## 本机验证
- **自动化测试**：
  - `.\gradlew.bat testDebugUnitTest --tests "com.conime.ime.voice.*"`：全部通过（含新增尾音保留用例与既有分段/overlap 用例）。
- **构建与部署**：
  - `.\gradlew.bat assembleDebug`：构建成功，生成 debug APK。
  - 同时修复了阻塞打包的资源重复问题：`app/build.gradle` 的 `optimizeOnnxModelsForAndroid` 现在只复制 `models_raw/sherpa/` 模型树，并清理生成目录中非 `sherpa` 的陈旧文件，避免与 `app/src/main/assets/conime_core.bin` 在 `mergeDebugAssets` 冲突。
  - 未安装到真机，未改动已安装设备数据。
- **手动验证场景**：
  1. 安静/有环境噪声环境下长按说话，确认不再反复输出单独“嗯”“额”，不再出现大片无法识别。
  2. 说完一句话后自然停顿或立即松开空格，确认最后 2–3 个字完整上屏。
  3. 连续长语音超过 10 秒，确认自然停顿切分与 3 秒强制切分仍正常、无重复上屏。
  4. 连续说完后快速点按（<250 ms）仍按原误触丢弃逻辑处理。
