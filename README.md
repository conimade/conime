# Conime 注音输入法

一款轻量的 Android 注音（Bopomofo）输入法：注音中文 + 英文 26 键 + 长按空格本地离线语音，候选栏位于键盘上方，外观参照 Gboard。

<p align="center">
  <img src="docs/screenshots/zhuyin.png" width="245" alt="注音键盘输入计算">
  <img src="docs/screenshots/candidates.png" width="245" alt="全部候选分页">
  <img src="docs/screenshots/voice-listening.png" width="245" alt="长按空格语音输入">
</p>
<p align="center"><sub>注音输入 · 全部候选分页 · 本地离线语音</sub></p>

- 包名：`com.conime.ime`
- 当前版本：`1.2.5`（`versionCode 16`）
- 最低系统：Android 8.0（API 26），目标 API 36
- 仅打包 `arm64-v8a`；除内嵌的 sherpa-onnx 本地语音识别外，不依赖第三方输入法或云服务

## Windows 版（TSF）

`windows/` 目录提供原生 Rust TSF 输入法 DLL，复用同一 Rust 字典核心（`rust/conime-core`）与 `conime_core.bin`，候选窗为 8×8 网格（每格右上角显示可配置颜色的经纬角标，横向经线 1–8、竖向纬线 1–8，支持 `Shift+数字` 按经纬角标选字，如 `Shift+16`；`Tab` / 方向键选择、`Space` 上屏、`-` / `=` 翻页、`Shift+Tab` 符号面板），并附带原生 Win32 设置界面（简繁四模式、候选字体选择、候选字大小 14–30 px、角标高亮色调节与可选紧贴候选窗同宽无缝拼接的虚拟键盘，按键循环高亮、`Backspace` 移除对应高亮与连线、候选窗隐藏或上屏后清空重置）和通知区域托盘图标（右键或候选窗右键打开设置），候选窗支持鼠标左键点字直接上屏；常用候选按使用次数自动排到前面。`conime_tsf.dll` 为稳定加载壳，输入逻辑位于版本化实现 DLL（`conime_tsf_impl_<hash>.dll`），更新实现并广播设置后可被已启动的宿主热重载；首次从旧单体 DLL 升级仍需重启旧宿主。TSF 注册只保留一个简体中文 Conime 语言配置（简繁输出在设置中切换，旧版繁体 0404 配置会自动清理）。运行 `windows\package_nsis.ps1` 可生成 `Conime-<version>-x64-setup.exe`（原生 x64 NSIS 安装包，支持覆盖升级、静默安装 `setup.exe /S` 与静默卸载 `uninstall.exe /S`；卸载时仅显式附加 `/PURGEDATA` 才清除用户数据，默认保留用户设置与学习数据；被占用文件改名让位并延迟到下次重启替换，不强制重启，可在安全模式下静默安装/卸载）。v1.2.5 起内置本地离线语音输入：默认按住右 Alt（可在设置中改为右 Ctrl / F2 / F3）说话、松开结束，录音、VAD 与模型推理均在 `conime_tray.exe` 中运行，TSF 通过命名管道接收持续流式预览并写入 `ITfComposition`，按 VAD/3 秒滑窗分段提交定稿；录音/识别胶囊浮层跟随光标，失焦自动取消，设置页提供语音开关与快捷键选择并显示版本号 `v1.2.5`。Windows 版新增中英文输入模式：注音状态下单击 `Shift` 切到英文直输（26 个字母直接上屏、`Shift` 大写、`CapsLock` 生效），英文模式下再次单击 `Shift` 切回注音；`Shift+数字` 经纬选字与 `Shift+Tab` 等组合行为保持不变；英文模式下的语音输入与中文模式一致，均支持中英文混说；`conime_tsf.dll` 内嵌输入法图标并注册系统托盘支持分类，仅保留简体中文和 Conime 一个输入法时系统托盘仍显示当前输入语言图标；实现 DLL 额外内嵌中文/英文状态图标并注册 `GUID_TFCAT_TIPCAP_INPUTMODECOMPARTMENT`，通过 `GUID_LBI_INPUTMODE` 语言栏项与 `GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION` 随 `Shift` 单击同步切换系统托盘输入指示图标与中英文状态。构建、安装、NSIS 打包与按键说明见 [windows/README.md](windows/README.md)，语音架构见 [docs/windows-voice-architecture.md](docs/windows-voice-architecture.md)。Windows 版全部输入法浮层（候选窗、提交动画浮层、虚拟键盘、语音胶囊）均在注入宿主的实现 DLL 内通过 `BandAwareWindow` 按宿主窗口 Band 创建并支持跨 Band 自动重建，设置同时原子镜像到 `%APPDATA%\Conime\config\settings.ini`（并授予 AppContainer 只读权限），解决 Windows 11 开始菜单/搜索宿主无法读取 `HKCU` 而回退繁体候选的问题；`conime_tray.exe` 保持无语音 UI 的后台音频/ASR 守护进程。

