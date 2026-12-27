#![cfg(windows)]
#![windows_subsystem = "windows"]
#![allow(non_snake_case)]

use std::ffi::c_void;
use std::mem::zeroed;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use conime_config as config;
use conime_config::{open_settings_app, to_wide, to_wide_nul};
use conime_voice::protocol::{ScriptMode, StartOptions};
use conime_voice::DaemonSender;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, COLORREF, ERROR_ALREADY_EXISTS, ERROR_CLASS_ALREADY_EXISTS,
    HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateCompatibleDC, CreateDIBSection, CreateFontW, CreateSolidBrush, DeleteDC,
    DeleteObject, DrawTextW, FillRect, GdiFlush, GetDC, ReleaseDC, SelectObject, SetBkMode,
    SetTextColor, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE,
    DT_VCENTER, FF_DONTCARE, FW_BOLD, OUT_DEFAULT_PRECIS, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, SetPriorityClass, SetProcessWorkingSetSize,
    BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS,
};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, VK_CONTROL, VK_LCONTROL, VK_MENU, VK_RMENU,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateIconIndirect, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DispatchMessageW, GetMessageW, LoadIconW, PostQuitMessage, RegisterClassExW,
    RegisterWindowMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx,
    HC_ACTION, HHOOK, HICON, ICONINFO, IDI_APPLICATION, KBDLLHOOKSTRUCT, LLKHF_EXTENDED,
    LLKHF_UP, MSG, WH_KEYBOARD_LL, WNDCLASSEXW, WM_APP, WM_CONTEXTMENU, WM_DESTROY,
    WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WM_SYSKEYDOWN,
    WM_SYSKEYUP, WS_OVERLAPPED,
};

const TRAY_WINDOW_CLASS: &str = "ConimeTrayWindowClass";
const TRAY_MUTEX_NAME: &str = "Local\\ConimeTraySingleton";
const TRAY_CALLBACK_MESSAGE: u32 = WM_APP + 1;
const TRAY_ICON_ID: u32 = 1;

static mut ICON: HICON = ptr::null_mut();
static ICON_OWNED: AtomicBool = AtomicBool::new(false);
static mut NID: NOTIFYICONDATAW = unsafe { zeroed() };
static ICON_ADDED: AtomicBool = AtomicBool::new(false);
static TASKBAR_CREATED_MESSAGE: AtomicU64 = AtomicU64::new(0);
static SETTINGS_CHANGED_MESSAGE: AtomicU64 = AtomicU64::new(0);
static LAST_OPEN_TICK: AtomicU64 = AtomicU64::new(0);
static VOICE_WORKING_SET_TUNED: AtomicBool = AtomicBool::new(false);
static VOICE_HOOK_HANDLE: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

const VOICE_HOTKEY_HOLD_MS: u64 = 3_000;

struct VoiceHookState {
    sender: DaemonSender,
    ime_active: Arc<AtomicBool>,
    enabled: AtomicBool,
    hotkey_vk: AtomicU32,
    /// Hotkey is physically held down (between an owned key-down and key-up).
    key_down: AtomicBool,
    /// Waiting for the 3-second hold delay before starting long recording.
    pending: AtomicBool,
    /// Hands-free long recording is active; the next fresh tap stops it.
    recording: AtomicBool,
    /// Generation counter used to cancel a pending hold timer.
    hold_seq: AtomicU64,
    companion_ctrl: AtomicBool,
    script_mode: Mutex<ScriptMode>,
}

static VOICE_HOOK: OnceLock<VoiceHookState> = OnceLock::new();

fn voice_hotkey_matches(configured: u32, vk: u32, extended: bool) -> bool {
    match configured {
        config::VOICE_HOTKEY_RMENU => {
            vk == config::VOICE_HOTKEY_RMENU || (vk == VK_MENU as u32 && extended)
        }
        config::VOICE_HOTKEY_RCONTROL => {
            vk == config::VOICE_HOTKEY_RCONTROL || (vk == VK_CONTROL as u32 && extended)
        }
        other => vk == other,
    }
}

fn right_alt_pressed() -> bool {
    unsafe {
        (GetAsyncKeyState(VK_RMENU as i32) as u16 & 0x8000) != 0
            || (GetKeyState(VK_RMENU as i32) as u16 & 0x8000) != 0
    }
}

