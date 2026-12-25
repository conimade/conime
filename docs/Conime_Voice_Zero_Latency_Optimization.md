# Conime 离线语音输入极致零延迟优化方案（MMAP + 常驻锁页 + 假推理预热 + ORT 缓存）

## 1. 背景与优化目标

针对 Conime（Android / Windows 双端）本地离线语音输入在首次唤醒或长时间闲置后响应较慢的问题，本方案采用**“空间换时间”**策略，以常驻约 280–350 MB 物理内存为代价，消除磁盘 I/O、模型拷贝、计算图优化以及首次推理冷启动延迟，实现按键说话**毫秒级首字上屏**。

### 核心优化矩阵

| 优化层级 | 核心技术手段 | 解决的性能瓶颈 | 预期收益 |
| :--- | :--- | :--- | :--- |
| **存储与加载层** | **MMAP 零拷贝映射 + ORT 图优化缓存** | 消除 APK 流式解压、双倍内存堆拷贝，跳过每次冷启动的算子图优化编译 | 后台冷加载耗时降低 **50%–70%**，彻底消除加载期 OOM 内存峰值 |
| **生命周期层** | **启动即常驻 + 物理内存锁页 (`mlock` / `VirtualLock`)** | 消除按下说话键时的模型加载等待，防止常驻内存被操作系统换出到 Swap/Pagefile | 唤醒识别器延迟降至 **0 ms**，闲置数小时后唤醒依然零卡顿 |
| **推理计算层** | **空音频“假推理”全链路预热** | 消除 ONNX Runtime 首次执行 `AcceptWaveform` 时的内部 Arena 内存池分配与线程池初始化延迟 | 首帧真实语音输入即刻触发高效计算，首字上屏瞬时响应 |

---

## 2. 存储与加载层：MMAP 零拷贝 + ORT 图优化缓存

### 2.1 Android 端配置与路径加载改造

目前 Android 端若直接将 `AssetManager` 传入 `sherpa-onnx`，底层需读取字节流到内存缓冲区，不仅慢而且会产生双倍内存占用。改为本地文件路径加载可触发 ONNX Runtime 底层的 `mmap` 机制。

1. **禁止压缩 `.onnx` 资源**：修改 `app/build.gradle`，将 `'onnx'` 加入 `noCompress` 列表：
   ```groovy
   android {
       aaptOptions {
           noCompress += ['bin', 'onnx']
       }
   }
   ```
2. **首次启动释放至私有目录并走文件路径加载**：
   * 在应用首次安装或 `versionCode` 升级时，将 `assets/sherpa/` 下的模型文件校验并释放到 `context.filesDir/sherpa/`。
   * 初始化 `OnlineRecognizer`（流式 Zipformer）与 `OfflineRecognizer`（SenseVoice）时，传入 `filesDir` 下的**绝对文件路径**（`assetManager = null`），使 ONNX Runtime 直接通过 `mmap` 映射磁盘文件。

### 2.2 开启 ONNX Runtime 预优化模型缓存（`.opt.onnx`）

ONNX Runtime 每次创建 `Session` 时都会执行图融合、常量折叠等优化，大模型的图编译耗费数百毫秒。

* **运行时序列化缓存（推荐）**：
  在配置 ONNX Runtime `SessionOptions` 时，开启全量图优化并指定序列化输出路径（如 Android 下的 `filesDir/sherpa/sensevoice.opt.onnx` 或 Windows 下的 `%LOCALAPPDATA%\Conime\cache\sensevoice.opt.onnx`）：
  * **首次运行**：加载原始 `.onnx`（开启 `ORT_ENABLE_ALL`），优化完成后自动将计算图序列化保存为 `.opt.onnx`。
  * **后续启动**：检测到 `.opt.onnx` 存在且与当前应用版本一致时，直接加载 `.opt.onnx` 并将图优化级别设为 `ORT_DISABLE_ALL`，跳过重复编译。
* **构建期离线导出（可选）**：
  也可在打包构建阶段（`tools/` 脚本中）通过 Python `onnxruntime` 提前离线生成 `.opt.onnx` 并直接打包进安装包，使首次安装冷启动也无需经历图优化。

---

## 3. 生命周期层：启动即常驻 + 物理锁页防换出

### 3.1 彻底取消闲置卸载，服务启动即后台初始化