## 功能

### 注音输入

<p align="center">
  <img src="docs/screenshots/zhuyin.png" width="300" alt="注音键盘与候选栏">
</p>

- 4 行 41 个注音符号 + 声调键，底行为 `?123`、`，`、表情、宽空格、`ㄦ`、退格、回车。
- 声调键直接标注「三聲 / 四聲 / 二聲 / 輕聲」；再按声调键会替换当前音节的尾调。
- 按声母、介音、韵母、声调的顺序组字，候选栏实时更新。
- 输入新声母时自动提交上一音节的首选字；空格提交首选；点候选直接上屏。
- 长按「，」输入「。」；长按退格连续删除。
- 空格键显示「注音 / zhuyin」，回车键为 Gboard 风格蓝色实心键，并会随输入框动作显示搜索 / 发送 / 完成图标。

### 候选栏与分页

<p align="center">
  <img src="docs/screenshots/candidates.png" width="300" alt="全部候选面板，共 321 个，第 1/7 页">
</p>

- 候选栏优先放入前 10 个高频候选，超出部分可横向滑动；右侧向下箭头展开「全部候选」面板。
- 输入已是一个完整音节时，候选只来自该音节（如 ㄐㄧ 只列 jī/jí/jǐ/jì，不会混入 ㄐㄧㄚ、ㄐㄧㄡ、ㄐㄧㄝ）；只有还没组成完整音节时才用更长音节补全。
- 面板按候选长度自适应 4 / 6 列，每页数量根据面板可见高度动态计算（可容纳行数 × 列数），一页正好铺满面板。
- 展开面板时键盘容器自动加高到屏幕的约 50%，收起后恢复原来的键盘高度。
- 标题显示「共 N 个 · x/y」，`‹ ›` 翻页；单音节几百个同音字都能翻到，不再截断。
- 选过的候选会被记住，下次输入同一读音时自动排到前面；可在设置页关闭「常用字自动提前」。

### 简繁汉字

- 字典覆盖 **44,390 个汉字**：GB2312 全部 6,763 字，GBK 20,892 / 20,902 字，Big5 13,058 / 13,061 字（差的 10 个是没有普通话音节的度量衡用字）。
- 设置页提供四种中文简繁模式，默认「繁体」，下次唤出键盘后生效：
  - **简体**：候选只显示简体字，上屏为简体。
  - **繁体**：候选只显示繁体字，不出现简体字，上屏为繁体。
  - **繁简**：候选全部显示繁体，上屏时转为简体。
  - **简繁**：候选全部显示简体，上屏时转为繁体。
- 简体 / 繁简共用简体候选集，繁体 / 简繁共用繁体候选集；简繁同形与中性字两种模式都保留，单音节不截断。
- 学习记录按显示候选保存，跨模式保留；上屏时才按模式转换输出文本，切换模式会清空候选缓存。
- 语音输入的上屏字形跟随模式的上屏脚本：简体、繁简使用 `zh-CN` 并按简体输出；繁体、简繁使用 `zh-TW` 并转为繁体。

### 英文键盘

<p align="center">
  <img src="docs/screenshots/english.png" width="300" alt="英文键盘与前缀联想">
</p>

