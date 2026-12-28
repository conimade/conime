# ONNX 构建期离线图优化验证记录（T-OPT-07）

- 验证日期：2026-12-29
- 适用版本：Conime v1.2.5（sherpa-onnx 2.0.4）
- 验证范围：Windows 端 `dist\models\` 优化模型加载与端到端语音识别；Android 端 Debug APK 内置优化模型加载与端到端语音识别；优化前后首次模型加载耗时与初始化阶段峰值内存对比；真实模型兼容性与原始模型自动降级兜底路径验证。
- 约束确认：本次验证**未修改任何 Rust/Kotlin 业务源码**，仅使用临时验证入口采集数据，验证完成后已全部移除。

## 1. 验证环境与方法

### 1.1 Windows 端

- 原始模型：`app\models_raw\sherpa\`（流式 Zipformer int8 三件套、SenseVoice int8、Silero VAD 及词表）
- 优化模型：`dist\models\sherpa\`（由 `tools\optimize_models.ps1` 按 `--target windows` / `ORT_ENABLE_ALL` 生成，包含 5 个 `.onnx` 与 2 个词表）
- 验证方式：通过 `conime-voice` 的 `VoiceDaemon` 真实加载链路（与 `conime_tray` 一致：先加载 Silero VAD，再并行加载流式 Zipformer 与离线 SenseVoice，随后执行 0.5 秒静音全链路预热），分别以独立进程加载优化模型与原始模型。
- 数据采集：
  - 加载耗时：`sender.preload()` 发出到 `ModelStats.loaded()` 置位（包含模型初始化与静音预热）；
  - 峰值内存：进程内 `K32GetProcessMemoryInfo` 返回的 `PeakWorkingSetSize`；
  - 识别结果：使用 `rust/conime-voice/tests/assets/zh_filler.wav` 走完整按住/松手分段定稿流程，断言输出文本为 `啊，我觉得明天可以去公园`。
- Windows 原始模型与优化模型均使用 `windows/build/bin/conime_core.bin`，保持除 sherpa 模型目录外环境一致。

### 1.2 Android 端

- 设备：OnePlus GM1910（Android 12 / API 31 / arm64-v8a / SM8150）
- 验证 APK：`app\build\outputs\apk\debug\app-debug.apk`（由 `.\gradlew.bat assembleDebug` 生成，内置 `optimizeOnnxModelsForAndroid` 产出的 `--target android` / `ORT_ENABLE_EXTENDED` 优化模型）
- 验证方式：在 Debug 包中临时加入仅用于验证的模型加载/解码入口，以与 `LocalSpeechRecognizer` 相同的 `sherpa-onnx` Kotlin AAR 2.0.4 配置依次加载 `OnlineRecognizer`、`OfflineRecognizer`、`Vad` 并执行 0.5 秒静音预热，随后解码 `zh_filler.wav`（16 kHz 单声道 PCM）并验证 VAD 可检测到语音段。
- 数据采集：
  - 每次运行前 `adb shell am force-stop com.conime.ime`，确保使用全新进程；
  - 加载耗时：`SystemClock.elapsedRealtime()` 从开始创建模型到预热完成；
  - 峰值内存：`/proc/self/status` 中的 `VmHWM`（进程峰值 RSS）与 `Debug.MemoryInfo.totalPss`；
  - 对比方式：
    1. `assets` 模式：从 APK 内置优化模型资产按生产路径释放到应用私有目录后加载，验证随包发布的优化模型可用；
    2. `external` 模式：将 `build/generated/assets/optimized_models/sherpa`（Android target 优化产物）与 `app/models_raw/sherpa`（原始模型）分别推送到应用外部私有目录后加载，保证两种模型的操作系统/文件路径/进程初始条件一致，用于公平对比性能。

## 2. 端到端加载与识别验证

### 2.1 Windows 端结果

| 模型 | 加载链路 | 识别文本 | 结果 |
| --- | --- | --- | --- |
| `dist\models\sherpa`（优化后） | Silero VAD + 流式 Zipformer + SenseVoice 初始化与静音预热均成功 | `啊，我觉得明天可以去公园` | 通过，无 ONNX Runtime 报错/算子不支持 |
| `app\models_raw\sherpa`（原始，兜底路径） | 同上 | `啊，我觉得明天可以去公园` | 通过 |

### 2.2 Android 端结果

| 模型来源 | 加载链路 | 识别文本 | VAD | 结果 |
| --- | --- | --- | --- | --- |
| APK 内置 `assets/sherpa`（Android 优化后） | `OnlineRecognizer` + `OfflineRecognizer` + `Vad` 初始化与预热成功，无 `OrtException` | `啊，我觉得明天可以去公园。` | `vad_segments=1` | 通过 |
| 外部 `build/generated/assets/optimized_models/sherpa`（Android 优化后） | 同上 | `啊，我觉得明天可以去公园。` | `vad_segments=1` | 通过 |
| 外部 `app/models_raw/sherpa`（原始，兜底路径） | 同上 | `啊，我觉得明天可以去公园。` | `vad_segments=1` | 通过 |

Android 端流式 Zipformer 同样输出中文流式预览（`啊我觉得天` 等），离线 SenseVoice 输出与 Windows 端一致的中文定稿文本。

## 3. 首次加载耗时与初始化阶段峰值内存对比

### 3.1 Windows 端（独立进程，3 次运行中位数）

| 指标 | 原始模型（raw） | 离线优化模型（dist/windows） | 变化 |
| --- | ---: | ---: | ---: |
| 首次加载 + 预热耗时 | 2685.4 ms | 1457.2 ms | **-45.7%**（缩短 1228.2 ms） |
| 进程 `PeakWorkingSetSize` | 402.6 MB | 380.4 MB | **-22.2 MB（-5.5%）** |
| 扣除空测试进程基线（8.9 MB）后的初始化增量峰值 | 393.7 MB | 371.5 MB | **-22.2 MB** |

说明：
- 原始模型 3 次测量加载时间：2660.8 / 2685.4 / 2700.4 ms；优化模型：1453.3 / 1457.2 / 1389.2 ms。
- 峰值内存 3 次测量：原始模型 402.6 / 402.7 / 402.2 MB；优化模型 380.5 / 379.1 / 380.4 MB。
- 优化后首次冷启动单次实测约 2354.8 ms，仍显著低于原始模型同条件约 2673.1 ms。

### 3.2 Android 端（外部私有目录同条件对比，全新进程，2 次运行均值）

| 指标 | 原始模型（raw） | 离线优化模型（android target） | 变化 |
| --- | ---: | ---: | ---: |
| 模型总加载 + 预热耗时 | 12505 ms | 5529 ms | **-55.8%**（缩短 6976 ms） |
| 其中流式 Zipformer 加载 | 3204 ms | 1398 ms | -56.4% |
| 其中 SenseVoice 加载 | 8794 ms | 3626 ms | -58.8% |
| 其中 Silero VAD 加载 | 53 ms | 32 ms | -39.6% |
| 静音预热耗时 | 455 ms | 474 ms | 基本持平 |
| 加载后进程峰值 RSS（`VmHWM`） | 448.9 MB | 441.3 MB | **-7.6 MB（-1.7%）** |
| 加载后 PSS（`Debug.MemoryInfo.totalPss`） | 389.6 MB | 383.3 MB | **-6.3 MB（-1.6%）** |

说明：
- 原始模型两次运行：加载 12503 / 12507 ms，`VmHWM` 459480 / 459832 KB，PSS 398853 / 399150 KB；
- 优化模型两次运行：加载 5584 / 5474 ms，`VmHWM` 454704 / 449060 KB，PSS 392648 / 392345 KB；
- 加载前空进程 RSS 约 77–79 MB，Android 端峰值内存主要被 SenseVoice 权重本身占据，因此优化后的内存收益小于加载耗时收益，但无异常峰值回涨；
- APK 内置优化模型 `assets` 模式实测加载 + 预热约 5854–5998 ms，PSS 约 390–392 MB，同样可正常初始化并识别中文（该模式在计时前包含约 290 MB 模型从 APK 到应用私有目录的释放步骤，故其 `VmHWM` 会包含资产释放阶段开销，不与 external 对比值直接混算）。

### 3.3 模型体积变化

| 模型 | 原始大小 | Windows 优化后 | Android 优化后 |
| --- | ---: | ---: | ---: |
| `encoder.int8.onnx` | 42,980,793 B | 42,766,272 B | 42,765,431 B |
| `decoder.int8.onnx` | 3,486,740 B | 3,485,927 B | 3,485,927 B |
| `joiner.int8.onnx` | 3,228,485 B | 3,228,000 B | 3,228,000 B |
| `silero_vad.onnx` | 643,854 B | 637,340 B | 637,340 B |
| `sensevoice/model.int8.onnx` | 239,233,841 B | 238,105,149 B | 238,105,149 B |

## 4. 兼容性问题记录与降级兜底验证

### 4.1 真实模型兼容性结论

- Windows 目标优化的真实模型（`ORT_ENABLE_ALL`）在 Windows `sherpa-onnx 2.0.4` 下可正常加载、预热并完成中文定稿，无 `OrtException` 或算子不支持。
- Android 目标优化的真实模型（`ORT_ENABLE_EXTENDED`）在 Android `sherpa-onnx 2.0.4` AAR 下可正常加载、预热并完成离线/流式识别，无 `OrtException` 或算子不支持。
- **跨目标复用告警**：验证中尝试将 Windows `dist\models\sherpa`（`ORT_ENABLE_ALL`）直接放到 Android 端加载，触发：
  `Fatal error: com.microsoft.nchwc:Conv(-1) is not a registered function/op`
  即 Windows 目标的 NCHWc 图融合产生的 `com.microsoft` 算子在 Android 内置运行时不可用。当前双端构建流水线已按目标隔离（Windows 只使用 `dist\models`，Android 只使用 `app/build/generated/assets/optimized_models`），因此不影响正式产物；但后续维护不得将 Windows 优化产物直接用于 Android 打包。

### 4.2 自动降级原始模型路径验证

- **Windows 端**：`tools/optimize_models.ps1` 对单个模型优化失败时自动复制原始 `.onnx` 并移除 `.stamp`（T-OPT-04 已注入非法模型验证）；本次再次实测原始模型 `app/models_raw/sherpa` 走同一 Rust 语音守护进程加载链路，初始化、预热与中文识别均正常。
- **Android 端**：实测在 `app/models_raw/sherpa/` 临时注入非法模型 `__fallback_test.onnx` 后执行 `.\gradlew.bat optimizeOnnxModelsForAndroid`：
  - 日志输出 `optimize_onnx.py failed (exit 2) ... falling back to raw model` 与 `using raw fallback model: sherpa\__fallback_test.onnx`；
  - 汇总 `optimized=5, fallback=1, copied=2`，Gradle 构建成功；
  - 生成的降级文件与注入原始文件字节数一致（17 B），且未残留 `.stamp`；
  - 删除临时非法模型后重新执行任务，`optimized=5, fallback=0, copied=2`，输出目录恢复仅包含正式模型与词表，无临时/过期文件残留。
- 综上，双端优化失败时均具备自动回退原始模型的可用路径，且原始模型本身可被 `sherpa-onnx 2.0.4` 正常加载识别。

## 5. 验收结论

- [x] Windows 端在零 Rust/Kotlin 业务代码修改前提下加载 `dist\models` 优化真实模型并完成中文离线语音转写，加载耗时中位数由 2685.4 ms 降至 1457.2 ms（-45.7%），峰值工作集中位数由 402.6 MB 降至 380.4 MB。
- [x] Android 端在零 Rust/Kotlin 业务代码修改前提下安装包含优化模型的 Debug APK，`sherpa-onnx` Kotlin 初始化无 `OrtException`/算子崩溃，离线与 VAD 识别正常；同条件加载耗时由 12505 ms 降至 5529 ms（-55.8%），峰值 `VmHWM` 由 448.9 MB 降至 441.3 MB。
- [x] 双端优化前后加载耗时与峰值内存数据已记录至本文档。
- [x] 真实模型兼容性与自动降级原始模型兜底路径均已验证并记录；跨目标使用 Windows 优化模型的算子限制已明确记录。