* **Android 端（`ConimeImeService.kt` & `VoiceInputController.kt`）**：
  1. **移除自动卸载定时器**：删除键盘收起（`onFinishInputView`）后“延迟 2 分钟销毁语音控制器与模型”的调度逻辑。
  2. **服务创建即预加载**：在 `ConimeImeService.onCreate()` 阶段，若用户已开启语音输入开关，立即启动高优先级后台线程（`Process.THREAD_PRIORITY_URGENT_AUDIO`）异步初始化 `LocalSpeechRecognizer`。
  3. **免疫常规内存回收**：重写 `onTrimMemory(level)`，忽略 `TRIM_MEMORY_UI_HIDDEN` 和 `TRIM_MEMORY_BACKGROUND` 级别的清理请求，仅在系统极端内存濒危（`TRIM_MEMORY_COMPLETE`）时才考虑释放模型。

* **Windows 端（`rust/conime-tray` & `rust/conime-voice`）**：
  * `conime-tray.exe` 托盘守护进程启动时，在独立后台线程中立即完成 Silero VAD、流式 Zipformer 与 SenseVoice 模型的加载与初始化，通过全局单例（`OnceLock<Arc<VoiceEngine>>`）全程常驻内存，直至托盘进程退出。

### 3.2 物理内存锁页（`mlock` / `VirtualLock`）

常驻进程在长时间未触发语音输入时，操作系统内核可能会将只读的 `.onnx` 内存映射页换出到磁盘（Swap 或 Windows 页面文件）。当用户再次按下按键时，会触发大量硬缺页中断（Hard Page Fault），导致明显卡顿。

* **Windows 端实现（Rust `windows-sys`）**：
  在 `conime-tray` 完成模型初始化后，提高进程最小工作集配额，防止 Windows 内存管理器在进程后台闲置时裁剪工作集：
  ```rust
  use windows_sys::Win32::System::Memory::SetProcessWorkingSetSize;
  use windows_sys::Win32::System::Threading::GetCurrentProcess;

  pub fn lock_voice_working_set() {
      unsafe {
          let handle = GetCurrentProcess();
          // 将最小工作集锁定为 512 MB，最大工作集设为 1 GB
          let min_ws: usize = 512 * 1024 * 1024;
          let max_ws: usize = 1024 * 1024 * 1024;
          let _ = SetProcessWorkingSetSize(handle, min_ws, max_ws);
      }
  }
  ```

* **Android 端实现（Rust JNI `libc::mlock`）**：
  在 `rust/conime-jni` 中，对释放到本地的高频模型文件执行 `mmap` 后调用 `libc::mlock(addr, len)`。受限于 Android 系统的 `RLIMIT_MEMLOCK` 配额，建议优先锁定体积小但按键瞬间立即触发的 **Silero VAD** 与 **43 MB 流式 Zipformer 模型**，确保首字上屏零磁盘 I/O。

---

## 4. 推理计算层：空音频“假推理”全链路预热

即使模型权重已全部加载进物理内存，ONNX Runtime **真正第一次执行 `AcceptWaveform` 推理时**依然会产生数百毫秒的延迟（用于分配内部算子内存池、初始化 OpenMP/Eigen 线程池以及预热 CPU 指令缓存）。

### 4.1 预热管线设计（Warm-up Pipeline）

在后台线程完成模型初始化的紧接着，自动喂入 **0.5 秒的静音 PCM 数据** 跑通全链路推理，将首次推理冷启动耗时完全消化在后台阶段：

1. **构造静音数据**：生成 `8000` 个采样点（`0.5s @ 16000Hz`）的全 `0.0f` 浮点数组。
2. **预热 VAD**：送入 Silero VAD 执行一次检测计算，随后调用 `vad.reset()` 清空状态。
3. **预热流式模型（Zipformer）**：创建临时 `OnlineStream`，喂入静音数组并循环调用 `decode(stream)` 直至 `isReady(stream)` 为 `false`，提取一次空结果后立即释放临时流。
4. **预热定稿模型（SenseVoice）**：创建临时 `OfflineStream`，喂入静音数组并调用 `decode(stream)` 触发完整非流式推理，随后释放临时流。
5. **标记引擎就绪**：将原子状态标志 `isEngineReady` 置为 `true`。

### 4.2 参考实现代码（Kotlin 示例）

