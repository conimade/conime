# Conime 待办任务清单 (TASKS.md)

> 已完成任务已归档至 [archives/tasks_archive.md](./archives/tasks_archive.md)。
> 执行规范：严格按阶段顺序逐个认领并执行单个任务，完成当前任务的构建与验收后再进入下一个。

## 阶段四：语音识别准确率进阶调优与音频前端保护（在 T07 之后追加）

- [ ] **T08: 补充中文语境逆文本标准化（ITN）增强规则 (`rust/conime-core`)**
  - **目标文件**：`rust/conime-core/src/voice_clean.rs`
  - **具体要求**：
    - 在 `clean_voice_text` 管线中接入零外部依赖的中文 ITN 规范化处理（位于语气词/口吃折叠之后、最终标点修复之前）：
      - **百分比与小数**：将“百分之 + 中文数字/小数”（如 `百分之二十点五` -> `20.5%`、`百分之百` -> `100%`）转换为阿拉伯数字与 `%`。
      - **时间表达**：将中文口语时间（如 `三点半` -> `3:30`、`下午两点十五分` -> `下午2:15`、`十点一刻` -> `10:15`、`九点差五分` -> `8:55`）规范化为标准时间格式，注意避免误伤非时间语境（如“有道理，三点原因”不误转为 `3:00`）。
      - **金额与度量单位**：将口语金额（如 `三块五` / `三元五角` -> `3.5元`、`两百五十块钱` -> `250元`、`五万八` -> `5.8万`）规范化输出。
      - **网址与邮箱还原**：将口语读出的域名与邮箱符号（如 `三W点` / `www点` -> `www.`、`点com` -> `.com`、`点cn` -> `.cn`、`艾特` / `at` 夹在字母数字间 -> `@`）合并去除中间多余空格，还原合法 URL/Email 字符串。
  - **验收标准**：在 `voice_clean.rs` 中追加百分比、时间（含歧义保护）、金额、网址邮箱的单元测试，运行 `cargo test -p conime-core` 100% 通过。

- [ ] **T09: 集成 Silero VAD 与前后各 300ms 防吞字环形缓冲区（Android 端）**
  - **目标文件**：`app/src/main/assets/sherpa/silero_vad.onnx`、`app/src/main/java/com/conime/ime/voice/LocalSpeechRecognizer.kt`、`app/src/main/java/com/conime/ime/voice/VoiceInputController.kt`
  - **具体要求**：
    - 引入 `silero_vad.onnx`（约 1.8 MB）至 `app/src/main/assets/sherpa/` 并配置 `SileroVadModelConfig`（16kHz, `windowSize = 512`, `threshold = 0.5f`, `minSilenceDuration = 0.5f`, `minSpeechDuration = 0.2f`）。
    - **前 300ms 环形缓冲（Pre-roll）**：仅在键盘展开且语音开关开启时维持定长 `4800` 采样点（300ms @ 16kHz）的环形缓冲区；键盘收起时立即停止采集并清空缓冲以保障隐私与功耗；按下空格瞬间导出全部 300ms 历史音频拼入流式与定稿输入开头。
    - **后 300ms 尾音补采（Post-roll）**：松开空格瞬间 UI 立即切换为「识别中…」，后台录音线程继续采集 `300ms` 尾音后再停止并触发定稿；若总按住时长低于 `250ms`（误触轻点），直接丢弃不触发识别。
    - **VAD 有效人声切片**：定稿推理前先通过 `Vad` 提取有效人声片段（`SpeechSegment`）拼接后送入 SenseVoice；若未检测到有效人声，直接返回空结果触发「没有听清，请再说一次」，杜绝纯噪音幻觉乱码。
  - **验收标准**：快速按下空格即刻说话不吞首字、说完立即松开不吞尾音；纯环境底噪下按住空格不会误上屏幻觉文字。

- [ ] **T10: 集成 Silero VAD 与前后各 300ms 防吞字环形缓冲区（Windows 端 `rust/conime-voice`）**
  - **目标文件**：`rust/conime-voice/src/audio_frontend.rs`、`rust/conime-voice/src/lib.rs`、`windows/package_msi.ps1`
  - **具体要求**：
    - 在 `conime-voice` 中实现四阶段音频捕获状态机 `VoiceCapturePipeline`（`PreRolling` -> `Recording` -> `PostRolling` -> `PreRolling`）：
      - **Pre-roll（前 300ms）**：输入法处于激活上下文且开启语音时在后台维护 `4800` 采样点定长环形缓冲；失焦切出立即停止采集并清空缓冲；按下热键瞬间导出全部历史样本拼入开头。
      - **Post-roll（后 300ms）**：收到 `StopVoice` 后继续补采 `4800` 采样点尾音再结束本轮采集；按住总时长 `< 250ms` 视为误触直接丢弃。
    - 绑定 `sherpa-onnx` C-API 的 `SherpaOnnxVoiceActivityDetector` 加载 `silero_vad.onnx`，定稿前过滤纯底噪并同步更新 Windows 打包脚本复制该模型文件。
  - **验收标准**：编写 `audio_frontend.rs` 单元测试验证 `4800` 采样点环形溢出、前后拼接完整性与 `< 250ms` 误触丢弃逻辑，`cargo test -p conime-voice` 全部通过。

