# Conime 待办任务清单 (TASKS.md)

> 已完成任务已归档至 [archives/tasks_archive.md](./archives/tasks_archive.md)。
> 执行规范：严格按阶段顺序逐个认领并执行单个任务，完成当前任务的构建与验收后再进入下一个。


#  语音定稿“删错重输”学习与同音纠错

## 核心目标
在 `rust/conime-core` 中实现纯本地离线闭环：捕获用户在语音定稿上屏后**“退格删除错字 → 键盘重输正字”**的显式纠错行为，提取核心词对并持久化存储；在后续 SenseVoice 语音定稿输出前，执行**声调宽容的同音自动纠错**。Android 与 Windows 双端共用同一套 Rust 核心逻辑。

## 架构约束
- **零外部依赖**：`rust/conime-core` 不引入 `serde`、`regex` 或第三方分词库，使用纯 Rust 标准库与现有 `conime_core.bin` 字典。
- **隐私红线**：密码框、隐私输入框严禁触发采集与存盘。
- **简繁自然对齐**：直接以用户当前选择的输出字形进行学习与匹配，不额外做繁简反向归一。
- **原子执行**：每次仅执行一个任务，完成后必须通过对应的 `cargo test` / 构建验证后再进入下一任务。

---

## Phase 1: Rust 核心引擎 (`rust/conime-core`)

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

---

## Phase 2: 双端宿主事件埋点与设置项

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


## 阶段四：语音识别准确率进阶调优与音频前端保护（在 T07 之后追加）

- [x] **T08: 补充中文语境逆文本标准化（ITN）增强规则 (`rust/conime-core`)**
  - **目标文件**：`rust/conime-core/src/voice_clean.rs`
  - **具体要求**：
    - 在 `clean_voice_text` 管线中接入零外部依赖的中文 ITN 规范化处理（位于语气词/口吃折叠之后、最终标点修复之前）：
      - **百分比与小数**：将“百分之 + 中文数字/小数”（如 `百分之二十点五` -> `20.5%`、`百分之百` -> `100%`）转换为阿拉伯数字与 `%`。
      - **时间表达**：将中文口语时间（如 `三点半` -> `3:30`、`下午两点十五分` -> `下午2:15`、`十点一刻` -> `10:15`、`九点差五分` -> `8:55`）规范化为标准时间格式，注意避免误伤非时间语境（如“有道理，三点原因”不误转为 `3:00`）。
      - **金额与度量单位**：将口语金额（如 `三块五` / `三元五角` -> `3.5元`、`两百五十块钱` -> `250元`、`五万八` -> `5.8万`）规范化输出。
      - **网址与邮箱还原**：将口语读出的域名与邮箱符号（如 `三W点` / `www点` -> `www.`、`点com` -> `.com`、`点cn` -> `.cn`、`艾特` / `at` 夹在字母数字间 -> `@`）合并去除中间多余空格，还原合法 URL/Email 字符串。
  - **验收标准**：在 `voice_clean.rs` 中追加百分比、时间（含歧义保护）、金额、网址邮箱的单元测试，运行 `cargo test -p conime-core` 100% 通过。

- [ ] **T13: 升级双端语音识别主力模型至最新高精度版本（2025-09-09 SenseVoice + 2023-02-20 Zipformer）**
  - **目标文件**：`build.cmd`（模型下载清单）、`app/src/main/java/com/conime/ime/voice/LocalSpeechRecognizer.kt`、`rust/conime-voice/src/lib.rs`、`README.md`
  - **具体要求**：
    - **升级全平台离线定稿模型**：将定稿模型从旧版 `2024-07-17` 升级为 `sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2025-09-09`（体积约 228 MB，保持 C-API/JNI 接口零改动原位替换，大幅提升中英混说、抗噪与标点断句准确率）。
    - **升级双语流式预览模型**：将流式模型从 `small` 版（`2023-02-16`）升级为标准版 `sherpa-onnx-streaming-zipformer-bilingual-zh-en-2023-02-20`（int8 量化版），提升流式预览跟手准确率并完整支持 `hotwords_file` 热词增强。
    - **更新构建下载清单一并校验**：在 `build.cmd` 的自动检测下载逻辑中更新上述两套主力模型与 `silero_vad.onnx` 的下载 URL、文件名校验与解压映射路径，确保 Android APK 打包与 Windows MSI 打包均自动使用最新模型资产。
  - **验收标准**：运行 `build.cmd` 可自动拉取 `2025-09-09` 版 SenseVoice 与 `2023-02-20` 版 Zipformer int8 模型并成功构建 Android 与 Windows 产物，双端实测中英混说与热词识别准确率正常生效。

---


## Phase: ONNX 模型构建期离线图优化（Windows & Android 零代码入侵方案）

> **背景与目标**：由于 `sherpa-onnx` 2.0.4 的 C-API / Rust / Kotlin 封装均未暴露 `SessionOptions` 或 `optimized_model_filepath`，本阶段通过在构建期离线执行 ONNX Runtime 图融合与序列化，消除客户端首次加载时的图优化耗时与内存峰值，且不修改任何 Rust/Kotlin 运行时推理代码。

