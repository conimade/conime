# 问题记录：Android SelfTestActivity 语音分段断言仍使用旧 3 秒/400ms 参数导致 6 项失败

## 作者
  - Buffy（Freebuff）

## 现象
- **环境**：OnePlus GM1910 / Android 12 / Debug APK（v1.2.5 工作区）。
- **操作步骤**：`adb shell am start -n com.conime.ime/.SelfTestActivity`。
- **预期结果**：74,394 项差分检查全部通过，`done checks=74394 failures=0`。
- **实际结果**：通用注音/转换/英文检查均通过，但语音分段 6 项失败：`voice max segment samples=160000`、`voice segmenter constants mismatch`、`voice hard cut reason/overlap mismatch`、`voice 25s chunks=3`、`voice 25s first chunk=10500ms`、`voice 25s last chunk=4150ms`。

## 根因
- **核心原因**：`AudioSegmenter.kt` 已按双端新方案改为 700 ms VAD 停顿 + 9.0–10.5 s 能量谷底/硬切分 + 150 ms Overlap（`MAX_SEGMENT_SAMPLES = 160_000`、`OVERLAP_SAMPLES = 2_400`），但调试自测 `SelfTestActivity.testVoiceSegmentation()` 的期望值仍停留在旧的 3 s 滑窗 / 400 ms Overlap（`48_000` / `6_400` / `9` 段 / `3_000 ms` / `1_400 ms`）。
- **代码定位**：`app/src/debug/java/com/conime/ime/SelfTestActivity.kt` 的 `testVoiceSegmentation()`。
- **诊断佐证**：Logcat `ConimeSelfTest` 仅 6 项语音分段断言失败，`AudioSegmenterTest` 的 JUnit 用例已按新参数全部通过。

## 修复
- **修改方案**：将自测断言同步为当前 `AudioSegmenter` 常量与行为：常量 `160_000 / 2_400 / 700 / 9_000 / 10_500`；能量谷底窗口改为 9.0–10.5 s（11 s 正弦 + 9.85 s 静音）；硬切分后待处理采样点为 `2_400`、片段长度 `168_000`；25 秒连续流输出 3 段，首段 `10_500..10_560 ms`，尾段 `4_100..4_200 ms`。
- **代码变更**：
```kotlin
if (AudioSegmenter.MAX_SEGMENT_SAMPLES != 160_000) { ... }
if (AudioSegmenter.OVERLAP_SAMPLES != 2_400 || ... HARD_CUT_MS != 10_500) { ... }
val valley = AudioSegmenter.findEnergyValley(valleyPcm, rate, 9_000, 10_500)
if (chunks.size != 3) fail(...)
```
- **边界处理**：仅修改 debug 自测代码，不改动生产 `AudioSegmenter` 与键盘逻辑；预期值与 `AudioSegmenterTest` 保持一致。

## 本机验证
- **自动化测试**：`.\\gradlew.bat :app:assembleDebug` 通过；`.\\gradlew.bat :app:testDebugUnitTest --tests "com.conime.ime.voice.*"` 通过。
- **构建与部署**：Debug APK 经 `adb install -r` 覆盖安装到 OnePlus GM1910。
- **手动验证场景**：
  1. 真机运行 `SelfTestActivity`：`done checks=74394 failures=0`。
  2. 通用注音/简繁/英文差分检查保持 0 差异。
