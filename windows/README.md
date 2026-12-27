# Conime Windows 注音输入法（TSF）

基于与 Android 共用的 Rust 字典核心（`rust/conime-core`）与 mmap 数据（`conime_core.bin`），以原生 **TSF（Text Services Framework）文本服务 DLL** 实现的 Windows 注音输入法。Windows 侧同样全部使用 Rust（`windows-sys` + 手写 COM/TSF 原始 vtable），没有 Electron、.NET 或 WebView 运行时；候选窗使用原生 Win32/GDI 双缓冲自绘，按键路径直接调用 mmap 字典核心。

> 当前版本：`v1.2.5`。Windows 工程、引擎测试、DLL COM 冒烟测试、NSIS 打包及 Windows 11 记事本离线语音输入已完成实测；其他宿主与多 DPI 场景仍可按文末“验证状态”继续补充。下一阶段性能优化计划见 [NEXT_OPTIMIZATION.md](NEXT_OPTIMIZATION.md)。

### 稳定加载壳与可热重载实现 DLL

- TSF 注册的 `conime_tsf.dll` 是稳定加载壳，只包含 COM 类工厂、TSF/COM 注册逻辑、TSF sink 注册与私有的 `IConimeImpl` ABI 转发；实际输入法逻辑位于独立实现 DLL `conime_tsf_impl_<hash>.dll`（文件名取 `conime_tsf_impl.dll` 的 SHA256 前 12 位十六进制）。
- 壳运行时从 `HKLM\Software\Conime\IME` 的 `ImplementationDll` 值（仅文件名，相对壳所在目录）加载当前实现。安装或升级脚本把新实现安装为新的版本化文件名并更新该指针，不再覆盖正在被旧进程映射的 DLL。
- 设置保存广播 `ConimeSettingsChangedMessage` 会通知正在运行的壳立即检查指针；指针变化时壳在同一进程内创建并激活新实现，再停用并释放旧实现。若当前正在组字（`IsComposing()` 为真），切换会延迟到上屏或取消后的按键释放/下一次焦点或窗口消息时执行，不丢失正在组合的文本。
- 旧实现对象全部释放（包括异步 `ITfEditSession`）后才卸载旧实现 DLL；卸载时若仍有引用，会进入退休队列，在后续操作或 `DllCanUnloadNow` 时回收。
- 从旧的单体 `conime_tsf.dll` 升级到本架构时，升级前已经启动并加载旧 DLL 的进程必须重启一次；进入新架构后，仅更新实现 DLL 时，已启动的宿主无需重启。若将来修改壳本身（`conime_tsf.dll`），仍需要重启已加载旧壳的宿主。
- 实现在运行时会刷新读取 `ShowVirtualKeyboard` 等用户设置，因此同一轮设置广播既会触发热重载检查，也会即时生效现有候选窗设置。

### 进程内浮层、Window Band 与设置快照

- 全部输入法浮层（8×8 候选窗、虚拟键盘、提交动画离屏/精灵浮层、语音状态胶囊）均由注入宿主进程的 `conime_tsf_impl_<hash>.dll` 内存创建与绘制，`conime_tray.exe` 仅保留系统托盘图标、全局语音热键钩子与离线音频/ASR 推理守护进程，不创建或绘制任何语音胶囊窗口。
- `conime-ui/src/window_band.rs` 使用 `OnceLock` 缓存 `user32.dll` 的 `GetWindowBand` / `CreateWindowInBand`，通过当前 `ITfContextView::GetWnd()`（空时依次回退 `GetFocus()`、`GetForegroundWindow()`）解析宿主 Band；高 Band（如 Windows 11 开始菜单 / 搜索框的 `ZBID_SYSTEM_TOOLS`）优先用 `CreateWindowInBand` 建窗，API 不可用、失败或普通桌面 Band 时自动回退 `CreateWindowExW`，空/无效句柄或原始 Band 0 统一按 `ZBID_DESKTOP` 处理。
- 候选窗、提交动画浮层、虚拟键盘与语音胶囊共享 `BandAwareWindow`：记录请求 Band 与唯一窗口类名，同 Band 复用、跨 Band 先销毁再重建，并记住回退窗口的请求 Band 以避免反复重建；候选窗重建后会重新安装回调并重定向语音事件通知窗口。语音胶囊重建时保留当前可见状态、锚点与预览/提示文本。
- 所有实现 DLL 窗口类名带模块路径哈希后缀（`<Class>_<16位十六进制>`）；`Deactivate` 与组件 `destroy` 会销毁全部窗口并 `UnregisterClassW` 对应窗口类，支持同一宿主进程连续热重载而不发生类名冲突或悬空 HWND。
- 设置除继续写入 `HKCU\Software\Conime\IME` 兼容旧版外，还会以唯一临时文件 + `sync_all` + `MoveFileExW(REPLACE_EXISTING | WRITE_THROUGH)` 原子镜像到 `%APPDATA%\Conime\config\settings.ini`，并对目录/文件非破坏性追加 `ALL APPLICATION PACKAGES` / `ALL RESTRICTED APPLICATION PACKAGES` 只读执行权限。读取时快照文件优先，文件不存在时回退注册表；托盘与设置程序启动时会自动补齐/修复快照，解决开始菜单等 AppContainer 宿主无法读取 `HKCU` 导致简体设置回退为默认繁体的问题。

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
- 上屏后自动统计每个读音下各候选字的使用次数，保存在 `%APPDATA%\Conime\zhuyin_learned.txt`（每个读音最多保留 12 个候选）；常用字按使用次数从高到低自动排到前面，次数相同则最近选择的优先。旧版仅保存候选顺序的文件会自动兼容读取（视为次数相同）。

### 中英文输入模式（单击 Shift 切换）

- 在注音输入状态下**单击** `Shift`（按下后不配合其他按键直接松开）切换到英文直输模式；在英文模式下再次单击 `Shift` 切回注音模式。每次 TSF 服务激活默认回到注音模式，切换焦点不会重置当前会话已选模式。
- 英文模式下 26 个字母键直接向应用提交半角 ASCII 字母（`a`–`z`；按住 `Shift` 或开启 `CapsLock` 时输出大写），不进入注音组字，也不显示候选窗、虚拟键盘或长按符号面板。数字、标点、空格、`Enter`、`Backspace`、方向键及 `Ctrl`/`Alt` 快捷键原样透传给应用。
- `Shift` 与其他按键的组合保持原有语义：候选窗/符号面板显示时 `Shift+经纬数字` 选字、空闲/组字时 `Shift+Tab` 打开符号面板或切换上一个候选、`Shift+,` / `Shift+.` / `Shift+/` 输出标点，以及英文模式下 `Shift+字母` 输出大写字母，均不会触发模式切换。
- 英文模式同样支持离线语音输入，行为与中文模式完全一致：固定使用 `StartOptions.chinese = true`，支持中文、英文及中英混说识别，采用中文标点清洗风格并跟随设置进行简繁转换，松开热键后定稿文本直接提交到当前输入上下文；输入模式仅影响键盘直接输入，不影响语音识别策略。
- 系统托盘输入指示器会同步反映当前模式：实现 DLL 通过 `GUID_LBI_INPUTMODE` 语言栏按钮项提供中文（蓝底 `中`）与英文（橙底 `A`）状态图标，并在模式变化时写入 `GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION`、通知 `ITfLangBarItemSink::OnUpdate`；单击 `Shift` 或直接点击该指示器均可切换，且保持键盘开启状态。该能力需要重新执行安装脚本（或重新注册 TSF）以写入 `GUID_TFCAT_TIPCAP_INPUTMODECOMPARTMENT` 分类。

### 8×8 候选窗（每页 64 个）

