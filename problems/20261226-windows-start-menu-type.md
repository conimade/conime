# TASKS.md - 修复 Windows 11 开始菜单按键丢失与无法上屏问题

## 背景与根因
在 Commit `0993f4f` 引入 `tested_key_eaten` 守卫后，Windows 11 开始菜单输入时触发的跨焦点按键时序（`OnTestKeyDown` -> `OnSetFocus` / `OnPushContext` -> `OnKeyDown`）导致首键及后续按键被吞掉却未进入引擎：
1. **焦点切换清空了 `tested_key_eaten`**：`on_thread_set_focus` 与 `on_push_context` 中调用了 `focus_guard::clear_all_tested(&mut self.tested_key_eaten)`，在同一个物理按键的 `OnTestKeyDown`（已返回 `eaten = 1`）与 `OnKeyDown` 之间抹掉了标记，导致 `on_key_down` 误判该键未被吞入而直接 `return S_OK`，按键彻底丢失。
2. **`on_push_context` 过早提交/重置缓冲**：当上下文切换发生在首键缓冲期间，`on_push_context` 调用 `commit_pending_edit()` 破坏了尚未刷入新输入框的 `pending_context_flush` 状态。

---

## 原子化执行任务（T17 – T19）

### [x] T17: 修复跨焦点按键时 `tested_key_eaten` 被意外清空导致丢键的问题
- **目标文件**:
  - `rust/conime-tsf-impl/src/lib.rs`
  - `rust/conime-tsf-impl/src/focus_guard.rs`（如有未使用的清理辅助函数可保留或标注说明）
- **执行步骤**:
  1. 在 `rust/conime-tsf-impl/src/lib.rs` 中，**移除** `on_thread_set_focus` 和 `on_push_context` 里的 `focus_guard::clear_all_tested(&mut self.tested_key_eaten)` 调用（按键的吞入配对状态仅应由 `OnKeyDown` 消费时通过 `take_tested_key` 清除，或物理松开按键时在 `OnKeyUp` 通过 `clear_tested_key` 清除，或在 `deactivate` 时重置）。
  2. 检查 `on_key_down` 中 `take_tested_key` 的判断逻辑：当 `OnTestKeyDown` 已经吞下按键（`take_tested_key` 返回 `true`）时，无论中间是否发生过 `on_thread_set_focus` / `on_push_context`，`on_key_down` 都必须继续将其送入 `self.engine` 处理并设置 `*eaten = 1`。
  3. 确保 `on_key_down` 在因为 `!take_tested_key` 提前返回 `S_OK` 时，显式保证 `*eaten = 0`，避免未初始化或脏值影响宿主行为。
- **验收标准**:
  - 在 Windows 11 开始菜单弹出后直接盲打任意拼音/注音字母，第一键不会被吞掉，能够正常进入输入法引擎并显示组字与候选窗。

### [x] T18: 保护 `on_push_context` 期间的 `pending_context_flush` 待补刷缓冲
- **目标文件**:
  - `rust/conime-tsf-impl/src/lib.rs`
- **执行步骤**:
  1. 在 `on_push_context` 中，参照 `on_thread_set_focus` 的做法，判断 `let keep_pending_buffer = self.pending_context_flush && !self.engine.buffer().is_empty();`。
  2. 当 `changed` 为 `true` 且 `keep_pending_buffer` 为 `true` 时，**跳过** `self.commit_pending_edit()`，避免在旧上下文或过渡态清空当前待补刷的引擎缓冲。
  3. 确认在 `on_push_context` 更新完 `self.context` 并同步窗口后，调用 `self.flush_pending_context()` 将缓冲中的首键组字写入新上下文。
- **验收标准**:
  - 首键在 `context` 尚未就绪时被引擎缓冲后，一旦 `on_push_context` 或 `on_thread_set_focus` 绑定新 `context`，首键注音/拼音能完整补刷进开始菜单搜索框，且不会出现吞字或乱序。

### [x] T19: 补充跨焦点按键回归测试并验证构建
- **目标文件**:
  - `rust/conime-win-tests/src/engine_tests.rs`
- **执行步骤**:
  1. 新增单元测试，模拟 `mark_tested_key`（`OnTestKeyDown`）-> 焦点/上下文切换回调 -> `take_tested_key`（`OnKeyDown`）的完整时序，断言中间经历焦点切换后 `take_tested_key` 依然返回 `true`，且不会错误丢弃按键。
  2. 运行 `cargo test`（或项目构建脚本 `windows\build.ps1 -Test`）验证所有单元与集成测试通过，无新增编译警告。
- **验收标准**:
  - 所有测试用例全部通过，开始菜单及常规桌面应用（记事本、浏览器、终端）中首键与连续输入均正常。