/// Keep the tray's resident speech models from being trimmed out of the
/// working set under normal memory pressure. Best effort only; failure just
/// leaves the default Windows working-set policy in place.
fn tune_voice_working_set() {
    if VOICE_WORKING_SET_TUNED.swap(true, Ordering::SeqCst) {
        return;
    }
    const MIN_BYTES: usize = 512 * 1024 * 1024;
    const MAX_BYTES: usize = 1024 * 1024 * 1024;
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), MIN_BYTES, MAX_BYTES);
    }
}

fn reload_voice_hook_settings(notify: bool) {
    let Some(state) = VOICE_HOOK.get() else {
        return;
    };
    let settings = config::load_settings();
    let enabled = settings.voice_enabled;
    let hotkey = config::normalize_voice_hotkey_vk(settings.voice_hotkey_vk);
    let previous_hotkey = state.hotkey_vk.swap(hotkey, Ordering::SeqCst);
    state.enabled.store(enabled, Ordering::SeqCst);
    if let Ok(mut mode) = state.script_mode.lock() {
        *mode = ScriptMode::parse(&settings.script_mode).unwrap_or(ScriptMode::Traditional);
    }
    // Keep the speech models resident while voice input is enabled so the
    // first hotkey press after boot never waits for model loading.
    if enabled {
        tune_voice_working_set();
        state.sender.preload();
    } else {
        state.sender.release_models();
    }
    if notify && (!enabled || previous_hotkey != hotkey) {
        state.pending.store(false, Ordering::SeqCst);
        state.recording.store(false, Ordering::SeqCst);
        state.key_down.store(false, Ordering::SeqCst);
        state.hold_seq.fetch_add(1, Ordering::SeqCst);
        state.companion_ctrl.store(false, Ordering::SeqCst);
        state.sender.cancel();
    }
}

unsafe extern "system" fn low_level_keyboard_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code == HC_ACTION as i32 {
        if let Some(state) = VOICE_HOOK.get() {
            let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
            let message = wparam as u32;
            let is_up = matches!(message, WM_KEYUP | WM_SYSKEYUP)
                || (kb.flags & LLKHF_UP) != 0;
            let is_down = matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN) && !is_up;
            let vk = kb.vkCode;
            let extended = (kb.flags & LLKHF_EXTENDED) != 0;
            let configured = state.hotkey_vk.load(Ordering::SeqCst);
            let enabled = state.enabled.load(Ordering::SeqCst);
            let active = state.ime_active.load(Ordering::SeqCst);
            let pending = state.pending.load(Ordering::SeqCst);
            let recording = state.recording.load(Ordering::SeqCst);
            let key_down = state.key_down.load(Ordering::SeqCst);

            // Swallow repeats and the matching release once this hook owns the
            // press, even if the IME lost focus before the key was released.
            if voice_hotkey_matches(configured, vk, extended) {
                if is_down {
                    if pending || (recording && key_down) {
                        // Auto-repeat while holding for the 3-second delay or
                        // still holding after hands-free recording started.
                        return 1;
                    }
                    if recording {
                        // A fresh short tap while recording stops the session;
                        // the engine drains queued chunks and emits
                        // SegmentCommit before Final/Idle.
                        state.key_down.store(true, Ordering::SeqCst);
                        state.recording.store(false, Ordering::SeqCst);
                        state.sender.flush_and_stop();
                        return 1;
                    }
                    if key_down {
                        return 1;
                    }
                    if active && enabled {
                        state.key_down.store(true, Ordering::SeqCst);
                        state.pending.store(true, Ordering::SeqCst);
                        let seq = state.hold_seq.fetch_add(1, Ordering::SeqCst) + 1;
                        let hotkey = configured;
                        thread::spawn(move || {
                            thread::sleep(Duration::from_millis(VOICE_HOTKEY_HOLD_MS));
                            let Some(state) = VOICE_HOOK.get() else {
                                return;
                            };
                            if state.hold_seq.load(Ordering::SeqCst) != seq
                                || !state.pending.load(Ordering::SeqCst)
                                || !state.key_down.load(Ordering::SeqCst)
                            {
                                return;
                            }
                            state.pending.store(false, Ordering::SeqCst);
                            if !state.enabled.load(Ordering::SeqCst)
                                || state.hotkey_vk.load(Ordering::SeqCst) != hotkey
                                || !state.ime_active.load(Ordering::SeqCst)
                            {
                                return;
                            }
                            let script_mode = *state
                                .script_mode
                                .lock()
                                .unwrap_or_else(|error| error.into_inner());
                            let options = StartOptions {
                                chinese: true,
                                script_mode,
                            };
                            if state.sender.start(options) {
                                state.recording.store(true, Ordering::SeqCst);
                            }
                        });
                        return 1;
                    }
                    return 0;
                }
                if is_up && (key_down || pending) {
                    state.key_down.store(false, Ordering::SeqCst);
                    if pending {
                        state.pending.store(false, Ordering::SeqCst);
                        state.hold_seq.fetch_add(1, Ordering::SeqCst);
                    }
                    // Release never stops an active hands-free session.
                    return 1;
                }
                if is_up {
                    // The key-down was not owned by this hook (fallback path);
                    // let TSF receive the release and finish its session.
                    return 0;
                }
            }

            // Some layouts synthesize a companion left Ctrl around right Alt
            // (AltGr). Only swallow that pair, never ordinary Ctrl shortcuts.
            if configured == config::VOICE_HOTKEY_RMENU
                && vk == VK_LCONTROL as u32
                && !extended
            {
                if state.companion_ctrl.load(Ordering::SeqCst) {
                    if is_up {
                        state.companion_ctrl.store(false, Ordering::SeqCst);
                    }
                    return 1;
                }
                if is_down
                    && (pending
                        || recording
                        || (active && enabled && right_alt_pressed()))
                {
                    state.companion_ctrl.store(true, Ordering::SeqCst);
                    return 1;
                }
            }
        }
    }
    CallNextHookEx(ptr::null_mut(), code, wparam, lparam)
}

