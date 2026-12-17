# Conime Windows 注音输入法（TSF）

基于 Conime Android 版的 C++17 字典核心与 mmap 数据（`conime_core.bin`），以原生 **TSF（Text Services Framework）文本服务 DLL** 实现的 Windows 注音输入法。没有 Electron、.NET 或 WebView 运行时；候选窗使用原生 Win32/GDI 双缓冲自绘，按键路径直接调用 mmap 字典核心。

> 当前状态：Windows 工程、引擎测试与 DLL COM 冒烟测试已通过；真实 TSF 注册与各软件兼容性需要管理员安装后在目标应用（记事本、Edge、Chrome、Office、终端等）中逐一手动验证。详见文末“验证状态”。

## 功能与按键

### 注音组字（台湾标准/大千键位）

| 键 | 注音 | 键 | 注音 | 键 | 注音 | 键 | 注音 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `1` | ㄅ | `q` | ㄆ | `a` | ㄇ | `z` | ㄈ |
| `2` | ㄉ | `w` | ㄊ | `s` | ㄋ | `x` | ㄌ |
| `e` | ㄍ | `d` | ㄎ | `c` | ㄏ | | |
| `r` | ㄐ | `f` | ㄑ | `v` | ㄒ | | |
| `5` | ㄓ | `t` | ㄔ | `g` | ㄕ | `b` | ㄖ |
| `y` | ㄗ | `h` | ㄘ | `n` | ㄙ | | |
| `u` | ㄧ | `j` | ㄨ | `m` | ㄩ | | |
| `8` | ㄚ | `i` | ㄛ | `k` | ㄜ | `,` | ㄝ |
| `9` | ㄞ | `o` | ㄟ | `l` | ㄠ | `.` | ㄡ |
| `0` | ㄢ | `p` | ㄣ | `;` | ㄤ | `/` | ㄥ |
| `-` | ㄦ（空闲时） | `\` | ㄦ（备用键） | | | | |
| `6` | ˊ | `3` | ˇ | `4` | ˋ | `7` | ˙ |

- 按声母/介音/韵母组合音节；再按声调键会替换当前音节尾调；无匹配的声调组合会被忽略。
- 输入新声母会自动上屏上一音节的首选字并开始新音节；无效的韵母续接也会自动上屏并重新开始。
- 只输入了声母/韵母前缀（例如只按了 ㄅ）时，候选窗列出所有以该前缀开头的音节候选；原始注音串显示在候选窗标题。
- 上屏后学到的首选字保存在 `%APPDATA%\Conime\zhuyin_learned.txt`（每个读音保留最近 6 个选择），下次重排到前面；与 Android 版格式一致。

### 8×8 候选窗（每页 64 个）

- 候选窗固定为 **8 列 × 8 行 = 64 格**，从上到下、从左到右排列；空间不足时最后一页只显示实际候选数。
- 标题左侧显示当前注音串（符号面板显示“符號”），右侧显示 `当前页/总页数`。
- `Tab`：开始从上到下、从左到右选字；第一次按 `Tab` 停在左上角第 1 个，之后每次按 `Tab` 移向下一个候选。
- 方向键 `↑ ↓ ← →`：在 64 格网格中移动选中项（`←/→` 为 ±1，`↑/↓` 为 ±8，边界处夹紧）。
- `Space` 或 `Enter`：将当前选中候选上屏并结束组合；`Enter` 在空闲时透传给应用（换行/发送）。
- `-` / `=`：候选向前 / 向后翻一页（`Page Up` / `Page Down` 同样可用）。
- `Backspace`：删除注音缓冲末尾一个符号；缓冲为空时透传给应用执行普通退格。
- `Esc`：取消当前组合并清除组合文本；空闲时透传。
- 空闲时 `Space`、`Enter`、`Backspace`、`Esc`、`Tab` 和普通字符均透传给应用。

### 符号面板与标点

- `Shift+Tab`：打开/关闭“全部符号”面板；面板与候选窗一样是 **8×8 = 64 格/页**，共 **477 个符号、8 页**（第 8 页 29 个），来自 Android 版符号分类去重后的合集。
- 面板打开时：`Tab`、方向键选符号；`-` / `=`（及 `Page Up/Down`）翻页；`Space` / `Enter` 上屏选中符号并关闭；`Esc` / `Backspace` / `Shift+Tab` 关闭且不输出；其他按键被吞掉，不会漏字到应用。
- 若打开符号面板时正在组字，会先上屏当前首选字，再打开面板。
- 空闲时在组字状态下按 `Shift+,`、`Shift+.`、`Shift+/`：分别直接输入字面 ASCII 的 `,`、`.`、`?`；如果正在组字，会先上屏当前首选字，再紧跟标点。
- 不按 Shift 的 `,`、`.`、`/`、`;` 保留为标准注音键位（ㄝ、ㄡ、ㄥ、ㄤ）。

### `-` 键与 ㄦ 的冲突规则

标准注音键位中 `-` 是 ㄦ，但本输入法按需求把 `-` 用作候选/符号向前翻页。规则如下：

1. **没有组字时**按 `-`：输入 ㄦ 并开始组字（随后用 `Space` 上屏）。
2. **正在组字时**按 `-`：始终是“向前翻页”，不会插入 ㄦ。
3. 需要输入 ㄦ 时，空闲按 `-` 即可；`\` 键也映射为 ㄦ，作为备用键。
4. 空闲时 `Shift+-`（下划线）与 `=`、`Shift+=` 透传为普通字符；组字时它们也按翻页键处理。

### 简繁模式

与 Android 版相同的四种模式，默认繁体：

| ScriptMode 值 | 候选显示 | 上屏输出 |
| --- | --- | --- |
| `tc`（默认） | 繁体 | 繁体 |
| `sc` | 简体 | 简体 |
| `tc_sc` | 繁体 | 简体（上屏时转换） |
| `sc_tc` | 简体 | 繁体（上屏时转换） |

使用 `windows\set-script-mode.ps1 -Mode tc|sc|tc_sc|sc_tc` 写入 `HKCU\Software\Conime\IME\ScriptMode`。输入法在下一次激活时读取该设置（切换输入法或重启目标应用后生效）。学习记录按显示候选保存，跨模式保留。

## 构建

环境：Windows 10/11 x64、Visual Studio Build Tools（MSVC v143+ 与 Windows SDK）、CMake 3.22+、Ninja。脚本会自动查找 `vswhere` / `VsDevCmd.bat`，也可用环境变量 `CONIME_VSDEVCMD` 指定。

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File windows\build.ps1 -Test
```

