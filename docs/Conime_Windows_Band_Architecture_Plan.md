# Conime Windows 版 UI 架构整改与 `CreateWindowInBand` 实施方案

> **目标概述**：将 Conime Windows 版（Rust TSF 实现）的全部浮层 UI（候选窗、虚拟键盘、提交动画浮层、语音胶囊）统一收敛至注入宿主进程的 TSF 实现 DLL（`conime-tsf-impl`）内部创建，并通过动态探测宿主前景窗口的 Window Band 调用 `CreateWindowInBand`（不可用或普通桌面窗口时安全回退至 `CreateWindowExW`），从根本上解决跨进程权限断层与系统高优先级界面（开始菜单、系统搜索框、UWP 应用、锁屏等）遮挡输入法窗口的问题。
>
> **实施状态（已完成，未发布）**：`rust/conime-ui/src/window_band.rs`、`BandAwareWindow`、候选窗/提交动画浮层/虚拟键盘/`VoiceCapsuleWindow` 接入、`conime-tray` 无语音 UI 守护进程、`conime-voice-protocol::VoiceUiFrame` 状态投影、窗口类模块哈希后缀与 `Deactivate` 清理、`engine_tests` 10 轮创建/销毁及回退/协议测试均已落地并通过 `windows\build.ps1 -Test`。此外，为避免 Windows 11 开始菜单等 AppContainer TSF 宿主无法读取 `HKCU` 而回退默认繁体，配置在保留注册表兼容写入的同时原子镜像到 `%APPDATA%\Conime\config\settings.ini` 并授予 AppContainer 只读权限，读取时快照优先。详见 `CHANGELOG.md`、`TASKS.md` 与 `windows/README.md`。

---

## 一、 现状问题分析

1. **跨进程权限断层（最核心隐患）**
   * 候选窗、虚拟键盘和提交动画运行在注入宿主进程的 `conime_tsf_impl_<hash>.dll` 中，而语音胶囊（Voice Capsule）却由独立后台进程 `conime_tray.exe` 创建。
   * Windows 内核对 `CreateWindowInBand` 执行严格的进程安全校验：普通桌面进程（无 `UIAccess=true` 受信任数字签名及 `Program Files` 安装要求）尝试在 `ZBID_IMMERSIVE_INAPP`、`ZBID_SYSTEM_TOOLS` 等高优先级 Band 建窗时，内核会直接拒绝并返回 `ERROR_ACCESS_DENIED`。
   * 结果：在系统搜索框或全屏 UWP 应用中进行语音输入时，注入宿主进程的 TSF DLL 能够成功进入高 Band，而独立的 `conime_tray.exe` 只能回退到普通桌面层（`ZBID_DESKTOP`），导致语音胶囊被宿主界面遮挡。

2. **Window Band 不可动态修改，全局复用 HWND 会卡死在旧层级**
   * Win32 窗口一旦创建，其所属的 `ZBID` 便终身固定，无法通过 `SetWindowPos` 变更。
   * 若输入法为了性能将浮层窗口作为单例隐藏复用，当用户从普通桌面窗口（记事本，`ZBID_DESKTOP`）切换到系统搜索框（高 Band）时，若没有“检测 Band 变化 -> 销毁旧 HWND -> 在新 Band 重建”的机制，浮层将继续停留在桌面层并被遮挡。

3. **热重载（Hot Reload）与进程内 UI 生命周期冲突**
   * Conime 采用 `conime_tsf.dll` 加载版本化 `conime_tsf_impl_<hash>.dll` 的热重载机制。在宿主进程内创建的 In-Band 窗口与注册的窗口类（Window Class）若未在 DLL 卸载前彻底销毁与注销，极易在热重载切换瞬间引发宿主进程崩溃（Access Violation）。

---

## 二、 推荐架构设计与职责边界重构

采用 **“UI 渲染全量进程内化 + 线程/宿主 Band 生命周期绑定”** 架构，无需购买昂贵的 `UIAccess` 代码签名证书，完全保留绿色解压测试能力。