- 候选窗固定为 **8 列 × 8 行 = 64 格**，从上到下、从左到右排列；空间不足时最后一页只显示实际候选数。
- 标题左侧显示当前注音串（符号面板显示“符號”），右侧显示 `当前页/总页数`。
- 每个候选格右上角以设置中的高亮色显示经纬角标：横向为经线 1–8（第一位），竖向为纬线 1–8（第二位），例如左上角为 `11`，第 1 列第 6 行为 `16`（默认 `#E53935`，选中格为白色）；颜色保存在 `HKCU\Software\Conime\IME\CandidateBadgeColor`，并镜像到 `%APPDATA%\Conime\config\settings.ini` 供受限宿主读取。
- 候选窗或符号面板显示时按住 `Shift` 输入经纬数字即可上屏对应项：例如按住 `Shift` 依次按 `1`、`6` 选中角标 `16`（经线 1、纬线 6，即第 1 列第 6 行）的候选；第一位 `1`–`8` 为经线，待输入第二位 `1`–`8` 纬线后立即上屏；若只按了第一位数字就松开 `Shift`（例如按住 `Shift` 按 `7` 后松开），则选中该经线第 1 行的角标（如 `71`，即第 7 列第 1 行）并上屏；`0`、`9`、超出当前页实际项数的空格被吞掉并保持组合。
- 按住 `Shift` 选字时带有可调的选字与上屏动效（见下节）：第一位数字将对应列作为一个整体自上而下用红色填充（跨过格间缝隙连续填充，而非逐格填充），第二位数字将对应行作为一个整体自左至右用青色填充；行填充完成后通过关键帧过渡让选中格平滑变为蓝底白字、列/行填充同步淡出，随后停留可配置的选字后上屏延迟（默认 350 ms）再上屏：选中字在 100 ms 内以关键帧缓动放大到 200%，沿缓入缓出的抛物线抛向输入光标位置并在末段加速缩小消失；打字越快，抛射速度越快。
- 候选窗默认选中第 1 个候选；`Tab`：移到下一个候选，`Shift+Tab`：移到上一个候选，均按从左到右、从上到下循环（到达最后一个后再按回到第一个，反之亦然）。
- 方向键 `↑ ↓ ← →`：在 64 格网格中移动选中项（`←/→` 为 ±1，`↑/↓` 为 ±8，边界处夹紧）。
- `Space` 或 `Enter`：将当前选中候选上屏并结束组合；`Enter` 在空闲时透传给应用（换行/发送）。
- `-` / `=`：候选向前 / 向后翻一页（`Page Up` / `Page Down` 同样可用）。
- `Backspace`：删除注音缓冲末尾一个符号，并移除该次按键对应的虚拟键盘高亮与连接箭头；缓冲为空时透传给应用执行普通退格。
- `Esc`：取消当前组合并清除组合文本；空闲时透传。
- 空闲时 `Space`、`Enter`、`Backspace`、`Esc`、`Tab` 和普通字符均透传给应用。
- 鼠标左键点击候选窗中的任意候选或符号面板中的任意符号：直接上屏该项并关闭窗口（无需先按 Tab 选中）；点击空白处无效果。
- 鼠标右键点击候选窗或符号面板：打开“Conime 设置”窗口；候选窗不会抢占宿主焦点。

### 选字与上屏动效

- 所有动效参数均可在“Conime 设置”中调整并即时生效（主开关关闭时恢复为直接选字/上屏，无填充、抛射及窗口过渡动画），保存在 `HKCU\Software\Conime\IME` 并镜像到 `%APPDATA%\Conime\config\settings.ini`：
  - `AnimationsEnabled`：是否启用选字与上屏动效（默认开启）。
  - `ColumnFillColor` / `ColumnFillDurationMs`：第一位经纬数字的列填充颜色（默认红色 `#E53935`）与自上而下填充时长（默认 220 ms，0 为立即完成）。
  - `RowFillColor` / `RowFillDurationMs`：第二位经纬数字的行填充颜色（默认青色 `#00BCD4`）与自左至右填充时长（默认 220 ms，0 为立即完成）。
  - `SelectionColor`：选中格的蓝底颜色（默认蓝色 `#2F6BFF`，选中文字固定为白色）。
  - `CommitDelayMs`：按住 `Shift` 选字后到上屏抛射前的延迟时间（默认 350 ms，范围 0–2000 ms，0 为立即上屏；选中字保持蓝底白字停留该时长后才真正提交并开始放大抛射）。
  - `ScaleDurationMs` / `ScalePercent`：上屏时选中字蓝底白字放大到指定比例的时长（默认 100 ms、200%，放大比例范围 100–400%）。
  - `ParabolaMinHeight` / `ParabolaMaxHeight`：抛物线抛射高度随机范围（默认 40–180 逻辑像素，96 DPI 基准，按高 DPI 缩放；若最低大于最高会自动交换）。
  - `FlightBaseDurationMs`：慢速打字时的基础抛射时长（默认 420 ms，范围 100–2000 ms，数值越小越快）。
  - `TypingSpeedInfluence`：打字速度对抛射速度的影响比例（默认 100%，范围 0–100%；设为 0 时抛射时长固定为基础时长，100% 且最快打字时抛射速度可达基础速度的 4 倍）。输入法会按最近按键间隔的滑动平均值估算打字速度。
- 列填充是覆盖整列（含格间缝隙）的连续矩形自上而下展开，行填充是覆盖整行（含格间缝隙）的连续矩形自左至右展开；扫过进度使用关键帧曲线（缓入—中段加速—缓出减速），行填充完成后约 90 ms 内选中格以关键帧过渡变为蓝底白字并带轻微回弹，同时列/行填充淡出，网格恢复未填充状态仅保留选中格高亮。待输入第二位数字期间，已填充完成的列保持整体红色显示，取消或松开 Shift 时清除。
- `SHIFT` 选字后、上屏前会先停留 `CommitDelayMs`（默认 350 ms）：期间候选窗保持选中格蓝底白字，应用中的文字提交也延后到延迟结束、抛射开始的时刻才执行；若延迟期间继续按键或失焦，会先提交该选中字以保持输入顺序。该延迟仅在启用动效且通过经纬角标 `Shift` 选字时生效。
- 所有窗口动画共用 `rust/conime-ui/src/animation.rs` 中的归一化关键帧轨道（`Keyframe { time, value, easing }`）与缓动曲线：淡入/淡出、列/行扫过、选中揭示与旧填充淡出、选中项移动、放大、抛射路径与抛射缩放、虚拟键高亮弹跳与箭头绘制均由多段关键帧插值驱动；相邻阶段（例如放大结束到抛射开始、行扫过结束到选中揭示）使用端点速度为 0 的缓动衔接，避免生硬突变。
- 动效由原生 Win32/GDI 实现，不引入额外运行时：列/行填充和放大阶段绘制在候选窗网格上并复用双缓冲；抛射阶段由小型透明鼠标穿透置顶分层窗口承载蓝底白字精灵，每帧用 `UpdateLayeredWindow` 原子提交位置与像素（避免整屏透明窗或逐帧失效重绘造成的闪烁），因此可以飞出候选窗范围并到达应用中的输入光标位置，最终缩小消失。新的组合、取消、失焦或窗口隐藏会立即结束并清理未完成的动效。
- 动效期间候选窗与虚拟键盘保持显示，直到精灵开始抛射才淡出隐藏；选字后停留延迟阶段不再重复失效重绘静态网格。动效计时器仅在高精度 1 ms 计时分辨率下以约 8 ms 间隔推进（动画结束后恢复系统计时精度），可充分利用 DWM 的 GPU 合成与高刷新率显示器。
- 候选窗与虚拟键盘均使用 `WS_EX_LAYERED` 分层窗口，每帧先绘制到 32 位 DIB 双缓冲，再通过 `UpdateLayeredWindow(ULW_ALPHA)` 原子提交像素、位置、尺寸与整窗透明度（圆角由像素 Alpha 通道定义，不再使用 `SetWindowRgn` 或逐帧失效重绘），首次显示与移动前先同步合成首帧，避免空白、旧帧或半绘制表面被 DWM 合成造成闪烁：显示时约 55 ms 关键帧淡入（首帧即快速揭示，随后缓出落定）、隐藏时约 40 ms 关键帧淡出（立即干脆收尾，抛射开始时候选网格与键盘约 45 ms 淡出），快速重新输入会从当前透明度平滑反向过渡到目标透明度；位置与尺寸未变化时跳过重复 `SetWindowPos` 与冗余重绘，减少连续按键时的窗口抖动。关闭动效开关时窗口直接显示/隐藏。