- 标准 QWERTY 26 键，Shift 单击切换大小写、长按锁定大写；输入一个字母后 Shift 自动复位。
- 候选栏提供前缀联想（约 9,000 个常用词 + 本地学习词），点选候选后自动补空格。
- 大小写跟随已输入内容（如 `Hel` → `Help`）。
- 点候选栏左侧的「注音 / EN」胶囊即可在中英文键盘之间切换。

### 符号与表情

| 符号页 | 表情页 | 深色模式 |
| :---: | :---: | :---: |
| <img src="docs/screenshots/symbols.png" width="230" alt="中文符号页 2/4，带页码圆点"> | <img src="docs/screenshots/emoji.png" width="230" alt="表情页 1/8"> | <img src="docs/screenshots/dark-mode.png" width="230" alt="深色模式注音键盘"> |

- `?123` 符号页：顶部分类标签可切换「常用 / 中文 / 英文 / 数学 / 希腊 / 其他」，左右滑动或点箭头翻页。
- 空格键写着当前分类和页码（如「中文 · 2/4」），符号区下方圆点标出一共几页、停在第几页。
- 滑动时当前页跟着手指让开，下一页从侧边滑入并带上页码。
- 中文标点 4 页共 120 个，数学与科学符号 5 页共 150 个，另含完整 ASCII 标点、希腊字母、货币、箭头及常用特殊符号。
- 表情页按 8×4 网格分页，共 8 页，含表情、手势、常用符号。

### 语音输入

语音输入**默认关闭**。关闭时输入法不创建语音控制器、不加载 sherpa-onnx 模型，只保留注音与英文键盘；长按空格会提示「语音输入已关闭，可在设置中开启」。实测关闭时进程 PSS 约 117 MB，日志中没有模型加载记录。

在设置页打开「启用语音输入」后：

- 长按空格开始说话、松开即结束并提交最后一段；开始时会补入最近 300 ms 的预卷音频，结束时再补采 300 ms 尾音，过快轻点（低于 250 ms）视为误触丢弃，避免吞首字或截断句尾。
- 录音期间流式模型把临时结果作为 composing 文本实时上屏；采用「VAD 自然停顿（700 ms）优先 + 3 秒滑窗自动分段」策略：检测到停顿或连续说话进入 2.7–3.0 秒窗口时立即在能量谷底切段，用内嵌 SenseVoice 串行队列重新识别该段、自动补标点并直接定稿上屏，随后流式预览从新段落重新开始，长语音不再等待整段结束。
- 每段定稿前先由 Silero VAD 判断是否含有效人声，纯底噪不会触发误上屏；若没有有效语音则提示「没有听清，请再说一次」。VAD 只做门禁、不再裁剪片段首尾，3 秒强制切分保留切分点前 400 ms 音频作为下一段前缀重叠，并在提交时按上一段末尾去重合并，既避免边界丢字也避免重字；强制切分剥离句末终止标点（保留逗号），自然停顿则保留句末标点；SenseVoice 队列积压时自动降级为流式兜底文本，避免采集阻塞或内存上涨。
- 中文与英文键盘都接受中文、英文及中英混说结果（日文假名、韩文等不支持的文字会被丢弃），键盘语言只影响标点与简繁风格；语音结果按识别内容原样保留语气词和重复词（不再剔除“嗯、额、like like”等），仅规范化标点、混排空格与简繁转换。
- 中文上屏字形跟随设置的简繁模式：简体 / 繁简输出简体，繁体 / 简繁输出繁体；流式临时结果与每段定稿结果同步转换。
- 语音识别完全离线，模型内嵌在 `assets/sherpa/`（含 `silero_vad.onnx`）；首次启用或版本升级后模型释放到应用私有目录并改用绝对路径加载（ONNX Runtime mmap，失败时回退到 AssetManager），IME 服务创建时即后台预加载并执行 0.5 秒静音全链路推理预热；语音开启期间模型常驻（键盘收起不释放），仅关闭语音开关或服务销毁时取消会话、销毁控制器并释放模型。
- 录音时显示「正在聆听…」与实时音量；收到首个分段定稿后显示「正在聆听…（已上屏 N 字）」；识别中显示「识别中…」；无结果或失败时显示对应提示。

