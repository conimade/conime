# 问题记录：Android 输入法启用语音后一启动即崩溃退出

## 作者
  - DeepSeek（opencode）

## 现象
- **环境**：OnePlus GM1910 / Android 12 / Android Debug APK（versionCode 16，versionName 1.2.5），设备已开启语音输入开关 `voice_input=true`。
- **操作步骤**：切换/打开 Conime 输入法（或打开任意输入框弹出键盘）。
- **预期结果**：键盘正常显示，语音模型在后台预加载并常驻。
- **实际结果**：进程启动约 3–4 秒后直接退出，输入法无法使用；系统反复重启服务并最终切回其他输入法。日志中只有 sherpa-onnx 告警后出现 `Zygote: Process <pid> exited cleanly (255)`，没有 Java 崩溃栈或 `FATAL EXCEPTION`。

## 根因
- **核心原因**：T11 在流式 Zipformer 配置中启用了 `hotwordsFile` / `hotwordsScore`，但未设置 `OnlineModelConfig.modelingUnit`。sherpa-onnx Kotlin 该字段默认值为空字符串；原生层 `EncodeHotwords()` 在解析热词时发现 `modeling_unit` 不属于 `bpe` / `cjkchar` / `cjkchar+bpe`，直接调用 `SHERPA_ONNX_EXIT(-1)`，以退出码 255 结束整个进程，因此不会产生 Java 异常栈。
- **代码定位**：`app/src/main/java/com/conime/ime/voice/LocalSpeechRecognizer.kt` 的 `ensureOnline()` 中 `OnlineModelConfig` 配置；原生逻辑位于 sherpa-onnx `sherpa-onnx/csrc/utils.cc` 的 `EncodeHotwords()`。
- **诊断佐证**：
  - logcat 在每次进程退出前固定出现：
    `W/sherpa-onnx: utils.cc:EncodeHotwords:228 modeling_unit should be one of bpe, cjkchar or cjkchar+bpe, given`
  - 紧接着 `Zygote: Process <pid> exited cleanly (255)` 与 `ActivityManager: Process com.conime.ime has died`。
  - 该告警仅由 `LocalSpeechRecognizer.prepare()` 异步初始化流式模型时触发。

## 修复
- **修改方案**：在 `OnlineModelConfig` 中显式设置 `modelingUnit = "cjkchar"`，确保原生热词解析永远不会进入 `SHERPA_ONNX_EXIT(-1)` 分支。
- **代码变更**：
```kotlin
modelConfig = OnlineModelConfig().apply {
    ...
    modelType = "zipformer"
    // sherpa-onnx calls exit(-1) while parsing hotwords when
    // modeling_unit is empty (the Kotlin default), which
    // kills the IME process on startup. Use character-level
    // units so the native parser never aborts.
    modelingUnit = "cjkchar"
}
```
- **边界处理**：当前双语模型的热词中英文单词会被按字符拆分并因 `tokens.txt` 无对应小写 token 而由 sherpa-onnx 记录告警并跳过（不影响空 `hotwordsFile` 时的正常加载路径），但启动过程不再退出；后续若需恢复英文热词，应补全 `bpe_vocab` 并改用 `cjkchar+bpe`。

## 本机验证
- **自动化测试**：`.\gradlew.bat assembleDebug testDebugUnitTest` 通过。
- **构建与部署**：生成 Debug APK 并通过 `adb install -r` 覆盖安装到 OnePlus GM1910。
- **手动验证场景**：
  1. 设置默认输入法为 `com.conime.ime/.ConimeImeService` 后打开 `InputTestActivity`，键盘弹出，进程 PID 持续存活且未再出现 `exited cleanly (255)`。
  2. logcat 正常输出 `streaming model ready`、`SenseVoice model ready`、`Silero VAD ready`、`speech models warmed up`，语音预加载与麦克风 pre-roll 正常完成。
  3. 语音输入开关保持开启状态下重复启动输入法，未再触发进程退出。