### 符号面板与标点

- `Shift+Tab`：空闲时打开/关闭“全部符号”面板；面板与候选窗一样是 **8×8 = 64 格/页**，共 **477 个符号、8 页**（第 8 页 29 个），来自 Android 版符号分类去重后的合集。组字时 `Shift+Tab` 用于向上一个候选循环选字；需要打开符号面板时先按 `Esc` 取消组字。
- 面板打开时：`Tab`、方向键选符号；`-` / `=`（及 `Page Up/Down`）翻页；`Space` / `Enter` 上屏选中符号并关闭；`Esc` / `Backspace` / `Shift+Tab` 关闭且不输出；其他按键被吞掉，不会漏字到应用。
- 空闲时在组字状态下按 `Shift+,`、`Shift+.`、`Shift+/`：分别直接输入标点；默认“全角符号”输出 `，`、`。`、`？`，设置为“半角符号”时输出字面 ASCII 的 `,`、`.`、`?`；如果正在组字，会先上屏当前首选字，再紧跟标点。
- 符号宽度设置（`HKCU\Software\Conime\IME\FullWidthSymbols`，并镜像到设置快照；默认 `1` 全角符号，`0` 半角符号）同时控制上述 `Shift` 标点与长按符号输入中 ASCII 标点/符号的全角转换（例如 `,`→`，`、`.`→`。`、`?`→`？`、`<`→`＜`、`!`→`！`）；ASCII 字母与数字保持半角不变。符号面板仍按 `symbols.txt` 原样列出全部半角/全角符号供直接选择。
- 不按 Shift 的 `,`、`.`、`/`、`;` 保留为标准注音键位（ㄝ、ㄡ、ㄥ、ㄤ）。

### 长按按键输入模式

- 按住任意注音键不放约 450 ms（字母、数字、声调及 `,`、`.`、`/`、`;`、`-`、`\` 键）会弹出候选窗，列出该物理键的全部符号，按“未按 Shift 的字符 → 按 Shift 的字符 → 注音/声调”排列，注音/声调放在最后一个候选；默认全角符号下 `,` 键依次为 `，`、`＜`、`ㄝ`（设为半角符号时为 `,`、`<`、`ㄝ`），`Q` 键依次为 `q`、`Q`、`ㄆ`（字母与数字始终为半角）。
- 按住期间选中状态每 500 ms 在全部符号间循环移动，候选窗通过关键帧交叉淡入/淡出平滑移动当前项高亮（`Tab`/方向键切换候选同样适用）；松开按键后把当前选中的符号直接上屏。若松开前正在组字，会先上屏当前首选候选字，再紧跟所选符号（与 `Shift+,.` 标点规则一致），随后清空组合。
- 长按期间系统自动重复的按键事件会被吞掉，不会重复输入；先松开按键（未到长按时间）则按普通按键处理。`Shift` 组合键、符号面板打开时以及组字中的 `-` 翻页键不进入长按模式。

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

> **为什么有些字打不出来（例如“务”）？**
>
> 字典同时收录简繁字，但“繁体”模式只显示繁体候选：`ㄨˋ` 在繁体模式下是“物、務、誤……”，“务”只存在于简体候选集。Android 版如果已切到“简体”模式就能输入“务”；Windows 版此前没有设置界面，默认停留在繁体，所以找不到简体字。现在打开“Conime 设置”（开始菜单、托盘图标右键或候选窗右键）选择“简体”（或“繁简”：繁体候选上屏时转为简体），即可输入“务”等简体字。

使用“Conime 设置”或 `windows\set-script-mode.ps1 -Mode tc|sc|tc_sc|sc_tc` 写入 `HKCU\Software\Conime\IME\ScriptMode`（下次启动/保存设置时同步镜像到 `%APPDATA%\Conime\config\settings.ini`；使用 `set-script-mode.ps1` 修改注册表后重新打开并保存一次设置或重启托盘即可刷新快照）。设置界面保存后会广播刷新消息并立即生效；输入法也会在按键/获得焦点时重新读取设置。学习记录按显示候选保存，跨模式保留。

### 本地离线语音输入

- 在“Conime 设置”中勾选“启用本地离线语音输入”并选择快捷键后生效（默认右 Alt，可选右 Ctrl / F2 / F3）；关闭时不会拦截热键，也不会启动录音或加载语音模型，并会释放已常驻的语音模型；开启后托盘启动即后台预加载并保持模型常驻。
- 热键与语音守护逻辑位于 `conime_tray.exe`：托盘通过全局低级键盘钩子（`WH_KEYBOARD_LL`）识别并吞掉热键按下、自动连发与松开事件，仅当语音开关开启且存在已聚焦的 Conime TSF 客户端时触发；Tray 在独立进程中维护 300 ms 预卷/尾音缓冲、Silero VAD、流式 Zipformer 与 SenseVoice 推理，模型在后台线程加载（先 VAD，再并行 Zipformer/SenseVoice，加载后并行执行 0.5 秒静音推理预热）并将工作集配额提升为 512 MB–1 GB（最佳努力），语音开启期间模型常驻、不设空闲释放，关闭语音开关时释放；TSF 宿主 DLL 内不加载模型。登录自启项以 `--autostart` 启动托盘，预加载期间使用低于正常优先级，加载完成后恢复，避免影响登录与前台应用响应。
- 长按热键 1 秒进入免手持长录音，输入法宿主进程内的语音胶囊浮层在光标附近显示并切换为「正在聆听…」，松手后继续录音；流式识别时在胶囊中持续显示最新预览文字并通过 TSF `ITfComposition` 以虚线组合文本实时预览，后台按 VAD 停顿（700 ms）/ 3 秒滑窗分段定稿并上屏，分段提交后流式文本仍保留为胶囊提示，若新段预览已到达则在旧段提交后立即恢复。再次短按同一热键结束录音并切换为「识别中…」，最后一段定稿后提交上屏并隐藏浮层；未满 1 秒松开不启动录音，无有效语音或失败时显示提示并自动隐藏。若模型仍在加载，胶囊显示「语音引擎加载中，请稍候…」，本次录音音频会被缓冲并在模型就绪后自动继续聆听/识别，不再直接提示模型不可用。浮层由 TSF 实现 DLL 通过 `ITfContextView::GetTextExt` 跟随当前输入光标并始终使用与宿主相同的 Window Band，失焦、取消或切换设置时立即取消录音并清理组合。
- 现有右 Ctrl、F2/F3 及普通 Alt / AltGr / 菜单操作不受影响；语音管道安全描述符同时允许当前用户与 AppContainer（`S-1-15-2-1`）。详细架构见 [../docs/windows-voice-architecture.md](../docs/windows-voice-architecture.md)。

### 托盘图标与鼠标右键

- 安装后在当前用户通知区域显示 Conime 托盘图标（`conime_tray.exe`）；登录时通过 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 的 `ConimeTray` 值自动启动。
- 鼠标右键（或左键）点击托盘图标直接打开“Conime 设置”；若设置窗口已经打开，则将其带到前台而不会重复启动。
- 在候选窗或符号面板上鼠标右键同样直接打开“Conime 设置”。
- 托盘程序不加载字典，也不参与注音键盘输入路径；它同时托管本地离线语音守护进程与全局语音热键钩子，通过命名管道与 TSF 实现 DLL 通信。

### 虚拟键盘（可选）

- 在“Conime 设置”勾选“展示虚拟键盘”并保存后（`HKCU\Software\Conime\IME\ShowVirtualKeyboard=1`，同时写入设置快照，默认关闭），候选窗显示时会在其正上方紧贴并排显示同宽的完整 QWERTY 虚拟键盘，并始终保持在上方（不会改放到候选窗下方）；靠近屏幕顶部时候选窗会为其预留上方空间并整体下移。两块窗口的接缝边均为直角（其余外角保持圆角），中间没有间隙；组合文本与页码标题绘制在虚拟键盘顶部。
- 虚拟键盘按 4 行排列（数字行、QWERTY、ASDF、ZXCV），每个注音/声调键同时标注拉丁键名与注音符号，未映射键（`=`）灰显。
- 每次输入法实际处理且键盘上有对应键帽的按键（注音、声调、标点以及组字时的 `-`/`=` 翻页键等）都会按固定色表依次高亮对应虚拟键，并循环推进颜色：赤 → 橙 → 黄 → 绿 → 青 → 蓝 → 紫 → 赤……；键帽高亮以关键帧颜色交叉过渡并带轻微缩放回弹，相邻的已高亮键会按按下顺序用同色箭头以关键帧生长动画依次连接，形成可视的按键轨迹。
- 高亮状态与色表顺序在组字期间持续累积；`Backspace` 删除一次按键输入时同步移除该键的高亮及与其相连的箭头（若同一按键仍有更早的输入则保留该键高亮），移除的键帽高亮以关键帧淡出回普通键色。**有字上屏（空格/回车、`Shift+数字` 选字、鼠标点击候选或符号、自动上屏新声母等）或候选窗隐藏（取消组合 `Esc`、失焦、符号面板关闭、无候选等）后，所有按键高亮与连接箭头清除（可见时高亮淡出），色表重新从赤色开始**；输入法停用或重新激活后同样从赤色重新开始。
- 候选窗隐藏（无候选或符号面板关闭）时虚拟键盘随之隐藏；该项设置与其他设置一样即时广播生效。

### 设置界面（`conime_settings.exe`）

安装后可从开始菜单、托盘图标右键或候选窗右键打开 **Conime 设置**，或直接运行 `C:\Program Files\Conime\conime_settings.exe`。原生 Win32 界面，无额外运行时：

- **中文简繁模式**：简体 / 繁体（默认）/ 繁简 / 简繁四选一，带候选字形预览。
- **候选字体**：下拉选择系统已安装字体（默认 `Microsoft JhengHei UI`，自动排除 `@` 竖排字体），实时预览。
- **候选字大小**：14–30 逻辑像素（96 DPI 基准，默认 21），滑块实时预览，候选窗格子与字体同步缩放。
- **候选角标颜色**：点击“选择颜色…”打开系统调色板设置 8×8 候选格经纬角标的颜色（默认 `#E53935`），右侧色块实时预览。
- **展示虚拟键盘**：复选框，开启后在候选窗上方显示虚拟键盘并按色表高亮按键（默认关闭）。
- **符号宽度**：全角符号（默认）/ 半角符号二选一，控制 `Shift` 标点与长按符号输入中的标点/符号宽度。
- **本地离线语音输入**：复选框控制是否启用（默认关闭），下拉框选择语音输入快捷键（右 Alt 默认 / 右 Ctrl / F2 / F3），长按 1 秒开始免手持录音、再按一次结束，保存后立即通知托盘与输入法生效。
- **版本号**：窗口右下角显示当前版本（如 `版本 v1.2.5`）。
- **选字动效**：右侧分组可启用/关闭动效，设置列填充颜色与时长、行填充颜色与时长、选中蓝底颜色。
- **上屏抛射动效**：右侧分组可设置 SHIFT 选字后上屏延迟（默认 350 ms）、放大时长与比例、抛物线最低/最高高度、抛射基础时长、打字速度影响比例。
- 点击“保存”写入 `HKCU\Software\Conime\IME`（`ScriptMode`、`CandidateFontSize`、`CandidateFontFamily`、`CandidateBadgeColor`、`ShowVirtualKeyboard`、`FullWidthSymbols`、`VoiceEnabled`、`VoiceHotkeyVk` 以及上列动效参数），并原子镜像到 `%APPDATA%\Conime\config\settings.ini`（受限宿主优先读取该快照），同时广播通知正在运行的输入法刷新，设置立即生效。
- 支持高 DPI 系统缩放；可用 `Tab` 在控件间切换，`Enter` 保存，`Esc` 关闭。