fn install_voice_keyboard_hook(host: &conime_voice::VoiceHost) -> bool {
    if VOICE_HOOK.get().is_none() {
        let state = VoiceHookState {
            sender: host.sender(),
            ime_active: host.ime_active(),
            enabled: AtomicBool::new(false),
            hotkey_vk: AtomicU32::new(config::DEFAULT_VOICE_HOTKEY_VK),
            key_down: AtomicBool::new(false),
            pending: AtomicBool::new(false),
            recording: AtomicBool::new(false),
            hold_seq: AtomicU64::new(0),
            companion_ctrl: AtomicBool::new(false),
            script_mode: Mutex::new(ScriptMode::Traditional),
        };
        if VOICE_HOOK.set(state).is_err() {
            return false;
        }
        reload_voice_hook_settings(false);
    }
    let existing = VOICE_HOOK_HANDLE.load(Ordering::SeqCst);
    if !existing.is_null() {
        return true;
    }
    let module = unsafe { GetModuleHandleW(ptr::null()) };
    let hook = unsafe {
        SetWindowsHookExW(
            WH_KEYBOARD_LL,
            Some(low_level_keyboard_proc),
            module,
            0,
        )
    };
    if hook.is_null() {
        return false;
    }
    VOICE_HOOK_HANDLE.store(hook, Ordering::SeqCst);
    true
}

fn remove_voice_keyboard_hook() {
    let hook = VOICE_HOOK_HANDLE.swap(ptr::null_mut(), Ordering::SeqCst);
    if !hook.is_null() {
        unsafe {
            UnhookWindowsHookEx(hook as HHOOK);
        }
    }
}

fn rgb(r: u32, g: u32, b: u32) -> COLORREF {
    r | (g << 8) | (b << 16)
}

fn copy_wide_z(dest: &mut [u16], text: &str) {
    let mut index = 0usize;
    for unit in text.encode_utf16() {
        if index + 1 >= dest.len() {
            break;
        }
        dest[index] = unit;
        index += 1;
    }
    dest[index] = 0;
}

