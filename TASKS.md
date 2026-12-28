# Conime 待办任务清单 (TASKS.md)

> 已完成任务已归档至 [archives/tasks_archive.md](./archives/tasks_archive.md)。
> 执行规范：严格按阶段顺序逐个认领并执行单个任务，完成当前任务的构建与验收后再进入下一个。


## 性能优化专项（v1.2.5 之后）

> **执行约束**：涉及 `conime_core.bin` 格式变更时，须同步更新 `tools/build_core_data.py` 与 `rust/conime-core`，重新生成资产文件，并确保 `SelfTestActivity` 差分测试与 Windows `engine_tests` 全部通过。

### 第一阶段：Rust 字典核心与二进制格式优化（双端共享收益）

### 第二阶段：Android 端首字响应与内存/绘制优化

### 第三阶段：全量回归与基准验收

- [ ] **T-PERF-08：双端自动化测试与真机基准对比**
  - **目标文件**：`TASKS.md`、`README.md`（如需更新基准数据）
  - **执行内容**：
    1. 运行 `windows\build.ps1 -Test` 验证 Windows TSF 共享核心无回归。
    2. 安装 Android Debug 包，运行 `SelfTestActivity` 确认差分测试全绿。
    3. 运行 `BenchmarkActivity` 对比优化前后的冷启动、首字无缓存延迟、四模式候选耗时与面板渲染耗时。
  - **验收标准**：所有测试通过，性能指标达到预期并在 `TASKS.md` 勾选完成。