### 输入类型自适应

- 数字、电话、日期时间输入框自动切到符号页。
- 网址、邮箱、密码输入框自动切到英文键盘。
- 密码等隐私输入框禁用英文联想与词频学习。
- 支持深色模式与横屏（自动压缩行高）。

### 设置页

| 设置首页 | 语音开关与试用 |
| :---: | :---: |
| <img src="docs/screenshots/settings.png" width="300" alt="设置首页：启用输入法、切换输入法、麦克风权限、中文简繁模式"> | <img src="docs/screenshots/voice-settings.png" width="300" alt="语音识别开关默认关闭，试用键盘"> |

启用状态、切换输入法、麦克风权限、中文简繁模式四选一、键盘高度调节（70%–140%）、常用字自动提前、语音输入开关（默认关闭）、语音快捷键（右 Alt / 右 Ctrl / F2 / F3）、试用输入框与页面底部版本号 `v1.2.5`。

## 架构与性能（v1.2.5）

- 注音候选、英文联想、简繁过滤与转换都在 Rust native 核心（`rust/conime-core` + JNI 桥 `rust/conime-jni`）中完成；字典从 APK 内的 `conime_core.bin` 直接 mmap，冷启动不再解析文本或构建 Kotlin HashMap。
- Windows 版与 Android 共用 `rust/conime-core`，其余 TSF 稳定壳、可热重载实现 DLL、设置界面、托盘与测试位于同一 Rust workspace（`rust/conime-com` / `conime-config` / `conime-engine` / `conime-ui` / `conime-tsf-impl` / `conime-tsf` / `conime-settings` / `conime-tray` / `conime-voice` / `conime-voice-protocol` / `conime-win-tests`）；旧 C++ 源码已全部移除。
- v1.2.5 新增双端本地离线语音输入：Android 端加入 Silero VAD 与前后各 300 ms 环形缓冲；Windows 端由 `conime-tray` 运行全局低级键盘钩子与语音守护进程，通过命名管道与 TSF 通信，在宿主组合文本中流式预览并提交定稿，状态胶囊实时跟随输入光标。双端进一步采用「VAD 自然停顿（700 ms）+ 10 秒滑窗分段定稿」异步流水线：流式预览与串行 SenseVoice 定稿解耦，强制切分保留 150 ms Overlap 并去句末标点，Windows 通过 `SegmentCommit` 帧、Android 通过 `onSegmentCommit` 在中途分批正式上屏，胶囊/浮层显示累计已上屏字数。
- 系统字形检查结果保存在本机 `files/glyph_cache_v2.bin`，首次使用后由低优先级后台线程预热；之后按键到候选不再受 `Paint.hasGlyph` 影响，同时仍会隐藏设备字体缺少字形的候选。
- 键盘、候选条与展开候选面板都由单个自定义 View 直接 Canvas 绘制，移除了每键 `KeyView` 子 View 以及每次输入重建的候选 `TextView`。

在 OnePlus 7 Pro（GM1910，Android 12）debug 构建上的基准（`BenchmarkActivity`）：

| 项目 | v1.1.0 | v1.2.0 |
| --- | ---: | ---: |
| 引擎冷启动 | 339.0 ms | 34.2 ms |
| 简体候选 平均 / 最坏 | 37.1 / 114.0 ms | 1.2 / 3.6 ms（首次无字形缓存 13.6 / 61.1 ms） |
| 繁体候选 平均 / 最坏 | 5.2 / 14.0 ms | 1.1 / 4.5 ms |
| 繁简 / 简繁候选 平均 | 3.0 / 2.5 ms | 0.8 / 0.8 ms |
| `toOutput` 20,000 次 | 152.4 ms | 约 55 ms |
| 进程 PSS（语音关闭） | 108,976 KB | 约 54–59 MB（首次生成字形缓存约 84 MB） |
| 候选栏更新 200 次 | 856.3 ms | 1.2 ms |
| 键盘重排 + 绘制 200 次 | 254.3 ms | 160 ms |
| 展开候选面板 100 次 | 2,486.3 ms | 384 ms |