## 构建

环境：Windows 10/11 x64、Rust 稳定版（`cargo`，已安装 `x86_64-pc-windows-msvc` target）、Visual Studio Build Tools（MSVC 链接器与 Windows SDK）。`rust/.cargo/config.toml` 为 Windows 目标启用静态 CRT（`+crt-static`），产物不依赖 VC Redistributable。

### 构建环境自动检查与安装

根目录 `build.cmd` 弹出图形界面选择构建目标（`1` Windows + Android、`2` Windows、`3` Android；也可直接 `build.cmd 2` 等跳过选择）。构建前会按所选范围逐项检测环境，列出缺失项；随后每项弹出确认框说明用途、将执行的操作与预计耗时，确认后自动下载/安装并显示进度窗口（状态、耗时与日志，窗口支持最大化/调整大小）。安装完成后再次复检，失败会给出错误与手动安装方法。构建或安装失败时进度/日志窗口不会自动关闭，会保留完整输出与错误位置，待用户查看后手动关闭才结束流程。构建成功时结果窗口同样保持打开，并启用「打开目标文件夹」按钮（打开 NSIS 安装包 / APK 产物所在目录；同时构建 Windows 与 Android 时会分别打开对应目录），点击「关闭」后退出。Java / Rust 等已有满足要求的版本时直接跳过安装（例如已安装 JDK 21 时不再安装 JDK 17）。`build.cmd 2 -CheckOnly` 可只输出检测结果而不安装或构建。

Windows 构建所需项：

| 缺失项 | 检测内容 | 自动安装方式 | 预计耗时 | 权限 |
| --- | --- | --- | --- | --- |
| Rust | `cargo` / `rustc` / `rustup` | 从 `https://win.rustup.rs/x86_64` 下载官方 `rustup-init.exe`，按当前用户静默安装 stable 工具链（minimal profile） | 约 1–3 分钟 | 普通用户 |
| Rust target | `rustup target list --installed` | 运行 `rustup target add x86_64-pc-windows-msvc` | 约 10–60 秒 | 普通用户 |
| MSVC | Build Tools 的 MSVC C++ 生成工具（`vswhere` / `link.exe`） | 下载并安装 Visual Studio Build Tools（`VCTools` 工作负载及推荐组件），安装包较大 | 约 5–20 分钟 | 管理员 |
| NSIS | 支持 `Target amd64-unicode` 的 `makensis.exe` 及 `Stubs\*-amd64-unicode`（`CONIME_NSIS_DIR`、`NSIS_MAKENSIS`、`windows\build\tools\nsis` 或 PATH / 已安装目录） | 下载 negrutiu-NSIS 3.13 amd64 构建（`nsis-3.13.7507.353-negrutiu-amd64.exe`）并校验 SHA256，静默安装到 `windows\build\tools\nsis` | 约 10–40 秒 | 普通用户 |

Android 构建所需项（另含上面的 Rust）：

| 缺失项 | 检测内容 | 自动安装方式 | 预计耗时 | 权限 |
| --- | --- | --- | --- | --- |
| Rust target | `aarch64-linux-android` | 运行 `rustup target add aarch64-linux-android` | 约 10–60 秒 | 普通用户 |
| JDK | JDK 17 或更高版本（`java` 与 `javac`） | 下载 Adoptium Temurin JDK 17 MSI 并静默安装 | 约 1–3 分钟 | 管理员 |
| Command-line Tools | SDK 的 `cmdline-tools\latest\bin\sdkmanager.bat` | 下载 Android SDK Command-line Tools 并解压到 SDK 目录的 `cmdline-tools\latest` | 约 1–2 分钟 | 普通用户 |
| 许可协议 | `licenses\android-sdk-license` 非空 | 运行 `sdkmanager --licenses` 并自动输入 `y` 接受 Android SDK 许可协议 | 约 5–15 秒 | 普通用户 |
| SDK 组件 | `platforms;android-36`、`build-tools` 36+、`platform-tools`、`ndk;27.1.12297006` | 使用 `sdkmanager` 安装缺失的 `platforms;android-36`、`build-tools;36.0.0`、`platform-tools`、`ndk;27.1.12297006` | 约 2–10 分钟（取决于下载速度） | 普通用户 |