```kotlin
fun warmUpRecognizer() {
    val silencePcm = FloatArray(8000) { 0.0f } // 0.5 秒 16kHz 静音

    // 1. 预热流式 Zipformer 模型
    val onlineStream = onlineRecognizer.createStream()
    onlineStream.acceptWaveform(silencePcm, 16000)
    while (onlineRecognizer.isReady(onlineStream)) {
        onlineRecognizer.decode(onlineStream)
    }
    onlineStream.release()

    // 2. 预热 SenseVoice 定稿模型
    val offlineStream = offlineRecognizer.createStream()
    offlineStream.acceptWaveform(silencePcm, 16000)
    offlineRecognizer.decode(offlineStream)
    offlineStream.release()

    // 3. 预热 Silero VAD
    vad.acceptWaveform(silencePcm)
    vad.reset()
}
```

---

## 5. 推荐落地实施步骤（可直接纳入 `TASKS.md`）

* **阶段一（零延迟核心改造，收益最高）**：
  * [x] 移除 Android 端收起键盘 2 分钟后卸载语音模型的定时任务，改为 `ConimeImeService.onCreate()` 后台初始化；Windows 托盘启动即预加载、禁用语音时才释放。
  * [x] 双端在模型加载完毕后立即执行 0.5 秒静音假推理预热。
* **阶段二（内存映射与防换出加固）**：
  * [x] Android 端配置 `noCompress += ['onnx']`，将模型释放到 `filesDir/asr_models` 并改用绝对路径触发底层 `mmap`（首次/版本升级时写入临时文件、fsync 后原子重命名，并以版本标记收尾；失败回退 AssetManager）。
  * [x] Windows 端在 `conime-tray` 中集成 `SetProcessWorkingSetSize`（实际 API 位于 `Win32::System::Threading`）设置工作集最小/最大配额（512 MB / 1 GB，失败忽略）。
  * [ ] Android `mlock` 保护（未实施：模型 mmap 由 sherpa-onnx 内部持有，公开 API 无法取得映射地址；普通应用 `RLIMIT_MEMLOCK` 配额通常不足以锁定 43 MB 流式模型，需设备实测后另案处理）。
* **阶段三（极速冷启动优化）**：
  * [ ] 启用 ONNX Runtime `optimized_model_filepath`（`.opt.onnx`）图优化缓存或构建期离线导出优化图（未实施：sherpa-onnx 2.0.4 的 Rust C-API 绑定与 Kotlin Config 均未暴露 `optimized_model_filepath` / SessionOptions，需上游支持或构建期方案）。

## 6. 本轮落地记录（2026-12-25）

- Android：`ConimeImeService` 移除 `onFinishInputView` 后的 120 秒释放任务；语音开启时 `onCreate()` 与开关变更即预加载，键盘展开时才启动 300 ms 麦克风预卷。`LocalSpeechRecognizer` 在加载后执行在线/离线/VAD 静音预热，关闭语音或服务销毁时置 `closed` 防止继续初始化，并在后台线程等待在途推理结束后释放模型，避免阻塞主线程或与原生推理竞态。
- Windows：`DaemonConfig` 默认 `unload_after_idle: None`（测试仍可用 `Some` 验证闲置释放）；新增 `Preload` / `ReleaseModels` 守护消息；托盘启动与设置变更触发预加载/释放，并在托盘进程设置工作集配额。模型加载移到后台线程（VAD 优先，Zipformer 与 SenseVoice 并行，再并行 0.5 秒静音预热）；加载期按热键进入 `Initializing` 状态并缓冲音频，就绪后回放识别，不再误报失败。登录自启项与 `ensure_tray_running()` 传入 `--autostart`，自启动预加载期间使用低于正常优先级，加载完成后恢复。
- 存储代价：`.onnx` 不再压缩会增大 APK，同时首次启用/升级会在 `filesDir/asr_models` 保存约 290 MB 模型副本用于 mmap；这是“空间换时间”的明确取舍。
- 验证：`cargo test --manifest-path Cargo.toml -p conime-voice`（12 单元 + 5 集成）通过；`windows\build.ps1 -Test`（Release 构建 + 全部工作区测试 + `engine_tests` + `com_smoke`）通过；Android `:app:compileDebugKotlin --offline` 与 `:app:assembleRelease --offline` 通过；Release APK 318,791,933 字节，确认 `assets/sherpa/*.onnx` 与 `conime_core.bin` 均为 stored（未压缩）打包。
