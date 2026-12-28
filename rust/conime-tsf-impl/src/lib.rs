#![allow(non_snake_case)]
#![allow(clippy::missing_safety_doc)]

mod focus_guard;
mod voice;

use std::cell::{Cell, UnsafeCell};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use conime_com::*;
use conime_config as config;
use conime_engine::{
    local_index_for_badge, CandidateStreamBatch, Engine, EngineOutcome, InputModeTracker, KeyInput,
    WindowState,
};
use conime_ui::{
    prewarm_candidate_font, resolve_voice_anchor, text_ext_anchor, Attachment, CandidateWindow,
    FloatingBarAction, FloatingBarState, FloatingBarWindow, VirtualKeyboard, VoiceCapsule,
    WindowJoinEdge, CANDIDATE_STREAM_MESSAGE,
};
use conime_voice_protocol::{
    Command, ScriptMode, StartOptions, VoiceError, VoiceEvent, VoiceState,
};
use voice::VoiceClient;
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::{
    BOOL, HMODULE, HWND, LPARAM, POINT, RECT, WPARAM, SysAllocString,
};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::Storage::FileSystem::GetFileAttributesW;
use windows_sys::Win32::System::LibraryLoader::{
    DisableThreadLibraryCalls, GetModuleFileNameW, GetModuleHandleExW,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::System::Variant::{VariantClear, VariantInit, VARIANT, VT_BOOL, VT_I4};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetFocus, GetKeyState};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetCaretPos, GetForegroundWindow, GetGUIThreadInfo, GetSystemMetrics,
    GetWindowRect, GetWindowThreadProcessId, IsWindow, IsWindowVisible, LoadImageW, PostMessageW,
    GA_ROOT, GUITHREADINFO, IMAGE_ICON, LR_SHARED, SM_CXSMICON, SM_CYSMICON,
};

const VK_BACK: u32 = 0x08;
const VK_TAB: u32 = 0x09;
const VK_SHIFT: u32 = 0x10;
const VK_CONTROL: u32 = 0x11;
const VK_MENU: u32 = 0x12;
const VK_CAPITAL: u32 = 0x14;
const VK_ESCAPE: u32 = 0x1B;
const VK_RETURN: u32 = 0x0D;
const VK_SPACE: u32 = 0x20;
const VK_PRIOR: u32 = 0x21;
const VK_NEXT: u32 = 0x22;
const VK_LEFT: u32 = 0x25;
const VK_UP: u32 = 0x26;
const VK_RIGHT: u32 = 0x27;
const VK_DOWN: u32 = 0x28;
const VK_LSHIFT: u32 = 0xA0;
const VK_RSHIFT: u32 = 0xA1;
const VK_LCONTROL: u32 = 0xA2;
const VK_RMENU: u32 = 0xA5;
const VK_OEM_1: u32 = 0xBA;
const VK_OEM_PLUS: u32 = 0xBB;
const VK_OEM_COMMA: u32 = 0xBC;
const VK_OEM_MINUS: u32 = 0xBD;
const VK_OEM_PERIOD: u32 = 0xBE;
const VK_OEM_2: u32 = 0xBF;
const VK_OEM_5: u32 = 0xDC;

fn is_manual_boundary_key(vk: u32) -> bool {
    matches!(
        vk,
        VK_SPACE
            | VK_RETURN
            | VK_OEM_1
            | VK_OEM_PLUS
            | VK_OEM_COMMA
            | VK_OEM_MINUS
            | VK_OEM_PERIOD
            | VK_OEM_2
            | VK_OEM_5
    )
}

const VOICE_NOTICE_EMPTY: &str = "没有听清，请再说一次";
const VOICE_NOTICE_UNAVAILABLE: &str = "语音输入不可用";
const VOICE_NOTICE_MICROPHONE: &str = "无法访问麦克风";
const VOICE_NOTICE_MODEL: &str = "语音模型不可用";
const VOICE_NOTICE_DISABLED: &str = "语音输入已关闭";

const LONG_PRESS_START_TIMER_ID: i32 = 2;
const LONG_PRESS_CYCLE_TIMER_ID: i32 = 3;
const VOICE_CARET_TIMER_ID: i32 = 4;
const LONG_PRESS_DELAY_MS: u32 = 450;
const LONG_PRESS_CYCLE_MS: u32 = 500;
const VOICE_CARET_INTERVAL_MS: u32 = 60;

const TF_ES_SYNC: u32 = 0x1;
const TF_ES_READ: u32 = 0x2;
const TF_ES_READWRITE: u32 = 0x6;
const TF_ES_ASYNCDONTCARE: u32 = 0;
const TF_IAS_QUERYONLY: u32 = 0x2;

const MODE_ICON_ZH: u32 = 1;
const MODE_ICON_EN: u32 = 2;

const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 0x0000_0002;
const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x0000_0004;

static LIVE_OBJECTS: AtomicI32 = AtomicI32::new(0);
static MODULE_HANDLE: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
static TRAY_ENSURE_STARTED: AtomicBool = AtomicBool::new(false);
static FONT_PREWARM_STARTED: AtomicBool = AtomicBool::new(false);
// The pipe server broadcasts voice events to every TSF client. Inside one
// host process several ServiceObjects can be active at once, so only the
// elected foreground instance is allowed to consume events and show the
// shared voice capsule.
static VOICE_UI_OWNER: AtomicUsize = AtomicUsize::new(0);

fn is_shift_key(vk: u32) -> bool {
    vk == VK_SHIFT || vk == VK_LSHIFT || vk == VK_RSHIFT
}

unsafe fn module_handle() -> HMODULE {
    let stored = MODULE_HANDLE.load(Ordering::Relaxed);
    if !stored.is_null() {
        return stored;
    }
    let mut module: HMODULE = ptr::null_mut();
    if GetModuleHandleExW(
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        module_handle as *const u16,
        &mut module,
    ) != 0
    {
        MODULE_HANDLE.store(module, Ordering::Relaxed);
    }
    module
}

unsafe fn module_directory() -> Vec<u16> {
    let module = module_handle();
    let mut buffer = vec![0u16; 1024];
    let length = GetModuleFileNameW(module, buffer.as_mut_ptr(), buffer.len() as u32);
    if length == 0 || length as usize >= buffer.len() {
        return Vec::new();
    }
    buffer.truncate(length as usize);
    let slash = buffer
        .iter()
        .rposition(|&c| c == b'\\' as u16 || c == b'/' as u16);
    match slash {
        Some(index) => {
            buffer.truncate(index);
            buffer
        }
        None => buffer,
    }
}

unsafe fn path_file_exists(path: &[u16]) -> bool {
    let mut nul = path.to_vec();
    nul.push(0);
    let attrs = GetFileAttributesW(nul.as_ptr());
    attrs != u32::MAX && (attrs & 0x10) == 0
}

unsafe fn join_path(directory: &[u16], name: &str) -> Vec<u16> {
    let mut path = directory.to_vec();
    if !path.is_empty() {
        path.push(b'\\' as u16);
    }
    path.extend(name.encode_utf16());
    path
}

unsafe fn resolve_asset_directory() -> PathBuf {
    let directory = module_directory();
    if !directory.is_empty() {
        let core = join_path(&directory, "conime_core.bin");
        if path_file_exists(&core) {
            return PathBuf::from(String::from_utf16_lossy(&directory));
        }
        let assets = join_path(&directory, "assets");
        let asset_core = join_path(&assets, "conime_core.bin");
        if path_file_exists(&asset_core) {
            return PathBuf::from(String::from_utf16_lossy(&assets));
        }
    }
    let relative: Vec<u16> = "conime_core.bin".encode_utf16().collect();
    if path_file_exists(&relative) {
        return PathBuf::from(".");
    }
    PathBuf::from(String::from_utf16_lossy(&directory))
}

#[repr(C)]
struct EditSession {
    vtbl: *const ITfEditSessionVtbl,
    refs: Cell<u32>,
    service: *mut ServiceObject,
    context: RawCom,
    commit: Vec<u16>,
    buffer: Vec<u16>,
    has_buffer: bool,
}

impl EditSession {
    unsafe fn create(
        service: *mut ServiceObject,
        context: RawCom,
        commit: Vec<u16>,
        buffer: Vec<u16>,
        has_buffer: bool,
    ) -> *mut EditSession {
        add_ref_object(service);
        com_add_ref(context);
        Box::into_raw(Box::new(EditSession {
            vtbl: &EDIT_SESSION_VTBL,
            refs: Cell::new(1),
            service,
            context,
            commit,
            buffer,
            has_buffer,
        }))
    }
}

/// Cheap fingerprint of the shared learned-word file so the TSF process can
/// pick up single-entry deletions made by the settings process.
fn voice_hotwords_stamp() -> Option<(u64, u64)> {
    let path = config::voice_hotwords_file()?;
    let metadata = std::fs::metadata(path).ok()?;
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0);
    Some((metadata.len(), modified))
}

#[repr(C)]
struct ServiceObject {
    impl_vtbl: *const IConimeImplVtbl,
    sink_vtbl: *const ITfCompositionSinkVtbl,
    layout_vtbl: *const ITfTextLayoutSinkVtbl,
    refs: Cell<u32>,
    dropping: Cell<bool>,
    inner: UnsafeCell<Inner>,
}

const SINK_OFFSET: usize = std::mem::size_of::<usize>();
const LAYOUT_SINK_OFFSET: usize = std::mem::size_of::<usize>() * 2;

fn sink_ptr(object: *mut ServiceObject) -> RawCom {
    (object as *mut u8).wrapping_add(SINK_OFFSET) as RawCom
}

unsafe fn object_from_sink(sink: RawCom) -> *mut ServiceObject {
    (sink as *mut u8).sub(SINK_OFFSET) as *mut ServiceObject
}

fn layout_sink_ptr(object: *mut ServiceObject) -> RawCom {
    (object as *mut u8).wrapping_add(LAYOUT_SINK_OFFSET) as RawCom
}

unsafe fn object_from_layout_sink(sink: RawCom) -> *mut ServiceObject {
    (sink as *mut u8).sub(LAYOUT_SINK_OFFSET) as *mut ServiceObject
}

const ITEM_SOURCE_OFFSET: usize = std::mem::size_of::<usize>();

#[repr(C)]
struct LangBarItem {
    button_vtbl: *const ITfLangBarItemButtonVtbl,
    source_vtbl: *const ITfSourceVtbl,
    refs: Cell<u32>,
    owner: *mut ServiceObject,
    sink: Cell<RawCom>,
    sink_cookie: Cell<u32>,
}

impl LangBarItem {
    unsafe fn create(owner: *mut ServiceObject) -> *mut LangBarItem {
        Box::into_raw(Box::new(LangBarItem {
            button_vtbl: &LANGBAR_BUTTON_VTBL,
            source_vtbl: &LANGBAR_SOURCE_VTBL,
            refs: Cell::new(1),
            owner,
            sink: Cell::new(ptr::null_mut()),
            sink_cookie: Cell::new(0),
        }))
    }

    unsafe fn inner(&self) -> Option<&mut Inner> {
        if self.owner.is_null() {
            return None;
        }
        let inner = &mut *(*self.owner).inner.get();
        if inner.active {
            Some(inner)
        } else {
            None
        }
    }

    unsafe fn is_english(&self) -> bool {
        if self.owner.is_null() {
            return false;
        }
        (*(*self.owner).inner.get()).engine.english_input()
    }

    unsafe fn notify(&self, flags: u32) {
        let sink = self.sink.get();
        if !sink.is_null() {
            let vt = &*vtbl_of::<ITfLangBarItemSinkVtbl>(sink);
            (vt.on_update)(sink, flags);
        }
    }
}

impl Drop for LangBarItem {
    fn drop(&mut self) {
        let sink = self.sink.replace(ptr::null_mut());
        if !sink.is_null() {
            unsafe { com_release(sink) };
        }
    }
}

fn langbar_source_ptr(item: *mut LangBarItem) -> RawCom {
    (item as *mut u8).wrapping_add(ITEM_SOURCE_OFFSET) as RawCom
}

unsafe fn langbar_from_source(source: RawCom) -> *mut LangBarItem {
    (source as *mut u8).sub(ITEM_SOURCE_OFFSET) as *mut LangBarItem
}

unsafe fn langbar_add_ref(item: *mut LangBarItem) -> u32 {
    let count = (*item).refs.get().wrapping_add(1);
    (*item).refs.set(count);
    count
}

unsafe fn langbar_release(item: *mut LangBarItem) -> u32 {
    let current = (*item).refs.get();
    if current == 0 {
        return 0;
    }
    let count = current - 1;
    (*item).refs.set(count);
    if count == 0 {
        drop(Box::from_raw(item));
    }
    count
}