- 构建类型默认 `Release`（可用 `-Config Debug`）。
- 增量产物位于 `windows\build\bin\`：
  - `conime_tsf.dll`：x64 TSF 文本服务 DLL
  - `conime_core.bin`：mmap 字典数据（从 `app/src/main/assets/conime_core.bin` 复制）
  - `symbols.txt`：477 个符号（从 Android `KeyLayouts.kt` 提取）
  - `engine_tests.exe`、`com_smoke.exe`：自动化测试
- `-Clean` 可删除 `windows\build` 后重新配置。
- 单独跑测试：`ctest --test-dir windows\build --output-on-failure`。

## 安装、启用与卸载

需要管理员权限（TSF 语言配置写入 `HKLM`）：

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File windows\install.ps1
```

脚本会：

1. 若没有 Release 产物则先执行构建（`-NoBuild` 可禁止自动构建）。
2. 复制 `conime_tsf.dll`、`conime_core.bin`、`symbols.txt` 到 `C:\Program Files\Conime`（可用 `-InstallDir` 修改）。
3. 调用 64 位 `regsvr32 /s` 执行 DLL 自注册：
   - COM 类 `{529D6494-4925-46AA-A966-EA9BD225A763}`，Apartment 线程模型；
   - TSF 类别 `GUID_TFCAT_TIP_KEYBOARD`；
   - 语言配置：中文（繁体，台湾）`0x0404`（配置 GUID `{371E2706-9033-47EA-BF6D-7A520C2951F3}`）与中文（简体，中国）`0x0804`（配置 GUID `{64C62EC6-9A2B-4FC9-8EEE-D3CE78AEFFC8}`）。

启用步骤：

1. 打开 **设置 > 时间和语言 > 语言和区域**，添加或选择“中文（繁体，台湾）”或“中文（简体，中国）”。
2. 在该语言的“语言选项 / 键盘”中添加 **Conime 注音輸入法**。
3. 用任务栏语言栏或 `Win+Space` 切换到 Conime 即可在记事本、浏览器、Office 等 TSF 应用中使用。

> 若 Windows 正在使用旧版 DLL 的进程，覆盖复制可能失败；请关闭已加载输入法的应用或重启后重新运行安装脚本。