v1.2.1 将 Android native 核心与 Windows TSF 壳/实现 DLL、设置和托盘全部从 C++17 迁移到 Rust；v1.2.2 调整 Windows 长按输入模式的候选顺序，将注音/声调放到最后（例如长按 `,` 键依次为 `，`、`＜`、`ㄝ`）；v1.2.4 优化 Windows 冷启动（延迟虚拟键盘与字体预热、按真实 DPI 建字体、后台拉起托盘）并把候选查词改为后台流式分批填充，候选窗先显示首帧。Android 侧行为保持不变：Android 差分测试 74,372 项全部通过（0 差异）；OnePlus 7 Pro 实测冷启动约 51 ms，四种模式候选平均约 1.5 / 1.0 / 0.85 / 0.59 ms，`toOutput` 20,000 次约 56 ms，关闭语音时进程 PSS 约 48 MB，与 v1.2.0 持平或略优；Windows 侧 `windows\build.ps1 -Test` 的 `engine_tests` 与 `com_smoke` 全部通过，并生成 `Conime-1.2.2-x64.msi`。

v1.2.5 性能优化专项（T-PERF-01–08）完成二进制字典英文有序索引与前缀表、注音前缀二分/热路径零 HashMap 去重、首次无字形缓存按需过滤、学习记录防抖写盘、展开候选面板页级绘制缓存以及键盘布局 Slot/Drawable 缓存。OnePlus 7 Pro（GM1910，Android 12）上 `BenchmarkActivity` 实测：引擎冷启动约 69–70 ms；简体 / 繁体 / 繁简 / 简繁四模式候选平均 0.89–1.00 / 0.80–0.89 / 0.77–0.74 / 0.67–0.59 ms（最坏 2.1–4.3 ms）；`toOutput` 20,000 次 53–55 ms；关闭语音时 PSS 约 51 MB；候选栏更新 200 次 1.2 ms；键盘重排 + 绘制 200 次约 160 ms；展开候选面板 100 次约 420–426 ms。Android 差分测试 74,394 项全部通过（0 差异）；Windows `windows\build.ps1 -Test` 全部单元测试、`engine_tests` 与 `com_smoke` 通过。

调试构建内置差分测试与基准（不进入 release）：

```powershell
adb shell am start -n com.conime.ime/.SelfTestActivity   # adb logcat -s ConimeSelfTest:*
adb shell am start -n com.conime.ime/.BenchmarkActivity  # adb logcat -s ConimeBench:I
```

## 形式化验证与维护规范

核心纯逻辑与双端异步状态机采用 Verus + Quint 形式化验证；修改以下任一区域时必须先运行对应验证并通过，再提交代码。

| 区域 | 目录 / 文件 | 维护约束 |
| --- | --- | --- |
| Verus 证明模型 | `rust/conime-core/src/verified/`、`rust/conime-voice-protocol/src/verified/`、`rust/conime-config/src/verified/` | 改动 `verified/` 必须同步更新纯 Rust 生产镜像，并确认 Verus 全部通过；证明隔离在 `verus_keep_ghost` 特性内 |
| Quint 状态机模型 | `formal/android_voice_ime.qnt`、`formal/windows_tsf_voice.qnt`、`formal/windows_hot_reload.qnt` | 改动语音分段/输入状态机、TSF 分段提交、Tray 管道会话或 DLL 热重载时，必须同步更新模型与不变式并重新验证 |
| 属性测试 | `rust/conime-core/tests/proptest_fuzz.rs` | 10,000 个生成用例覆盖 CJK 扩展区汉字、>256 字符超长注音串与随机损坏字节流，必须零 Panic |
| 调试契约断言 | `VoiceText.debugContract`、`VoiceText.shouldLearn`、`NativeCore` 关闭拦截 | 仅 `BuildConfig.DEBUG` 生效，用于验证密码框零学习、语言门禁与销毁后 JNI 拦截，不得删除或弱化 |

统一验证命令：