| 维度 | 现状架构 (存在隐患) | 整改后架构 (推荐方案) |
| :--- | :--- | :--- |
| **候选窗 / 虚拟键盘 / 提交动画** | 在 `conime-tsf-impl` 内创建，但存在跨 Band 复用旧 HWND 或未对齐宿主 Band 的风险 | 统一收敛至 `conime-ui` 的 `BandAwareWindow`，严格对齐当前 TSF 宿主窗口 Band，不一致即销毁重建 |
| **语音胶囊 (Voice Capsule)** | 由独立进程 `conime_tray.exe` 创建并直接跟随光标，高权限 Band 下易触发 `ERROR_ACCESS_DENIED` | **UI 剥离**：`conime_tray` 降级为纯无界面后台音频/ASR 守护进程；UI 渲染迁入 `conime-ui`，由 `conime-tsf-impl` 在宿主进程内同 Band 绘制 |
| **命名管道 (`conime-voice-protocol`)** | 传递识别文本 + 窗口定位/显示控制 | 精简为**纯数据与状态帧协议**（录音状态枚举、音量分贝值、流式中间文本、定稿文本、错误码），不再包含任何窗口坐标或显示指令 |
| **坐标定位与失焦取消** | `conime_tray` 需跨进程查询光标/焦点状态 | `conime-tsf-impl` 直接通过 `ITfContextView::GetTextExt` 获取精确光标矩形，并在 `OnKillFocus` 时同步销毁/隐藏胶囊 |

---

## 三、 分模块详细技术整改说明

### 1. `rust/conime-ui`：打造统一的 Band 感知建窗底座

在 `conime-ui` 中新增 `window_band.rs` 模块，替换所有分散的 `CreateWindowExW` 调用：

* **动态加载未公开 API**：
  * 使用 `std::sync::OnceLock` 缓存 `user32.dll` 中的 `GetWindowBand` 与 `CreateWindowInBand` 函数指针，避免每次建窗重复调用 `GetProcAddress`。
  * 预设常用常量：`ZBID_DEFAULT = 0`、`ZBID_DESKTOP = 1`、`ZBID_UIACCESS = 2`、`ZBID_IMMERSIVE_INAPP = 8`、`ZBID_IMMERSIVE_SYSTEM = 9`、`ZBID_SYSTEM_TOOLS = 16`。
* **封装 `BandAwareWindow` 生命周期管理器**：
  * **状态记录**：保存当前已创建的 `hwnd: HWND`、`current_band: u32` 以及绑定的唯一 `class_name`。
  * **按需重建策略 (`ensure_created_for_host`)**：
    1. 接收当前宿主编辑框的 `host_hwnd`（优先取 TSF 焦点上下文的 `HWND`，兜底取 `GetForegroundWindow()`）。
    2. 调用 `GetWindowBand(host_hwnd)` 得到 `target_band`（失败或为 `0` 时归一化为 `ZBID_DESKTOP = 1`）。
    3. 检查现有窗口：若 `self.hwnd` 有效且 `self.current_band == target_band`，直接复用并更新位置；若 `self.current_band != target_band`，先调用 `DestroyWindow(self.hwnd)`，再在 `target_band` 中重建。
    4. **建窗与安全回退**：当 `target_band > ZBID_DESKTOP` 时调用 `CreateWindowInBand`；若返回空句柄（兼容特殊沙盒限制或旧版系统）或 `target_band == ZBID_DESKTOP`，无缝回退至 `CreateWindowExW`。
    5. **统一窗口样式**：浮层建窗统一附加 `WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`，防止抢占宿主焦点或在任务栏产生多余图标。
* **统一四类浮层接入**：
  * **候选窗**与**虚拟键盘**：共享同一套 `target_band` 检查；虚拟键盘作为独立同 Band 窗口紧贴候选窗下方定位，确保 Z-Order 严丝合缝。
  * **提交动画浮层**：优先合并进候选窗的离屏渲染层；若需独立浮层（如候选窗隐藏后的飞字残影），同样通过 `BandAwareWindow` 继承宿主 Band 创建，动画结束即销毁。
  * **语音胶囊**：从 `conime-tray` 迁入 `conime-ui` 作为独立组件 `VoiceCapsuleWindow`，内部持有 `BandAwareWindow`。

