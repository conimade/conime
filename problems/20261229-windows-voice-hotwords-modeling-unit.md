# 问题记录：Windows 端语音热词配置缺少 modeling_unit 存在进程退出风险

## 作者
  - DeepSeek（opencode）

## 现象
- **环境**：Windows 版 Conime，启用语音输入且使用流式 Zipformer 热词配置。
- **操作步骤**：启动托盘语音守护进程并加载流式识别模型。
- **预期结果**：流式模型与热词配置正常初始化，语音输入可用；热词配置异常时不得导致整个进程退出。
- **实际结果**：与 Android 同源问题——Windows 的 `OnlineRecognizerConfig` 只设置了 `hotwords_file` / `hotwords_score`，未设置 `modeling_unit`。Rust `OnlineModelConfig::default()` 中该字段为 `None`，传给 sherpa-onnx 原生层后为空，可能在解析热词时触发 `SHERPA_ONNX_EXIT(-1)` 直接结束进程。

## 根因
- **核心原因**：sherpa-onnx 的 `EncodeHotwords()` 仅接受 `bpe`、`cjkchar`、`cjkchar+bpe` 三种 `modeling_unit`；非法或空值会调用进程退出，而 Rust 侧默认没有为 `modeling_unit` 赋值。
- **代码定位**：`rust/conime-voice/src/engine.rs` 的 `create_online_recognizer()`（现已拆分为 `build_online_recognizer_config()` + `create_online_recognizer()`）。

## 修复
- **修改方案**：显式设置 `online_config.model_config.modeling_unit = Some("cjkchar".into())`，与 Android 端修复保持一致，确保不会进入 sherpa-onnx 的退出分支。
- **代码变更**：
```rust
online_config.model_config.model_type = Some("zipformer".into());
online_config.model_config.modeling_unit = Some("cjkchar".into());
```
  同时拆出 `build_online_recognizer_config()` 并新增单元测试 `online_config_sets_valid_modeling_unit_with_hotwords`，校验热词配置下的 `modeling_unit`、`hotwords_file` 与 `hotwords_score`。
- **边界处理**：当前双语模型无 `bpe.vocab`，英文热词可能被 sherpa-onnx 告警跳过，但不再影响启动和语音识别主流程；无热词文件时同样保持合法单位。

## 关联修复：仓库根目录调用 `cargo test` 时集成测试加载到系统旧版 ONNX Runtime

### 根因
- 仓库仅配置了 `rust/.cargo/config.toml`，当从仓库根目录执行 `cargo test --manifest-path rust/Cargo.toml` 时 Cargo 不会读取该配置，导致 `cargo-runner.ps1` 未把 sherpa-onnx 自带的 `onnxruntime.dll`（1.28.2，API 28）复制到测试可执行文件目录。
- Windows 随后从 `C:\Windows\System32\onnxruntime.dll` 加载了系统自带的旧版 ONNX Runtime 1.17.1（API 17），sherpa-onnx 请求 API 28 失败并在 VAD/识别初始化时以 `STATUS_ACCESS_VIOLATION` 退出。

### 修复
- 新增根目录 `.cargo/config.toml`，与 `rust/.cargo/config.toml` 保持一致（`+crt-static` 与 Cargo runner），runner 命令同时兼容仓库根目录和 `rust/` 目录调用，向上查找 `scripts/cargo-runner.ps1` 或 `rust/scripts/cargo-runner.ps1`。

### 验证
- 从仓库根目录执行 `cargo test -p conime-voice --manifest-path rust/Cargo.toml`：单元测试 26 项、集成测试 6 项（含真实模型 VAD、预加载、热词、管道会话）全部通过。
- `cargo check --all`：全部通过（仅 `conime-win-tests` 原有 `unused_mut` 警告）。