Android SDK 目录取自 `local.properties` 的 `sdk.dir`，其次 `ANDROID_HOME` / `ANDROID_SDK_ROOT`，最后为 `%LOCALAPPDATA%\Android\Sdk`。MSVC / JDK 安装会触发 Windows 用户账户控制（UAC），需在弹窗中选择“是”；JDK 或 MSVC 刚安装后若当前终端尚未识别，脚本会在本次会话内补充 `PATH` / `JAVA_HOME`，新开终端重启后同样可用。

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File windows\build.ps1 -Test
```

- 构建类型默认 `Release`（可用 `-Config Debug` / `RelWithDebInfo` / `MinSizeRel`）。
- 增量产物位于 `windows\build\bin\`：
  - `conime_tsf.dll`：x64 TSF 稳定加载壳（COM/TSF 注册与转发）
  - `conime_tsf_impl.dll`：可热重载的 TSF/输入法实现 DLL（安装时改名为版本化文件名）
  - `conime_settings.exe`：原生 Win32 设置界面
  - `conime_tray.exe`：通知区域托盘图标程序
  - `conime_core.bin`：mmap 字典数据（从 `app/src/main/assets/conime_core.bin` 复制）
  - `symbols.txt`：477 个符号（从 Android `KeyLayouts.kt` 提取）
  - `sherpa\` 与 `sherpa-onnx-c-api.dll` / `onnxruntime.dll` 等运行库：Windows x64 离线语音模型与推理运行时（随 NSIS 安装包一并安装）
  - `engine_tests.exe`、`com_smoke.exe`：自动化测试
- `-Clean` 可删除 `windows\build` 后重新构建（会同时清掉本地 NSIS 缓存，下次打包时自动重新下载）。
- `-Package` 在构建/测试后调用 `windows\package_nsis.ps1` 生成安装包（缺少支持 amd64-unicode 的 NSIS 时自动下载安装）。
- `-Test` 会在构建后依次运行 `engine_tests.exe` 与 `com_smoke.exe`；也可单独运行：

```powershell
windows\build\bin\engine_tests.exe windows\build\bin
windows\build\bin\com_smoke.exe windows\build\bin\conime_tsf.dll
```

## NSIS 安装包

无需预装 NSIS：`windows\package_nsis.ps1` 会自动查找支持原生 64 位 `Target amd64-unicode` 的 `makensis.exe`（带 `Stubs\*-amd64-unicode`）；缺少时自动下载 negrutiu-NSIS 3.13 amd64 构建、校验 SHA256 后静默安装到 `windows\build\tools\nsis`（`build/` 已被忽略）。也可用环境变量 `CONIME_NSIS_DIR` 或 `NSIS_MAKENSIS` 指向已有安装，或安装官方 NSIS 3.11+ / negrutiu 构建。

```powershell
# 构建 Release（可加 -Test 先跑测试）并生成安装包
powershell -NoProfile -ExecutionPolicy Bypass -File windows\package_nsis.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File windows\package_nsis.ps1 -Test

# 跳过构建，直接打包现有 windows\build\bin 产物
powershell -NoProfile -ExecutionPolicy Bypass -File windows\package_nsis.ps1 -NoBuild

# 指定版本 / 输出目录；下载 NSIS 时走代理
powershell -NoProfile -ExecutionPolicy Bypass -File windows\package_nsis.ps1 -NoBuild -Version 1.3.0 -OutputDir windows\build\dist
powershell -NoProfile -ExecutionPolicy Bypass -File windows\package_nsis.ps1 -Proxy http://127.0.0.1:7897
```

- 产物：`windows\build\dist\Conime-<version>-x64-setup.exe`（原生 x64 安装/卸载程序）。未指定 `-Version` 时使用最近一个 `vX.Y.Z` git tag 的版本号（尚无标签时回退为 `1.2.5`）。
- NSIS 下载文件会校验 SHA256；下载失败时可用 `-Proxy` 指定本地 HTTP 代理。
- 安装（需要管理员权限，会触发 UAC；也可直接双击安装包）：

```powershell
windows\build\dist\Conime-1.2.5-x64-setup.exe
# 静默安装（默认保留已有用户配置与学习数据）
windows\build\dist\Conime-1.2.5-x64-setup.exe /S
# 静默安装到自定义目录（/D= 必须是最后一个参数，路径不要带引号）
windows\build\dist\Conime-1.2.5-x64-setup.exe /S /D=C:\Program Files\Conime
# 静默卸载：运行安装目录下的 uninstall.exe，默认保留用户数据
"C:\Program Files\Conime\uninstall.exe" /S
# 静默卸载并清除 %APPDATA%\Conime 与 HKCU\Software\Conime
"C:\Program Files\Conime\uninstall.exe" /S /PURGEDATA
```

安装包行为：

1. 将 `conime_tsf.dll`、版本化实现 DLL（`conime_tsf_impl_<hash>.dll`）、`conime_core.bin`、`symbols.txt`、`conime_settings.exe`、`conime_tray.exe`、`sherpa-onnx` 运行库 DLL 及 `sherpa\` 离线语音模型安装到 `C:\Program Files\Conime`（64 位 per-machine），写入 `HKLM\Software\Conime\IME\ImplementationDll` 指向当前实现，并注册到“应用和功能”。
2. 安装/覆盖安装前终止正在运行的 `conime_tray.exe` 并清理旧版本化 `conime_tsf_impl_*.dll`；被宿主占用的 `conime_tsf.dll` / 实现 DLL / 运行库会先在 NTFS 上改名为 `*.old-*` 让位，仅在原子改名实际失败时使用 NSIS `/REBOOTOK` 安排下次重启替换，**不会强制重启**；不会在正常安装时残留指向不存在 `.new` 文件的待重启操作。安装后以提权方式调用 64 位 `regsvr32 /s` 注册机器级 COM 与简体中文 TSF 配置，再以当前登录用户身份调用 `regsvr32 /n /i:user /s` 加入用户输入法列表。
3. 为安装目录（`$INSTDIR`）与当前用户 `%APPDATA%\Conime\config` 授予 AppContainer（`ALL APPLICATION PACKAGES` / `ALL RESTRICTED APPLICATION PACKAGES`）只读执行权限，使 Windows 11 开始菜单/搜索等沙盒宿主重启后仍可加载 TSF DLL、读取字典镜像与 `settings.ini`；安装脚本在访问 `$APPDATA` 前切回当前用户上下文，不会误写 `C:\ProgramData\Conime`。
4. 在“所有用户”开始菜单创建“Conime 设置”快捷方式，写入 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\ConimeTray` 自启动项；不在提权安装过程中直接启动托盘，下次登录或打开“Conime 设置”时自动拉起。
5. 用户配置保留：交互安装的“清除已有用户配置与学习数据”选项默认不勾选；静默安装 `/S` 也始终保留 `%APPDATA%\Conime` 与 `HKCU\Software\Conime`。卸载时交互模式询问是否清除（默认“否”），静默卸载 `/S` 默认保留，仅显式附加 `/PURGEDATA` 才清除；清理操作同样使用当前用户的 `%APPDATA%\Conime`，不会误删或遗漏到 `C:\ProgramData\Conime`。
6. 安全模式（Safe Mode）说明：安装/卸载不依赖 Windows Installer，可在安全模式下以 `/S` 静默执行；安全模式下 TSF 输入法不会被系统加载，回到正常模式并重新登录后生效。安装包只在存在被占用文件需要延迟替换时由系统在下次重启后完成清理，不主动重启电脑。

> 从旧的 `install.ps1` 安装迁移到 NSIS 时，建议先运行 `windows\uninstall.ps1` 卸载脚本版，再安装 NSIS 安装包，避免开始菜单出现两个快捷方式。

## 安装、启用与卸载