#### 参考核心实现（Rust）

```rust
use std::ffi::c_void;
use std::sync::OnceLock;
use windows::core::{s, w, PCWSTR};
use windows::Win32::Foundation::{BOOL, HINSTANCE, HWND};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetForegroundWindow, IsWindow, HMENU, WINDOW_EX_STYLE,
    WINDOW_STYLE,
};

pub const ZBID_DEFAULT: u32 = 0;
pub const ZBID_DESKTOP: u32 = 1;

type FnGetWindowBand = unsafe extern "system" fn(hwnd: HWND, pdw_band: *mut u32) -> BOOL;
type FnCreateWindowInBand = unsafe extern "system" fn(
    dw_ex_style: u32,
    lp_class_name: PCWSTR,
    lp_window_name: PCWSTR,
    dw_style: u32,
    x: i32,
    y: i32,
    n_width: i32,
    n_height: i32,
    hwnd_parent: HWND,
    h_menu: HMENU,
    h_instance: HINSTANCE,
    lp_param: *const c_void,
    dw_band: u32,
) -> HWND;

struct BandApi {
    get_window_band: Option<FnGetWindowBand>,
    create_window_in_band: Option<FnCreateWindowInBand>,
}

fn band_api() -> &'static BandApi {
    static API: OnceLock<BandApi> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let Ok(user32) = GetModuleHandleW(w!("user32.dll")) else {
            return BandApi {
                get_window_band: None,
                create_window_in_band: None,
            };
        };
        let get_window_band = GetProcAddress(user32, s!("GetWindowBand"))
            .map(|p| std::mem::transmute::<_, FnGetWindowBand>(p));
        let create_window_in_band = GetProcAddress(user32, s!("CreateWindowInBand"))
            .map(|p| std::mem::transmute::<_, FnCreateWindowInBand>(p));
        BandApi {
            get_window_band,
            create_window_in_band,
        }
    })
}

pub unsafe fn query_window_band(target_hwnd: HWND) -> u32 {
    if target_hwnd.0.is_null() {
        return ZBID_DESKTOP;
    }
    if let Some(get_band) = band_api().get_window_band {
        let mut band = ZBID_DESKTOP;
        if get_band(target_hwnd, &mut band).as_bool() && band != ZBID_DEFAULT {
            return band;
        }
    }
    ZBID_DESKTOP
}

pub unsafe fn create_window_matching_host_band(
    ex_style: WINDOW_EX_STYLE,
    class_name: PCWSTR,
    window_name: PCWSTR,
    style: WINDOW_STYLE,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    parent: HWND,
    menu: HMENU,
    instance: HINSTANCE,
    param: *const c_void,
    host_hwnd: Option<HWND>,
) -> windows::core::Result<(HWND, u32)> {
    let target = host_hwnd.unwrap_or_else(|| GetForegroundWindow());
    let target_band = query_window_band(target);

    if target_band > ZBID_DESKTOP {
        if let Some(create_in_band) = band_api().create_window_in_band {
            let hwnd = create_in_band(
                ex_style.0,
                class_name,
                window_name,
                style.0,
                x,
                y,
                width,
                height,
                parent,
                menu,
                instance,
                param,
                target_band,
            );
            if !hwnd.0.is_null() {
                return Ok((hwnd, target_band));
            }
        }
    }

    let hwnd = CreateWindowExW(
        ex_style,
        class_name,
        window_name,
        style,
        x,
        y,
        width,
        height,
        Some(parent),
        Some(menu),
        Some(instance),
        Some(param),
    )?;
    Ok((hwnd, ZBID_DESKTOP))
}
```

---

### 2. `rust/conime-voice-protocol` & `rust/conime-tray`：语音守护进程“无头化”改造

* **裁剪 `conime-tray`**：
  * 移除 `conime-tray` 中所有与语音胶囊相关的 Win32 窗口创建、GDI/Direct2D 绘图、光标位置轮询及失焦检测代码。
  * 仅保留系统托盘图标（`Shell_NotifyIconW`）、全局低级键盘钩子（`WH_KEYBOARD_LL`）与 `sherpa-onnx` 录音/VAD/ASR 推理管线。
  * 当检测到快捷键（如右 Alt / 右 Ctrl / F2 / F3）触发时，向当前活跃的 TSF 实例推送状态协议帧。