卸载：

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File windows\uninstall.ps1
# 同时删除 %APPDATA%\Conime 与 HKCU\Software\Conime：
powershell -NoProfile -ExecutionPolicy Bypass -File windows\uninstall.ps1 -PurgeData
```

卸载会反注册 COM/TSF 配置并删除安装目录中由脚本复制的三个文件；默认保留用户学习数据。

## 架构与文件

```
windows/
  CMakeLists.txt              复用 Android C++17 core.cpp，构建 conime_tsf.dll 与测试
  assets/symbols.txt          全部符号（477 行，UTF-8）
  src/
    engine.h / engine.cpp     可移植注音输入状态机：缓冲、声调替换、自动上屏、
                              8×8 分页、Tab/方向键导航、符号面板、标点、学习、简繁模式
    candidate_window.h/.cpp   原生 Win32/GDI 候选/符号窗口（8×8、双缓冲、DPI 感知、缓存字体/画刷/画笔）
    text_service.h/.cpp       TSF 文本服务：ITfTextInputProcessorEx、ITfKeyEventSink、
                              ITfThreadMgrEventSink、ITfCompositionSink、ITfEditSession
    register.cpp              DllRegisterServer / DllUnregisterServer（COM + TSF 配置）
    dllmain.cpp               DllMain、DllGetClassObject、DllCanUnloadNow、COM 类工厂
    tsf_guids.h               CLSID / Profile GUID / 语言 ID
  tests/
    engine_tests.cpp          无窗口引擎行为测试（组字、翻页、导航、符号面板、标点、简繁、学习持久化）
    com_smoke.cpp             LoadLibrary + DllGetClassObject/QueryInterface/引用计数/卸载冒烟测试
  build.ps1                   查找 VS Build Tools、配置 Ninja 并构建/测试
  install.ps1 / uninstall.ps1 提权安装/卸载
  set-script-mode.ps1         设置四简繁模式
```

实现要点：

- 字典通过 `CreateFileMapping` / `MapViewOfFile` 只读映射 `conime_core.bin`，不复制到堆；`Core::Candidates` 直接扫描 mmap 数据。
- 静态链接 MSVC 运行时（`/MT`），DLL 仅依赖系统 `ole32/advapi32/user32/gdi32/kernel32`，不需要 VC Redistributable。
- 组合文本使用原生 TSF composition（`ITfContextComposition::StartComposition` + `ITfInsertAtSelection` 的 `TF_IAS_QUERYONLY` 定位），按键后通过同步 `ITfEditSession` 替换组合文本或结束组合并上屏；宿主拒绝同步会话时退回异步会话。
- 候选窗为 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST` 弹出窗口，不抢焦点；使用缓存的内存 DC/位图、字体、画刷与画笔，仅在状态变化时重绘并定位到组合文本/光标矩形附近。
- 通过 `GetDpiForWindow` 与 `WM_DPICHANGED` 适配高 DPI，窗口尺寸和字体随 DPI 缩放。
- 候选窗鼠标穿透，不参与输入；当前定位为键盘操作优化。

## 验证状态

已在本机（Windows 10/11 内核 10.0.26300，非管理员会话）完成：

- `windows\build.ps1 -Test`：MSVC x64 Release 构建通过，无编译警告（工程源码）。
- `engine_tests`：组字、声调替换、自动上屏、无效续接、8×8 分页、Tab/方向键、Shift 标点、符号面板 8 页/477 项、`-`/ㄦ 规则、简繁四模式、学习文件往返全部通过。
- `com_smoke`：DLL 导出、`DllGetClassObject`、各 TSF 接口 `QueryInterface`、引用计数与 `DllCanUnloadNow` 通过。
- DLL 导出表确认包含 `DllGetClassObject`、`DllCanUnloadNow`、`DllRegisterServer`、`DllUnregisterServer`。

**尚未在本机完成**：管理员权限下的 TSF 注册、语言栏启用以及在真实应用中的键盘输入验证（当前会话无管理员权限，未执行安装）。运行 `install.ps1` 后建议重点验证：

1. 记事本 / WordPad：`1`、`u`、`4` 组字与 `Space` 上屏；`Tab` 选字、`-`/`=` 翻页；`Esc` 取消。
2. 浏览器输入框（Chrome / Edge）与 Office：composition 文本替换、上屏无残留注音、无重复字符。
3. `Shift+Tab` 符号面板、`Shift+,` / `Shift+.` / `Shift+/` 标点、`-` 空闲输入 ㄦ 与组字中翻页的冲突行为。
4. 不同 DPI 缩放（100% / 150% / 200%）下候选窗的位置、尺寸，以及多显示器 / 任务栏遮挡时的定位。
5. 切换窗口、最小化、Win+Space 切换输入法时的组合清理与候选窗隐藏。