unsafe fn create_tray_icon(mut size: i32) -> HICON {
    if size < 8 {
        size = 16;
    }
    let mut bmi: BITMAPINFO = zeroed();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = size;
    bmi.bmiHeader.biHeight = -size;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;

    let screen = GetDC(ptr::null_mut());
    let dc = CreateCompatibleDC(screen);
    let mut bits: *mut c_void = ptr::null_mut();
    let color = CreateDIBSection(
        dc,
        &bmi,
        DIB_RGB_COLORS,
        &mut bits,
        ptr::null_mut(),
        0,
    );
    if screen.is_null() || dc.is_null() || color.is_null() || bits.is_null() {
        if !color.is_null() {
            DeleteObject(color);
        }
        if !dc.is_null() {
            DeleteDC(dc);
        }
        if !screen.is_null() {
            ReleaseDC(ptr::null_mut(), screen);
        }
        return ptr::null_mut();
    }

    let old_bitmap = SelectObject(dc, color);
    let mut full: RECT = RECT {
        left: 0,
        top: 0,
        right: size,
        bottom: size,
    };
    let background = CreateSolidBrush(rgb(47, 107, 255));
    FillRect(dc, &full, background);
    DeleteObject(background);

    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, rgb(255, 255, 255));
    let face = to_wide_nul("Microsoft YaHei UI");
    let font = CreateFontW(
        -((size * 70) / 100),
        0,
        0,
        0,
        FW_BOLD as i32,
        0,
        0,
        0,
        DEFAULT_CHARSET as u32,
        OUT_DEFAULT_PRECIS as u32,
        CLIP_DEFAULT_PRECIS as u32,
        CLEARTYPE_QUALITY as u32,
        (DEFAULT_PITCH | FF_DONTCARE) as u32,
        face.as_ptr(),
    );
    let old_font = SelectObject(dc, font);
    let label = to_wide("注");
    DrawTextW(
        dc,
        label.as_ptr(),
        1,
        &mut full,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
    );
    SelectObject(dc, old_font);
    if !font.is_null() {
        DeleteObject(font);
    }
    SelectObject(dc, old_bitmap);
    GdiFlush();

    let radius = size / 5;
    let pixels = bits as *mut u32;
    let row_words = (size + 15) / 16;
    let mask_stride = row_words * 2;
    let mut mask = vec![0u8; (mask_stride * size) as usize];
    for y in 0..size {
        for x in 0..size {
            let mut inside = true;
            let mut in_corner = false;
            let mut corner_x = 0;
            let mut corner_y = 0;
            if x < radius && y < radius {
                in_corner = true;
                corner_x = radius;
                corner_y = radius;
            } else if x >= size - radius && y < radius {
                in_corner = true;
                corner_x = size - radius;
                corner_y = radius;
            } else if x < radius && y >= size - radius {
                in_corner = true;
                corner_x = radius;
                corner_y = size - radius;
            } else if x >= size - radius && y >= size - radius {
                in_corner = true;
                corner_x = size - radius;
                corner_y = size - radius;
            }
            if in_corner {
                let dx = (2 * x + 1) - 2 * corner_x;
                let dy = (2 * y + 1) - 2 * corner_y;
                inside = dx * dx + dy * dy <= (2 * radius) * (2 * radius);
            }
            let pixel = pixels.offset((y * size + x) as isize);
            if inside {
                *pixel |= 0xFF00_0000;
            } else {
                *pixel = 0;
                mask[(y * mask_stride + x / 8) as usize] |= (0x80u16 >> (x % 8)) as u8;
            }
        }
    }

    let mask_bitmap = CreateBitmap(size, size, 1, 1, mask.as_ptr() as *const c_void);
    let mut info: ICONINFO = zeroed();
    info.fIcon = 1;
    info.hbmMask = mask_bitmap;
    info.hbmColor = color;
    let icon = CreateIconIndirect(&info);
    if !mask_bitmap.is_null() {
        DeleteObject(mask_bitmap);
    }
    DeleteObject(color);
    DeleteDC(dc);
    ReleaseDC(ptr::null_mut(), screen);
    icon
}

unsafe fn add_tray_icon(hwnd: HWND) {
    let mut nid: NOTIFYICONDATAW = zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ICON_ID;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = TRAY_CALLBACK_MESSAGE;
    nid.hIcon = ICON;
    copy_wide_z(&mut nid.szTip, "Conime 注音输入法（右键打开设置）");
    NID = nid;
    if Shell_NotifyIconW(NIM_ADD, &nid) != 0 {
        ICON_ADDED.store(true, Ordering::SeqCst);
    }
}

unsafe fn remove_tray_icon() {
    if !ICON_ADDED.swap(false, Ordering::SeqCst) {
        return;
    }
    Shell_NotifyIconW(NIM_DELETE, std::ptr::addr_of!(NID));
}