```powershell
.\scripts\verify_formal.ps1 -Only verus    # 全部 rust/*/src/verified/*.rs Verus 证明
.\scripts\verify_formal.ps1 -Only quint    # 全部 formal/*.qnt Quint 模型检查
.\scripts\verify_formal.ps1 -Strict        # 工具缺失视为失败的完整检查
quint verify --max-steps=10 formal/android_voice_ime.qnt
quint verify --max-steps=10 formal/windows_tsf_voice.qnt
quint verify --max-steps=10 formal/windows_hot_reload.qnt
cargo test -p conime-core                   # 单元测试 + 10,000 例 proptest 属性测试
```

macOS / Linux 使用 `./scripts/verify_formal.sh`（参数 `--only verus|quint`、`--strict`）。目录职责与详细工具安装说明见 [formal/README.md](formal/README.md)。

## 安装与启用

```powershell
adb install -r app\build\outputs\apk\debug\app-debug.apk
adb shell am start -n com.conime.ime/.SettingsActivity
```

1. 在设置页点「打开系统设置」，在系统列表中打开 Conime 注音输入法的开关。
2. 回到设置页点「选择输入法」，选择「Conime 注音输入法」。
3. 需要语音时，先在设置页打开「启用语音输入」，再点「允许使用麦克风」（或按首次使用提示授权）。

部分系统（如 MIUI、HyperOS）需要在系统设置中额外允许输入法「显示在其他应用上层」或关闭电池优化，否则键盘可能无法弹出。

## 输入规则速查

| 操作 | 结果 |
| --- | --- |
| 输入声母/韵母 | 组字，候选栏实时更新 |
| 按声调键 | 替换当前音节尾调（无匹配时忽略） |
| 输入新声母 | 自动提交上一音节首选字并开始新音节 |
| 空格 | 有组字时提交首选；无组字时输入空格 |
| 长按空格 | 语音开启后按住说话、松开结束并上屏 |
| 长按「，」 | 输入「。」 |
| 长按 Shift | 锁定大写 |
| 长按退格 | 连续删除 |
| 点候选栏「注音 / EN」 | 切换中英文键盘 |

## 构建

推荐直接运行根目录的 `build.cmd`：图形界面提供「构建 Windows + Android」「构建 Windows」「构建 Android」三个选项。构建前会自动检查环境，缺失组件逐项弹窗确认并自动安装（含下载/安装进度，窗口可最大化；成功后提供「打开目标文件夹」按钮，失败时日志窗口保持打开以便查看）；环境检查与各平台安装项见 [windows/README.md](windows/README.md) 的「构建环境自动检查与安装」。也可用参数 `build.cmd 1` / `2` / `3` 跳过选择窗口，或 `build.cmd 3 -CheckOnly` 仅检查环境。

手动构建 Android 需要 JDK 17、Android SDK（compileSdk 36）、NDK 27.1.12297006、Rust 稳定版与 `aarch64-linux-android` target（`rustup target add aarch64-linux-android`）。Gradle 会自动调用 Cargo 编译 JNI 库；项目自带 Gradle Wrapper 8.14.3：

```powershell
.\gradlew.bat assembleDebug
```

产物：

```
app\build\outputs\apk\debug\app-debug.apk
```

APK 约 319 MB（约 304 MiB），仅包含 `arm64-v8a`：其中 sherpa-onnx 原生库约 26 MB，流式双语模型约 43 MB，SenseVoice int8 定稿模型约 228 MB。ONNX 模型以不压缩方式打包（首次启用或版本升级时再复制到应用私有目录用于文件 mmap，约 290 MB），因此 APK 明显大于旧版。

## 数据来源与再生成

候选数据在构建时离线生成，打包为 assets：