- [ ] **T11: 双端解码参数调优：热词增强、动态语种加权与 15~20s 长音频分段**
  - **目标文件**：`app/src/main/java/com/conime/ime/voice/LocalSpeechRecognizer.kt`、`rust/conime-voice/src/lib.rs`
  - **具体要求**：
    - **热词增强（Contextual Biasing）**：读取本地用户高频学习词（Android 端来自 `SharedPreferences`，Windows 端来自 `conime-core` 本地学习词频记录）并融合常见技术专有名词（如 `TSF`、`Rust`、`Bopomofo`、`Conime`），动态生成 `hotwords.txt` 注入流式 Zipformer（设置 `hotwords_score = 2.0`）。
    - **语种提示动态加权与兜底重解码**：SenseVoice 默认使用 `auto` 自动语种检测；当短促发音（如单字“是/对/好”）返回空、乱码、被拒的日韩语种或极低置信度单音节时，自动以当前键盘主语种（中文键盘传 `zh`，英文键盘传 `en`）执行一次兜底重解码。
    - **对齐 SenseVoice 最佳采样窗口（15~20s 自动分段）**：当单次按住说话超过 `15~20` 秒时，在 Silero VAD 检测到 `0.8~1.2` 秒静音停顿点处自动切片，将前半段音频提前送入 SenseVoice 定稿上屏并清空该段缓冲，避免超长音频注意力衰减导致吞字或漏字。
  - **验收标准**：用户高频英文词与专有名词流式识别准确率明显提升；短促单字不再误判为日韩语被丢弃；连续长按说话超过 25 秒可自动分段上屏且不漏字。


- [ ] **T12: 大文件 Git 忽略配置与 `build.cmd` 自动检测下载 `.onnx` 模型资源**
  - **目标文件**：`.gitignore`、`build.cmd`（及底层调用的构建检查脚本）
  - **具体要求**：
    - **禁止大文件纳入 Git 版本控制**：在根目录 `.gitignore` 中添加 `*.onnx` 和 `*.wav` 忽略规则，避免庞大的模型权重文件与测试音频录音污染 Git 仓库历史。
    - **构建前自动检测与下载 `.onnx` 资源**：在 `build.cmd` 的构建环境与资源预检阶段，自动校验 `app/src/main/assets/sherpa/` 下全部必需的 `.onnx` 模型文件（流式 Zipformer 模型、SenseVoice int8 模型及 `silero_vad.onnx`）是否存在且非空。
    - **缺失提示与自动拉取**：若检测到缺失任意 `.onnx` 模型文件，在 `build.cmd` 界面/日志中提示缺失项并自动从官方 GitHub Release（`k2-fsa/sherpa-onnx`）下载解压至对应目录（支持 `-CheckOnly` 模式下报告缺失状态）。
  - **验收标准**：`git status` 不会追踪任何 `.onnx` 或 `.wav` 文件；删除本地某个 `.onnx` 后运行 `build.cmd` 可自动检测到缺失并重新下载恢复，随后正常完成构建。

- [ ] **T13: 升级双端语音识别主力模型至最新高精度版本（2025-09-09 SenseVoice + 2023-02-20 Zipformer）**
  - **目标文件**：`build.cmd`（模型下载清单）、`app/src/main/java/com/conime/ime/voice/LocalSpeechRecognizer.kt`、`rust/conime-voice/src/lib.rs`、`README.md`
  - **具体要求**：
    - **升级全平台离线定稿模型**：将定稿模型从旧版 `2024-07-17` 升级为 `sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2025-09-09`（体积约 228 MB，保持 C-API/JNI 接口零改动原位替换，大幅提升中英混说、抗噪与标点断句准确率）。
    - **升级双语流式预览模型**：将流式模型从 `small` 版（`2023-02-16`）升级为标准版 `sherpa-onnx-streaming-zipformer-bilingual-zh-en-2023-02-20`（int8 量化版），提升流式预览跟手准确率并完整支持 `hotwords_file` 热词增强。
    - **更新构建下载清单一并校验**：在 `build.cmd` 的自动检测下载逻辑中更新上述两套主力模型与 `silero_vad.onnx` 的下载 URL、文件名校验与解压映射路径，确保 Android APK 打包与 Windows MSI 打包均自动使用最新模型资产。
  - **验收标准**：运行 `build.cmd` 可自动拉取 `2025-09-09` 版 SenseVoice 与 `2023-02-20` 版 Zipformer int8 模型并成功构建 Android 与 Windows 产物，双端实测中英混说与热词识别准确率正常生效。

---
## 阶段五：离线语音零延迟优化（2026-12-25）

参考方案：`docs/Conime_Voice_Zero_Latency_Optimization.md`。

- [ ] **T15: 后续项：Android mlock 与 ORT 优化图缓存**
  - **目标文件**：待上游/设备验证后确定
  - **具体要求**：
    - Android `mlock` 锁定流式模型：sherpa-onnx 2.0.4 内部持有 mmap，公开 API 无法取得地址；需评估 JNI 另行映射锁定及 `RLIMIT_MEMLOCK` 配额，设备实测后再实施。
    - ONNX Runtime `.opt.onnx` 图优化缓存：sherpa-onnx 2.0.4 的 C-API / Rust 绑定 / Kotlin Config 均未暴露 `optimized_model_filepath` 或 SessionOptions；需等待上游支持、本地补丁或构建期离线导出方案。
---
