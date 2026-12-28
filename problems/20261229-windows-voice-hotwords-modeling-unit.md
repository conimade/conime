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

## 本机验证
- `cargo test -p conime-voice --lib`：26 项全部通过（含新增配置测试）。
- `cargo check --all`：全部通过（仅 `conime-win-tests` 原有 `unused_mut` 警告）。
- 注：`conime-voice` 集成测试 `tests/voice_daemon.rs` 在本机因既有 ONNX Runtime 版本/环境问题以 `STATUS_ACCESS_VIOLATION` 退出，stash 本次改动后同样复现，与本次修改无关。
