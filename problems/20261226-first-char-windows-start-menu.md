## Bugfix: Windows 11 开始菜单首键焦点迁移导致的组字中断与错字

### 根因总结
1. **过渡期 `OnCompositionTerminated` 永久拉黑组合态**: Windows 11 开始菜单首键触发假框切真框时，宿主会终止过渡期组合并触发 `on_composition_terminated`；当前实现直接将 `self.composition_unavailable` 设为 `true`，导致后续 `apply_edit_session` 跳过 `start_composition`，注音缓冲再也无法写入输入框（只显示候选窗）。
2. **`on_test_key_down` 与 `on_key_down` 焦点切换时序不一致**: 若 `on_test_key_down` 时未拿到有效上下文放行了按键（`eaten = 0`），而 `on_key_down` 时又重新拉取到上下文并处理了该键，会导致系统同时把原始字符打进搜索框。
3. **焦点延迟就绪后的补刷缺失**: 若首键在 `context` 尚未就绪时被吞入内存缓冲，`on_thread_set_focus` 拿到新 `context` 后必须自动补发一次 `request_edit` 将缓冲写回输入框。

---

### 原子化执行任务（T14 – T16）

#### [x] T14: 修复 `on_composition_terminated` 过早锁定 `composition_unavailable`
- **目标文件**:
  - `rust/conime-tsf-impl/src/lib.rs`
- **执行步骤**:
  1. 在 `Inner` 中增加 `composition_fail_count: u8`（初始为 `0`，在 `on_thread_set_focus` / `on_pop_context` / `deactivate` 时归零）。
  2. 修改 `on_composition_terminated`：当宿主终止 `composition` 且 `!self.engine.buffer().is_empty()` 时，仅释放 `self.composition`，**不要**将 `self.composition_unavailable` 置为 `true`（允许后续按键或焦点迁移后重新调用 `start_composition` 恢复组字显示）。
  3. 修改 `apply_edit_session`：仅当 `self.start_composition(context, ec, buffer)` 连续失败达到 2 次（`composition_fail_count >= 2`）时，才将 `self.composition_unavailable` 置为 `true` 并退化为纯候选窗 + 定稿直接插入模式；一旦 `start_composition` 成功则将 `composition_fail_count` 归零。
- **验收标准**:
  - 在 Windows 11 开始菜单搜索框中输入多键注音（如 `ㄐㄧ`）时，注音组字文本能正常出现在搜索框内并随候选切换更新，不再被卡死在无组合状态。

#### [x] T15: 统一 `on_test_key_down` 与 `on_key_down` 的首键决策与缓冲补刷
- **目标文件**:
  - `rust/conime-tsf-impl/src/lib.rs`
- **执行步骤**:
  1. 在 `Inner` 中记录 `tested_key_eaten: [bool; 256]`（在 `on_test_key_down` 决定 `eaten = 1` 时置 `true`，在 `on_key_down` 消费或 `on_key_up` 时清零）。
  2. 在 `on_key_down` 中，对于普通输入键（非语音热键/Shift），若 `on_test_key_down` 阶段未决定吞键（`!self.tested_key_eaten[vk]`），则 `on_key_down` 必须直接返回 `eaten = 0`，避免出现“系统打出了原字母、输入法又吞了同一键”的双重输入。
  3. 若 `on_test_key_down` 遇到 `self.context.is_null()`（开始菜单真框尚未完成焦点绑定），允许吞入首键并写入 `self.engine` 缓冲，同时标记 `pending_context_flush = true`；当随后的 `on_thread_set_focus` 或 `on_push_context` 拿到有效 `context` 且 `pending_context_flush == true` 时，自动调用 `self.request_edit(&[], &buffer, true)` 将首键组字补刷进新创建的搜索框并刷新候选窗定位。
- **验收标准**:
  - 打开 Windows 11 开始菜单后立刻盲打第一键，搜索框中不会出现原始英文字母错字，且第一键注音能准确上屏并弹出候选窗。

#### [x] T16: 补充回归测试并验证构建
- **目标文件**:
  - `rust/conime-win-tests/src/engine_tests.rs`
- **执行步骤**:
  1. 补充测试用例验证 `composition_fail_count` 重试阈值逻辑及 `tested_key_eaten` 首键一致性保护。
  2. 运行 `windows\build.ps1 -Test`（或 `cargo test`）确认编译与全部单元测试通过。
- **验收标准**:
  - 所有单元测试与集成冒烟测试通过，无新增编译警告。