---

### [ ] T-OPT-01: 创建跨平台 ONNX 离线图优化核心脚本 (`scripts/optimize_onnx.py`)
- **前置依赖**: 无
- **目标文件**: `scripts/optimize_onnx.py`
- **实现要求**:
  1. 实现 CLI 参数解析：`--input`（原始 `.onnx` 路径）、`--output`（输出 `.onnx` 路径）、`--target`（枚举值：`windows` | `android`）、`--force`（可选，忽略缓存强制重新优化）。
  2. **架构分级图优化策略**：
     - 当 `--target windows` 时，设置 `GraphOptimizationLevel.ORT_ENABLE_ALL`（开启含 NCHWc 内存布局转换及 x86 算子融合的全量优化）。
     - 当 `--target android` 时，设置 `GraphOptimizationLevel.ORT_ENABLE_EXTENDED`（仅开启图级常量折叠与硬件无关算子融合，严禁生成特定芯片指令导致多厂商 ARM SoC 闪退）。
  3. **元数据完整性校验 (`verify_metadata`)**：
     - 使用 `onnx.load(..., load_external_data=False)` 对比输入与输出模型的 `metadata_props`。
     - 断言 `sherpa-onnx` 依赖的所有键值对（如 `model_type`、`vocab_size`、`neg_mean`、`inv_stddev` 等）100% 保留；若缺失任何 key，立即抛出异常并删除临时文件。
  4. **可加载性二次校验**：
     - 使用 `GraphOptimizationLevel.ORT_DISABLE_ALL` 初始化临时 `InferenceSession`，验证序列化后的 `.onnx` 文件结构完整无损坏。
  5. **幂等缓存与原子写入**：
     - 计算 `SHA256(input_file) + target + ort.__version__` 并写入 `<output>.stamp`。若目标文件与 `.stamp` 匹配且未传 `--force`，输出 `[SKIP]` 并以退出码 `0` 结束。
     - 先输出至 `<output>.tmp.onnx`，校验通过后调用 `os.replace()` 原子替换目标路径，避免中断产生半截损坏文件。
- **验收标准 (DoD)**:
  - 运行 `python scripts/optimize_onnx.py --help` 正常打印参数说明。
  - 使用任意测试 `.onnx` 模型分别执行 `--target windows` 和 `--target android`，退出码为 `0`，生成 `.onnx` 与 `.stamp` 文件；二次执行输出 `[SKIP]`。

---

### [ ] T-OPT-02: 添加构建期 Python 依赖声明与版本对齐校验
- **前置依赖**: T-OPT-01
- **目标文件**: `scripts/requirements-build.txt`、`scripts/optimize_onnx.py`
- **实现要求**:
  1. 创建 `scripts/requirements-build.txt`，锁定与 `sherpa-onnx` 2.0.4 兼容的 `onnx` 与 `onnxruntime` 版本范围（如 `onnx>=1.15.0,<1.18.0`、`onnxruntime>=1.17.0,<1.20.0`），确保导出的 Opset 与 Contrib Ops（如 `com.microsoft` 融合算子）能被 `sherpa-onnx` 内置 runtime 识别。
  2. 在 `scripts/optimize_onnx.py` 启动时打印当前 `onnxruntime.__version__` 与模型的 `opset_import` 版本，并在检测到不兼容警告时输出明确提示。
- **验收标准 (DoD)**:
  - `pip install -r scripts/requirements-build.txt` 可在纯净环境中顺利安装完成。

---

### [ ] T-OPT-03: 隔离原始模型与优化产物目录并更新 `.gitignore`
- **前置依赖**: 无
- **目标文件**: `.gitignore`
- **实现要求**:
  1. 确立统一的模型目录规范：
     - Windows 原始下载模型目录：`models/raw/`
     - Windows 优化后打包输出目录：`dist/models/`（或对应 TSF/桌面端打包资源目录）
     - Android 原始模型存放目录：`app/models_raw/`
     - Android 构建期生成资源目录：`app/build/generated/assets/optimized_models/`
  2. 更新根目录 `.gitignore`，确保 `models/raw/`、`dist/models/`、`app/models_raw/` 以及所有 `*.onnx`、`*.onnx.stamp`、`*.tmp.onnx` 均被排除在 Git 版本控制之外，仅跟踪 `scripts/` 与构建配置文件。
- **验收标准 (DoD)**:
  - 执行 `git status` 时，在 `models/raw/` 和 `app/models_raw/` 放入测试 `.onnx` 与 `.stamp` 文件均不会显示为 Untracked files。

---

