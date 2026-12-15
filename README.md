# Conime 注音输入法

一款轻量的 Android 注音（Bopomofo）输入法：注音中文 + 英文 26 键 + 长按空格本地离线语音，候选栏位于键盘上方，外观参照 Gboard。

<p align="center">
  <img src="docs/screenshots/zhuyin.png" width="245" alt="注音键盘输入计算">
  <img src="docs/screenshots/candidates.png" width="245" alt="全部候选分页">
  <img src="docs/screenshots/voice-listening.png" width="245" alt="长按空格语音输入">
</p>
<p align="center"><sub>注音输入 · 全部候选分页 · 本地离线语音</sub></p>

- 包名：`com.conime.ime`
- 当前版本：`1.0.7`（`versionCode 7`）
- 最低系统：Android 8.0（API 26），目标 API 36
- 仅打包 `arm64-v8a`；除内嵌的 sherpa-onnx 本地语音识别外，不依赖第三方输入法或云服务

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
- 面板按 48 个一页，按候选长度自适应 4 / 6 列，面板内可上下滚动。
- 展开面板时键盘容器自动加高到屏幕的约 80%，收起后恢复原来的键盘高度，一屏能看到更多候选。
- 标题显示「共 N 个 · x/y」，`‹ ›` 翻页；单音节几百个同音字都能翻到，不再截断。
- 选过的候选会被记住，下次输入同一读音时自动排到前面；可在设置页关闭「常用字自动提前」。

### 简繁汉字

- 字典覆盖 **44,390 个汉字**：GB2312 全部 6,763 字，GBK 20,892 / 20,902 字，Big5 13,058 / 13,061 字（差的 10 个是没有普通话音节的度量衡用字）。
- 简繁共用一套字典，同频时简体排在繁体之前，繁体紧随其后；单音节不截断。
- 「繁体 / 简体」设置只影响语音输出，候选栏两种写法都会出现，方便混排和对照。
- 默认输出繁体，可在设置页切换到简体，下次唤出键盘后生效。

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

- 长按空格开始录音，松开结束。录音期间流式模型把临时结果作为 composing 文本实时上屏。
- 检测到约 1.2 秒停顿或松开时，用内嵌 SenseVoice 模型重新识别整段、自动补标点，并用定稿结果覆盖临时文本。
- 中文键盘只接受中文，英文键盘只接受英文；日文、韩文等不符合当前键盘语言的结果会被丢弃，不会上屏。
- 语音识别完全离线，模型内嵌在 `assets/sherpa/`；开启语音后键盘展开时异步预热，键盘收起 2 分钟后释放推理内存；关闭开关会立即取消会话、销毁控制器并释放模型。
- 录音时显示「正在聆听…」与实时音量；识别中显示「识别中…」；无结果时提示「没有听清，请再说一次」。

### 输入类型自适应

- 数字、电话、日期时间输入框自动切到符号页。
- 网址、邮箱、密码输入框自动切到英文键盘。
- 密码等隐私输入框禁用英文联想与词频学习。
- 支持深色模式与横屏（自动压缩行高）。

### 设置页

| 设置首页 | 语音开关与试用 |
| :---: | :---: |
| <img src="docs/screenshots/settings.png" width="300" alt="设置首页：启用输入法、切换输入法、麦克风权限、简繁切换"> | <img src="docs/screenshots/voice-settings.png" width="300" alt="语音识别开关默认关闭，试用键盘"> |

启用状态、切换输入法、麦克风权限、繁体/简体切换、键盘高度调节（70%–140%）、常用字自动提前、语音输入开关（默认关闭）、试用输入框。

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
| 长按空格 | 语音开启后说中文 / 英文，松开上屏 |
| 长按「，」 | 输入「。」 |
| 长按 Shift | 锁定大写 |
| 长按退格 | 连续删除 |
| 点候选栏「注音 / EN」 | 切换中英文键盘 |

## 构建

需要 JDK 17 与 Android SDK（compileSdk 36）。项目自带 Gradle Wrapper 8.14.3：

```powershell
.\gradlew.bat assembleDebug
```

产物：

```
app\build\outputs\apk\debug\app-debug.apk
```

APK 约 225 MB，仅包含 `arm64-v8a`：其中 sherpa-onnx 原生库约 26 MB，流式双语模型约 43 MB，SenseVoice int8 定稿模型约 228 MB（打包后压缩）。

## 数据来源与再生成

候选数据在构建时离线生成，打包为 assets：

| 文件 | 内容 |
| --- | --- |
| `app/src/main/assets/zhuyin.txt` | 注音字典：1,664 个音节、44,390 个汉字（简繁共用，单音节不截断） |
| `app/src/main/assets/zhuyin_order.txt` | 全局字频顺序（现代汉语字频优先），用于合并多声调候选 |
| `app/src/main/assets/english_words.txt` | 9,000 个常用英文词，按词频排序 |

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

## 语音模型

- 流式模型：[sherpa-onnx-streaming-zipformer-small-bilingual-zh-en-2023-02-16](https://github.com/k2-fsa/sherpa-onnx/releases/tag/asr-models)，int8。
- 定稿模型：[sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2024-07-17](https://github.com/k2-fsa/sherpa-onnx/releases/tag/asr-models)，自动检测语言；中文键盘只接受 `zh` / `yue`，其他语言在上屏前丢弃。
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
- 简繁共用一套字典（占用更小、不丢字）；「繁体 / 简体」设置只影响语音输出，候选栏两种写法都会出现。
- 语音模型仅打包 `arm64-v8a`，APK 约 225 MB；其他 ABI 的设备无法安装语音版本。
- 中英文语音都使用 SenseVoice 定稿；结果会按当前键盘语言过滤，不会把中文识别结果插入英文键盘。
- 表情页为固定内置列表，不可自定义。

## 目录结构

```
app/src/main/java/com/conime/ime/
  ConimeImeService.kt      IME 主逻辑（模式、组字、语音、输入类型适配）
  SettingsActivity.kt      设置 / 引导页
  PermissionActivity.kt    透明权限页（IME 不能直接申请权限）
  input/ZhuyinEngine.kt    注音候选引擎
  input/EnglishEngine.kt   英文联想与学习
  keyboard/KeyLayouts.kt   全部键盘布局
  keyboard/KeyboardView.kt 布局、触摸、长按与连发
  keyboard/KeyView.kt      按键绘制
  keyboard/KeyboardHost.kt 候选栏 + 键盘容器
  voice/LocalSpeechRecognizer.kt 流式识别 + SenseVoice 停顿定稿
  voice/VoiceInputController.kt  语音会话状态机
  voice/VoiceText.kt       中/英文语言门禁与字符过滤
  voice/VoiceS2T.kt        语音输出简→繁映射
  voice/VoicePanel.kt      录音浮层
app/src/main/assets/sherpa/          流式 zipformer int8 模型
app/src/main/assets/sherpa/sensevoice/ SenseVoice int8 定稿模型
docs/screenshots/                     README 截图
tools/                     字典生成脚本
```

## 更新日志

见 [CHANGELOG.md](CHANGELOG.md)。

## 许可

应用代码可自由修改使用；内置词典数据的使用需遵守上表列出的上游许可（CC BY-SA 4.0、LGPL-3.0 等）。