| 文件 | 内容 |
| --- | --- |
| `app/src/main/assets/zhuyin.txt` | 注音字典：1,664 个音节、44,390 个汉字（简繁共用，单音节不截断） |
| `app/src/main/assets/zhuyin_order.txt` | 全局字频顺序（现代汉语字频优先），用于合并多声调候选 |
| `app/src/main/assets/english_words.txt` | 9,000 个常用英文词，按词频排序 |
| `app/src/main/assets/script_chars.txt` | 简体 / 繁体候选字符集：简体 41,195 字、繁体 40,703 字（交集 37,508 字） |
| `app/src/main/assets/script_s2t.txt` | 简→繁输出映射 3,881 条，含 1,141 个扩展区汉字 |
| `app/src/main/assets/script_t2s.txt` | 繁→简输出映射 3,221 条，含 66 个扩展区汉字 |
| `app/src/main/assets/conime_core.bin` | native 核心使用的紧凑二进制字典（1,016,720 字节，15 个 section，v2 含有序注音前缀、英文索引与前缀区间表），打包时不压缩并直接 mmap |

字典由 `tools/build_zhuyin_dict.py` 生成，来源：

- [CC-CEDICT](https://www.mdbg.net/chinese/dictionary?page=cc-cedict)：提供词条中每个字的读音，CC BY-SA 4.0
- [pinyin-data](https://github.com/mozillazg/pinyin-data)：补全所有单字读音（含罕用字），MIT
- [现代汉语汉字频率表](https://github.com/argb/hanzi-data)：常用字排序的主要依据，MIT
- [rime-essay](https://github.com/rime/rime-essay)：字频表未覆盖的字用它的字符频次，遵循上游 LICENSE（LGPL-3.0）

```powershell
python tools\build_zhuyin_dict.py cedict_1_0_ts_utf-8_mdbg.txt.gz essay.txt pinyin.txt 现代汉语汉字频率表.csv
```

英文词表由 `tools/build_english_words.py` 生成，来源：
[google-10000-english](https://github.com/first20hours/google-10000-english)（基于 Google Trillion Word Corpus），截取前 9,000 个 2–24 字母的单词。

```powershell
python tools\build_english_words.py google-10000-english-usa.txt
```

简繁字符集与转换映射由 `tools/build_script_data.py` 生成，来源：

- [OpenCC](https://github.com/BYVoid/OpenCC)：`STCharacters.txt`（简→繁）与 `TSCharacters.txt`（繁→简），Apache-2.0
- [CC-CEDICT](https://www.mdbg.net/chinese/dictionary?page=cc-cedict)：同形词条作为双用字判定依据，CC BY-SA 4.0

脚本从 `tools/data/` 读取 `STCharacters.txt`、`TSCharacters.txt` 与 `cedict.txt.gz`（该目录不纳入版本控制，需自行下载放入），同时以 `app/src/main/assets/zhuyin_order.txt` 作为字集范围：

```powershell
python tools\build_script_data.py
```

二进制字典由仓库内的文本 assets 生成（不依赖外部数据），修改注音/字频/英文/简繁文本后重新运行：

```powershell
python tools\build_script_data.py  # 若改动了简繁映射
python tools\build_core_data.py    # 生成 app/src/main/assets/conime_core.bin
```

`conime_core.bin` 必须保持不压缩（`app/build.gradle` 中的 `noCompress += ['bin', 'onnx']`），否则无法通过 `AssetFileDescriptor` 直接 mmap，引擎会静默降级为空候选。`.onnx` 同样不压缩，并在首次启用或版本升级时由 `LocalSpeechRecognizer` 安全复制到 `filesDir/asr_models`，再以绝对路径加载触发 ONNX Runtime 文件 mmap（复制失败时回退到 AssetManager）。

## 语音模型

- 流式模型：[sherpa-onnx-streaming-zipformer-bilingual-zh-en-2023-02-20](https://github.com/k2-fsa/sherpa-onnx/releases/tag/asr-models)，int8，支持 `hotwords_file` 热词增强。
- 定稿模型：[sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2025-09-09](https://github.com/k2-fsa/sherpa-onnx/releases/tag/asr-models)，自动检测语言；中文键盘只接受 `zh` / `yue`，其他语言在上屏前丢弃。
- 运行时：[sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) v2.0.4，本地 AAR 静态链接；模型与代码遵循上游 Apache-2.0 等许可。

## 隐私说明

- 应用不申请 `INTERNET` 权限，不收集、不上传任何输入内容；英文学习词与注音调频仅保存在本机 `SharedPreferences`。
- 语音识别完全由内嵌的 sherpa-onnx 模型在本机完成，录音不会离开设备。
- 密码类输入框禁用联想与学习。
- 语音定稿只保留当前键盘语言的结果，其他语言会在上屏前被丢弃。

## 已知限制

- 目前是单字注音输入，尚无词组联想与整句转换。
- 候选按字频与本地调频排序，同频时简体优先、繁体其次；个别异体字（如「伱」「袮」）可能与常用字同时出现。
- 字典收录的生僻字若系统字体没有字形，候选里会自动隐藏，避免出现无法辨认的空心方框。
- 简繁转换按单字映射：一字多形时只取首选写法（如 后/後、面/麵、干/乾/幹、发/髮），不根据词义消歧。
- 候选显示集按字符收录而非词内判定；极少数异体字（如「苧」「薴」）按 OpenCC 与 CC-CEDICT 证据归类，转换取首选写法。
- 语音模型仅打包 `arm64-v8a`，APK 约 319 MB（约 304 MiB），且启用语音后应用私有目录还会保存约 290 MB 的模型副本用于 mmap；其他 ABI 的设备无法安装语音版本。
- 中英文语音都使用 SenseVoice 定稿；结果会按当前键盘语言过滤，不会把中文识别结果插入英文键盘。
- 表情页为固定内置列表，不可自定义。

## 目录结构

```
app/src/main/java/com/conime/ime/
  ConimeImeService.kt      IME 主逻辑（模式、组字、语音、输入类型适配）
  ScriptMode.kt            简繁四模式与偏好值映射
  SettingsActivity.kt      设置 / 引导页
  PermissionActivity.kt    透明权限页（IME 不能直接申请权限）
  input/ZhuyinEngine.kt    注音候选引擎（native 调用 + 字形过滤）
  input/EnglishEngine.kt   英文联想与学习
  input/NativeCore.kt      JNI 桥与 mmap 字典资产加载
  input/GlyphCache.kt      系统字形可用性缓存与后台预热
  keyboard/KeyLayouts.kt   全部键盘布局
  keyboard/KeyboardView.kt 单 View Canvas 键位绘制、触摸、长按与连发
  keyboard/CandidateStripView.kt 自绘候选条
  keyboard/CandidateGridView.kt  自绘分页候选网格
  keyboard/KeyboardHost.kt 候选栏 + 键盘容器 + 展开候选面板
  voice/LocalSpeechRecognizer.kt 流式识别 + SenseVoice 停顿定稿
  voice/VoiceInputController.kt  语音会话状态机
  voice/VoiceText.kt       中/英文语言门禁与字符过滤
  voice/VoiceS2T.kt        简→繁输出转换（语音与统一码位处理）
  voice/VoicePanel.kt      录音浮层
app/src/main/assets/script_chars.txt 简体 / 繁体候选字符集
app/src/main/assets/script_s2t.txt   简→繁输出映射
app/src/main/assets/script_t2s.txt   繁→简输出映射
app/src/main/assets/conime_core.bin  mmap 紧凑二进制字典（由 build_core_data.py 生成）
rust/conime-core/                    Rust 字典核心（mmap、候选匹配、简繁转换、学习；Android/Windows 共用）
rust/conime-jni/                     Android JNI 动态库（libconime_core.so）
rust/conime-com/ … conime-win-tests/  Windows TSF/COM 壳与实现 DLL、设置、托盘、引擎/UI 与测试
windows/                             Windows 构建脚本、NSIS 安装包与符号资源（源码在 rust/）
app/src/debug/java/                  debug-only 差分测试与基准（不进入 release）
app/src/main/assets/sherpa/          流式 zipformer int8 模型
app/src/main/assets/sherpa/sensevoice/ SenseVoice int8 定稿模型
docs/screenshots/                     README 截图
tools/                     字典与简繁数据生成脚本
```

## 更新日志

见 [CHANGELOG.md](CHANGELOG.md)。

## 许可

应用代码可自由修改使用；内置词典数据的使用需遵守上表列出的上游许可（CC BY-SA 4.0、LGPL-3.0 等）。