* **升级 `conime-voice-protocol` 消息定义**：

```rust
pub enum VoiceUiFrame {
    /// 开始录音或录音中：显示胶囊并刷新实时音量波形
    Listening { rms_level: f32 },
    /// 流式识别中间结果：更新 TSF composing 文本与胶囊预览文字
    StreamingPreview { text: String },
    /// 停顿或松开键后进入二遍精修：显示“识别中…”状态
    Recognizing,
    /// 定稿完成：提交最终文本至宿主并隐藏/销毁胶囊
    Finalized { text: String },
    /// 取消或异常（如误触短按、纯底噪无有效语音）：显示简短提示或立即隐藏胶囊
    Cancelled { reason: Option<String> },
}
```

---

### 3. `rust/conime-tsf-impl`：宿主上下文绑定与热重载安全防护

* **精准获取宿主 `HWND`**：
  * 在 `ITfThreadMgrEventSink::OnSetFocus` 或处理按键/管道消息时，通过当前活跃 `ITfContext` 的 `GetActiveView()` -> `ITfContextView::GetWnd()` 获取宿主编辑框窗口句柄（若返回空句柄，再依次通过 `GetFocus()`、`GetForegroundWindow()` 兜底），将其传入 `conime-ui` 的 `ensure_created_for_host(host_hwnd)`。
* **管道事件驱动本地 UI**：
  * 在 TSF 线程消息循环（或关联的隐藏消息窗口 `WM_APP_VOICE_FRAME`）中接收来自 `conime-tray` 的 `VoiceUiFrame`，在宿主 UI 线程安全地调用 `VoiceCapsuleWindow` 刷新画面，并通过 `ITfContextView::GetTextExt` 获取精确光标坐标定位胶囊，严禁在后台管道读取线程直接操作 HWND。
* **热重载（Hot Reload）安全清理**：
  * `conime_tsf_impl_<hash>.dll` 注册的所有窗口类必须在类名中拼接构建 `<hash>` 后缀（如 `ConimeCand_<hash>`、`ConimeVkbd_<hash>`、`ConimeVoice_<hash>`），防止新旧版本 DLL 在同一宿主进程短暂共存时发生窗口类名冲突。
  * 在 `ITfTextInputProcessor::Deactivate` 及 DLL 卸载清理路径中，显式调用 `DestroyWindow` 销毁当前线程持有的所有 `BandAwareWindow` 实例，并执行 `UnregisterClassW` 注销窗口类，彻底杜绝热重载后宿主进程崩溃。

---

## 四、 分阶段实施路线图

| 阶段 | 目标任务 | 涉及 Crate | 验收标准 |
| :--- | :--- | :--- | :--- |
| **Phase 1** | **实现 `BandAwareWindow` 底座** | `conime-ui` | 封装动态 `GetWindowBand` / `CreateWindowInBand` 与 `CreateWindowExW` 回退逻辑；支持 Band 变更自动销毁重建。 |
| **Phase 2** | **迁移候选窗、虚拟键盘与提交动画** | `conime-ui`, `conime-tsf-impl` | 在记事本（`ZBID_DESKTOP`）与 Windows 开始菜单/系统搜索框（高 Band）间反复切换输入，浮层均不被遮挡且无焦点抢占。 |
| **Phase 3** | **语音胶囊迁移与协议精简** | `conime-voice-protocol`, `conime-tray`, `conime-ui`, `conime-tsf-impl` | 移除 `conime-tray` 窗口逻辑；在系统搜索框及 UWP 应用中按住右 Alt 说话，语音胶囊正常浮现于光标旁并随失焦自动关闭。 |
| **Phase 4** | **热重载清理与测试加固** | `conime-tsf-impl`, `conime-win-tests` | 连续触发 10 次实现 DLL 热重载无崩溃；补充 `BandAwareWindow` 回退路径及状态切换的单元/烟雾测试。 |