### [ ] T-OPT-04: 集成 Windows 构建流水线 (`build.cmd`) 离线模型优化与降级保护
- **前置依赖**: T-OPT-01, T-OPT-02, T-OPT-03
- **目标文件**: `build.cmd`
- **实现要求**:
  1. 在 `build.cmd` 的模型下载/校验步骤之后、Rust/安装包打包步骤之前，插入离线图优化阶段。
  2. 自动检测本机 Python 环境及 `onnx` / `onnxruntime` 模块；若缺失则自动执行 `python -m pip install --quiet -r scripts\requirements-build.txt`。
  3. 遍历 `models\raw\` 下的所有 ASR/VAD 模型文件（包括 SenseVoice `model.int8.onnx`、Zipformer encoder/decoder/joiner 及 `silero_vad.onnx`），调用 `python scripts\optimize_onnx.py --target windows` 输出至 `dist\models\`（保持相对目录结构，并同步复制 `tokens.txt` 等非 `.onnx` 词表文件）。
  4. **安全降级兜底**：若某个模型的 `optimize_onnx.py` 返回非零退出码，打印 `[WARN]` 日志并自动将 `models\raw\` 下的原始 `.onnx` 复制到 `dist\models\`，确保构建流程不中断。
- **验收标准 (DoD)**:
  - 执行 `build.cmd` 后，`dist\models\` 下包含完整的优化后 `.onnx` 模型及 `tokens.txt`；模拟 `optimize_onnx.py` 报错时，原始模型能自动降级拷贝至目标目录且构建继续成功。

---

### [ ] T-OPT-05: 集成 Android Gradle 构建任务 (`optimizeOnnxModelsForAndroid`)
- **前置依赖**: T-OPT-01, T-OPT-02, T-OPT-03
- **目标文件**: `app/build.gradle.kts`（或对应模块 `build.gradle.kts`）
- **实现要求**:
  1. 注册 Gradle 自定义任务 `optimizeOnnxModelsForAndroid`，声明标准增量构建注解：
     - `inputs.dir(layout.projectDirectory.dir("models_raw"))`
     - `inputs.file(rootProject.file("scripts/optimize_onnx.py"))`
     - `outputs.dir(layout.buildDirectory.dir("generated/assets/optimized_models"))`
  2. 在任务执行体中遍历 `app/models_raw/`：
     - 对所有 `.onnx` 文件调用 `scripts/optimize_onnx.py --target android` 输出到 `generated/assets/optimized_models/` 对应相对路径（若失败则降级复制原始 `.onnx`）。
     - 对 `tokens.txt` 等非 `.onnx` 附属文件直接镜像拷贝至输出目录。
  3. 通过 `android.sourceSets.getByName("main").assets.srcDir(...)` 将生成的目录挂载为 Android Assets 源目录（注意避免将未优化的 `app/models_raw/` 重复打入 APK）。
  4. 配置 `tasks.named("preBuild") { dependsOn(optimizeOnnxModelsForAndroid) }`。
- **验收标准 (DoD)**:
  - 执行 `./gradlew assembleDebug` 后，解压生成的 APK 检查 `assets/` 目录：确认仅包含一份优化后的 `.onnx` 模型与 `tokens.txt`，无 `.stamp` 残留文件（打包时过滤或确认不影响 AssetManager）。
  - 连续执行两次 `./gradlew assembleDebug`，第二次 `optimizeOnnxModelsForAndroid` 状态显示为 `UP-TO-DATE`。

---

### [ ] T-OPT-06: Android 打包过滤 `.stamp` 辅助文件配置
- **前置依赖**: T-OPT-05
- **目标文件**: `app/build.gradle.kts`
- **实现要求**:
  1. 在 `android.packaging`（或 `aaptOptions.ignoreAssetsPattern`）中配置排除 `*.stamp` 与 `*.tmp.onnx`，防止构建生成的哈希标记文件被打包进最终 APK/AAB 占用体积或干扰模型目录遍历逻辑。
- **验收标准 (DoD)**:
  - 检查构建产出的 APK `assets/` 目录，确认不存在任何 `.stamp` 或 `.tmp.onnx` 后缀文件。

---

### [ ] T-OPT-07: 双端端到端加载验证与冷启动性能基准测试
- **前置依赖**: T-OPT-04, T-OPT-06
- **目标文件**: 无需修改业务源码（可记录测试结果至 `docs/` 或验证日志）
- **实现要求**:
  1. **Windows 端验证**：启动加载 `dist\models\` 下优化后模型的 Rust 语音识别服务，验证 `sherpa-onnx` 2.0.4 能正常解析模型 Metadata、完成 SenseVoice / Silero VAD 初始化并输出正确中文识别文本。
  2. **Android 端验证**：将包含优化后模型的 Debug APK 安装至真机/模拟器，验证 `SherpaOnnx` Kotlin 初始化无 `OrtException` 或算子不支持崩溃，且语音识别功能正常。
  3. **性能对比记录**：对比优化前（原始模型）与优化后（离线图优化模型）在双端的首次模型加载耗时（ms）与初始化阶段峰值内存占用（MB）。
- **验收标准 (DoD)**:
  - Windows 与 Android 双端均在零 Rust/Kotlin 业务代码修改的前提下顺利加载模型并完成端到端离线语音转写，且首次加载耗时明显下降。
