# Conime 待办任务清单 (TASKS.md)

> 已完成任务已归档至 [archives/tasks_archive.md](./archives/tasks_archive.md)。
> 执行规范：严格按阶段顺序逐个认领并执行单个任务，完成当前任务的构建与验收后再进入下一个。


## 阶段四：语音识别准确率进阶调优与音频前端保护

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



## 性能优化专项（v1.2.5 之后）

> **执行约束**：涉及 `conime_core.bin` 格式变更时，须同步更新 `tools/build_core_data.py` 与 `rust/conime-core`，重新生成资产文件，并确保 `SelfTestActivity` 差分测试与 Windows `engine_tests` 全部通过。

### 第一阶段：Rust 字典核心与二进制格式优化（双端共享收益）

- [ ] **T-PERF-01：二进制字典增加有序英文索引与前缀表**
  - **目标文件**：`tools/build_core_data.py`、`app/src/main/assets/conime_core.bin`
  - **执行内容**：
    1. 在打包脚本中保留原有词频序的同时，额外生成按 ASCII 字典序排列的英文词索引数组（记录原始词频排名与偏移），并生成 1–3 字母前缀的首末区间查找表。
    2. 将所有合法注音前缀（所有音节的真前缀集合）去重排序后写入新增数据段。
    3. 升级二进制文件头版本号或段数量校验，重新生成 `conime_core.bin`。
  - **验收标准**：脚本成功生成新版二进制字典，段偏移与字节对齐校验无误。

- [ ] **T-PERF-02：优化 `conime-core` 前缀判断与英文前缀查询**
  - **目标文件**：`rust/conime-core/src/lib.rs`（及字典解析模块）、`rust/conime-jni/src/lib.rs`
  - **执行内容**：
    1. 重写 `is_prefix`，直接对新增的有序前缀段执行二分查找（兼容旧版字典降级回退）。
    2. 重写英文联想查询，通过前缀区间表定位切片范围，仅遍历命中区间并按词频排名取前 N 条（默认 `limit = 20`），避免全量扫描。
    3. 调整 JNI 英文查询接口直接返回 `jobjectArray`（`String[]`），移除换行拼接逻辑；同步适配 `EnglishEngine.kt`。
  - **验收标准**：`cargo test` 单元测试通过；输入任意字母前缀返回的候选顺序与去重结果和旧版 100% 一致，且无多余字符串分割开销。

- [ ] **T-PERF-03：注音候选热路径消除哈希表与全量扫描**
  - **目标文件**：`rust/conime-core/src/lib.rs`
  - **执行内容**：
    1. 在核心查询上下文中预分配一个与总字数等长的 `Vec<u32>` 标记数组及自增 `generation: u32` 计数器，每次查询仅递增 `generation` 来判断字符是否已收录，彻底移除热路径中的 `HashMap`/`HashSet` 分配。
    2. 为音节表按首音符号或字典序建立索引区间，查询时仅遍历匹配前缀的音节条目。
  - **验收标准**：运行 `SelfTestActivity` 全量差分测试 0 差异；`BenchmarkActivity` 中简体/繁体平均查询耗时降至 `0.5 ms` 以内。

### 第二阶段：Android 端首字响应与内存/绘制优化

- [ ] **T-PERF-04：首次无字形缓存的按需分页过滤**
  - **目标文件**：`app/src/main/java/com/conime/ime/input/ZhuyinEngine.kt`、`GlyphCache.kt`、`KeyboardHost.kt`
  - **执行内容**：
    1. 检查 `GlyphCache` 预热状态：若尚未预热完成，查询候选时仅同步过滤前 10 个展示在候选条的候选字，其余候选暂不过滤直接返回。
    2. 当用户点击展开「全部候选」面板或翻页时，仅对当前可见页的候选子集执行同步字形检查并写入缓存。
  - **验收标准**：清空应用数据后首次输入注音，首个按键最坏延迟从 `60+ ms` 降至 `5 ms` 以内，且候选栏与展开面板均不出现缺失字形的空框。

- [ ] **T-PERF-05：学习记录防抖批量写入（Debounced Save）**
  - **目标文件**：`app/src/main/java/com/conime/ime/input/ZhuyinEngine.kt`、`EnglishEngine.kt`、`ConimeImeService.kt`
  - **执行内容**：
    1. 选字更新本地调频时，仅修改内存映射并置位 `dirty = true`，移除每次选字立即执行全量 `joinToString` 写 `SharedPreferences` 的逻辑。
    2. 增加 2.5 秒防抖延迟任务，并在 `onFinishInputView`（键盘收起）及 `onDestroy` 时触发一次异步 `apply()` 落盘。
  - **验收标准**：快速连续选字 50 次无主线程磁盘序列化开销；收起键盘或重启应用后，学习词频完整保留。

- [ ] **T-PERF-06：展开候选面板分页测量缓存**
  - **目标文件**：`app/src/main/java/com/conime/ime/keyboard/CandidateGridView.kt`
  - **执行内容**：
    1. 引入页级绘制缓存结构，按 `(候选列表版本, 页码, 列数, 字体大小)` 缓存当前页每个格子的裁剪后文本（`ellipsize` 结果）与绘制 X 偏移量。
    2. 在 `onDraw` 中直接复用缓存绘制，仅在数据源更新、翻页或视图尺寸变化时失效重建。
  - **验收标准**：`BenchmarkActivity` 中展开候选面板 100 次渲染总耗时从 `384 ms` 降至 `120 ms` 以内。

- [ ] **T-PERF-07：常用键盘布局 Slot 与 Drawable 缓存**
  - **目标文件**：`app/src/main/java/com/conime/ime/keyboard/KeyboardView.kt`、`KeyLayouts.kt`
  - **执行内容**：
    1. 以 `(布局模式, 视图宽高, 深浅色主题)` 为键缓存已计算的按键矩形 `Slot` 列表与退格/回车/Shift 图标 `Drawable`。
    2. 切换中英键盘或符号页时优先命中缓存，跳过权重重算与资源重复加载。
  - **验收标准**：频繁切换「注音 / EN / ?123」无明显掉帧，重排 + 绘制基准耗时进一步下降。

### 第三阶段：全量回归与基准验收

- [ ] **T-PERF-08：双端自动化测试与真机基准对比**
  - **目标文件**：`TASKS.md`、`README.md`（如需更新基准数据）
  - **执行内容**：
    1. 运行 `windows\build.ps1 -Test` 验证 Windows TSF 共享核心无回归。
    2. 安装 Android Debug 包，运行 `SelfTestActivity` 确认差分测试全绿。
    3. 运行 `BenchmarkActivity` 对比优化前后的冷启动、首字无缓存延迟、四模式候选耗时与面板渲染耗时。
  - **验收标准**：所有测试通过，性能指标达到预期并在 `TASKS.md` 勾选完成。