需要管理员权限（TSF 语言配置写入 `HKLM`）。推荐使用上面的 NSIS 安装包；也可以使用 PowerShell 脚本：

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File windows\install.ps1
```

脚本会：

1. 若没有 Release 产物则先执行构建（`-NoBuild` 可禁止自动构建）。
2. 停止正在运行的旧托盘程序，复制 `conime_tsf.dll`、`conime_settings.exe`、`conime_tray.exe`、`conime_core.bin`、`symbols.txt` 到 `C:\Program Files\Conime`（可用 `-InstallDir` 修改），并把 `conime_tsf_impl.dll` 安装为 `conime_tsf_impl_<hash>.dll`，更新 `HKLM\Software\Conime\IME\ImplementationDll` 指针。旧实现副本只会在未被占用时清理；若旧版 DLL/设置程序正被进程占用，脚本会先在 NTFS 上将其改名为 `*.old-*` 再写入新版。安装结束后广播 `ConimeSettingsChangedMessage` 让已加载新壳的进程尝试热重载（从旧单体 DLL 升级时，已启动进程仍需重启一次）。
3. 调用 64 位 `regsvr32 /s` 执行 DLL 机器级自注册，再调用 `regsvr32 /n /i:user /s` 完成当前用户配置注册：
   - COM 类 `{529D6494-4925-46AA-A966-EA9BD225A763}`，Apartment 线程模型；
   - TSF 类别 `GUID_TFCAT_TIP_KEYBOARD`、`GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT`、`GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT`、`GUID_TFCAT_TIPCAP_INPUTMODECOMPARTMENT`；`conime_tsf.dll` 内嵌 `注` 输入法品牌图标资源（16/20/24/32/40/48 像素），实现 DLL 内嵌中文 `中` / 英文 `A` 状态图标，用于 Windows 系统托盘输入指示器，仅保留一个输入法时也能显示并随中英文模式切换图标；
   - 只注册一个简体中文语言配置：中文（简体，中国）`0x0804`（配置 GUID `{64C62EC6-9A2B-4FC9-8EEE-D3CE78AEFFC8}`，显示名“Conime 注音输入法”）；简繁输出改由“Conime 设置”的四种模式控制，不再额外注册繁体台湾 `0x0404` 配置，系统语言列表中只会出现一个 Conime 键盘布局；
   - 从旧版升级时自动反注册并清理旧的繁体配置 `0x0404`（GUID `{371E2706-9033-47EA-BF6D-7A520C2951F3}`）、对应的 `HKLM` TSF 配置以及当前用户语言列表中的残留项；
   - 通过 `input.dll!InstallLayoutOrTip` 把简体配置加入当前用户的输入法列表并启用（`RegisterProfile` 使用 `bEnabledByDefault=FALSE`），同时保留已有的其他输入法。卸载时先使用 `InstallLayoutOrTip(..., 0x1)` 从当前用户列表移除，再反注册机器级配置。
4. 在当前用户开始菜单程序目录创建“Conime 设置.lnk”快捷方式。
5. 写入 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 的 `ConimeTray` 值，并启动 `conime_tray.exe`（非管理员运行时由普通权限父进程在提权安装结束后启动，避免托盘进程继承管理员权限）。

启用步骤：

1. 安装脚本执行后，当前用户语言列表中应只出现一个 **Conime 注音输入法**（简体中文）键盘布局（旧版注册的繁体台湾配置会被自动移除）。如语言列表未刷新，可在 **设置 > 时间和语言 > 语言和区域** 中确认/添加对应语言与键盘。
2. 用任务栏语言栏或按 `Win+Space` 切换到 Conime。
3. 切换到 Conime 后即可在记事本、浏览器、Office 等 TSF 应用中使用；若某应用在安装前已启动，重启该应用以加载新版 DLL。

卸载：

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File windows\uninstall.ps1
# 同时删除 %APPDATA%\Conime 与 HKCU\Software\Conime：
powershell -NoProfile -ExecutionPolicy Bypass -File windows\uninstall.ps1 -PurgeData
```

卸载会停止托盘程序、删除 `ConimeTray` 启动项、反注册 COM/TSF 配置、删除开始菜单快捷方式、版本化实现 DLL 与 `ImplementationDll` 指针，并移除安装目录中由脚本复制的文件；默认保留用户学习数据、配置快照与设置。

## 架构与文件

```
rust/
  Cargo.toml                  Rust workspace（Android 与 Windows 共用）
  .cargo/config.toml          Windows x86_64-pc-windows-msvc 静态 CRT 配置
  conime-core/                字典核心：mmap 解析、候选匹配、简繁过滤/转换、英文联想、学习调频（Android/Windows 共用）
  conime-jni/                 Android JNI 动态库（libconime_core.so）
  conime-com/                 COM/TSF 原始 vtable、接口与 HRESULT/IID 辅助
  conime-config/              设置读写（HKCU\Software\Conime\IME + 原子镜像 %APPDATA%\Conime\config\settings.ini 快照、
                              AppContainer 只读 ACL、ScriptMode/CandidateFontSize/CandidateFontFamily/CandidateBadgeColor/
                              ShowVirtualKeyboard/FullWidthSymbols/VoiceEnabled/VoiceHotkeyVk 及选字/上屏动效参数）、
                              规范化、变更广播、打开设置与托盘助手
  conime-engine/              可移植注音输入状态机：缓冲、声调替换、自动上屏、
                              8×8 分页、Tab/方向键导航、鼠标点击直上屏、符号面板、标点、长按符号选择、学习、简繁模式
  conime-ui/                  原生 Win32/GDI Band 感知窗口底座（window_band.rs：动态 GetWindowBand/CreateWindowInBand、
                              CreateWindowExW 回退、BandAwareWindow 跨 Band 自动销毁重建）
                              候选/符号窗口（8×8、双缓冲、DPI 感知、可调字体、左键点字上屏、右键打开设置、
                              行列填充/放大/抛物线抛射动效及透明分层提交动画浮窗）、虚拟键盘窗口
                              （完整 QWERTY + 注音标注、紧贴候选窗上方同宽无缝拼接、按键赤橙黄绿青蓝紫循环高亮、依次连线箭头与上屏重置）
                              以及语音状态胶囊 VoiceCapsuleWindow（正在聆听/流式预览/识别中/提示，跟随输入光标，重建保留状态）
  conime-tsf-impl/            可热重载实现 DLL：IConimeImpl、ITfCompositionSink、ITfEditSession、
                              引擎/候选窗/虚拟键盘衔接、语音管道收发、焦点同步与兜底热键、ITfComposition 流式预览、
                              光标追踪胶囊、GUID_LBI_INPUTMODE 语言栏项与中/英文状态图标、模式 compartment 同步，
                              DllMain 与 ConimeImplAbiVersion/Create/CanUnloadNow 导出
  conime-tsf/                 稳定壳 DLL：ShellTextService、TSF/COM 接收端、TSF sink 注册、IConimeImpl 转发、
                              设置广播监听窗口、热重载/延迟切换与退休 DLL 回收、DllRegisterServer/DllUnregisterServer/DllInstall
  conime-settings/            原生 Win32 设置界面（简繁模式、候选字体下拉、候选字大小滑块与预览、角标高亮色选择、
                              虚拟键盘开关、全角/半角符号、选字与上屏动效参数、离线语音开关与快捷键、版本号显示，单实例）
  conime-tray/                无界面后台守护：通知区域托盘图标（右键/左键打开设置，处理 TaskbarCreated）、
                              全局 WH_KEYBOARD_LL 语音热键钩子、离线语音守护进程宿主（命名管道服务端）；
                              不创建/绘制语音胶囊或任何输入法浮层窗口
  conime-voice/               离线语音引擎：cpal 采集、16kHz 重采样、前后 300ms 环形缓冲、Silero VAD、
                              Zipformer 流式预览、SenseVoice 定稿与文本后处理、启动预加载/静音预热/常驻（禁用时释放）
  conime-voice-protocol/      命名管道纯数据/状态帧协议：Command/Event 编解码、VoiceUiFrame 状态投影（无坐标/显示指令）、
                              服务端/客户端、AppContainer 允许的安全描述符
  conime-win-tests/           自动化测试二进制：engine_tests（引擎/设置/UI Band 生命周期与热重载清理）与 com_smoke（COM/ABI 冒烟）
windows/
  assets/symbols.txt          全部符号（477 行，UTF-8）
  installer.nsi               原生 64 位 NSIS 安装/卸载脚本（Target amd64-unicode，保留用户配置）
  installer/
    License.rtf               安装界面许可协议
  build.ps1                   Cargo 构建 x64 Release 产物并复制到 windows\build\bin（-Package 可接续 NSIS 打包）
  package_nsis.ps1            自动定位/安装支持 amd64-unicode 的 NSIS 并生成 x64 安装包
  install.ps1 / uninstall.ps1 提权安装/卸载
  set-script-mode.ps1         设置四简繁模式（与设置界面兼容，仍可使用）
```

