# 问题记录：Windows 11 记事本等 TSF 感知宿主无法输入中文

## 现象

重启后打开 Windows 11 自带记事本（Microsoft.WindowsNotepad，WinUI EditControl），语言栏已切到 Conime、TSF 也正常激活，但输入 `1` + `Space` 或 `1U4` + `Space` 只会出现原样 ASCII 字符（`1 `、`1u4 `），无法上屏中文；而在 WinForms TextBox 中同样的按键可以正常输入汉字。

## 根因（`rust/conime-tsf-impl`）

T14-T16 引入 `tested_key_eaten` 守卫，要求 `OnKeyDown` 只在 `OnTestKeyDown` 已经把该键标记为吞下时才处理：

```rust
if !is_shift_key(vk_num)
    && !focus_guard::take_tested_key(&mut self.tested_key_eaten, vk_num)
{
    unsafe { *eaten = 0 };
    return S_OK;
}
```

该逻辑默认所有宿主都会先调用 `OnTestKeyDown` 再调用 `OnKeyDown`。但 TSF 感知宿主（Windows 11 记事本 / WinUI EditControl 等）直接调用 `ITfKeystrokeMgr::KeyDown`，**不会调用 `OnTestKeyDown`**。于是 `tested_key_eaten[vk]` 始终为 `false`，`OnKeyDown` 对每个字符直接返回 `*eaten = 0`，按键原样透传给记事本，中文输入完全失效。

诊断日志佐证：记事本进程中 `activate done ok`、`on_key_down vk=0x31 ... active=true init=true english=false context_null=false` 均正常，却没有 `on_test_key_down`；WinForms 进程两者成对出现且输入正常。

## 修复

在 `focus_guard.rs` 新增 `tested_key_seen` 三态判定所需的辅助函数（`note_tested_key` / `take_tested_key_seen` / `clear_tested_key_seen` / `clear_all_tested_seen`），并在 `Inner` 中维护：

- `OnTestKeyDown` 记录「已测试该键」（无论吞下还是放行）。
- `OnKeyDown` 同时消费 `tested_key_seen` 与 `tested_key_eaten`；只有 `tested_seen && !tested_eaten` 才判定宿主已经收到该键并返回 `*eaten = 0`。
- 从未经过 `OnTestKeyDown` 的按键（TSF 感知宿主直接 `KeyDown`）按 `engine.can_handle` 正常处理并上屏。
- `OnKeyUp` 与 `deactivate` 清理 `tested_key_seen`；焦点/上下文切换不清空，保留 T17/T19 开始菜单跨焦点序列的语义。

## 本机验证

- `windows\build.ps1 -Test` 通过，`engine_tests` 与 `com_smoke` 全绿（含新增的 TSF 感知宿主 / 放行键 / 吞键 / 跨焦点 / 抬起 / 停用重置用例）。
- `windows\package_nsis.ps1 -NoBuild` 生成 `Conime-1.2.5-x64-setup.exe`，静默覆盖安装后 `HKLM\Software\Conime\IME\ImplementationDll = conime_tsf_impl_660501985364.dll`。
- Windows 11 记事本（Conime 已激活，`hkl=0x8040804`）：`1` + `Space` 输出 `不`（U+4E0D），`1U4` + `Space` 输出 `比`（U+6BD4），`ITfEditSession` 同步提交返回 `S_OK`。
- WinForms TextBox 回归：`1` + `Space` → `不`，`2` + `Space` → `的`，无重复字符。
