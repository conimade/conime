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
  * [ ] 移除 Android 端收起键盘 2 分钟后卸载语音模型的定时任务，改为 `ConimeImeService.onCreate()` 后台高优先级初始化。
  * [ ] 双端在模型加载完毕后立即执行 `warmUpRecognizer()` 0.5 秒静音假推理预热。
* **阶段二（内存映射与防换出加固）**：
  * [ ] Android 端配置 `noCompress += ['onnx']`，将模型释放到 `filesDir` 并改用绝对路径触发底层 `mmap`。
  * [ ] Windows 端在 `conime-tray` 中集成 `SetProcessWorkingSetSize` 锁住工作集；Android Rust 层对流式模型增加 `mlock` 保护。
* **阶段三（极速冷启动优化）**：
  * [ ] 启用 ONNX Runtime `optimized_model_filepath`（`.opt.onnx`）图优化缓存或构建期离线导出优化图。