实现要点：

- 字典通过 `CreateFileMappingW` / `MapViewOfFile` 只读映射 `conime_core.bin`，不复制到堆；`conime-engine` 的候选查询直接驱动 mmap 的 `conime-core`（映射在 `MappedCore` 释放核心后再解除，避免悬垂）。
- 候选查询流式化：后台工作线程持有独立的只读字典映射，按音节分批返回部分排序快照；UI 线程先用组合文本标题显示空候选框架，再通过自定义窗口消息逐批填充候选。提交、翻页、方向键、角标与符号操作需要完整结果时会同步补全排序；新按键会使旧查询批次失效。rank 表延迟到首次候选计算时初始化，符号表首次打开符号面板时再加载。
- 冷启动优化：激活阶段不再同步拉起托盘进程、创建默认关闭的虚拟键盘或等待字体预热；托盘启动与 GDI 字体缓存预热移到后台线程（停用时 join 后再卸载实现 DLL），虚拟键盘首次需要时才创建，候选窗按窗口实际 DPI 直接创建字体避免 96 DPI 与真实 DPI 两次重建。
- 静态链接 MSVC 运行时（`+crt-static`），DLL 仅依赖系统 `ole32/advapi32/user32/gdi32/shell32/kernel32` 等系统 DLL，不需要 VC Redistributable。
- 壳与实现 DLL 之间的私有版本化 ABI（`IConimeImpl`、`ConimeImplAbiVersion`/`ConimeImplCreate`/`ConimeImplCanUnloadNow`，ABI 版本 1）与 C++ 版本保持兼容；COM/TSF 接口通过 `windows-sys` + 手写原始 vtable 实现。
- `conime_tsf.dll` 壳保持 TSF 注册与 COM 身份不变；实现 DLL 以版本化文件名加载，因此升级时不会覆盖已加载文件。壳通过隐藏顶层窗口接收设置广播并检查 `HKLM\Software\Conime\IME\ImplementationDll`；切换前先创建并激活新实现，失败则保留旧实现并在 5 秒内不重复尝试同一失败文件。候选窗、提交动画浮层、虚拟键盘与语音胶囊的窗口类名均带模块路径哈希后缀，`Deactivate`/`destroy` 会销毁窗口并注销类，避免新旧实现 DLL 在同一进程内同时注册同名窗口类冲突。
- 浮层统一使用 `BandAwareWindow`：通过 `ITfContextView::GetWnd()` → `GetFocus()` → `GetForegroundWindow()` 解析宿主 Band，高 Band 调用 `CreateWindowInBand`，不可用/失败/桌面 Band 回退 `CreateWindowExW`；宿主 Band 变化时销毁旧 HWND 并在目标 Band 重建，所有浮层保持同一 Band 对齐且不抢焦点。
- 设置采用双写：`HKCU\Software\Conime\IME` 兼容旧版，`%APPDATA%\Conime\config\settings.ini` 为受限宿主可读快照（快照优先读取）；快照经临时文件 + `sync_all` + `MoveFileExW(REPLACE_EXISTING | WRITE_THROUGH)` 原子替换，ACL 仅追加 AppContainer SID 只读权限。
- 组合文本使用原生 TSF composition（`ITfContextComposition::StartComposition` + `ITfInsertAtSelection` 的 `TF_IAS_QUERYONLY` 定位），按键后通过同步 `ITfEditSession` 替换组合文本或结束组合并上屏；宿主拒绝同步会话时退回异步会话。
- 语音输入采用进程隔离：`conime_tray.exe` 为无界面后台音频/ASR 守护进程，负责托盘图标、全局低级热键钩子、麦克风采集/缓冲、Silero VAD 与 sherpa-onnx 推理，仅通过命名管道交换焦点、流式预览与定稿等纯数据/状态帧；TSF 实现 DLL 在宿主进程内通过 `BandAwareWindow` 创建语音胶囊，管道事件经 `PostMessageW` 投递到 UI 线程后再在只读/读写 `ITfEditSession` 中更新组合与光标锚点，失焦立即取消并隐藏胶囊。
- 候选窗为 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED` 弹出窗口，不抢焦点；使用缓存的 32 位 DIB 内存 DC 双缓冲、字体、画刷与画笔，仅在状态变化或动画帧时重绘，并通过 `UpdateLayeredWindow(ULW_ALPHA)` 原子提交位置、尺寸、像素与透明度，定位到组合文本/光标矩形附近；显示与隐藏通过整窗透明度关键帧缓动，淡出期间忽略鼠标操作。
- 通过 `GetDpiForWindow` 与 `WM_DPICHANGED` 适配高 DPI，窗口尺寸和字体随 DPI 缩放。
- 候选窗不抢占宿主焦点；鼠标右键可打开设置（`WM_NCHITTEST` 返回 `HTCLIENT`，左键不会穿透到下方窗口）。
- 学习记录按读音统计候选使用次数，写入 `zhuyin_learned.txt`（`key<TAB>chars<TAB>counts`），加载时按原有计数/顺序调用 `conime-core` 的 `set_learned` 将常用字排到候选前面。

## 验证状态

已在本机（Windows 10/11 内核 10.0.26300，非管理员会话）完成：

- **未发布（离线语音零延迟优化 + Windows 中英文模式切换 + 输入指示器图标与模式同步）**：`windows\build.ps1 -Test` 通过：Rust x64 Release 构建无错误（`conime-tsf` 与 `conime-tsf-impl` 构建脚本分别调用 Windows SDK `rc.exe` 将 `conime.ico` 与中/英文状态图标编译为资源并链接进对应 DLL），`conime-voice` 12 项单元 + 5 项集成测试（含启动预加载常驻/禁用释放与首次会话复用预加载模型）、全部工作区测试、`engine_tests` 与 `com_smoke`（检查 `conime_tsf.dll` 品牌图标及实现 DLL 中/英文状态图标资源可加载且互异）全部通过；`engine_tests` 新增单击 Shift 状态机（独立切换/组合不切换）与英文模式 26 字母大小写直输、数字/标点/快捷键透传、长按禁用及切回注音用例；Android `gradlew :app:compileDebugKotlin --offline` 与 `:app:assembleRelease --offline` 通过。
- **v1.2.5**：`build.cmd 2` / `windows\package_nsis.ps1 -Test` 构建与全部 Rust 单元/集成测试、`engine_tests`、`com_smoke` 通过，生成 `Conime-1.2.5-x64-setup.exe`；Windows 11 记事本实测右 Alt 开始录音、胶囊切换「正在聆听…」→「识别中…」、流式组合预览、定稿提交、失焦取消与胶囊跟随输入光标正常；F2 / 右 Ctrl / 普通 Alt 与 AltGr 未受影响；设置页显示 `版本 v1.2.5`。
- **NSIS 安装包验证（v1.2.5）**：`build.cmd 2 -CheckOnly` 正确检测到 `windows\build\tools\nsis`（negrutiu-NSIS 3.13.7507.353，`Target amd64-unicode`）；`build.cmd 2` 完成 Release 构建、全部测试与 NSIS 打包，生成 PE32+ AMD64（`0x8664`）安装包 `Conime-1.2.5-x64-setup.exe`。管理员静默安装 `setup.exe /S`（默认目录与 `/D=` 自定义目录）后文件哈希与构建产物一致，`HKLM\Software\Conime\IME\ImplementationDll` 指向 `conime_tsf_impl_d4319b2a4f7c.dll`，`HKCU\...\Run\ConimeTray`、所有用户开始菜单“Conime 设置.lnk”、卸载信息、`%APPDATA%\Conime\config` 的 AppContainer 只读 ACL 与 `Get-WinUserLanguageList` 中唯一 `0804` Conime 键盘布局均正常；覆盖安装会终止运行中的 `conime_tray.exe` 并替换文件且无 `.old-*`/`.new` 残留；占住 `conime_tsf.dll` 时重复安装仍返回 0、不强制重启，并通过 `PendingFileRenameOperations` 安排在下次重启替换。`uninstall.exe /S` 后安装目录、快捷方式、Run 项、卸载项、IMPLEMENTATION 指针与机器级 TSF 注册均清理，用户输入法列表恢复原状，`%APPDATA%\Conime\zhuyin_learned.txt`、`config\settings.ini` 与 `HKCU\Software\Conime\IME` 保持原哈希不变。
- **NSIS 安装器健壮性修复（v1.2.5，T22/T23）**：`windows/installer.nsi` 现在先写卸载器/ARP/快捷方式/Run 项再做 TSF 注册，并检查机器级与用户级 `regsvr32` 两次退出码，注册失败时中止但保留可卸载状态；安装前检测提权账户与交互桌面用户是否一致，避免 UAC 输入其他管理员凭据时把用户级注册与托盘 Run 写到错误 HKCU；`InstallPayload` 仅在直接改名失败时才删除旧目标并回退 `/REBOOTOK`，安装开始时清理陈旧的 `.old-*` / `.new`；新增非破坏性的 `EnsureChineseFirstInSortOrder`，把 `00000804`（中文简体）提到 `HKCU\Software\Microsoft\CTF\SortOrder\Language` 首位并保留其余语言项。修复后静默覆盖安装退出码 0、`HKLM\Software\Conime\IME\ImplementationDll` 指向 `conime_tsf_impl_660501985364.dll`、`SortOrder\Language` 为 `00000804` + `00000409`；记事本 `1`+Space / `1U4`+Space 正常上屏 `不` / `比`，WinForms 无重复字符；`uninstall.exe /S` 后用户配置保留、排序键由系统恢复为原状，再次安装退出码 0。
- **v1.2.4**：`windows\build.ps1 -Test`：Cargo/Rust x64 Release 构建通过，无编译警告；`engine_tests` 与 `com_smoke` 全部通过，产物不依赖 `VCRUNTIME140.dll` / `MSVCP*.dll`。
- 历史 MSI 验证（v1.2.4，已由 NSIS 安装包取代，相关 MSI 打包脚本与 WiX 源文件已移除）：当时生成过 `Conime-1.2.4-x64.msi`，完成过静默安装、覆盖升级与卸载验证；后续版本统一使用 NSIS 安装包，详见上方 NSIS 验证记录。
- `engine_tests`：组字、声调替换、自动上屏、无效续接、8×8 分页、Tab/方向键、Shift 标点、Shift 单选第一列后松开提交第 1 行、长按符号循环/提交/组字时追加、符号面板 8 页/477 项、`-`/ㄦ 规则、简繁四模式、学习文件往返全部通过；并补充“务”简繁用例（简体模式 `ㄨˋ` 候选含“务”并可上屏；繁体模式不含“务”；繁简模式显示“務”上屏“务”）以及候选字大小边界/模式/字体名归一化检查；同时验证符号宽度默认全角与半角切换下 `Shift` 标点和长按符号列表/提交的转换。
- `com_smoke`：壳 DLL 导出、`DllGetClassObject`、各 TSF 接口 `QueryInterface`、引用计数与 `DllCanUnloadNow` 通过；并加载实现 DLL 校验 `ConimeImplAbiVersion == 1`、`ConimeImplCreate`、`IConimeImpl` 的 `IUnknown`/`IsComposing`、引用计数与 `ConimeImplCanUnloadNow`。
- DLL 导出表确认包含 `DllGetClassObject`、`DllCanUnloadNow`、`DllRegisterServer`、`DllUnregisterServer`、`DllInstall`。
- 设置界面自动化验证：启动 `conime_settings.exe`，切换简繁单选项、拖动滑块、点击保存后，预览标签更新且 `HKCU\Software\Conime\IME` 的 `ScriptMode` / `CandidateFontSize` / `CandidateFontFamily` 正确写入；重新打开时能读取已保存值。
- 虚拟键盘验证：在设置界面勾选“展示虚拟键盘”并保存后，`HKCU\Software\Conime\IME\ShowVirtualKeyboard=1` 正确写入；在新启动的 TSF 宿主（RichEdit）窗口中输入 `1`、`U`、`4`、`1`、`6`，候选窗上方实测显示同宽虚拟键盘（当前候选字号 30 时实测候选窗 556×540、虚拟键盘 556×205，左边缘对齐、上下紧贴无间隙且接缝边为直角；靠近屏幕顶部时候选窗自动下移为其预留空间，键盘始终位于候选窗上方、间距为 0px），各键依次以赤、橙、黄、绿、青、蓝、紫高亮对应键帽并循环回到赤色，组字时 `=` 翻页键同样高亮；按 `Space`、数字选字或鼠标点击候选上屏后候选窗与虚拟键盘同时隐藏，高亮全部清空，下一次按键从赤色重新开始；`Backspace` 会移除对应按键的高亮与连接箭头，取消组合、失焦或候选窗隐藏时同样清空全部高亮与箭头。

- 单一简体布局验证：运行新版 `windows\install.ps1 -NoBuild` 后 `Get-WinUserLanguageList` 中 `zh-Hant-TW` 不再带 Conime 配置，只有 `zh-Hans-CN` 保留一个简体 Conime 配置；`HKLM/HKCU\Software\Microsoft\CTF\TIP\{529D6494-...}` 仅剩 `0x0804`，`HKCU\Control Panel\International\User Profile` 下旧的 `0404:...` 值已被清理。

- 热重载验证：在独立 RichEdit TSF 宿主进程中确认启动即加载壳 `conime_tsf.dll` 与版本化实现 `conime_tsf_impl_<hash>.dll`，输入 `1`/`U`/`4` 显示候选窗与虚拟键盘；空闲时切换 `ImplementationDll` 并发送 `ConimeSettingsChangedMessage` 广播，同一 PID 内模块从旧实现切换到新实现且旧实现被卸载；组字中切换并广播时旧实现保持加载、候选窗与组合文本保持，`Space` 上屏后（按键释放时）切换到新实现且上屏内容无丢失；仅改指针不广播时下一次按键前切换；取消组合（`Esc`）后同样延迟切换；最后恢复正式实现文件指针并验证输入正常。

**已在 Windows 记事本（新版 Notepad / RichEdit）完成真实端到端验证**：

- 通过提权的 `windows\install.ps1` 安装到 `C:\Program Files\Conime`（含 `conime_settings.exe` 与开始菜单快捷方式）；`Win+Space` 切换到 Conime 后，新启动的记事本加载 `C:\Program Files\Conime\conime_tsf.dll`。
- 输入 `1` `u` `4` 显示组合文本 `ㄅㄧˋ` 与 8×8 候选窗（`1/5` 页），`Space` 上屏首选字并隐藏候选窗。
- `Tab` 开始选字、方向键移动、`Space` 上屏所选候选；`-` 空闲输入 ㄦ、组字中 `=`/`-` 翻页；`Esc` 取消并清空组合文本。
- `Shift+,` / `Shift+.` / `Shift+/` 默认直接输出全角 `，` `。` `？`（设置切换为半角符号后输出 `,` `.` `?`）；`Shift+Tab` 打开 8×8 符号面板（`1/8` 页，477 项），`Tab` + `Space` 上屏所选符号。
- 简体模式（`sc`）下输入 `j` `4`（ㄨˋ），`Tab` `Tab` `Space` 上屏第二个候选“务”；候选窗隐藏。繁体模式候选为“物、務、誤……”，不含“务”。
- 设置 `CandidateFontSize=27` 时候选窗实测 `508×520`（96 DPI）；在设置界面改为 `21` 并保存后，下一次组合实测 `412×424`，设置立即被输入法读取。

仍建议在其他宿主中补充验证：

1. 浏览器输入框（Chrome / Edge）与 Office：composition 文本替换、上屏无残留注音、无重复字符。
2. 不同 DPI 缩放（100% / 150% / 200%）下候选窗的位置、尺寸，以及多显示器 / 任务栏遮挡时的定位。
3. 切换窗口、最小化、Win+Space 切换输入法时的组合清理与候选窗隐藏（尤其组合未上屏时切换窗口）。