unsafe fn bstr_from_str(text: &str) -> windows_sys::core::BSTR {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    SysAllocString(wide.as_ptr())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VoicePhase {
    Idle,
    Initializing,
    Listening,
    Recognizing,
    Notice,
}

struct Inner {
    owner: *mut ServiceObject,
    thread_mgr: RawCom,
    client_id: TfClientId,
    langbar_item: *mut LangBarItem,
    langbar_mgr: RawCom,
    context: RawCom,
    composition: RawCom,
    composition_unavailable: bool,
    composition_fail_count: u8,
    tested_key_eaten: [bool; 256],
    tested_key_seen: [bool; 256],
    pending_context_flush: bool,
    voice_hotwords_present: bool,
    voice_hotwords_stamp: Option<(u64, u64)>,
    engine: Engine,
    window: CandidateWindow,
    keyboard: VirtualKeyboard,
    anchor: RECT,
    has_anchor: bool,
    active: bool,
    eaten_keys: [bool; 256],
    last_typing_key_ms: u64,
    average_key_interval_ms: f64,
    pending_commit_active: bool,
    pending_commit_text: Vec<u16>,
    pending_commit_buffer: Vec<u16>,
    pending_commit_has_buffer: bool,
    long_press_pending: bool,
    long_press_vk: u32,
    long_press_input: KeyInput,
    badge_held_vk: u32,
    mode_tracker: InputModeTracker,
    stream_queue: Arc<Mutex<VecDeque<CandidateStreamBatch>>>,
    stream_hwnd: Arc<AtomicUsize>,
    layout_context: RawCom,
    layout_cookie: u32,
    tray_thread: Option<JoinHandle<()>>,
    prewarm_thread: Option<JoinHandle<()>>,
    voice_phase: VoicePhase,
    voice_enabled: bool,
    voice_hotkey_vk: u32,
    voice_foreground: bool,
    voice_hotkey_held: bool,
    voice_hotkey_wparam: u32,
    voice_companion_ctrl: bool,
    voice_partial: String,
    /// Most recent non-empty streaming preview kept as a hint across commits.
    voice_stream_hint: String,
    voice_composition: bool,
    /// Next segment id expected from the voice daemon; stale Partial frames
    /// from an already committed segment are discarded.
    voice_segment_id: u64,
    /// Number of characters already committed through SegmentCommit.
    voice_committed_chars: usize,
    /// Text of the most recent SegmentCommit so the final duplicated legacy
    /// Final payload is not inserted twice.
    voice_last_committed: String,
    voice_client: Option<VoiceClient>,
    capsule: VoiceCapsule,
    floating_bar: FloatingBarWindow,
    host_hwnd: HWND,
}

fn rect_has_extent(rect: &RECT) -> bool {
    rect.right > rect.left || rect.bottom > rect.top
}

unsafe fn legacy_caret_rect(host_hwnd: HWND) -> Option<RECT> {
    let foreground = GetForegroundWindow();
    let mut thread_id = if foreground.is_null() {
        0
    } else {
        GetWindowThreadProcessId(foreground, ptr::null_mut())
    };
    if thread_id == 0 {
        thread_id = GetCurrentThreadId();
    }
    if thread_id != 0 {
        let mut info: GUITHREADINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(thread_id, &mut info) != 0 && !info.hwndCaret.is_null() {
            let mut top_left = POINT {
                x: info.rcCaret.left,
                y: info.rcCaret.top,
            };
            let mut bottom_right = POINT {
                x: info.rcCaret.right,
                y: info.rcCaret.bottom,
            };
            if ClientToScreen(info.hwndCaret, &mut top_left) != 0
                && ClientToScreen(info.hwndCaret, &mut bottom_right) != 0
            {
                let mut rect = RECT {
                    left: top_left.x,
                    top: top_left.y,
                    right: bottom_right.x,
                    bottom: bottom_right.y,
                };
                if rect.right <= rect.left {
                    rect.right = rect.left + 1;
                }
                if rect.bottom <= rect.top {
                    rect.bottom = rect.top + 1;
                }
                if rect_has_extent(&rect) {
                    return Some(rect);
                }
            }
        }
    }

    let mut point = POINT { x: 0, y: 0 };
    if GetCaretPos(&mut point) != 0 && (point.x != 0 || point.y != 0) {
        let target = {
            let focus = GetFocus();
            if focus.is_null() {
                host_hwnd
            } else {
                focus
            }
        };
        if !target.is_null() && ClientToScreen(target, &mut point) != 0 {
            return Some(RECT {
                left: point.x,
                top: point.y,
                right: point.x + 1,
                bottom: point.y + 1,
            });
        }
    }
    None
}

// Anchor priority: TSF text extent at the caret -> legacy Win32 caret ->
// input box screen extent -> host window safe area. Never falls back to the
// mouse cursor position.
unsafe fn resolve_anchor_rect(
    context: RawCom,
    ec: TfEditCookie,
    range: RawCom,
    host_hwnd: HWND,
) -> Option<RECT> {
    let mut text_ext: Option<RECT> = None;
    let mut screen_ext: Option<RECT> = None;
    let mut view: RawCom = ptr::null_mut();
    if !context.is_null() {
        let hr = {
            let ctx = &*vtbl_of::<ITfContextVtbl>(context);
            (ctx.get_active_view)(context, &mut view)
        };
        if succeeded(hr) && !view.is_null() {
            if !range.is_null() {
                let mut rect = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                let mut clipped: BOOL = 0;
                let hr = {
                    let vt = &*vtbl_of::<ITfContextViewVtbl>(view);
                    (vt.get_text_ext)(view, ec, range, &mut rect, &mut clipped)
                };
                if succeeded(hr) {
                    text_ext = Some(rect);
                }
            }
            if text_ext_anchor(text_ext).is_none() {
                let mut screen = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                let hr = {
                    let vt = &*vtbl_of::<ITfContextViewVtbl>(view);
                    (vt.get_screen_ext)(view, &mut screen)
                };
                if succeeded(hr) {
                    screen_ext = Some(screen);
                }
            }
        }
    }
    if !view.is_null() {
        com_release(view);
    }

    let caret = legacy_caret_rect(host_hwnd);

    let host_window = if !host_hwnd.is_null() {
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetWindowRect(host_hwnd, &mut rect) != 0 {
            Some(rect)
        } else {
            None
        }
    } else {
        None
    };

    resolve_voice_anchor(text_ext, caret, screen_ext, host_window)
}

impl Inner {
    fn new() -> Self {
        Inner {
            owner: ptr::null_mut(),
            thread_mgr: ptr::null_mut(),
            client_id: TF_CLIENTID_NULL,
            langbar_item: ptr::null_mut(),
            langbar_mgr: ptr::null_mut(),
            context: ptr::null_mut(),
            composition: ptr::null_mut(),
            composition_unavailable: false,
            composition_fail_count: 0,
            tested_key_eaten: [false; 256],
            tested_key_seen: [false; 256],
            pending_context_flush: false,
            voice_hotwords_present: false,
            voice_hotwords_stamp: None,
            engine: Engine::new(),
            window: CandidateWindow::new(),
            keyboard: VirtualKeyboard::new(),
            anchor: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            has_anchor: false,
            active: false,
            eaten_keys: [false; 256],
            last_typing_key_ms: 0,
            average_key_interval_ms: 300.0,
            pending_commit_active: false,
            pending_commit_text: Vec::new(),
            pending_commit_buffer: Vec::new(),
            pending_commit_has_buffer: false,
            long_press_pending: false,
            long_press_vk: 0,
            long_press_input: KeyInput::default(),
            badge_held_vk: 0,
            mode_tracker: InputModeTracker::default(),
            stream_queue: Arc::new(Mutex::new(VecDeque::new())),
            stream_hwnd: Arc::new(AtomicUsize::new(0)),
            layout_context: ptr::null_mut(),
            layout_cookie: TF_INVALID_COOKIE,
            tray_thread: None,
            prewarm_thread: None,
            voice_phase: VoicePhase::Idle,
            voice_enabled: false,
            voice_hotkey_vk: config::DEFAULT_VOICE_HOTKEY_VK,
            voice_foreground: false,
            voice_hotkey_held: false,
            voice_hotkey_wparam: 0,
            voice_companion_ctrl: false,
            voice_partial: String::new(),
            voice_stream_hint: String::new(),
            voice_composition: false,
            voice_segment_id: 0,
            voice_committed_chars: 0,
            voice_last_committed: String::new(),
            voice_client: None,
            capsule: VoiceCapsule::new(),
            floating_bar: FloatingBarWindow::new(),
            host_hwnd: ptr::null_mut(),
        }
    }

    fn install_runtime_callbacks(&mut self) {
        let owner = self.owner as usize;
        self.window.set_settings_changed_callback(Box::new(move || unsafe {
            let object = owner as *mut ServiceObject;
            if object.is_null() {
                return;
            }
            let inner = &mut *(*object).inner.get();
            inner.engine.reload_script_mode();
            inner.engine.reload_symbol_width();
            inner.reload_voice_settings();
            inner.update_candidate_window();
        }));
        self.floating_bar
            .set_action_callback(Box::new(move |action| unsafe {
                let object = owner as *mut ServiceObject;
                if object.is_null() {
                    return;
                }
                let inner = &mut *(*object).inner.get();
                inner.apply_floating_bar_action(action);
            }));
        self.window.set_commit_delay_callback(Box::new(move || unsafe {
            let object = owner as *mut ServiceObject;
            if object.is_null() {
                return;
            }
            let inner = &mut *(*object).inner.get();
            inner.commit_pending_edit();
        }));
        self.window.set_commit_grid_hidden_callback(Box::new(move || unsafe {
            let object = owner as *mut ServiceObject;
            if object.is_null() {
                return;
            }
            let inner = &mut *(*object).inner.get();
            inner.keyboard.hide();
            inner.keyboard.reset_highlights();
        }));
        self.window.set_timer_callback(Box::new(move |timer_id| unsafe {
            let object = owner as *mut ServiceObject;
            if object.is_null() {
                return;
            }
            let inner = &mut *(*object).inner.get();
            inner.on_long_press_timer(timer_id);
        }));
        self.window.set_item_clicked_callback(Box::new(move |index| unsafe {
            let object = owner as *mut ServiceObject;
            if object.is_null() {
                return;
            }
            let inner = &mut *(*object).inner.get();
            inner.on_item_clicked(index);
        }));
        self.window.set_stream_update_callback(Box::new(move || unsafe {
            let object = owner as *mut ServiceObject;
            if object.is_null() {
                return;
            }
            let inner = &mut *(*object).inner.get();
            inner.drain_candidate_stream();
        }));
        self.window.set_band_recheck_callback(Box::new(move || unsafe {
            let object = owner as *mut ServiceObject;
            if object.is_null() {
                return;
            }
            let inner = &mut *(*object).inner.get();
            if !inner.active {
                return;
            }
            inner.sync_host_window(inner.context);
            if inner.engine.get_window_state().visible {
                inner.update_candidate_window();
            }
        }));

        let queue = self.stream_queue.clone();
        let stream_hwnd = self.stream_hwnd.clone();
        stream_hwnd.store(self.window.hwnd() as usize, Ordering::Release);
        self.engine
            .set_candidate_stream_callback(Box::new(move |batch| {
                if let Ok(mut pending) = queue.lock() {
                    pending.push_back(batch);
                    while pending.len() > 32 {
                        pending.pop_front();
                    }
                }
                let target = stream_hwnd.load(Ordering::Acquire) as HWND;
                if target.is_null() {
                    return;
                }
                unsafe {
                    if PostMessageW(target, CANDIDATE_STREAM_MESSAGE, 0, 0) == 0 {
                        let latest = stream_hwnd.load(Ordering::Acquire) as HWND;
                        if !latest.is_null() && latest != target {
                            PostMessageW(latest, CANDIDATE_STREAM_MESSAGE, 0, 0);
                        }
                    }
                }
            }));
    }

    fn recreate_ui_windows_for_host(&mut self) {
        if !self.active {
            return;
        }
        let module = unsafe { module_handle() } as *mut c_void;
        let host = self.host_hwnd;

        // Recreate the candidate window in the host band when needed. The
        // candidate owns the message target for both streaming candidates and
        // queued voice frames, so callbacks must be re-installed on the new
        // HWND. Publish the new HWND atomically right away so an in-flight
        // streaming callback never posts to the destroyed window.
        let previous_hwnd = self.window.hwnd();
        let _ = self.window.ensure_created_for_host(module, host);
        let new_hwnd = self.window.hwnd();
        self.stream_hwnd.store(new_hwnd as usize, Ordering::Release);
        if new_hwnd != previous_hwnd {
            if !new_hwnd.is_null() {
                self.install_runtime_callbacks();
                let has_pending = self
                    .stream_queue
                    .lock()
                    .map(|queue| !queue.is_empty())
                    .unwrap_or(false);
                if has_pending {
                    unsafe {
                        PostMessageW(new_hwnd, CANDIDATE_STREAM_MESSAGE, 0, 0);
                    }
                }
            }
            if let Some(client) = &self.voice_client {
                client.set_notify_hwnd(new_hwnd);
            }
        }

        // The virtual keyboard is lazily created on demand. Only rebuild it
        // when it already exists, preserving its hidden state: the next
        // update_candidate_window call positions and shows it again.
        if !self.keyboard.hwnd().is_null() {
            let _ = self.keyboard.ensure_created_for_host(module, host);
        }

        // The voice capsule is also lazily created, but keeps its visible
        // phase, anchor and notice/preview text across band changes.
        let _ = self.capsule.ensure_created_for_host(module, host);

        if !self.floating_bar.hwnd().is_null() {
            let _ = self.floating_bar.ensure_created_for_host(module, host);
        }
    }

    fn sync_host_window(&mut self, context: RawCom) {
        if !self.active {
            return;
        }
        let host = unsafe { context_view_hwnd(context) };
        let host_changed = host != self.host_hwnd;
        if host_changed {
            self.host_hwnd = host;
        }
        let target_band = conime_ui::host_window_band(host);
        let candidate_mismatch = self.window.hwnd().is_null()
            || self.window.current_band() != target_band
            || unsafe { IsWindow(self.window.hwnd()) } == 0;
        let keyboard_mismatch = !self.keyboard.hwnd().is_null()
            && (self.keyboard.current_band() != target_band
                || unsafe { IsWindow(self.keyboard.hwnd()) } == 0);
        let capsule_mismatch = self.capsule.hwnd().is_null()
            || self.capsule.current_band() != target_band
            || unsafe { IsWindow(self.capsule.hwnd()) } == 0;
        let floating_bar_mismatch = !self.floating_bar.hwnd().is_null()
            && (self.floating_bar.current_band() != target_band
                || unsafe { IsWindow(self.floating_bar.hwnd()) } == 0);
        if candidate_mismatch || keyboard_mismatch || capsule_mismatch || floating_bar_mismatch {
            self.recreate_ui_windows_for_host();
        }
    }

    fn request_edit(&mut self, commit: &[u16], buffer: &[u16], has_buffer: bool) -> HRESULT {
        if self.context.is_null() || self.client_id == TF_CLIENTID_NULL || self.owner.is_null() {
            return E_FAIL;
        }
        if unsafe { (*self.owner).dropping.get() } {
            return E_FAIL;
        }
        unsafe { request_edit_impl(self.owner, self.context, self.client_id, commit, buffer, has_buffer) }
    }

    fn flush_pending_context(&mut self) {
        if !self.pending_context_flush || self.context.is_null() {
            return;
        }
        self.pending_context_flush = false;
        let buffer = self.engine.buffer().to_vec();
        if buffer.is_empty() {
            return;
        }
        self.request_edit(&[], &buffer, true);
        self.update_candidate_window();
    }

    fn build_key_input(vk: u32) -> KeyInput {
        unsafe {
            KeyInput {
                vk,
                shift: (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0,
                ctrl: (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0,
                alt: (GetKeyState(VK_MENU as i32) as u16 & 0x8000) != 0,
            }
        }
    }

    fn script_mode_from_config() -> ScriptMode {
        let settings = config::load_settings();
        ScriptMode::parse(&settings.script_mode).unwrap_or(ScriptMode::Traditional)
    }

    fn voice_anchor(&self) -> Option<RECT> {
        if self.has_anchor && rect_has_extent(&self.anchor) {
            Some(self.anchor)
        } else {
            None
        }
    }

    fn voice_active(&self) -> bool {
        matches!(
            self.voice_phase,
            VoicePhase::Initializing | VoicePhase::Listening | VoicePhase::Recognizing
        )
    }

    fn hotkey_vk_matches(&self, vk: u32, lparam: LPARAM) -> bool {
        let extended = (lparam & (1isize << 24)) != 0;
        match self.voice_hotkey_vk {
            config::VOICE_HOTKEY_RMENU => {
                (vk == config::VOICE_HOTKEY_RMENU || vk == VK_MENU) && extended
            }
            config::VOICE_HOTKEY_RCONTROL => {
                (vk == config::VOICE_HOTKEY_RCONTROL || vk == VK_CONTROL) && extended
            }
            configured => vk == configured,
        }
    }

    fn is_voice_hotkey(&self, vk: u32, lparam: LPARAM) -> bool {
        self.voice_enabled && self.hotkey_vk_matches(vk, lparam)
    }

    fn hotkey_matches_release(&self, vk: u32, lparam: LPARAM) -> bool {
        vk == self.voice_hotkey_wparam || self.hotkey_vk_matches(vk, lparam)
    }

    fn is_companion_ctrl(&self, vk: u32, lparam: LPARAM, repeated: bool) -> bool {
        if repeated
            || !self.voice_enabled
            || self.voice_hotkey_vk != config::VOICE_HOTKEY_RMENU
        {
            return false;
        }
        if vk != VK_LCONTROL || (lparam & (1isize << 24)) != 0 {
            return false;
        }
        // Some layouts synthesize LCtrl immediately before right Alt (AltGr).
        // Swallow only that companion event, never ordinary Ctrl shortcuts.
        if self.voice_companion_ctrl || self.voice_hotkey_held || self.voice_active() {
            return true;
        }
        unsafe {
            (GetAsyncKeyState(VK_RMENU as i32) as u16 & 0x8000) != 0
                || (GetKeyState(VK_RMENU as i32) as u16 & 0x8000) != 0
        }
    }

    fn voice_owner_key(&self) -> usize {
        if self.owner.is_null() {
            0
        } else {
            self.owner as usize
        }
    }

    fn foreground_owns_host(&self) -> bool {
        let fg = unsafe { GetForegroundWindow() };
        if fg.is_null() {
            return false;
        }
        if !self.host_hwnd.is_null() && unsafe { IsWindow(self.host_hwnd) } != 0 {
            let fg_root = unsafe { GetAncestor(fg, GA_ROOT) };
            let host_root = unsafe { GetAncestor(self.host_hwnd, GA_ROOT) };
            if !fg_root.is_null() && fg_root == host_root {
                return true;
            }
        }
        let mut pid: u32 = 0;
        let fg_thread = unsafe { GetWindowThreadProcessId(fg, &mut pid) };
        fg_thread != 0 && fg_thread == unsafe { GetCurrentThreadId() }
    }

    fn context_matches_focus(&self) -> bool {
        if self.thread_mgr.is_null() || self.context.is_null() {
            return false;
        }
        unsafe {
            let mut document: RawCom = ptr::null_mut();
            let vt = &*vtbl_of::<ITfThreadMgrVtbl>(self.thread_mgr);
            let hr = (vt.get_focus)(self.thread_mgr, &mut document);
            if !succeeded(hr) || document.is_null() {
                return false;
            }
            let mut context: RawCom = ptr::null_mut();
            let doc_vt = &*vtbl_of::<ITfDocumentMgrVtbl>(document);
            let hr2 = (doc_vt.get_top)(document, &mut context);
            com_release(document);
            if !succeeded(hr2) || context.is_null() {
                return false;
            }
            let same = context == self.context;
            com_release(context);
            same
        }
    }

    fn claim_voice_ui_owner(&self) -> bool {
        let key = self.voice_owner_key();
        if key == 0 {
            return false;
        }
        match VOICE_UI_OWNER.compare_exchange(0, key, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => true,
            Err(current) => current == key,
        }
    }

    fn release_voice_ui_owner(&self) {
        let key = self.voice_owner_key();
        if key != 0 {
            let _ = VOICE_UI_OWNER.compare_exchange(key, 0, Ordering::AcqRel, Ordering::Acquire);
        }
    }

    fn can_show_voice_ui(&self) -> bool {
        self.active
            && self.voice_foreground
            && self.voice_enabled
            && !self.context.is_null()
            && !self.thread_mgr.is_null()
            && self.foreground_owns_host()
            && self.context_matches_focus()
    }

    fn sync_voice_focus(&self) {
        if let Some(client) = &self.voice_client {
            client.set_focus(self.can_show_voice_ui());
        }
    }

    fn toggle_input_mode(&mut self) {
        let english = !self.engine.english_input();
        self.commit_pending_edit();
        self.cancel_pending_long_press();
        self.badge_held_vk = 0;
        self.window.cancel_pending_selection();
        let commit = self.engine.commit_composition();
        self.engine.set_english_input(english);
        if !commit.is_empty() {
            self.request_edit(&commit, &[], false);
        } else if !self.composition.is_null() {
            self.request_edit(&[], &[], false);
        }
        self.update_candidate_window();
        self.sync_input_mode_compartment();
        self.notify_langbar();
        self.update_floating_bar();
    }

    fn apply_floating_bar_action(&mut self, action: FloatingBarAction) {
        match action {
            FloatingBarAction::ToggleEnglish => {
                if self.active && !self.context.is_null() {
                    self.toggle_input_mode();
                }
            }
            FloatingBarAction::SetScriptMode(mode) => {
                let normalized = config::normalize_script_mode(&mode);
                if config::save_script_mode(&normalized) {
                    self.engine.reload_script_mode();
                    config::notify_settings_changed();
                    self.reload_voice_settings();
                }
            }
            FloatingBarAction::ToggleVoice => {
                let enabled = !config::load_voice_enabled();
                let hotkey = config::load_voice_hotkey_vk();
                if config::save_voice_settings(enabled, hotkey) {
                    config::notify_settings_changed();
                    self.reload_voice_settings();
                }
            }
        }
    }

    fn update_floating_bar(&mut self) {
        let enabled = config::load_show_floating_bar();
        if !enabled || !self.active || self.context.is_null() {
            self.floating_bar.hide();
            return;
        }
        let module = unsafe { module_handle() };
        if !self
            .floating_bar
            .ensure_created_for_host(module as *mut c_void, self.host_hwnd)
        {
            return;
        }
        let settings = config::load_settings();
        self.floating_bar.update(FloatingBarState {
            english: self.engine.english_input(),
            script_mode: settings.script_mode,
            voice_enabled: self.voice_enabled,
        });
    }

    unsafe fn set_compartment_value(&self, guid: &GUID, vt: u16, value: i32) -> HRESULT {
        if self.thread_mgr.is_null() || self.client_id == TF_CLIENTID_NULL {
            return E_FAIL;
        }
        let mgr = match com_query_interface(self.thread_mgr, &IID_ITF_COMPARTMENT_MGR) {
            Ok(p) => p,
            Err(hr) => return hr,
        };
        let mut compartment: RawCom = ptr::null_mut();
        let mgr_vt = &*vtbl_of::<ITfCompartmentMgrVtbl>(mgr);
        let hr = (mgr_vt.get_compartment)(mgr, guid as *const GUID, &mut compartment);
        com_release(mgr);
        if !succeeded(hr) {
            return hr;
        }
        if compartment.is_null() {
            return E_FAIL;
        }
        let mut var: VARIANT = std::mem::zeroed();
        VariantInit(&mut var);
        var.Anonymous.Anonymous.vt = vt;
        var.Anonymous.Anonymous.Anonymous.lVal = value;
        let vtbl = &*vtbl_of::<ITfCompartmentVtbl>(compartment);
        let set_hr = (vtbl.set_value)(
            compartment,
            self.client_id,
            &var as *const VARIANT as *const c_void,
        );
        VariantClear(&mut var);
        com_release(compartment);
        set_hr
    }

    fn sync_input_mode_compartment(&self) {
        let value = if self.engine.english_input() {
            TF_CONVERSIONMODE_ALPHANUMERIC as i32
        } else {
            TF_CONVERSIONMODE_NATIVE as i32
        };
        unsafe {
            self.set_compartment_value(
                &GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION,
                VT_I4,
                value,
            );
        }
    }

    fn set_keyboard_open(&self, open: bool) {
        unsafe {
            self.set_compartment_value(
                &GUID_COMPARTMENT_KEYBOARD_OPENCLOSE,
                VT_BOOL,
                if open { -1 } else { 0 },
            );
        }
    }

    unsafe fn ensure_langbar_item(&mut self) {
        if !self.langbar_item.is_null()
            || self.thread_mgr.is_null()
            || self.owner.is_null()
        {
            return;
        }
        let mgr = match com_query_interface(self.thread_mgr, &IID_ITF_LANGBAR_ITEM_MGR) {
            Ok(p) => p,
            Err(_) => return,
        };
        let item = LangBarItem::create(self.owner);
        let vt = &*vtbl_of::<ITfLangBarItemMgrVtbl>(mgr);
        let hr = (vt.add_item)(mgr, item as RawCom);
        if succeeded(hr) {
            self.langbar_item = item;
            self.langbar_mgr = mgr;
        } else {
            com_release(mgr);
            langbar_release(item);
        }
    }

    unsafe fn remove_langbar_item(&mut self) {
        let item = self.langbar_item;
        let mgr = self.langbar_mgr;
        self.langbar_item = ptr::null_mut();
        self.langbar_mgr = ptr::null_mut();
        if item.is_null() {
            if !mgr.is_null() {
                com_release(mgr);
            }
            return;
        }
        if !mgr.is_null() {
            let vt = &*vtbl_of::<ITfLangBarItemMgrVtbl>(mgr);
            langbar_add_ref(item);
            let _ = (vt.remove_item)(mgr, item as RawCom);
            langbar_release(item);
            com_release(mgr);
        }
        langbar_release(item);
    }

    fn notify_langbar(&self) {
        if !self.langbar_item.is_null() {
            unsafe {
                (*self.langbar_item).notify(TF_LBI_ICON | TF_LBI_TEXT | TF_LBI_TOOLTIP);
            }
        }
    }

    fn reload_voice_settings(&mut self) {
        let stamp = voice_hotwords_stamp();
        let hotwords_present = stamp.is_some();
        if stamp != self.voice_hotwords_stamp {
            if !hotwords_present {
                if self.voice_hotwords_present {
                    // Settings reset deleted the persisted file; clear the
                    // in-memory learner so old corrections stop immediately.
                    let _ = self.engine.clear_voice_learner();
                }
                self.voice_hotwords_present = false;
            } else if let Some(path) = config::voice_hotwords_file() {
                // Settings edited/deleted single entries: reload so the
                // in-memory learner matches the shared file again.
                let _ = self.engine.reload_voice_learner_from(&path);
                self.voice_hotwords_present = true;
            }
            self.voice_hotwords_stamp = stamp;
        } else if hotwords_present {
            self.voice_hotwords_present = true;
        }
        let enabled = config::load_voice_enabled();
        let hotkey = config::load_voice_hotkey_vk();
        let hotkey_changed = hotkey != self.voice_hotkey_vk;
        self.voice_enabled = enabled;
        self.voice_hotkey_vk = hotkey;
        if !enabled || (hotkey_changed && self.voice_active()) {
            self.cancel_voice_session(true);
        }
        self.capsule.reload_settings();
        self.sync_voice_focus();
        self.floating_bar.reload_settings();
        self.update_floating_bar();
    }

    fn voice_session_owner(&self) -> bool {
        self.can_show_voice_ui() && self.claim_voice_ui_owner()
    }

    fn ensure_voice_session(&mut self) {
        if matches!(self.voice_phase, VoicePhase::Idle | VoicePhase::Notice)
            && self.voice_session_owner()
        {
            self.voice_hotkey_held = false;
            self.voice_companion_ctrl = false;
            self.begin_voice_listening_state();
        }
    }

    fn begin_voice_listening_state(&mut self) {
        self.cancel_pending_long_press();
        self.commit_pending_edit();
        if self.engine.is_composing() {
            let buffer = self.engine.buffer().to_vec();
            if !buffer.is_empty() {
                self.request_edit(&buffer, &[], false);
            } else if !self.composition.is_null() {
                self.request_edit(&[], &[], false);
            }
            self.engine.reset();
            self.update_candidate_window();
        }

        self.capsule.hide();
        self.voice_phase = VoicePhase::Listening;
        self.voice_partial.clear();
        self.voice_stream_hint.clear();
        self.voice_composition = false;
        self.voice_segment_id = 0;
        self.voice_committed_chars = 0;
        self.voice_last_committed.clear();
    }

    fn start_voice_caret_tracking(&mut self) {
        self.window
            .start_timer(VOICE_CARET_TIMER_ID, VOICE_CARET_INTERVAL_MS);
    }

    fn stop_voice_caret_tracking(&mut self) {
        self.window.stop_timer(VOICE_CARET_TIMER_ID);
    }

    fn refresh_voice_caret(&mut self) {
        if !self.active
            || self.context.is_null()
            || self.client_id == TF_CLIENTID_NULL
            || self.owner.is_null()
        {
            return;
        }
        if unsafe { (*self.owner).dropping.get() } {
            return;
        }
        unsafe {
            request_caret_refresh_impl(self.owner, self.context, self.client_id);
        }
    }

    fn start_voice_session(&mut self, wparam_vk: u32) {
        if !self.can_show_voice_ui() || !self.claim_voice_ui_owner() {
            return;
        }
        self.begin_voice_listening_state();
        self.voice_hotkey_held = true;
        self.voice_hotkey_wparam = wparam_vk;
        self.voice_companion_ctrl = false;

        if self.voice_client.is_none() && !self.window.hwnd().is_null() {
            self.voice_client = VoiceClient::start(self.window.hwnd());
        }
        if self.voice_client.is_none() {
            self.voice_phase = VoicePhase::Notice;
            self.voice_hotkey_held = false;
            let anchor = self.voice_anchor();
            self.capsule.show_notice(anchor.as_ref(), VOICE_NOTICE_UNAVAILABLE);
            self.start_voice_caret_tracking();
            return;
        }
        self.sync_voice_focus();
        self.refresh_voice_caret();
        let anchor = self.voice_anchor();
        self.capsule.show_listening(anchor.as_ref());
        self.start_voice_caret_tracking();
        let options = StartOptions {
            // Voice input always keeps Chinese/English mixed recognition and
            // punctuation conventions, including while the keyboard is in
            // direct English mode.
            chinese: true,
            script_mode: Self::script_mode_from_config(),
        };
        if let Some(client) = &self.voice_client {
            client.send(Command::Start(options));
        }
    }

    fn release_voice_hotkey(&mut self) {
        if !self.voice_hotkey_held
            && !matches!(
                self.voice_phase,
                VoicePhase::Initializing | VoicePhase::Listening
            )
        {
            return;
        }
        self.voice_hotkey_held = false;
        if matches!(
            self.voice_phase,
            VoicePhase::Initializing | VoicePhase::Listening
        ) {
            self.voice_phase = VoicePhase::Recognizing;
            self.refresh_voice_caret();
            let anchor = self.voice_anchor();
            self.capsule.show_recognizing(anchor.as_ref());
            self.start_voice_caret_tracking();
            if let Some(client) = &self.voice_client {
                client.send(Command::Stop);
            }
        }
    }

    fn show_voice_stream_hint(&mut self) {
        if self.voice_phase != VoicePhase::Listening || self.voice_stream_hint.is_empty() {
            return;
        }
        self.refresh_voice_caret();
        let anchor = self.voice_anchor();
        let hint = self.voice_stream_hint.clone();
        self.capsule.show_preview(anchor.as_ref(), &hint);
    }

    fn reset_voice_state_locally(&mut self, clear_composition: bool) {
        self.voice_phase = VoicePhase::Idle;
        self.voice_hotkey_held = false;
        self.voice_companion_ctrl = false;
        self.voice_partial.clear();
        self.voice_stream_hint.clear();
        self.voice_segment_id = 0;
        self.voice_committed_chars = 0;
        self.voice_last_committed.clear();
        self.stop_voice_caret_tracking();
        self.capsule.hide();
        if self.voice_composition {
            if clear_composition
                && !self.composition.is_null()
                && !self.context.is_null()
                && self.client_id != TF_CLIENTID_NULL
            {
                self.request_edit(&[], &[], false);
            }
            self.voice_composition = false;
        }
    }

    fn cancel_voice_session(&mut self, clear_composition: bool) {
        let was_active = self.voice_active();
        self.reset_voice_state_locally(clear_composition);
        self.release_voice_ui_owner();
        if was_active {
            if let Some(client) = &self.voice_client {
                client.send(Command::Cancel);
            }
        }
    }

    fn drain_voice_events(&mut self) {
        if !self.active {
            return;
        }
        let events = match self.voice_client.as_ref() {
            Some(client) => client.drain_events(),
            None => return,
        };
        for event in events {
            self.handle_voice_event(event);
        }
    }

    fn handle_voice_event(&mut self, event: VoiceEvent) {
        if !self.can_show_voice_ui() {
            if self.voice_phase != VoicePhase::Idle || self.capsule.is_visible() {
                self.cancel_voice_session(true);
            } else {
                self.release_voice_ui_owner();
            }
            return;
        }
        if !self.claim_voice_ui_owner() {
            if self.voice_phase != VoicePhase::Idle || self.capsule.is_visible() {
                self.reset_voice_state_locally(true);
            }
            return;
        }
        match event {
            VoiceEvent::State(state) => match state {
                VoiceState::Initializing => {
                    self.ensure_voice_session();
                    if self.voice_phase == VoicePhase::Listening {
                        self.voice_phase = VoicePhase::Initializing;
                        self.refresh_voice_caret();
                        let anchor = self.voice_anchor();
                        self.capsule.show_initializing(anchor.as_ref());
                        self.start_voice_caret_tracking();
                    }
                }
                VoiceState::Listening => {
                    self.ensure_voice_session();
                    if matches!(
                        self.voice_phase,
                        VoicePhase::Initializing | VoicePhase::Listening
                    ) {
                        self.voice_phase = VoicePhase::Listening;
                        self.refresh_voice_caret();
                        let anchor = self.voice_anchor();
                        self.capsule.show_listening(anchor.as_ref());
                        self.start_voice_caret_tracking();
                    }
                }
                VoiceState::Recognizing => {
                    self.ensure_voice_session();
                    if matches!(
                        self.voice_phase,
                        VoicePhase::Initializing | VoicePhase::Listening
                    ) {
                        self.voice_hotkey_held = false;
                        self.voice_phase = VoicePhase::Recognizing;
                        self.refresh_voice_caret();
                        let anchor = self.voice_anchor();
                        self.capsule.show_recognizing(anchor.as_ref());
                        self.start_voice_caret_tracking();
                    }
                }
                VoiceState::Idle => {}
            },
            VoiceEvent::Level(level) => {
                self.ensure_voice_session();
                if self.voice_phase == VoicePhase::Listening {
                    self.capsule.set_level(level);
                }
            }
            VoiceEvent::Partial { segment_id, text } => {
                self.ensure_voice_session();
                if self.voice_active() && segment_id >= self.voice_segment_id {
                    if segment_id > self.voice_segment_id {
                        self.voice_partial.clear();
                        self.voice_segment_id = segment_id;
                    }
                    if !text.is_empty() {
                        self.voice_stream_hint = text.clone();
                    }
                    self.apply_voice_partial(&text);
                    if !text.is_empty() {
                        self.refresh_voice_caret();
                        let anchor = self.voice_anchor();
                        self.capsule.show_preview(anchor.as_ref(), &text);
                    }
                }
            }
            VoiceEvent::SegmentCommit { seq, text } => {
                self.ensure_voice_session();
                if self.voice_active() {
                    self.commit_voice_segment(seq, &text);
                }
            }
            VoiceEvent::Final(text) => {
                self.ensure_voice_session();
                if self.voice_active() {
                    self.finish_voice_final(text);
                }
            }
            VoiceEvent::Error(error) => {
                self.ensure_voice_session();
                if self.voice_active() {
                    self.fail_voice_session(error);
                }
            }
        }
    }

    fn apply_voice_partial(&mut self, text: &str) {
        if text == self.voice_partial {
            return;
        }
        self.voice_partial = text.to_string();
        let units: Vec<u16> = text.encode_utf16().collect();
        if units.is_empty() {
            if self.voice_composition && !self.composition.is_null() {
                self.request_edit(&[], &[], false);
                self.voice_composition = false;
            }
            return;
        }
        if self.context.is_null() || self.client_id == TF_CLIENTID_NULL {
            return;
        }
        self.voice_composition = true;
        self.request_edit(&[], &units, true);
    }

    /// Commit one mid-session segment: replace the dashed preview range with
    /// the finalized text and end the composition, then keep listening so the
    /// next Partial starts a fresh composition.
    fn commit_voice_segment(&mut self, seq: u64, text: &str) {
        // A newer segment's streaming preview may already be showing; commit
        // this older segment without discarding the live preview.
        let newer_preview = if self.voice_segment_id > seq && !self.voice_partial.is_empty() {
            Some(self.voice_partial.clone())
        } else {
            None
        };
        if newer_preview.is_none() {
            self.voice_segment_id = seq.wrapping_add(1);
            self.voice_partial.clear();
        }
        let corrected = self.engine.apply_voice_correction(text);
        let text = corrected.as_str();
        if !text.is_empty() && text != self.voice_last_committed {
            let units: Vec<u16> = text.encode_utf16().collect();
            if !self.context.is_null() && self.client_id != TF_CLIENTID_NULL {
                self.request_edit(&units, &[], false);
            }
            self.voice_composition = false;
            self.voice_last_committed = text.to_string();
            self.voice_committed_chars += text.chars().count();
            self.engine.on_voice_committed(text);
        } else {
            if self.voice_composition && !self.composition.is_null() {
                self.request_edit(&[], &[], false);
            }
            self.voice_composition = false;
        }
        if let Some(preview) = newer_preview {
            let units: Vec<u16> = preview.encode_utf16().collect();
            self.voice_partial = preview.clone();
            self.voice_composition = true;
            if !self.context.is_null() && self.client_id != TF_CLIENTID_NULL {
                self.request_edit(&[], &units, true);
            }
        }
        self.refresh_voice_caret();
        let anchor = self.voice_anchor();
        self.capsule.set_committed_chars(self.voice_committed_chars);
        if self.voice_phase == VoicePhase::Listening {
            if self.voice_stream_hint.is_empty() {
                self.capsule.show_listening(anchor.as_ref());
            } else {
                self.show_voice_stream_hint();
            }
        }
    }

    fn finish_voice_final(&mut self, text: String) {
        self.voice_hotkey_held = false;
        self.voice_partial.clear();
        self.voice_stream_hint.clear();
        let text = self.engine.apply_voice_correction(&text);
        // The daemon repeats the last committed segment in Final for legacy
        // single-segment compatibility; never insert it twice.
        if self.voice_committed_chars > 0
            && (text.is_empty() || text == self.voice_last_committed)
        {
            if self.voice_composition && !self.composition.is_null() {
                self.request_edit(&[], &[], false);
            }
            self.voice_composition = false;
            self.voice_phase = VoicePhase::Idle;
            self.voice_segment_id = 0;
            self.voice_committed_chars = 0;
            self.voice_last_committed.clear();
            self.stop_voice_caret_tracking();
            self.capsule.hide();
            return;
        }
        if !text.is_empty() {
            self.voice_committed_chars += text.chars().count();
        }
        if text.is_empty() {
            if self.voice_composition && !self.composition.is_null() {
                self.request_edit(&[], &[], false);
            }
            self.voice_composition = false;
            self.voice_phase = VoicePhase::Notice;
            self.refresh_voice_caret();
            let anchor = self.voice_anchor();
            self.capsule.show_notice(anchor.as_ref(), VOICE_NOTICE_EMPTY);
            self.start_voice_caret_tracking();
            return;
        }
        if !self.context.is_null() && self.client_id != TF_CLIENTID_NULL {
            let units: Vec<u16> = text.encode_utf16().collect();
            self.request_edit(&units, &[], false);
        } else if self.voice_composition && !self.composition.is_null() {
            self.request_edit(&[], &[], false);
        }
        if !text.is_empty() {
            self.engine.on_voice_committed(&text);
        }
        self.voice_composition = false;
        self.voice_phase = VoicePhase::Idle;
        self.stop_voice_caret_tracking();
        self.capsule.hide();
    }

    fn fail_voice_session(&mut self, error: VoiceError) {
        self.voice_hotkey_held = false;
        self.voice_partial.clear();
        self.voice_stream_hint.clear();
        if self.voice_composition && !self.composition.is_null() {
            self.request_edit(&[], &[], false);
        }
        self.voice_composition = false;
        self.voice_phase = VoicePhase::Notice;
        let message = match error {
            VoiceError::Microphone => VOICE_NOTICE_MICROPHONE,
            VoiceError::ModelUnavailable => VOICE_NOTICE_MODEL,
            VoiceError::Disabled => VOICE_NOTICE_DISABLED,
            VoiceError::NoMatch => VOICE_NOTICE_EMPTY,
            VoiceError::Busy | VoiceError::Internal => VOICE_NOTICE_UNAVAILABLE,
        };
        self.refresh_voice_caret();
        let anchor = self.voice_anchor();
        self.capsule.show_notice(anchor.as_ref(), message);
        self.start_voice_caret_tracking();
    }

    fn unadvise_layout_sink(&mut self) {
        let context = self.layout_context;
        let cookie = self.layout_cookie;
        self.layout_context = ptr::null_mut();
        self.layout_cookie = TF_INVALID_COOKIE;
        if context.is_null() || cookie == TF_INVALID_COOKIE {
            return;
        }
        unsafe {
            if let Ok(source) = com_query_interface(context, &IID_ITF_SOURCE) {
                let vt = &*vtbl_of::<ITfSourceVtbl>(source);
                let _ = (vt.unadvise_sink)(source, cookie);
                com_release(source);
            }
        }
    }

    fn advise_layout_sink(&mut self, context: RawCom) {
        self.unadvise_layout_sink();
        if context.is_null() || self.owner.is_null() {
            return;
        }
        unsafe {
            let source = match com_query_interface(context, &IID_ITF_SOURCE) {
                Ok(source) => source,
                Err(_) => return,
            };
            let mut cookie = TF_INVALID_COOKIE;
            let vt = &*vtbl_of::<ITfSourceVtbl>(source);
            let hr = (vt.advise_sink)(
                source,
                &IID_ITF_TEXT_LAYOUT_SINK,
                layout_sink_ptr(self.owner),
                &mut cookie,
            );
            com_release(source);
            if succeeded(hr) && cookie != TF_INVALID_COOKIE {
                self.layout_context = context;
                self.layout_cookie = cookie;
            }
        }
    }

    fn refresh_context_from_focus(&mut self) -> bool {
        let mut context: RawCom = ptr::null_mut();
        if !self.thread_mgr.is_null() {
            let mut document: RawCom = ptr::null_mut();
            let hr = unsafe {
                let vt = &*vtbl_of::<ITfThreadMgrVtbl>(self.thread_mgr);
                (vt.get_focus)(self.thread_mgr, &mut document)
            };
            if succeeded(hr) && !document.is_null() {
                let hr2 = unsafe {
                    let vt = &*vtbl_of::<ITfDocumentMgrVtbl>(document);
                    (vt.get_top)(document, &mut context)
                };
                unsafe { com_release(document) };
                if !succeeded(hr2) || context.is_null() {
                    context = ptr::null_mut();
                }
            }
        }
        if context == self.context {
            if !context.is_null() {
                unsafe { com_release(context) };
            }
            return false;
        }
        self.unadvise_layout_sink();
        unsafe {
            release_slot(&mut self.context);
            self.context = context;
        }
        if !self.context.is_null() {
            self.advise_layout_sink(self.context);
        }
        true
    }

    fn set_active_context(&mut self, context: RawCom) {
        if context.is_null() || context == self.context {
            return;
        }
        let keep_pending_buffer =
            self.pending_context_flush && !self.engine.buffer().is_empty();
        self.cancel_pending_long_press();
        self.badge_held_vk = 0;
        self.mode_tracker.reset();
        self.unadvise_layout_sink();
        unsafe {
            release_slot(&mut self.composition);
            com_add_ref(context);
            release_slot(&mut self.context);
        }
        self.context = context;
        self.advise_layout_sink(context);
        self.sync_host_window(context);
        if !keep_pending_buffer {
            self.engine.reset();
            self.pending_context_flush = false;
        }
        self.anchor = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        self.has_anchor = false;
        self.capsule.clear_anchor();
        for key in self.eaten_keys.iter_mut() {
            *key = false;
        }
    }

    fn activate(&mut self, thread_mgr: RawCom, client_id: TfClientId) -> HRESULT {
        if self.active {
            self.deactivate();
        }
        if thread_mgr.is_null() {
            return E_INVALIDARG;
        }
        unsafe { com_add_ref(thread_mgr) };
        self.thread_mgr = thread_mgr;
        self.client_id = client_id;

        let assets = unsafe { resolve_asset_directory() };
        if !self.engine.initialize(&assets) {
            self.deactivate();
            return E_FAIL;
        }
        let module = unsafe { module_handle() };
        if !self.window.create(module as *mut c_void, self.host_hwnd) {
            self.deactivate();
            return E_FAIL;
        }
        if self.capsule.hwnd().is_null() {
            let _ = self.capsule.create(module as *mut c_void, self.host_hwnd);
        }
        self.voice_client = VoiceClient::start(self.window.hwnd());

        self.install_runtime_callbacks();
        self.engine.enable_candidate_streaming(&assets);

        if !TRAY_ENSURE_STARTED.swap(true, Ordering::Relaxed) {
            if let Ok(join) = std::thread::Builder::new()
                .name("conime-tray-ensure".to_string())
                .spawn(|| {
                    let _ = config::ensure_tray_running();
                })
            {
                self.tray_thread = Some(join);
            }
        }
        if !FONT_PREWARM_STARTED.swap(true, Ordering::Relaxed) {
            let dpi = unsafe { GetDpiForWindow(self.window.hwnd()) } as i32;
            if let Ok(join) = std::thread::Builder::new()
                .name("conime-font-prewarm".to_string())
                .spawn(move || {
                    prewarm_candidate_font(dpi);
                })
            {
                self.prewarm_thread = Some(join);
            }
        }

        self.active = true;
        self.voice_foreground = false;
        self.voice_hotwords_stamp = voice_hotwords_stamp();
        self.voice_hotwords_present = self.voice_hotwords_stamp.is_some();
        self.refresh_context_from_focus();
        self.sync_host_window(self.context);
        self.voice_foreground = !self.context.is_null() && self.foreground_owns_host();
        self.reload_voice_settings();
        self.set_keyboard_open(true);
        self.sync_input_mode_compartment();
        unsafe {
            self.ensure_langbar_item();
        }
        self.notify_langbar();
        self.update_floating_bar();
        S_OK
    }

    fn is_composing(&self) -> BOOL {
        if self.composition.is_null() {
            0
        } else {
            1
        }
    }

    fn deactivate(&mut self) -> HRESULT {
        if !self.active && self.thread_mgr.is_null() {
            return S_OK;
        }
        self.active = false;
        self.stream_hwnd.store(0, Ordering::Release);
        self.composition_unavailable = false;
        self.composition_fail_count = 0;
        self.pending_context_flush = false;
        self.mode_tracker.reset();
        unsafe {
            self.remove_langbar_item();
        }
        self.cancel_voice_session(false);
        self.release_voice_ui_owner();
        self.capsule.hide();
        self.stop_voice_caret_tracking();
        self.commit_pending_edit();

        if !self.composition.is_null()
            && !self.context.is_null()
            && self.client_id != TF_CLIENTID_NULL
        {
            self.request_edit(&[], &[], false);
        }
        self.cancel_pending_long_press();
        self.badge_held_vk = 0;
        unsafe {
            release_slot(&mut self.composition);
        }
        self.engine.reset();

        self.unadvise_layout_sink();
        unsafe {
            release_slot(&mut self.context);
        }
        self.window.clear_callbacks();
        self.window.hide();
        self.host_hwnd = ptr::null_mut();
        self.keyboard.hide();
        self.keyboard.reset_highlights();
        self.window.set_join_edge(WindowJoinEdge::None);
        self.flush_and_save_voice_learner();
        self.engine.shutdown();
        if let Some(mut client) = self.voice_client.take() {
            client.set_focus(false);
            client.shutdown();
        }
        self.capsule.hide();
        self.capsule.destroy();
        self.floating_bar.hide();
        self.floating_bar.destroy();
        if let Ok(mut queue) = self.stream_queue.lock() {
            queue.clear();
        }
        if let Some(join) = self.tray_thread.take() {
            let _ = join.join();
        }
        // Allow the next activation (possibly in another application) to
        // ensure the tray process is still alive, without blocking this call.
        TRAY_ENSURE_STARTED.store(false, Ordering::Relaxed);
        if let Some(join) = self.prewarm_thread.take() {
            let _ = join.join();
        }
        self.keyboard.destroy();
        self.window.destroy();
        unsafe {
            release_slot(&mut self.thread_mgr);
        }
        self.client_id = TF_CLIENTID_NULL;
        self.anchor = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        self.has_anchor = false;
        for key in self.eaten_keys.iter_mut() {
            *key = false;
        }
        focus_guard::clear_all_tested(&mut self.tested_key_eaten);
        focus_guard::clear_all_tested_seen(&mut self.tested_key_seen);
        self.last_typing_key_ms = 0;
        self.average_key_interval_ms = 300.0;
        self.voice_phase = VoicePhase::Idle;
        self.voice_enabled = false;
        self.voice_foreground = false;
        self.voice_hotkey_held = false;
        self.voice_hotkey_wparam = 0;
        self.voice_companion_ctrl = false;
        self.voice_partial.clear();
        self.voice_stream_hint.clear();
        self.voice_composition = false;
        self.voice_segment_id = 0;
        self.voice_committed_chars = 0;
        self.voice_last_committed.clear();
        S_OK
    }

    fn flush_and_save_voice_learner(&mut self) {
        self.engine.flush_voice_learner();
        let _ = self.engine.save_voice_learner();
        self.voice_hotwords_stamp = voice_hotwords_stamp();
        self.voice_hotwords_present = self.voice_hotwords_stamp.is_some();
    }

    fn on_set_focus(&mut self, foreground: BOOL) -> HRESULT {
        self.voice_foreground = foreground != 0;
        if foreground == 0 {
            self.mode_tracker.reset();
            self.cancel_voice_session(true);
            self.capsule.hide();
            self.floating_bar.hide();
            self.sync_voice_focus();
            self.commit_pending_edit();
            self.cancel_pending_long_press();
            self.badge_held_vk = 0;
            self.engine.cancel_pending_badge();
            self.window.hide();
            self.keyboard.hide();
            self.keyboard.reset_highlights();
            self.flush_and_save_voice_learner();
        } else {
            self.engine.reload_script_mode();
            self.engine.reload_symbol_width();
            let _ = self.refresh_context_from_focus();
            if !self.context.is_null() {
                self.sync_host_window(self.context);
            }
            self.reload_voice_settings();
            self.update_candidate_window();
            self.sync_input_mode_compartment();
            self.notify_langbar();
            self.update_floating_bar();
        }
        S_OK
    }

    fn ensure_key_context(&mut self, context: RawCom) {
        if !context.is_null() {
            self.set_active_context(context);
        } else {
            let _ = self.refresh_context_from_focus();
        }
        if !self.context.is_null() {
            self.sync_host_window(self.context);
        }
        // Key events are only delivered to the focused TSF thread.
        self.voice_foreground = true;
        self.update_floating_bar();
    }

    fn on_test_key_down(
        &mut self,
        context: RawCom,
        wparam: WPARAM,
        lparam: LPARAM,
        eaten: *mut BOOL,
    ) -> HRESULT {
        if eaten.is_null() {
            return E_POINTER;
        }
        unsafe { *eaten = 0 };
        if !self.active || !self.engine.is_initialized() {
            return S_OK;
        }
        focus_guard::note_tested_key(&mut self.tested_key_seen, wparam as u32);
        self.ensure_key_context(context);
        let vk = wparam as u32;
        let repeated = (lparam & (1isize << 30)) != 0;
        if self.is_voice_hotkey(vk, lparam) {
            if repeated
                || self.voice_hotkey_held
                || self.voice_active()
                || matches!(self.voice_phase, VoicePhase::Idle | VoicePhase::Notice)
            {
                focus_guard::mark_tested_key(&mut self.tested_key_eaten, vk);
                unsafe { *eaten = 1 };
            }
            return S_OK;
        }
        if self.is_companion_ctrl(vk, lparam, repeated) {
            focus_guard::mark_tested_key(&mut self.tested_key_eaten, vk);
            unsafe { *eaten = 1 };
            return S_OK;
        }
        if self.voice_active() {
            return S_OK;
        }
        if is_shift_key(vk) {
            focus_guard::mark_tested_key(&mut self.tested_key_eaten, vk);
            unsafe { *eaten = 1 };
            return S_OK;
        }
        let input = Self::build_key_input(vk);
        let handled = self.engine.can_handle(&input);
        if handled {
            focus_guard::mark_tested_key(&mut self.tested_key_eaten, vk);
            if self.context.is_null() {
                // The search host may not expose its real edit context until
                // after the first key. Keep the key buffered in the engine and
                // flush it once focus/context arrives.
                self.pending_context_flush = true;
            }
        }
        unsafe {
            *eaten = if handled { 1 } else { 0 };
        }
        S_OK
    }

    fn on_test_key_up(
        &mut self,
        wparam: WPARAM,
        lparam: LPARAM,
        eaten: *mut BOOL,
    ) -> HRESULT {
        if eaten.is_null() {
            return E_POINTER;
        }
        let vk_num = wparam as u32;
        let vk = wparam as usize;
        let matched = vk < 256 && self.eaten_keys[vk];
        let hotkey_release =
            self.active && self.voice_hotkey_held && self.hotkey_matches_release(vk_num, lparam);
        let shift_pending = self.active
            && self.engine.is_initialized()
            && is_shift_key(vk_num)
            && self.mode_tracker.shift_down();
        unsafe {
            *eaten = if matched || hotkey_release || shift_pending { 1 } else { 0 };
        }
        if self.active
            && !self.voice_active()
            && self.engine.is_initialized()
            && self.engine.has_pending_badge()
            && is_shift_key(vk_num)
        {
            self.commit_pending_badge_on_shift_release(vk_num);
        }
        S_OK
    }

    fn is_long_press_eligible(&self, input: &KeyInput) -> bool {
        if input.ctrl || input.alt || input.shift {
            return false;
        }
        if self.engine.is_symbols_open() || self.engine.is_long_press_open() {
            return false;
        }
        if input.vk == VK_OEM_MINUS && self.engine.is_composing() {
            return false;
        }
        if !self.engine.can_handle(input) {
            return false;
        }
        self.engine.can_long_press(input.vk)
    }

    fn on_long_press_timer(&mut self, timer_id: i32) {
        if !self.active || !self.engine.is_initialized() {
            return;
        }
        if timer_id == VOICE_CARET_TIMER_ID {
            if !self.can_show_voice_ui() {
                if self.voice_phase != VoicePhase::Idle || self.capsule.is_visible() {
                    self.cancel_voice_session(true);
                }
                self.stop_voice_caret_tracking();
                return;
            }
            if !self.claim_voice_ui_owner() {
                if self.voice_phase != VoicePhase::Idle || self.capsule.is_visible() {
                    self.reset_voice_state_locally(true);
                }
                self.stop_voice_caret_tracking();
                return;
            }
            if !self.voice_active()
                && (self.voice_phase != VoicePhase::Notice || !self.capsule.is_visible())
            {
                self.window.stop_timer(VOICE_CARET_TIMER_ID);
                return;
            }
            self.refresh_voice_caret();
            return;
        }
        if timer_id == LONG_PRESS_START_TIMER_ID {
            if !self.long_press_pending {
                return;
            }
            self.window.stop_timer(LONG_PRESS_START_TIMER_ID);
            if !self.engine.begin_long_press(self.long_press_vk) {
                self.long_press_pending = false;
                self.long_press_vk = 0;
                self.long_press_input = KeyInput::default();
                return;
            }
            self.long_press_pending = false;
            self.keyboard.highlight(self.long_press_vk);
            self.window
                .start_timer(LONG_PRESS_CYCLE_TIMER_ID, LONG_PRESS_CYCLE_MS);
            self.update_candidate_window();
            return;
        }
        if timer_id == LONG_PRESS_CYCLE_TIMER_ID {
            if !self.engine.is_long_press_open() {
                self.window.stop_timer(LONG_PRESS_CYCLE_TIMER_ID);
                return;
            }
            self.engine.cycle_long_press(1);
            self.update_candidate_window();
        }
    }

    fn flush_pending_long_press(&mut self) {
        if !self.long_press_pending {
            return;
        }
        self.window.stop_timer(LONG_PRESS_START_TIMER_ID);
        self.long_press_pending = false;
        let pending = self.long_press_input;
        self.long_press_vk = 0;
        self.long_press_input = KeyInput::default();
        if self.engine.can_handle(&pending) {
            self.process_key_input(&pending, false, true);
        }
    }

    fn cancel_pending_long_press(&mut self) {
        self.window.stop_timer(LONG_PRESS_START_TIMER_ID);
        self.window.stop_timer(LONG_PRESS_CYCLE_TIMER_ID);
        self.long_press_pending = false;
        self.long_press_vk = 0;
        self.long_press_input = KeyInput::default();
        self.engine.cancel_long_press();
    }

    fn finish_long_press_and_commit(&mut self) {
        self.window.stop_timer(LONG_PRESS_START_TIMER_ID);
        self.window.stop_timer(LONG_PRESS_CYCLE_TIMER_ID);
        if !self.engine.is_long_press_open() {
            self.long_press_pending = false;
            self.long_press_vk = 0;
            self.long_press_input = KeyInput::default();
            return;
        }
        let before_state = self.engine.get_window_state();
        let previous_buffer = self.engine.buffer().to_vec();
        let input = self.long_press_input;
        self.long_press_pending = false;
        self.long_press_vk = 0;
        let outcome = self.engine.finish_long_press();
        self.long_press_input = KeyInput::default();
        if !outcome.eaten {
            return;
        }
        self.apply_engine_outcome(&input, outcome, &before_state, &previous_buffer, false, false);
    }

    fn process_key_input(&mut self, input: &KeyInput, repeated: bool, record_typing: bool) -> bool {
        let before_state = self.engine.get_window_state();
        let previous_buffer = self.engine.buffer().to_vec();
        let outcome = self.engine.handle_key(input);
        if !outcome.eaten {
            return false;
        }
        self.apply_engine_outcome(input, outcome, &before_state, &previous_buffer, repeated, record_typing);
        true
    }

    fn apply_engine_outcome(
        &mut self,
        input: &KeyInput,
        outcome: EngineOutcome,
        before_state: &WindowState,
        previous_buffer: &[u16],
        repeated: bool,
        record_typing: bool,
    ) {
        let grid_was_visible = before_state.visible;
        let previously_selected = before_state.selected;
        if !outcome.commit_text.is_empty() {
            let text = String::from_utf16_lossy(&outcome.commit_text);
            if !text.is_empty() {
                self.engine.on_manual_commit(&text);
            }
        }

        let is_typing_key = input.vk != VK_BACK
            && input.vk != VK_ESCAPE
            && input.vk != VK_TAB
            && input.vk != VK_LEFT
            && input.vk != VK_RIGHT
            && input.vk != VK_UP
            && input.vk != VK_DOWN
            && input.vk != VK_PRIOR
            && input.vk != VK_NEXT;
        if record_typing && !repeated && is_typing_key {
            self.record_typing_key();
        }

        if !outcome.commit_text.is_empty() {
            self.keyboard.reset_highlights();
            if !outcome.new_buffer.is_empty() && !outcome.badge_input {
                self.keyboard.highlight(input.vk);
            }
        } else if input.vk == VK_BACK && outcome.removed_key != 0 {
            if !outcome.removed_key_still_used {
                self.keyboard.remove_highlight(outcome.removed_key);
            }
        } else {
            if outcome.replaced_key != 0 && !outcome.replaced_key_still_used {
                self.keyboard.remove_highlight(outcome.replaced_key);
            }
            if !outcome.badge_input {
                self.keyboard.highlight(input.vk);
            }
        }

        if !outcome.badge_input {
            self.window.cancel_pending_selection();
        } else {
            self.badge_held_vk = if self.engine.has_pending_badge() {
                self.engine.pending_badge_vk()
            } else {
                0
            };
            if !outcome.badge_commit {
                if self.engine.has_pending_badge() {
                    self.window
                        .start_column_fill(self.engine.pending_badge_column());
                } else {
                    self.window.cancel_pending_selection();
                }
            }
        }

        let mut deferred_commit = false;
        if !outcome.commit_text.is_empty()
            && grid_was_visible
            && outcome.new_buffer.is_empty()
        {
            let mut animation_index = previously_selected;
            let mut badge_column = 0;
            let mut badge_row = 0;
            if outcome.badge_commit {
                badge_column = outcome.badge_column;
                badge_row = outcome.badge_row;
                animation_index = local_index_for_badge(badge_column, badge_row);
            }
            deferred_commit = self.window.start_commit_animation(
                animation_index,
                badge_column,
                badge_row,
                self.typing_speed_factor(),
            );
        }

        let buffer_changed = outcome.new_buffer.as_slice() != previous_buffer;
        let need_edit = !outcome.commit_text.is_empty()
            || buffer_changed
            || (self.composition.is_null() && !outcome.new_buffer.is_empty());
        if deferred_commit {
            self.pending_commit_active = true;
            self.pending_commit_text = outcome.commit_text;
            self.pending_commit_buffer = outcome.new_buffer;
            self.pending_commit_has_buffer = !self.pending_commit_buffer.is_empty();
        } else {
            if need_edit {
                let has_buffer = !outcome.new_buffer.is_empty();
                let commit = outcome.commit_text.clone();
                let buffer = outcome.new_buffer.clone();
                let hr = self.request_edit(&commit, &buffer, has_buffer);
                if succeeded(hr) {
                    self.pending_context_flush = false;
                }
            }
            if self.window.is_commit_animating() {
                let anchor = if self.has_anchor {
                    Some(self.anchor)
                } else {
                    None
                };
                self.window.set_commit_animation_target(anchor.as_ref());
            }
        }
        self.update_candidate_window();
    }

    fn on_key_down(
        &mut self,
        context: RawCom,
        wparam: WPARAM,
        lparam: LPARAM,
        eaten: *mut BOOL,
    ) -> HRESULT {
        if eaten.is_null() {
            return E_POINTER;
        }
        unsafe { *eaten = 0 };
        if !self.active || !self.engine.is_initialized() {
            return S_OK;
        }
        self.ensure_key_context(context);
        let vk_num = wparam as u32;
        let tested_seen = focus_guard::take_tested_key_seen(&mut self.tested_key_seen, vk_num);
        let tested_eaten = focus_guard::take_tested_key(&mut self.tested_key_eaten, vk_num);
        let repeated = (lparam & (1isize << 30)) != 0;
        self.mode_tracker.key_down(vk_num, repeated);
        if self.is_voice_hotkey(vk_num, lparam) {
            if !repeated
                && matches!(self.voice_phase, VoicePhase::Idle | VoicePhase::Notice)
            {
                self.start_voice_session(vk_num);
            }
            if (vk_num as usize) < 256 {
                self.eaten_keys[vk_num as usize] = true;
            }
            focus_guard::clear_tested_key(&mut self.tested_key_eaten, vk_num);
            unsafe { *eaten = 1 };
            return S_OK;
        }
        if self.is_companion_ctrl(vk_num, lparam, repeated) {
            self.voice_companion_ctrl = true;
            if (vk_num as usize) < 256 {
                self.eaten_keys[vk_num as usize] = true;
            }
            focus_guard::clear_tested_key(&mut self.tested_key_eaten, vk_num);
            unsafe { *eaten = 1 };
            return S_OK;
        }
        if self.voice_active() {
            focus_guard::clear_tested_key(&mut self.tested_key_eaten, vk_num);
            return S_OK;
        }
        if vk_num == VK_BACK
            && self.engine.buffer().is_empty()
            && !self.engine.is_symbols_open()
        {
            self.engine.on_backspace();
            focus_guard::clear_tested_key(&mut self.tested_key_eaten, vk_num);
            return S_OK;
        }
        if tested_seen && !tested_eaten {
            // OnTestKeyDown ran and passed this key through to the host, so
            // processing it here would double-insert the input. TSF-aware hosts
            // that call ITfKeystrokeMgr::KeyDown directly never invoke
            // OnTestKeyDown, in which case tested_seen is false and the key
            // is dispatched normally below.
            if is_manual_boundary_key(vk_num) {
                self.engine.on_manual_commit(" ");
            }
            unsafe { *eaten = 0 };
            return S_OK;
        }
        let mut input = Self::build_key_input(vk_num);
        if self.engine.english_input()
            && (b'A' as u32..=b'Z' as u32).contains(&input.vk)
            && (unsafe { GetKeyState(VK_CAPITAL as i32) } as u16 & 1) != 0
        {
            input.shift = !input.shift;
        }

        if (self.long_press_pending || self.engine.is_long_press_open())
            && input.vk == self.long_press_vk
        {
            if (input.vk as usize) < 256 {
                self.eaten_keys[input.vk as usize] = true;
            }
            unsafe { *eaten = 1 };
            return S_OK;
        }
        if repeated && self.badge_held_vk != 0 && input.vk == self.badge_held_vk {
            if (input.vk as usize) < 256 {
                self.eaten_keys[input.vk as usize] = true;
            }
            unsafe { *eaten = 1 };
            return S_OK;
        }

        self.commit_pending_edit();
        self.engine.reload_script_mode();
        self.engine.reload_symbol_width();

        if self.engine.is_long_press_open() && input.vk != self.long_press_vk {
            self.finish_long_press_and_commit();
        }
        if self.long_press_pending && input.vk != self.long_press_vk {
            self.flush_pending_long_press();
        }
        if is_shift_key(input.vk) {
            if (input.vk as usize) < 256 {
                self.eaten_keys[input.vk as usize] = true;
            }
            focus_guard::clear_tested_key(&mut self.tested_key_eaten, input.vk);
            unsafe { *eaten = 1 };
            return S_OK;
        }
        if !self.engine.can_handle(&input) {
            if !input.ctrl && !input.alt && is_manual_boundary_key(input.vk) {
                self.engine.on_manual_commit(" ");
            }
            return S_OK;
        }

        if repeated
            && input.shift
            && input.vk >= b'0' as u32
            && input.vk <= b'9' as u32
            && self.engine.has_pending_badge()
        {
            if (input.vk as usize) < 256 {
                self.eaten_keys[input.vk as usize] = true;
            }
            unsafe { *eaten = 1 };
            return S_OK;
        }

        if self.is_long_press_eligible(&input) {
            self.long_press_pending = true;
            self.long_press_vk = input.vk;
            self.long_press_input = input;
            if (input.vk as usize) < 256 {
                self.eaten_keys[input.vk as usize] = true;
            }
            unsafe { *eaten = 1 };
            self.window
                .start_timer(LONG_PRESS_START_TIMER_ID, LONG_PRESS_DELAY_MS);
            return S_OK;
        }

        if !self.process_key_input(&input, repeated, true) {
            return S_OK;
        }
        if (input.vk as usize) < 256 {
            self.eaten_keys[input.vk as usize] = true;
        }
        unsafe { *eaten = 1 };
        S_OK
    }

    fn on_key_up(
        &mut self,
        wparam: WPARAM,
        lparam: LPARAM,
        eaten: *mut BOOL,
    ) -> HRESULT {
        if eaten.is_null() {
            return E_POINTER;
        }
        let vk_num = wparam as u32;
        let vk = wparam as usize;
        let matched = vk < 256 && self.eaten_keys[vk];
        if matched {
            self.eaten_keys[vk] = false;
        }
        focus_guard::clear_tested_key(&mut self.tested_key_eaten, vk_num);
        focus_guard::clear_tested_key_seen(&mut self.tested_key_seen, vk_num);
        let mut released = false;
        if self.active && self.voice_hotkey_held && self.hotkey_matches_release(vk_num, lparam) {
            self.release_voice_hotkey();
            released = true;
        }
        if vk_num == VK_LCONTROL && self.voice_companion_ctrl {
            self.voice_companion_ctrl = false;
        }
        unsafe { *eaten = if matched || released { 1 } else { 0 } };
        if !self.active {
            self.mode_tracker.reset();
            return S_OK;
        }
        if released || self.voice_active() {
            self.mode_tracker.reset();
            return S_OK;
        }
        let shift_was_down = self.mode_tracker.shift_down();
        let shift_tap = self.mode_tracker.key_up(vk_num);
        if is_shift_key(vk_num) && (shift_was_down || matched) {
            unsafe { *eaten = 1 };
        }

        if self.long_press_pending && wparam as u32 == self.long_press_vk {
            self.commit_pending_edit();
            self.engine.reload_script_mode();
            self.engine.reload_symbol_width();
            self.flush_pending_long_press();
            if vk < 256 && self.badge_held_vk == wparam as u32 {
                self.badge_held_vk = 0;
            }
            return S_OK;
        }
        if self.engine.is_long_press_open() && wparam as u32 == self.long_press_vk {
            self.commit_pending_edit();
            self.engine.reload_script_mode();
            self.engine.reload_symbol_width();
            self.finish_long_press_and_commit();
            if vk < 256 && self.badge_held_vk == wparam as u32 {
                self.badge_held_vk = 0;
            }
            return S_OK;
        }
        if self.engine.has_pending_badge() && is_shift_key(wparam as u32) {
            self.commit_pending_badge_on_shift_release(wparam as u32);
        } else if shift_tap {
            self.toggle_input_mode();
        }
        if vk < 256 && self.badge_held_vk == wparam as u32 {
            self.badge_held_vk = 0;
        }
        S_OK
    }

    fn commit_pending_badge_on_shift_release(&mut self, shift_vk: u32) {
        if !self.engine.has_pending_badge() {
            return;
        }
        self.commit_pending_edit();
        self.engine.reload_script_mode();
        self.engine.reload_symbol_width();
        let pending_vk = self.engine.pending_badge_vk();
        let digit_still_held = pending_vk < 256
            && unsafe { (GetAsyncKeyState(pending_vk as i32) as u16 & 0x8000) != 0 };
        let before_state = self.engine.get_window_state();
        let previous_buffer = self.engine.buffer().to_vec();
        let outcome = self.engine.commit_pending_badge();
        if !outcome.eaten {
            return;
        }
        let mut input = KeyInput::default();
        input.vk = shift_vk;
        self.apply_engine_outcome(&input, outcome, &before_state, &previous_buffer, false, false);
        if digit_still_held {
            self.badge_held_vk = pending_vk;
        }
    }

    fn on_thread_set_focus(&mut self, focus: RawCom) -> HRESULT {
        if focus.is_null() {
            self.voice_foreground = false;
            self.cancel_voice_session(true);
            self.capsule.hide();
            self.floating_bar.hide();
        }
        let mut context: RawCom = ptr::null_mut();
        if !focus.is_null() {
            unsafe {
                let vt = &*vtbl_of::<ITfDocumentMgrVtbl>(focus);
                let _ = (vt.get_top)(focus, &mut context);
            }
        }
        if context != self.context {
            self.composition_unavailable = false;
            self.composition_fail_count = 0;
            let keep_pending_buffer =
                self.pending_context_flush && !self.engine.buffer().is_empty();
            self.mode_tracker.reset();
            self.cancel_voice_session(true);
            self.commit_pending_edit();
            self.cancel_pending_long_press();
            self.badge_held_vk = 0;
            self.unadvise_layout_sink();
            unsafe {
                release_slot(&mut self.composition);
                release_slot(&mut self.context);
            }
            self.context = context;
            if !self.context.is_null() {
                self.advise_layout_sink(self.context);
                self.sync_host_window(self.context);
                if self.foreground_owns_host() {
                    self.voice_foreground = true;
                }
            } else {
                self.voice_foreground = false;
            }
            if !keep_pending_buffer {
                self.engine.reset();
                self.pending_context_flush = false;
            }
            self.anchor = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            self.has_anchor = false;
            self.capsule.clear_anchor();
            for key in self.eaten_keys.iter_mut() {
                *key = false;
            }
            self.sync_voice_focus();
            self.update_candidate_window();
            self.update_floating_bar();
            self.flush_and_save_voice_learner();
        } else if !context.is_null() {
            unsafe { com_release(context) };
            self.sync_voice_focus();
            self.update_floating_bar();
        }
        self.flush_pending_context();
        S_OK
    }

    fn on_push_context(&mut self, context: RawCom) -> HRESULT {
        if !context.is_null() {
            let changed = context != self.context;
            let keep_pending_buffer =
                self.pending_context_flush && !self.engine.buffer().is_empty();
            if changed {
                self.composition_unavailable = false;
                self.composition_fail_count = 0;
                self.cancel_voice_session(true);
                if !keep_pending_buffer {
                    self.commit_pending_edit();
                }
            }
            self.set_active_context(context);
            if changed {
                self.sync_voice_focus();
                self.update_candidate_window();
            }
            self.flush_pending_context();
        }
        S_OK
    }

    fn on_pop_context(&mut self, context: RawCom) -> HRESULT {
        if !context.is_null() && context == self.context {
            self.composition_unavailable = false;
            self.composition_fail_count = 0;
            self.pending_context_flush = false;
            self.mode_tracker.reset();
            self.cancel_voice_session(true);
            self.commit_pending_edit();
            self.cancel_pending_long_press();
            self.badge_held_vk = 0;
            self.unadvise_layout_sink();
            unsafe {
                release_slot(&mut self.composition);
                release_slot(&mut self.context);
            }
            self.engine.reset();
            self.refresh_context_from_focus();
            self.anchor = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            self.has_anchor = false;
            self.capsule.clear_anchor();
            for key in self.eaten_keys.iter_mut() {
                *key = false;
            }
            self.sync_voice_focus();
            self.update_candidate_window();
            self.flush_and_save_voice_learner();
        }
        S_OK
    }

    fn on_composition_terminated(&mut self, composition: RawCom) -> HRESULT {
        if self.voice_active() {
            self.cancel_voice_session(false);
            if let Some(client) = &self.voice_client {
                client.set_focus(false);
            }
        }
        if !composition.is_null() && composition == self.composition {
            unsafe {
                release_slot(&mut self.composition);
            }
            self.commit_pending_edit();
            self.cancel_pending_long_press();
            self.badge_held_vk = 0;
            if self.engine.buffer().is_empty() {
                self.engine.reset();
                for key in self.eaten_keys.iter_mut() {
                    *key = false;
                }
            } else {
                // Restricted hosts (for example the Windows 11 search host)
                // may end our composition right after it starts while switching
                // from the transition frame to the real edit box. Keep the
                // engine buffer and allow the next edit to restart composition
                // instead of permanently disabling it; only repeated
                // start_composition failures fall back to direct insertion.
            }
            self.update_candidate_window();
        }
        S_OK
    }

    fn caret_after_range(&self, context: RawCom, ec: TfEditCookie, range: RawCom) {
        if context.is_null() || range.is_null() {
            return;
        }
        unsafe {
            let mut caret: RawCom = ptr::null_mut();
            let vt = &*vtbl_of::<ITfRangeVtbl>(range);
            if !succeeded((vt.clone)(range, &mut caret)) || caret.is_null() {
                return;
            }
            let cvt = &*vtbl_of::<ITfRangeVtbl>(caret);
            let _ = (cvt.collapse)(caret, ec, TF_ANCHOR_END);
            let selection = TfSelection {
                range: caret,
                style: TfSelectionStyle {
                    ase: TF_AE_NONE,
                    f_interim_char: 0,
                },
            };
            let ctx = &*vtbl_of::<ITfContextVtbl>(context);
            let _ = (ctx.set_selection)(context, ec, 1, &selection);
            com_release(caret);
        }
    }

    fn start_composition(&mut self, context: RawCom, ec: TfEditCookie, text: &[u16]) -> HRESULT {
        if context.is_null() {
            return E_INVALIDARG;
        }
        unsafe {
            let insert = match com_query_interface(context, &IID_ITF_INSERT_AT_SELECTION) {
                Ok(p) => p,
                Err(hr) => return hr,
            };
            let mut range: RawCom = ptr::null_mut();
            let hr = {
                let vt = &*vtbl_of::<ITfInsertAtSelectionVtbl>(insert);
                (vt.insert_text_at_selection)(
                    insert,
                    ec,
                    TF_IAS_QUERYONLY,
                    ptr::null(),
                    0,
                    &mut range,
                )
            };
            if !succeeded(hr) || range.is_null() {
                com_release(insert);
                return if !succeeded(hr) { hr } else { E_FAIL };
            }

            let ctx_comp = match com_query_interface(context, &IID_ITF_CONTEXT_COMPOSITION) {
                Ok(p) => p,
                Err(hr) => {
                    com_release(range);
                    com_release(insert);
                    return hr;
                }
            };

            let mut composition: RawCom = ptr::null_mut();
            let hr = {
                let vt = &*vtbl_of::<ITfContextCompositionVtbl>(ctx_comp);
                (vt.start_composition)(
                    ctx_comp,
                    ec,
                    range,
                    sink_ptr(self.owner),
                    &mut composition,
                )
            };
            com_release(ctx_comp);
            if !succeeded(hr) || composition.is_null() {
                com_release(range);
                com_release(insert);
                return if !succeeded(hr) { hr } else { E_FAIL };
            }
            self.composition = composition;

            if !text.is_empty() {
                let vt = &*vtbl_of::<ITfRangeVtbl>(range);
                let hr = (vt.set_text)(range, ec, 0, text.as_ptr(), text.len() as i32);
                if !succeeded(hr) {
                    self.composition = ptr::null_mut();
                    let cmp_vt = &*vtbl_of::<ITfCompositionVtbl>(composition);
                    let _ = (cmp_vt.end_composition)(composition, ec);
                    com_release(composition);
                    com_release(range);
                    com_release(insert);
                    return hr;
                }
            }
            self.caret_after_range(context, ec, range);
            com_release(range);
            com_release(insert);
            S_OK
        }
    }

    fn update_composition(&mut self, context: RawCom, ec: TfEditCookie, text: &[u16]) -> HRESULT {
        if self.composition.is_null() {
            return E_FAIL;
        }
        unsafe {
            let mut range: RawCom = ptr::null_mut();
            let cmp_vt = &*vtbl_of::<ITfCompositionVtbl>(self.composition);
            let hr = (cmp_vt.get_range)(self.composition, &mut range);
            if !succeeded(hr) || range.is_null() {
                return if !succeeded(hr) { hr } else { E_FAIL };
            }
            let vt = &*vtbl_of::<ITfRangeVtbl>(range);
            let hr = (vt.set_text)(range, ec, 0, text.as_ptr(), text.len() as i32);
            if succeeded(hr) {
                self.caret_after_range(context, ec, range);
            }
            com_release(range);
            hr
        }
    }

    fn finish_composition(&mut self, context: RawCom, ec: TfEditCookie, commit_text: &[u16]) -> HRESULT {
        if self.composition.is_null() {
            return S_OK;
        }
        unsafe {
            let composition = self.composition;
            self.composition = ptr::null_mut();

            let mut range: RawCom = ptr::null_mut();
            let cmp_vt = &*vtbl_of::<ITfCompositionVtbl>(composition);
            let mut text_hr = (cmp_vt.get_range)(composition, &mut range);
            if succeeded(text_hr) && !range.is_null() {
                let vt = &*vtbl_of::<ITfRangeVtbl>(range);
                let text_ptr = if commit_text.is_empty() {
                    ptr::null()
                } else {
                    commit_text.as_ptr()
                };
                text_hr = (vt.set_text)(range, ec, 0, text_ptr, commit_text.len() as i32);
                let _ = (vt.collapse)(range, ec, TF_ANCHOR_END);
            }
            let end_hr = (cmp_vt.end_composition)(composition, ec);
            if !range.is_null() {
                if !context.is_null() {
                    let selection = TfSelection {
                        range,
                        style: TfSelectionStyle {
                            ase: TF_AE_NONE,
                            f_interim_char: 0,
                        },
                    };
                    let ctx = &*vtbl_of::<ITfContextVtbl>(context);
                    let _ = (ctx.set_selection)(context, ec, 1, &selection);
                }
                com_release(range);
            }
            com_release(composition);
            if !succeeded(text_hr) {
                text_hr
            } else {
                end_hr
            }
        }
    }

    fn insert_text_at_selection(&self, context: RawCom, ec: TfEditCookie, text: &[u16]) -> HRESULT {
        if context.is_null() {
            return E_INVALIDARG;
        }
        unsafe {
            let insert = match com_query_interface(context, &IID_ITF_INSERT_AT_SELECTION) {
                Ok(p) => p,
                Err(hr) => return hr,
            };
            let mut range: RawCom = ptr::null_mut();
            let hr = {
                let vt = &*vtbl_of::<ITfInsertAtSelectionVtbl>(insert);
                (vt.insert_text_at_selection)(
                    insert,
                    ec,
                    0,
                    text.as_ptr(),
                    text.len() as i32,
                    &mut range,
                )
            };
            if succeeded(hr) && !range.is_null() {
                let vt = &*vtbl_of::<ITfRangeVtbl>(range);
                let _ = (vt.collapse)(range, ec, TF_ANCHOR_END);
                let selection = TfSelection {
                    range,
                    style: TfSelectionStyle {
                        ase: TF_AE_NONE,
                        f_interim_char: 0,
                    },
                };
                let ctx = &*vtbl_of::<ITfContextVtbl>(context);
                let _ = (ctx.set_selection)(context, ec, 1, &selection);
            }
            if !range.is_null() {
                com_release(range);
            }
            com_release(insert);
            hr
        }
    }

    fn apply_edit_session(
        &mut self,
        ec: TfEditCookie,
        context: RawCom,
        commit_text: &[u16],
        buffer: &[u16],
        has_buffer: bool,
    ) {
        if context.is_null() {
            return;
        }
        if self.composition_unavailable {
            if !commit_text.is_empty() {
                self.insert_text_at_selection(context, ec, commit_text);
            }
            self.update_anchor(context, ec);
            return;
        }
        let had_composition = !self.composition.is_null();
        let has_commit = !commit_text.is_empty();

        if had_composition && has_buffer && !has_commit {
            self.update_composition(context, ec, buffer);
        } else {
            if had_composition {
                self.finish_composition(context, ec, commit_text);
            } else if has_commit {
                self.insert_text_at_selection(context, ec, commit_text);
            }
            if has_buffer {
                let hr = self.start_composition(context, ec, buffer);
                let unavailable = focus_guard::note_composition_start(
                    &mut self.composition_fail_count,
                    succeeded(hr),
                );
                if unavailable {
                    self.composition_unavailable = true;
                }
            }
        }
        self.update_anchor(context, ec);
    }

    fn update_anchor(&mut self, context: RawCom, ec: TfEditCookie) {
        self.has_anchor = false;
        let mut range: RawCom = ptr::null_mut();
        if !self.composition.is_null() {
            unsafe {
                let vt = &*vtbl_of::<ITfCompositionVtbl>(self.composition);
                let _ = (vt.get_range)(self.composition, &mut range);
            }
        }
        let mut owned_selection_range = false;
        if range.is_null() && !context.is_null() {
            let mut selection = TfSelection::default();
            let mut fetched: u32 = 0;
            let hr = unsafe {
                let ctx = &*vtbl_of::<ITfContextVtbl>(context);
                (ctx.get_selection)(
                    context,
                    ec,
                    TF_DEFAULT_SELECTION,
                    1,
                    &mut selection,
                    &mut fetched,
                )
            };
            if succeeded(hr) && fetched > 0 && !selection.range.is_null() {
                range = selection.range;
                owned_selection_range = true;
            } else if !selection.range.is_null() {
                unsafe { com_release(selection.range) };
            }
        }
        if let Some(rect) =
            unsafe { resolve_anchor_rect(context, ec, range, self.host_hwnd) }
        {
            self.anchor = rect;
            self.has_anchor = true;
            self.capsule.set_anchor(Some(&rect));
        }
        if owned_selection_range && !range.is_null() {
            unsafe { com_release(range) };
        }
    }

    fn update_live_anchor(&mut self, context: RawCom, ec: TfEditCookie) {
        let mut range: RawCom = ptr::null_mut();
        let mut owned_range = false;
        if !self.composition.is_null() {
            unsafe {
                let mut composition_range: RawCom = ptr::null_mut();
                let vt = &*vtbl_of::<ITfCompositionVtbl>(self.composition);
                let hr = (vt.get_range)(self.composition, &mut composition_range);
                if succeeded(hr) && !composition_range.is_null() {
                    let range_vt = &*vtbl_of::<ITfRangeVtbl>(composition_range);
                    let _ = (range_vt.collapse)(composition_range, ec, TF_ANCHOR_END);
                    range = composition_range;
                    owned_range = true;
                }
            }
        }
        if range.is_null() && !context.is_null() {
            let mut selection = TfSelection::default();
            let mut fetched: u32 = 0;
            let hr = unsafe {
                let ctx = &*vtbl_of::<ITfContextVtbl>(context);
                (ctx.get_selection)(
                    context,
                    ec,
                    TF_DEFAULT_SELECTION,
                    1,
                    &mut selection,
                    &mut fetched,
                )
            };
            let selected = succeeded(hr) && fetched > 0 && !selection.range.is_null();
            if selected {
                unsafe {
                    let vt = &*vtbl_of::<ITfRangeVtbl>(selection.range);
                    let _ = (vt.collapse)(selection.range, ec, TF_ANCHOR_END);
                }
                range = selection.range;
                owned_range = true;
            } else if !selection.range.is_null() {
                unsafe { com_release(selection.range) };
            }
        }
        if let Some(rect) = unsafe { resolve_anchor_rect(context, ec, range, self.host_hwnd) } {
            self.anchor = rect;
            self.has_anchor = true;
            self.capsule.set_anchor(Some(&rect));
        }
        if owned_range && !range.is_null() {
            unsafe { com_release(range) };
        }
    }

    fn record_typing_key(&mut self) {
        let now = unsafe { GetTickCount64() };
        if self.last_typing_key_ms != 0 && now > self.last_typing_key_ms {
            let interval = (now - self.last_typing_key_ms) as f64;
            let interval = interval.clamp(20.0, 2000.0);
            self.average_key_interval_ms =
                self.average_key_interval_ms * 0.65 + interval * 0.35;
        }
        self.last_typing_key_ms = now;
    }

    fn typing_speed_factor(&self) -> f64 {
        let factor = (450.0 - self.average_key_interval_ms) / (450.0 - 80.0);
        factor.clamp(0.0, 1.0)
    }

    fn commit_pending_edit(&mut self) {
        if !self.pending_commit_active {
            return;
        }
        self.pending_commit_active = false;
        let commit_text = std::mem::take(&mut self.pending_commit_text);
        let buffer = std::mem::take(&mut self.pending_commit_buffer);
        let has_buffer = self.pending_commit_has_buffer;
        self.pending_commit_has_buffer = false;
        self.request_edit(&commit_text, &buffer, has_buffer);
        if self.window.is_commit_animating() {
            let anchor = if self.has_anchor {
                Some(self.anchor)
            } else {
                None
            };
            self.window.set_commit_animation_target(anchor.as_ref());
        }
    }

    fn update_candidate_window(&mut self) {
        if !self.active || self.window.hwnd().is_null() {
            self.engine.cancel_pending_badge();
            self.window.cancel_pending_selection();
            self.window.hide();
            self.keyboard.hide();
            self.keyboard.reset_highlights();
            self.window.set_join_edge(WindowJoinEdge::None);
            return;
        }
        let state = self.engine.get_window_state();
        self.keyboard.set_animation_enabled(self.window.animations_enabled());
        if !state.visible {
            self.engine.cancel_pending_badge();
            if self.window.is_commit_animating() {
                // The commit animation still drives the candidate grid and the
                // virtual keyboard; the window hides them together when the
                // sprite launches so the UI does not flash away mid-animation.
                return;
            }
            self.keyboard.hide();
            self.keyboard.reset_highlights();
            self.window.set_join_edge(WindowJoinEdge::None);
            self.window.cancel_pending_selection();
            self.window.hide();
            let _ = self.engine.save_voice_learner();
            return;
        }
        let show_keyboard = config::load_show_virtual_keyboard();
        self.window.set_header_visible(!show_keyboard);
        let anchor = self.anchor;
        let anchor_ref = if self.has_anchor { Some(&anchor) } else { None };
        self.window.update(&state, anchor_ref);
        self.keyboard.set_animation_enabled(self.window.animations_enabled());
        if show_keyboard && !self.keyboard.hwnd().is_null() {
            let mut candidate = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if unsafe { GetWindowRect(self.window.hwnd(), &mut candidate) } != 0 {
                let dpi = unsafe { GetDpiForWindow(self.window.hwnd()) } as i32;
                let keyboard_height =
                    self.keyboard
                        .height_for(candidate.right - candidate.left, dpi);
                self.window.set_reserved_above(keyboard_height);
            }
        } else {
            self.window.set_reserved_above(0);
        }
        self.update_virtual_keyboard(&state);
    }

    fn drain_candidate_stream(&mut self) {
        if !self.active {
            if let Ok(mut queue) = self.stream_queue.lock() {
                queue.clear();
            }
            return;
        }
        let mut changed = false;
        loop {
            let next = match self.stream_queue.lock() {
                Ok(mut queue) => queue.pop_front(),
                Err(_) => None,
            };
            let Some(batch) = next else { break };
            if self.engine.apply_stream_batch(batch) {
                changed = true;
            }
        }
        if changed {
            self.update_candidate_window();
        }
        self.drain_voice_events();
    }

    fn update_virtual_keyboard(&mut self, state: &WindowState) {
        if !config::load_show_virtual_keyboard() {
            if !self.keyboard.hwnd().is_null() {
                self.keyboard.hide();
            }
            self.window.set_join_edge(WindowJoinEdge::None);
            return;
        }
        let module = unsafe { module_handle() };
        if !self
            .keyboard
            .ensure_created_for_host(module as *mut c_void, self.host_hwnd)
        {
            self.window.set_join_edge(WindowJoinEdge::None);
            return;
        }
        let mut candidate = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if self.window.hwnd().is_null()
            || unsafe { IsWindowVisible(self.window.hwnd()) } == 0
            || unsafe { GetWindowRect(self.window.hwnd(), &mut candidate) } == 0
        {
            self.keyboard.hide();
            self.window.set_join_edge(WindowJoinEdge::None);
            return;
        }
        let dpi = unsafe { GetDpiForWindow(self.window.hwnd()) } as i32;
        self.keyboard.show(
            &candidate,
            dpi,
            &state.title,
            state.page,
            state.page_count,
        );
        match self.keyboard.attachment() {
            Attachment::Above => self.window.set_join_edge(WindowJoinEdge::Top),
            _ => self.window.set_join_edge(WindowJoinEdge::None),
        }
    }

    fn on_item_clicked(&mut self, index: i32) {
        let before = self.engine.get_window_state();
        let outcome = self.engine.commit_at(index);
        if !outcome.eaten {
            return;
        }
        if !outcome.commit_text.is_empty() {
            let text = String::from_utf16_lossy(&outcome.commit_text);
            if !text.is_empty() {
                self.engine.on_manual_commit(&text);
            }
            self.keyboard.reset_highlights();
        }
        if !outcome.commit_text.is_empty() && before.visible && outcome.new_buffer.is_empty() {
            self.window
                .start_commit_animation(index, 0, 0, self.typing_speed_factor());
        }
        let has_buffer = !outcome.new_buffer.is_empty();
        let commit = outcome.commit_text.clone();
        let buffer = outcome.new_buffer.clone();
        self.request_edit(&commit, &buffer, has_buffer);
        if self.window.is_commit_animating() {
            let anchor = if self.has_anchor {
                Some(self.anchor)
            } else {
                None
            };
            self.window.set_commit_animation_target(anchor.as_ref());
        }
        self.update_candidate_window();
    }
}

unsafe fn add_ref_object(object: *mut ServiceObject) -> u32 {
    if object.is_null() {
        return 0;
    }
    let count = (*object).refs.get().wrapping_add(1);
    (*object).refs.set(count);
    count
}

unsafe fn release_object(object: *mut ServiceObject) -> u32 {
    if object.is_null() {
        return 0;
    }
    let current = (*object).refs.get();
    if current == 0 {
        return 0;
    }
    let count = current - 1;
    (*object).refs.set(count);
    if count == 0 {
        (*object).dropping.set(true);
        let inner = &mut *(*object).inner.get();
        inner.deactivate();
        LIVE_OBJECTS.fetch_sub(1, Ordering::SeqCst);
        drop(Box::from_raw(object));
    }
    count
}

unsafe fn root_owner_hwnd(hwnd: HWND) -> HWND {
    if hwnd.is_null() {
        return hwnd;
    }
    let root = GetAncestor(hwnd, GA_ROOT);
    if root.is_null() {
        hwnd
    } else {
        root
    }
}

unsafe fn context_view_hwnd(context: RawCom) -> HWND {
    if !context.is_null() {
        let mut view: RawCom = ptr::null_mut();
        let ctx = &*vtbl_of::<ITfContextVtbl>(context);
        let hr = (ctx.get_active_view)(context, &mut view);
        if succeeded(hr) && !view.is_null() {
            let mut hwnd: HWND = ptr::null_mut();
            let view_vt = &*vtbl_of::<ITfContextViewVtbl>(view);
            let wnd_hr = (view_vt.get_wnd)(view, &mut hwnd);
            com_release(view);
            if succeeded(wnd_hr) && !hwnd.is_null() {
                return root_owner_hwnd(hwnd);
            }
        } else if !view.is_null() {
            com_release(view);
        }
    }
    let focus = GetFocus();
    if !focus.is_null() {
        return root_owner_hwnd(focus);
    }
    GetForegroundWindow()
}

unsafe fn request_edit_impl(
    service: *mut ServiceObject,
    context: RawCom,
    client_id: TfClientId,
    commit: &[u16],
    buffer: &[u16],
    has_buffer: bool,
) -> HRESULT {
    if context.is_null() || client_id == TF_CLIENTID_NULL {
        return E_FAIL;
    }
    let ctx_vt = &*vtbl_of::<ITfContextVtbl>(context);
    let session = EditSession::create(
        service,
        context,
        commit.to_vec(),
        buffer.to_vec(),
        has_buffer,
    );
    let mut session_result: HRESULT = S_OK;
    let hr = (ctx_vt.request_edit_session)(
        context,
        client_id,
        session as RawCom,
        TF_ES_SYNC | TF_ES_READWRITE,
        &mut session_result,
    );
    com_release(session as RawCom);
    let mut result = if succeeded(hr) && !succeeded(session_result) {
        session_result
    } else {
        hr
    };

    if !succeeded(result) {
        let async_session = EditSession::create(
            service,
            context,
            commit.to_vec(),
            buffer.to_vec(),
            has_buffer,
        );
        let mut async_result: HRESULT = S_OK;
        let async_hr = (ctx_vt.request_edit_session)(
            context,
            client_id,
            async_session as RawCom,
            TF_ES_ASYNCDONTCARE | TF_ES_READWRITE,
            &mut async_result,
        );
        com_release(async_session as RawCom);
        if succeeded(async_hr) {
            result = S_OK;
        }
    }
    result
}

unsafe fn request_caret_refresh_impl(
    service: *mut ServiceObject,
    context: RawCom,
    client_id: TfClientId,
) -> HRESULT {
    if context.is_null() || client_id == TF_CLIENTID_NULL {
        return E_FAIL;
    }
    let ctx_vt = &*vtbl_of::<ITfContextVtbl>(context);
    let session = CaretSession::create(service, context);
    let mut session_result: HRESULT = S_OK;
    let hr = (ctx_vt.request_edit_session)(
        context,
        client_id,
        session as RawCom,
        TF_ES_SYNC | TF_ES_READ,
        &mut session_result,
    );
    com_release(session as RawCom);
    let mut result = if succeeded(hr) && !succeeded(session_result) {
        session_result
    } else {
        hr
    };
    if !succeeded(result) {
        let async_session = CaretSession::create(service, context);
        let mut async_result: HRESULT = S_OK;
        let async_hr = (ctx_vt.request_edit_session)(
            context,
            client_id,
            async_session as RawCom,
            TF_ES_ASYNCDONTCARE | TF_ES_READ,
            &mut async_result,
        );
        com_release(async_session as RawCom);
        if succeeded(async_hr) {
            result = S_OK;
        }
    }
    result
}

unsafe fn request_layout_refresh_impl(
    service: *mut ServiceObject,
    context: RawCom,
    client_id: TfClientId,
) -> HRESULT {
    if context.is_null() || client_id == TF_CLIENTID_NULL {
        return E_FAIL;
    }
    let ctx_vt = &*vtbl_of::<ITfContextVtbl>(context);
    let session = CaretSession::create(service, context);
    let mut session_result: HRESULT = S_OK;
    let hr = (ctx_vt.request_edit_session)(
        context,
        client_id,
        session as RawCom,
        TF_ES_ASYNCDONTCARE | TF_ES_READ,
        &mut session_result,
    );
    com_release(session as RawCom);
    if succeeded(hr) && !succeeded(session_result) {
        session_result
    } else {
        hr
    }
}

// ---------------------------------------------------------------- EditSession vtable

unsafe extern "system" fn edit_session_qi(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = ptr::null_mut();
    if riid.is_null() {
        return E_POINTER;
    }
    let iid = &*riid;
    if guid_eq(iid, &IID_IUNKNOWN) || guid_eq(iid, &IID_ITF_EDIT_SESSION) {
        let session = this as *mut EditSession;
        (*session).refs.set((*session).refs.get() + 1);
        *ppv = this;
        S_OK
    } else {
        E_NOINTERFACE
    }
}

unsafe extern "system" fn edit_session_add_ref(this: RawCom) -> u32 {
    let session = this as *mut EditSession;
    let count = (*session).refs.get() + 1;
    (*session).refs.set(count);
    count
}

unsafe extern "system" fn edit_session_release(this: RawCom) -> u32 {
    let session = this as *mut EditSession;
    let current = (*session).refs.get();
    if current == 0 {
        return 0;
    }
    let count = current - 1;
    (*session).refs.set(count);
    if count == 0 {
        let service = (*session).service;
        let context = (*session).context;
        drop(Box::from_raw(session));
        if !context.is_null() {
            com_release(context);
        }
        if !service.is_null() {
            release_object(service);
        }
    }
    count
}

unsafe extern "system" fn edit_session_do(this: RawCom, ec: TfEditCookie) -> HRESULT {
    let session = this as *mut EditSession;
    let service = (*session).service;
    if !service.is_null() {
        let inner = &mut *(*service).inner.get();
        let context = (*session).context;
        let commit = &(*session).commit;
        let buffer = &(*session).buffer;
        let has_buffer = (*session).has_buffer;
        inner.sync_host_window(context);
        inner.apply_edit_session(ec, context, commit, buffer, has_buffer);
        inner.update_candidate_window();
    }
    S_OK
}

static EDIT_SESSION_VTBL: ITfEditSessionVtbl = ITfEditSessionVtbl {
    query_interface: edit_session_qi,
    add_ref: edit_session_add_ref,
    release: edit_session_release,
    do_edit_session: edit_session_do,
};

#[repr(C)]
struct CaretSession {
    vtbl: *const ITfEditSessionVtbl,
    refs: Cell<u32>,
    service: *mut ServiceObject,
    context: RawCom,
}

impl CaretSession {
    unsafe fn create(service: *mut ServiceObject, context: RawCom) -> *mut CaretSession {
        add_ref_object(service);
        com_add_ref(context);
        Box::into_raw(Box::new(CaretSession {
            vtbl: &CARET_SESSION_VTBL,
            refs: Cell::new(1),
            service,
            context,
        }))
    }
}

unsafe extern "system" fn caret_session_qi(
    this: RawCom,
    riid: *const GUID,
    ppv: *mut RawCom,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = ptr::null_mut();
    if riid.is_null() {
        return E_POINTER;
    }
    let iid = &*riid;
    if guid_eq(iid, &IID_IUNKNOWN) || guid_eq(iid, &IID_ITF_EDIT_SESSION) {
        let session = this as *mut CaretSession;
        (*session).refs.set((*session).refs.get() + 1);
        *ppv = this;
        S_OK
    } else {
        E_NOINTERFACE
    }
}

unsafe extern "system" fn caret_session_add_ref(this: RawCom) -> u32 {
    let session = this as *mut CaretSession;
    let count = (*session).refs.get() + 1;
    (*session).refs.set(count);
    count
}

unsafe extern "system" fn caret_session_release(this: RawCom) -> u32 {
    let session = this as *mut CaretSession;
    let current = (*session).refs.get();
    if current == 0 {
        return 0;
    }
    let count = current - 1;
    (*session).refs.set(count);
    if count == 0 {
        let service = (*session).service;
        let context = (*session).context;
        drop(Box::from_raw(session));
        if !context.is_null() {
            com_release(context);
        }
        if !service.is_null() {
            release_object(service);
        }
    }
    count
}

unsafe extern "system" fn caret_session_do(this: RawCom, ec: TfEditCookie) -> HRESULT {
    let session = this as *mut CaretSession;
    let service = (*session).service;
    let context = (*session).context;
    if !service.is_null() {
        let inner = &mut *(*service).inner.get();
        if inner.active {
            inner.sync_host_window(context);
            inner.update_live_anchor(context, ec);
            if inner.engine.get_window_state().visible {
                inner.update_candidate_window();
            }
        }
    }
    S_OK
}

static CARET_SESSION_VTBL: ITfEditSessionVtbl = ITfEditSessionVtbl {
    query_interface: caret_session_qi,
    add_ref: caret_session_add_ref,
    release: caret_session_release,
    do_edit_session: caret_session_do,
};

// ---------------------------------------------------------------- IConimeImpl vtable

unsafe extern "system" fn impl_qi(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = ptr::null_mut();
    if riid.is_null() {
        return E_POINTER;
    }
    let iid = &*riid;
    let object = this as *mut ServiceObject;
    if guid_eq(iid, &IID_IUNKNOWN) || guid_eq(iid, &IID_CONIME_IMPL) {
        add_ref_object(object);
        *ppv = this;
        S_OK
    } else if guid_eq(iid, &IID_ITF_COMPOSITION_SINK) {
        add_ref_object(object);
        *ppv = sink_ptr(object);
        S_OK
    } else {
        E_NOINTERFACE
    }
}

unsafe extern "system" fn impl_add_ref(this: RawCom) -> u32 {
    add_ref_object(this as *mut ServiceObject)
}

unsafe extern "system" fn impl_release(this: RawCom) -> u32 {
    release_object(this as *mut ServiceObject)
}

unsafe extern "system" fn impl_activate(
    this: RawCom,
    thread_mgr: RawCom,
    client_id: TfClientId,
) -> HRESULT {
    let object = this as *mut ServiceObject;
    let inner = &mut *(*object).inner.get();
    inner.activate(thread_mgr, client_id)
}

unsafe extern "system" fn impl_deactivate(this: RawCom) -> HRESULT {
    let object = this as *mut ServiceObject;
    let inner = &mut *(*object).inner.get();
    inner.deactivate()
}

unsafe extern "system" fn impl_is_composing(this: RawCom) -> BOOL {
    let object = this as *mut ServiceObject;
    let inner = &mut *(*object).inner.get();
    inner.is_composing()
}

unsafe extern "system" fn impl_on_set_focus(this: RawCom, foreground: BOOL) -> HRESULT {
    let object = this as *mut ServiceObject;
    let inner = &mut *(*object).inner.get();
    inner.on_set_focus(foreground)
}

unsafe extern "system" fn impl_on_test_key_down(
    this: RawCom,
    context: RawCom,
    wparam: WPARAM,
    lparam: LPARAM,
    eaten: *mut BOOL,
) -> HRESULT {
    let object = this as *mut ServiceObject;
    let inner = &mut *(*object).inner.get();
    inner.on_test_key_down(context, wparam, lparam, eaten)
}

unsafe extern "system" fn impl_on_test_key_up(
    this: RawCom,
    _context: RawCom,
    wparam: WPARAM,
    lparam: LPARAM,
    eaten: *mut BOOL,
) -> HRESULT {
    let object = this as *mut ServiceObject;
    let inner = &mut *(*object).inner.get();
    inner.on_test_key_up(wparam, lparam, eaten)
}

unsafe extern "system" fn impl_on_key_down(
    this: RawCom,
    context: RawCom,
    wparam: WPARAM,
    lparam: LPARAM,
    eaten: *mut BOOL,
) -> HRESULT {
    let object = this as *mut ServiceObject;
    let inner = &mut *(*object).inner.get();
    inner.on_key_down(context, wparam, lparam, eaten)
}

unsafe extern "system" fn impl_on_key_up(
    this: RawCom,
    _context: RawCom,
    wparam: WPARAM,
    lparam: LPARAM,
    eaten: *mut BOOL,
) -> HRESULT {
    let object = this as *mut ServiceObject;
    let inner = &mut *(*object).inner.get();
    inner.on_key_up(wparam, lparam, eaten)
}

unsafe extern "system" fn impl_on_preserved_key(
    this: RawCom,
    _context: RawCom,
    _guid: *const GUID,
    eaten: *mut BOOL,
) -> HRESULT {
    if eaten.is_null() {
        return E_POINTER;
    }
    *eaten = 0;
    let _ = this;
    S_OK
}

unsafe extern "system" fn impl_on_init_document_mgr(
    _this: RawCom,
    _document_mgr: RawCom,
) -> HRESULT {
    S_OK
}

unsafe extern "system" fn impl_on_uninit_document_mgr(
    _this: RawCom,
    _document_mgr: RawCom,
) -> HRESULT {
    S_OK
}

unsafe extern "system" fn impl_on_thread_set_focus(
    this: RawCom,
    focus: RawCom,
    _previous: RawCom,
) -> HRESULT {
    let object = this as *mut ServiceObject;
    let inner = &mut *(*object).inner.get();
    inner.on_thread_set_focus(focus)
}

unsafe extern "system" fn impl_on_push_context(this: RawCom, context: RawCom) -> HRESULT {
    let object = this as *mut ServiceObject;
    let inner = &mut *(*object).inner.get();
    inner.on_push_context(context)
}

unsafe extern "system" fn impl_on_pop_context(this: RawCom, context: RawCom) -> HRESULT {
    let object = this as *mut ServiceObject;
    let inner = &mut *(*object).inner.get();
    inner.on_pop_context(context)
}

unsafe extern "system" fn impl_on_composition_terminated(
    this: RawCom,
    _ec: TfEditCookie,
    composition: RawCom,
) -> HRESULT {
    let object = this as *mut ServiceObject;
    let inner = &mut *(*object).inner.get();
    inner.on_composition_terminated(composition)
}

static IMPL_VTBL: IConimeImplVtbl = IConimeImplVtbl {
    query_interface: impl_qi,
    add_ref: impl_add_ref,
    release: impl_release,
    activate: impl_activate,
    deactivate: impl_deactivate,
    is_composing: impl_is_composing,
    on_set_focus: impl_on_set_focus,
    on_test_key_down: impl_on_test_key_down,
    on_test_key_up: impl_on_test_key_up,
    on_key_down: impl_on_key_down,
    on_key_up: impl_on_key_up,
    on_preserved_key: impl_on_preserved_key,
    on_init_document_mgr: impl_on_init_document_mgr,
    on_uninit_document_mgr: impl_on_uninit_document_mgr,
    on_thread_set_focus: impl_on_thread_set_focus,
    on_push_context: impl_on_push_context,
    on_pop_context: impl_on_pop_context,
    on_composition_terminated: impl_on_composition_terminated,
};

// ---------------------------------------------------------------- ITfCompositionSink vtable

unsafe extern "system" fn sink_qi(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = ptr::null_mut();
    if riid.is_null() {
        return E_POINTER;
    }
    let iid = &*riid;
    let object = object_from_sink(this);
    if guid_eq(iid, &IID_IUNKNOWN) || guid_eq(iid, &IID_CONIME_IMPL) {
        add_ref_object(object);
        *ppv = object as RawCom;
        S_OK
    } else if guid_eq(iid, &IID_ITF_COMPOSITION_SINK) {
        add_ref_object(object);
        *ppv = this;
        S_OK
    } else {
        E_NOINTERFACE
    }
}

unsafe extern "system" fn sink_add_ref(this: RawCom) -> u32 {
    add_ref_object(object_from_sink(this))
}

unsafe extern "system" fn sink_release(this: RawCom) -> u32 {
    release_object(object_from_sink(this))
}

unsafe extern "system" fn sink_on_composition_terminated(
    this: RawCom,
    _ec: TfEditCookie,
    composition: RawCom,
) -> HRESULT {
    let object = object_from_sink(this);
    let inner = &mut *(*object).inner.get();
    inner.on_composition_terminated(composition)
}

static SINK_VTBL: ITfCompositionSinkVtbl = ITfCompositionSinkVtbl {
    query_interface: sink_qi,
    add_ref: sink_add_ref,
    release: sink_release,
    on_composition_terminated: sink_on_composition_terminated,
};

// ---------------------------------------------------------------- ITfTextLayoutSink vtable

unsafe extern "system" fn layout_sink_qi(
    this: RawCom,
    riid: *const GUID,
    ppv: *mut RawCom,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = ptr::null_mut();
    if riid.is_null() {
        return E_POINTER;
    }
    let iid = &*riid;
    if guid_eq(iid, &IID_IUNKNOWN) || guid_eq(iid, &IID_ITF_TEXT_LAYOUT_SINK) {
        add_ref_object(object_from_layout_sink(this));
        *ppv = this;
        S_OK
    } else {
        E_NOINTERFACE
    }
}

unsafe extern "system" fn layout_sink_add_ref(this: RawCom) -> u32 {
    add_ref_object(object_from_layout_sink(this))
}

unsafe extern "system" fn layout_sink_release(this: RawCom) -> u32 {
    release_object(object_from_layout_sink(this))
}

unsafe extern "system" fn layout_sink_on_layout_change(
    this: RawCom,
    context: RawCom,
    layout_code: u32,
    _view: RawCom,
) -> HRESULT {
    let object = object_from_layout_sink(this);
    let inner = &mut *(*object).inner.get();
    if !inner.active
        || context.is_null()
        || context != inner.context
        || layout_code == TF_LC_DESTROY
    {
        return S_OK;
    }
    if inner.engine.buffer().is_empty() && !inner.voice_active() {
        return S_OK;
    }
    let client_id = inner.client_id;
    let _ = request_layout_refresh_impl(object, context, client_id);
    S_OK
}

static LAYOUT_SINK_VTBL: ITfTextLayoutSinkVtbl = ITfTextLayoutSinkVtbl {
    query_interface: layout_sink_qi,
    add_ref: layout_sink_add_ref,
    release: layout_sink_release,
    on_layout_change: layout_sink_on_layout_change,
};

// ---------------------------------------------------------------- ITfLangBarItemButton / ITfSource vtable

unsafe extern "system" fn langbar_button_qi(
    this: RawCom,
    riid: *const GUID,
    ppv: *mut RawCom,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = ptr::null_mut();
    if riid.is_null() {
        return E_POINTER;
    }
    let iid = &*riid;
    let item = this as *mut LangBarItem;
    if guid_eq(iid, &IID_IUNKNOWN)
        || guid_eq(iid, &IID_ITF_LANGBAR_ITEM)
        || guid_eq(iid, &IID_ITF_LANGBAR_ITEM_BUTTON)
    {
        langbar_add_ref(item);
        *ppv = this;
        S_OK
    } else if guid_eq(iid, &IID_ITF_SOURCE) {
        langbar_add_ref(item);
        *ppv = langbar_source_ptr(item);
        S_OK
    } else {
        E_NOINTERFACE
    }
}

unsafe extern "system" fn langbar_button_add_ref(this: RawCom) -> u32 {
    langbar_add_ref(this as *mut LangBarItem)
}

unsafe extern "system" fn langbar_button_release(this: RawCom) -> u32 {
    langbar_release(this as *mut LangBarItem)
}

unsafe extern "system" fn langbar_get_info(
    _this: RawCom,
    info: *mut TfLangBarItemInfo,
) -> HRESULT {
    if info.is_null() {
        return E_POINTER;
    }
    let info = &mut *info;
    info.clsid_service = CLSID_CONIME_TEXT_SERVICE;
    info.guid_item = GUID_LBI_INPUTMODE;
    info.dw_style = TF_LBI_STYLE_BTN_BUTTON | TF_LBI_STYLE_SHOWNINTRAY;
    info.ul_sort = 0;
    info.sz_description = [0; TF_LBI_DESC_MAXLEN];
    let description: Vec<u16> = "Conime 注音输入法"
        .encode_utf16()
        .take(TF_LBI_DESC_MAXLEN - 1)
        .collect();
    info.sz_description[..description.len()].copy_from_slice(&description);
    S_OK
}

unsafe extern "system" fn langbar_get_status(_this: RawCom, status: *mut u32) -> HRESULT {
    if status.is_null() {
        return E_POINTER;
    }
    *status = 0;
    S_OK
}

unsafe extern "system" fn langbar_show(_this: RawCom, _show: BOOL) -> HRESULT {
    S_OK
}

unsafe extern "system" fn langbar_get_tooltip_string(
    this: RawCom,
    text: *mut windows_sys::core::BSTR,
) -> HRESULT {
    if text.is_null() {
        return E_POINTER;
    }
    *text = ptr::null_mut();
    let english = (*(this as *mut LangBarItem)).is_english();
    let label = if english {
        "Conime 注音输入法 - 英文"
    } else {
        "Conime 注音输入法 - 中文"
    };
    let value = bstr_from_str(label);
    if value.is_null() {
        E_OUTOFMEMORY
    } else {
        *text = value;
        S_OK
    }
}

unsafe extern "system" fn langbar_on_click(
    this: RawCom,
    click: u32,
    _pt: windows_sys::Win32::Foundation::POINT,
    _area: *const RECT,
) -> HRESULT {
    if click != TF_LBI_CLK_LEFT {
        return S_OK;
    }
    let item = &*(this as *mut LangBarItem);
    if let Some(inner) = item.inner() {
        inner.toggle_input_mode();
    }
    S_OK
}

unsafe extern "system" fn langbar_init_menu(_this: RawCom, _menu: RawCom) -> HRESULT {
    S_OK
}

unsafe extern "system" fn langbar_on_menu_select(_this: RawCom, _id: u32) -> HRESULT {
    S_OK
}

unsafe extern "system" fn langbar_get_icon(this: RawCom, icon: *mut RawCom) -> HRESULT {
    if icon.is_null() {
        return E_POINTER;
    }
    *icon = ptr::null_mut();
    let english = (*(this as *mut LangBarItem)).is_english();
    let resource_id = if english { MODE_ICON_EN } else { MODE_ICON_ZH };
    let module = module_handle();
    let loaded = LoadImageW(
        module,
        resource_id as usize as *const u16,
        IMAGE_ICON,
        GetSystemMetrics(SM_CXSMICON),
        GetSystemMetrics(SM_CYSMICON),
        LR_SHARED,
    );
    if loaded.is_null() {
        E_FAIL
    } else {
        *icon = loaded;
        S_OK
    }
}

unsafe extern "system" fn langbar_get_text(
    this: RawCom,
    text: *mut windows_sys::core::BSTR,
) -> HRESULT {
    if text.is_null() {
        return E_POINTER;
    }
    *text = ptr::null_mut();
    let english = (*(this as *mut LangBarItem)).is_english();
    let value = bstr_from_str(if english { "英" } else { "中" });
    if value.is_null() {
        E_OUTOFMEMORY
    } else {
        *text = value;
        S_OK
    }
}

unsafe extern "system" fn langbar_source_qi(
    this: RawCom,
    riid: *const GUID,
    ppv: *mut RawCom,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = ptr::null_mut();
    if riid.is_null() {
        return E_POINTER;
    }
    let iid = &*riid;
    let item = langbar_from_source(this);
    if guid_eq(iid, &IID_IUNKNOWN)
        || guid_eq(iid, &IID_ITF_LANGBAR_ITEM)
        || guid_eq(iid, &IID_ITF_LANGBAR_ITEM_BUTTON)
    {
        langbar_add_ref(item);
        *ppv = item as RawCom;
        S_OK
    } else if guid_eq(iid, &IID_ITF_SOURCE) {
        langbar_add_ref(item);
        *ppv = this;
        S_OK
    } else {
        E_NOINTERFACE
    }
}

unsafe extern "system" fn langbar_source_add_ref(this: RawCom) -> u32 {
    langbar_add_ref(langbar_from_source(this))
}

unsafe extern "system" fn langbar_source_release(this: RawCom) -> u32 {
    langbar_release(langbar_from_source(this))
}

unsafe extern "system" fn langbar_source_advise_sink(
    this: RawCom,
    riid: *const GUID,
    unknown: RawCom,
    cookie: *mut u32,
) -> HRESULT {
    if cookie.is_null() {
        return E_POINTER;
    }
    *cookie = 0;
    if riid.is_null() || unknown.is_null() {
        return E_POINTER;
    }
    let iid = &*riid;
    if !guid_eq(iid, &IID_ITF_LANGBAR_ITEM_SINK) {
        return E_NOINTERFACE;
    }
    let item = &mut *(langbar_from_source(this));
    if !item.sink.get().is_null() {
        return E_FAIL;
    }
    com_add_ref(unknown);
    item.sink.set(unknown);
    item.sink_cookie.set(1);
    *cookie = 1;
    S_OK
}

unsafe extern "system" fn langbar_source_unadvise_sink(
    this: RawCom,
    cookie: u32,
) -> HRESULT {
    let item = &mut *(langbar_from_source(this));
    if cookie == 0 || cookie != item.sink_cookie.get() || item.sink.get().is_null() {
        return E_INVALIDARG;
    }
    let sink = item.sink.replace(ptr::null_mut());
    item.sink_cookie.set(0);
    com_release(sink);
    S_OK
}

static LANGBAR_BUTTON_VTBL: ITfLangBarItemButtonVtbl = ITfLangBarItemButtonVtbl {
    query_interface: langbar_button_qi,
    add_ref: langbar_button_add_ref,
    release: langbar_button_release,
    get_info: langbar_get_info,
    get_status: langbar_get_status,
    show: langbar_show,
    get_tooltip_string: langbar_get_tooltip_string,
    on_click: langbar_on_click,
    init_menu: langbar_init_menu,
    on_menu_select: langbar_on_menu_select,
    get_icon: langbar_get_icon,
    get_text: langbar_get_text,
};

static LANGBAR_SOURCE_VTBL: ITfSourceVtbl = ITfSourceVtbl {
    query_interface: langbar_source_qi,
    add_ref: langbar_source_add_ref,
    release: langbar_source_release,
    advise_sink: langbar_source_advise_sink,
    unadvise_sink: langbar_source_unadvise_sink,
};

// ---------------------------------------------------------------- exports

#[no_mangle]
pub extern "system" fn DllMain(module: HMODULE, reason: u32, _reserved: *mut c_void) -> BOOL {
    const DLL_PROCESS_ATTACH: u32 = 1;
    if reason == DLL_PROCESS_ATTACH {
        MODULE_HANDLE.store(module, Ordering::Relaxed);
        unsafe {
            DisableThreadLibraryCalls(module);
        }
    }
    1
}

#[no_mangle]
pub extern "system" fn ConimeImplAbiVersion() -> u32 {
    CONIME_IMPL_ABI_VERSION
}

#[no_mangle]
pub unsafe extern "system" fn ConimeImplCreate(ppv: *mut *mut c_void) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = ptr::null_mut();
    let object = Box::into_raw(Box::new(ServiceObject {
        impl_vtbl: &IMPL_VTBL,
        sink_vtbl: &SINK_VTBL,
        layout_vtbl: &LAYOUT_SINK_VTBL,
        refs: Cell::new(1),
        dropping: Cell::new(false),
        inner: UnsafeCell::new(Inner::new()),
    }));
    (*object).inner().owner = object;
    LIVE_OBJECTS.fetch_add(1, Ordering::SeqCst);
    *ppv = object as RawCom;
    S_OK
}

#[no_mangle]
pub extern "system" fn ConimeImplCanUnloadNow() -> HRESULT {
    if LIVE_OBJECTS.load(Ordering::SeqCst) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

impl ServiceObject {
    unsafe fn inner(&self) -> &mut Inner {
        &mut *self.inner.get()
    }
}
