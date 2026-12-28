# 问题记录：voice_daemon 集成测试缺少 conime_core.bin 导致简繁转换断言失败

## 作者
  - DeepSeek（opencode）

## 现象
- **环境**：Windows 11 + Rust workspace，`windows\build.ps1 -Test`。
- **操作步骤**：运行 `cargo test -p conime-voice --test voice_daemon`。
- **预期结果**：`dictation_cleans_fillers_mixed_scripts_and_four_script_modes` 通过，繁体和简繁转换输出繁体。
- **实际结果**：简体输出正常，但 Traditional 模式返回简体 `啊，我觉得明天可以去公园`，期望 `啊，我覺得明天可以去公園`，断言失败。

## 根因
- **核心原因**：T-OPT-03 将测试 `assets_root()` 从 `app/src/main/assets` 改为原始模型目录 `app/models_raw`，该目录仅包含 `sherpa` 模型，没有 `conime_core.bin`。守护进程读取 `assets_root/conime_core.bin` 失败得到空字节，`convert_script()` 因 `core_bytes.is_empty()` 直接原样返回，跳过了简繁转换。
- **代码定位**：`rust/conime-voice/tests/voice_daemon.rs` 的 `assets_root()` 与 `rust/conime-voice/src/engine.rs` 的 `convert_script()` / 核心字典加载。
- **诊断佐证**：`app/models_raw` 下仅有 `sherpa/`；实际二进制字典位于 `app/src/main/assets/conime_core.bin`。

## 修复
- **修改方案**：测试初始化时把 `app/src/main/assets/conime_core.bin` 同步暂存到 `app/models_raw/conime_core.bin`（内容相同则跳过），使测试资产根目录同时具备模型与最新核心字典。
- **代码变更**：
```rust
let assets = root.join("app").join("models_raw");
let source = root.join("app").join("src").join("main").join("assets").join("conime_core.bin");
let destination = assets.join("conime_core.bin");
if !same { std::fs::copy(&source, &destination).expect("stage conime_core.bin for voice tests"); }
```
- **边界处理**：仅写入 `.gitignore` 已忽略的测试资产目录；每次对比内容保证与仓库二进制字典同步，不改变生产加载逻辑。

## 本机验证
- **自动化测试**：`cargo test -p conime-voice --test voice_daemon` 6 项全部通过；`windows\build.ps1 -Test` 全绿（含 `engine_tests`、`com_smoke`）。
- **构建与部署**：测试侧修改，无需额外部署。
- **手动验证场景**：
  1. 简体、繁体、繁简、简繁四种模式语音输出断言全部通过。
  2. 英文、VAD、预加载、管道收发等其余 5 项集成测试通过。