fn open_settings_from_tray() {
    let now = unsafe { GetTickCount64() };
    let last = LAST_OPEN_TICK.load(Ordering::SeqCst);
    if now.saturating_sub(last) < 400 {
        return;
    }
    LAST_OPEN_TICK.store(now, Ordering::SeqCst);
    let _ = open_settings_app();
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let taskbar = TASKBAR_CREATED_MESSAGE.load(Ordering::SeqCst);
    if taskbar != 0 && message as u64 == taskbar {
        ICON_ADDED.store(false, Ordering::SeqCst);
        add_tray_icon(hwnd);
        return 0;
    }
    let settings_changed = SETTINGS_CHANGED_MESSAGE.load(Ordering::SeqCst);
    if settings_changed != 0 && message as u64 == settings_changed {
        reload_voice_hook_settings(true);
        return 0;
    }
    match message {
        TRAY_CALLBACK_MESSAGE => {
            if wparam as u32 != TRAY_ICON_ID {
                return 0;
            }
            let event = (lparam as u32) & 0xFFFF;
            if event == WM_RBUTTONUP
                || event == WM_CONTEXTMENU
                || event == WM_LBUTTONUP
                || event == WM_LBUTTONDBLCLK
            {
                open_settings_from_tray();
            }
            0
        }
        WM_DESTROY => {
            remove_voice_keyboard_hook();
            remove_tray_icon();
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

fn is_autostart_invocation() -> bool {
    std::env::args()
        .skip(1)
        .any(|arg| arg.eq_ignore_ascii_case("--autostart"))
}

/// Restore normal scheduling priority once the autostart preload has finished
/// (or after a bounded grace period) so live voice inference stays responsive.
fn restore_priority_when_loaded(host: &conime_voice::VoiceHost) {
    let stats = host.stats();
    if std::thread::Builder::new()
        .name("conime-voice-priority".to_string())
        .spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
            while !stats.loaded() && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            unsafe {
                let _ = SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS);
            }
        })
        .is_err()
    {
        unsafe {
            let _ = SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS);
        }
    }
}

fn main() {
    unsafe {
        let mutex_name = to_wide_nul(TRAY_MUTEX_NAME);
        let mutex = CreateMutexW(ptr::null(), 1, mutex_name.as_ptr());
        if mutex.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
            if !mutex.is_null() {
                CloseHandle(mutex);
            }
            return;
        }

        let _ = config::ensure_settings_snapshot();
        let instance: HINSTANCE = GetModuleHandleW(ptr::null());
        let class_name = to_wide_nul(TRAY_WINDOW_CLASS);
        let mut wc: WNDCLASSEXW = zeroed();
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(wnd_proc);
        wc.hInstance = instance;
        wc.lpszClassName = class_name.as_ptr();
        if RegisterClassExW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            CloseHandle(mutex);
            return;
        }

        let title = to_wide_nul("Conime Tray");
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            ptr::null(),
        );
        if hwnd.is_null() {
            CloseHandle(mutex);
            return;
        }

        let taskbar_name = to_wide_nul("TaskbarCreated");
        TASKBAR_CREATED_MESSAGE.store(
            RegisterWindowMessageW(taskbar_name.as_ptr()) as u64,
            Ordering::SeqCst,
        );
        SETTINGS_CHANGED_MESSAGE.store(
            config::settings_changed_message() as u64,
            Ordering::SeqCst,
        );
        ICON = create_tray_icon(32);
        if !ICON.is_null() {
            ICON_OWNED.store(true, Ordering::SeqCst);
        } else {
            ICON = LoadIconW(ptr::null_mut(), IDI_APPLICATION);
        }
        add_tray_icon(hwnd);

        // The voice engine lives inside this tray process (never inside the
        // injected TSF DLL); it talks to the TSF through a named pipe.
        let voice_enabled = config::load_voice_enabled();
        if voice_enabled {
            tune_voice_working_set();
        }
        // Session autostart runs below normal priority while the background
        // model preload warms up so logon and foreground apps stay responsive.
        let lowered_priority = is_autostart_invocation()
            && voice_enabled
            && SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) != 0;
        let voice_host = conime_voice::resolve_assets_root()
            .and_then(|root| conime_voice::start_voice_host(&root));
        if let Some(host) = &voice_host {
            if lowered_priority {
                restore_priority_when_loaded(host);
            }
            install_voice_keyboard_hook(host);
        } else if lowered_priority {
            let _ = SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS);
        }

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        remove_voice_keyboard_hook();
        drop(voice_host);
        if ICON_OWNED.load(Ordering::SeqCst) && !ICON.is_null() {
            DestroyIcon(ICON);
        }
        ICON = ptr::null_mut();
        CloseHandle(mutex);
    }
}
