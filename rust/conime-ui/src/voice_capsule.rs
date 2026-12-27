//! Compact recording-status capsule shown near the caret while voice input is active.
//!
//! The capsule is a layered tool window painted into a 32-bpp DIB and committed
//! atomically with `UpdateLayeredWindow`, matching the candidate popup's
//! flicker-free presentation. It never activates or takes mouse input.

use std::ffi::c_void;
use std::ptr;

use conime_config as config;
use crate::layered::{apply_rounded_alpha, create_dib, present_layered};
use crate::window_band::{create_ime_window_for_band, BandAwareWindow};

use windows_sys::Win32::Foundation::{
    GetLastError, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateFontW, CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW,
    FillRect, GetDC, GetMonitorInfoW, GetTextExtentPoint32W, MonitorFromRect, ReleaseDC,
    SelectObject, SetBkMode, SetTextColor, ANTIALIASED_QUALITY, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DEFAULT_PITCH, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, FF_DONTCARE,
    FW_NORMAL, HDC, HFONT, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    OUT_DEFAULT_PRECIS, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::System::Registry::{
    RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, GetSystemMetrics,
    GetWindowLongPtrW, KillTimer, LoadCursorW, RegisterClassExW, SetTimer, SetWindowLongPtrW,
    ShowWindow, UnregisterClassW, CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA,
    HTTRANSPARENT, IDC_ARROW, MA_NOACTIVATE, SM_CXSCREEN, SM_CYSCREEN, SW_SHOWNOACTIVATE, SW_HIDE,
    WM_ERASEBKGND, WM_MOUSEACTIVATE, WM_NCCREATE, WM_NCHITTEST, WM_PAINT, WM_TIMER, WNDCLASSEXW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const ANIMATION_TIMER_ID: usize = 1;
const NOTICE_TIMER_ID: usize = 2;
const ANIMATION_INTERVAL_MS: u32 = 33;
const NOTICE_DURATION_MS: u32 = 1900;

const ERROR_CLASS_ALREADY_EXISTS: u32 = 1410;

const INITIALIZING_TEXT: &str = "语音引擎加载中，请稍候…";
const LISTENING_TEXT: &str = "正在聆听…";
const RECOGNIZING_TEXT: &str = "识别中…";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CapsuleState {
    Hidden,
    Initializing,
    Listening,
    Preview,
    Recognizing,
    Notice,
}

struct Palette {
    background: u32,
    text: u32,
    accent: u32,
    bar_track: u32,
    notice: u32,
}

fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

fn scale(value: i32, dpi: i32) -> i32 {
    (((value as i64 * dpi as i64) + 48) / 96) as i32
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn wide_nul(text: &str) -> Vec<u16> {
    let mut out = wide(text);
    out.push(0);
    out
}

fn make_window_class(base: &str, instance: *mut c_void) -> Vec<u16> {
    let mut buffer = vec![0u16; 1024];
    let length = unsafe { GetModuleFileNameW(instance, buffer.as_mut_ptr(), buffer.len() as u32) };
    let mut result: Vec<u16> = base.encode_utf16().collect();
    if length == 0 || length as usize >= buffer.len() {
        return result;
    }
    let mut hash: u64 = 1469598103934665603;
    for &unit in &buffer[..length as usize] {
        let lower = char::from_u32(unit as u32)
            .map(|c| c.to_lowercase().next().unwrap_or(c))
            .unwrap_or(char::REPLACEMENT_CHARACTER);
        hash ^= lower as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    result.extend(format!("_{:016X}", hash).encode_utf16());
    result
}

fn read_u32_registry(subkey: &str, value: &str) -> Option<u32> {
    let subkey = wide_nul(subkey);
    let value = wide_nul(value);
    let mut result: u32 = 1;
    let mut bytes: u32 = std::mem::size_of::<u32>() as u32;
    let mut value_type: u32 = 0;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            &mut value_type,
            &mut result as *mut u32 as *mut c_void,
            &mut bytes,
        )
    };
    if status == 0 {
        Some(result)
    } else {
        None
    }
}

fn palette() -> Palette {
    // Respect the Windows app theme (AppsUseLightTheme, default light).
    let light = read_u32_registry(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
        "AppsUseLightTheme",
    )
    .map(|value| value != 0)
    .unwrap_or(true);
    if light {
        Palette {
            background: rgb(250, 251, 253),
            text: rgb(24, 28, 35),
            accent: rgb(47, 107, 255),
            bar_track: rgb(209, 219, 235),
            notice: rgb(214, 69, 69),
        }
    } else {
        Palette {
            background: rgb(31, 34, 40),
            text: rgb(240, 244, 250),
            accent: rgb(96, 152, 255),
            bar_track: rgb(72, 79, 92),
            notice: rgb(255, 112, 104),
        }
    }
}

pub struct VoiceCapsuleWindow {
    hwnd: HWND,
    class_name: Vec<u16>,
    band_window: BandAwareWindow,
    instance: *mut c_void,
    mem_dc: HDC,
    mem_bitmap: *mut c_void,
    mem_bits: *mut c_void,
    old_bitmap: *mut c_void,
    mem_width: i32,
    mem_height: i32,
    dpi: i32,
    state: CapsuleState,
    anchor: Option<RECT>,
    visible: bool,
    font: HFONT,
    font_px: i32,
    font_family: String,
    target_level: f32,
    display_level: f32,
    phase: f32,
    notice_text: String,
    preview_text: String,
    /// Characters already committed through `SegmentCommit` in this session.
    committed_char_count: usize,
    /// Decaying 0..1 green pulse triggered by a fresh segment commit.
    commit_pulse: f32,
}

fn blend_rgb(from: u32, to: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |shift: u32| -> u32 {
        let a = (from >> shift) & 0xFF;
        let b = (to >> shift) & 0xFF;
        ((a as f32 + (b as f32 - a as f32) * t).round() as u32).min(255)
    };
    mix(0) | (mix(8) << 8) | (mix(16) << 16)
}

fn valid_anchor(anchor: Option<&RECT>) -> Option<RECT> {
    anchor
        .filter(|rect| rect.right > rect.left || rect.bottom > rect.top)
        .copied()
}

fn fallback_anchor(work: &RECT) -> RECT {
    let center_x = work.left + (work.right - work.left) / 2;
    RECT {
        left: center_x,
        top: work.bottom.saturating_sub(1),
        right: center_x.saturating_add(1),
        bottom: work.bottom,
    }
}

/// Priority 1: TSF exact caret/composition `GetTextExt` rectangle. Empty or
/// all-zero rectangles are rejected.
pub fn text_ext_anchor(rect: Option<RECT>) -> Option<RECT> {
    rect.filter(|r| r.right > r.left || r.bottom > r.top)
}

/// Priority 2: Win32 thread caret (`GetGUIThreadInfo` / `rcCaret` mapped to
/// screen coordinates).
pub fn caret_anchor(rect: Option<RECT>) -> Option<RECT> {
    rect.filter(|r| r.right > r.left || r.bottom > r.top)
}

/// Priority 3: whole input box `GetScreenExt` rectangle.
pub fn screen_ext_anchor(rect: Option<RECT>) -> Option<RECT> {
    rect.filter(|r| r.right > r.left && r.bottom > r.top)
}

/// Priority 4: host window safe area, anchored at the bottom-center edge.
pub fn host_window_anchor(rect: Option<RECT>) -> Option<RECT> {
    let rect = rect.filter(|r| r.right > r.left && r.bottom > r.top)?;
    let center_x = rect.left + (rect.right - rect.left) / 2;
    Some(RECT {
        left: center_x,
        top: rect.bottom - 1,
        right: center_x + 1,
        bottom: rect.bottom,
    })
}

/// Resolve the voice capsule anchor using the strict four-level priority
/// chain: TSF text extent -> Win32 caret -> input box screen extent -> host
/// window safe area. The mouse cursor position is never consulted.
pub fn resolve_voice_anchor(
    text_ext: Option<RECT>,
    caret: Option<RECT>,
    screen_ext: Option<RECT>,
    host_window: Option<RECT>,
) -> Option<RECT> {
    text_ext_anchor(text_ext)
        .or_else(|| caret_anchor(caret))
        .or_else(|| screen_ext_anchor(screen_ext))
        .or_else(|| host_window_anchor(host_window))
}

impl VoiceCapsuleWindow {
    pub fn new() -> Self {
        Self {
            hwnd: ptr::null_mut(),
            class_name: Vec::new(),
            band_window: BandAwareWindow::new(),
            instance: ptr::null_mut(),
            mem_dc: ptr::null_mut(),
            mem_bitmap: ptr::null_mut(),
            mem_bits: ptr::null_mut(),
            old_bitmap: ptr::null_mut(),
            mem_width: 0,
            mem_height: 0,
            dpi: 96,
            state: CapsuleState::Hidden,
            anchor: None,
            visible: false,
            font: ptr::null_mut(),
            font_px: 0,
            font_family: String::new(),
            target_level: 0.0,
            display_level: 0.0,
            phase: 0.0,
            notice_text: String::new(),
            preview_text: String::new(),
            committed_char_count: 0,
            commit_pulse: 0.0,
        }
    }

    pub fn committed_char_count(&self) -> usize {
        self.committed_char_count
    }

    /// Update the number of already committed characters; an increase starts
    /// a 300 ms green pulse to confirm that the segment reached the host.
    pub fn set_committed_chars(&mut self, count: usize) {
        if count > self.committed_char_count {
            self.commit_pulse = 1.0;
        }
        self.committed_char_count = count;
        if self.visible && self.state != CapsuleState::Hidden {
            self.render_present();
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn current_band(&self) -> u32 {
        self.band_window.current_band()
    }

    pub fn create(&mut self, instance: *mut c_void, host_hwnd: HWND) -> bool {
        if !self.hwnd.is_null() {
            return true;
        }
        let target_band = BandAwareWindow::target_band_for_host(host_hwnd);
        self.create_for_band(instance, target_band)
    }

    pub fn ensure_created_for_host(&mut self, instance: *mut c_void, host_hwnd: HWND) -> bool {
        let target_band = BandAwareWindow::target_band_for_host(host_hwnd);
        if !self.hwnd.is_null() && self.band_window.matches_target(target_band) {
            return true;
        }
        let preserved = if self.is_visible() {
            Some((
                self.state,
                self.anchor,
                self.notice_text.clone(),
                self.preview_text.clone(),
                self.target_level,
            ))
        } else {
            None
        };
        self.destroy();
        if !self.create_for_band(instance, target_band) {
            return false;
        }
        if let Some((state, anchor, notice, preview, level)) = preserved {
            self.anchor = anchor;
            match state {
                CapsuleState::Hidden => {
                    self.notice_text = notice;
                    self.preview_text = preview;
                }
                CapsuleState::Initializing => {
                    self.show_initializing(anchor.as_ref());
                    self.notice_text = notice;
                    self.preview_text = preview;
                }
                CapsuleState::Listening => {
                    self.show_listening(anchor.as_ref());
                    if self.state == CapsuleState::Listening {
                        self.target_level = level;
                        self.display_level = level;
                    }
                    self.notice_text = notice;
                    self.preview_text = preview;
                }
                CapsuleState::Preview => {
                    self.notice_text = notice;
                    self.show_preview(anchor.as_ref(), &preview);
                }
                CapsuleState::Recognizing => {
                    self.show_recognizing(anchor.as_ref());
                    self.notice_text = notice;
                    self.preview_text = preview;
                }
                CapsuleState::Notice => {
                    self.preview_text = preview;
                    self.show_notice(anchor.as_ref(), &notice);
                }
            }
        }
        true
    }

    fn create_for_band(&mut self, instance: *mut c_void, target_band: u32) -> bool {
        if !self.hwnd.is_null() {
            return true;
        }
        self.instance = instance;
        unsafe {
            let mut wc: WNDCLASSEXW = std::mem::zeroed();
            wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
            wc.style = CS_HREDRAW | CS_VREDRAW;
            wc.lpfnWndProc = Some(Self::static_wnd_proc);
            wc.hInstance = instance;
            wc.hCursor = LoadCursorW(ptr::null_mut(), IDC_ARROW);
            self.class_name = make_window_class("ConimeVoiceCapsuleWindowClass", instance);
            let class_w = wide_nul(&String::from_utf16_lossy(&self.class_name));
            wc.lpszClassName = class_w.as_ptr();
            let registered = RegisterClassExW(&wc);
            if registered == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                self.class_name.clear();
                return false;
            }
            let empty = wide_nul("");
            self.hwnd = create_ime_window_for_band(
                target_band,
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_LAYERED,
                class_w.as_ptr(),
                empty.as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                ptr::null_mut(),
                ptr::null_mut(),
                instance,
                self as *mut Self as *mut c_void,
            );
            if self.hwnd.is_null() {
                let class_w = wide_nul(&String::from_utf16_lossy(&self.class_name));
                UnregisterClassW(class_w.as_ptr(), instance);
                self.class_name.clear();
                return false;
            }
            let dpi = GetDpiForWindow(self.hwnd) as i32;
            self.dpi = if dpi > 0 { dpi } else { 96 };
            self.band_window.adopt(
                self.hwnd,
                target_band,
                &self.class_name,
                instance,
            );
            true
        }
    }

    pub fn destroy(&mut self) {
        unsafe {
            if !self.hwnd.is_null() {
                KillTimer(self.hwnd, ANIMATION_TIMER_ID);
                KillTimer(self.hwnd, NOTICE_TIMER_ID);
            }
            if !self.font.is_null() {
                DeleteObject(self.font);
                self.font = ptr::null_mut();
            }
            self.release_buffer();
            if !self.mem_dc.is_null() {
                DeleteDC(self.mem_dc);
                self.mem_dc = ptr::null_mut();
            }
            if !self.hwnd.is_null() {
                DestroyWindow(self.hwnd);
                self.hwnd = ptr::null_mut();
            }
            if !self.class_name.is_empty() && !self.instance.is_null() {
                let class_w = wide_nul(&String::from_utf16_lossy(&self.class_name));
                UnregisterClassW(class_w.as_ptr(), self.instance);
                self.class_name.clear();
            }
        }
        self.band_window.clear();
        self.state = CapsuleState::Hidden;
        self.visible = false;
        self.anchor = None;
    }

    fn release_buffer(&mut self) {
        unsafe {
            if !self.mem_dc.is_null() && !self.old_bitmap.is_null() {
                SelectObject(self.mem_dc, self.old_bitmap);
            }
            if !self.mem_bitmap.is_null() {
                DeleteObject(self.mem_bitmap);
            }
        }
        self.mem_bitmap = ptr::null_mut();
        self.mem_bits = ptr::null_mut();
        self.old_bitmap = ptr::null_mut();
        self.mem_width = 0;
        self.mem_height = 0;
    }

    pub fn show_initializing(&mut self, anchor: Option<&RECT>) {
        if self.hwnd.is_null() {
            return;
        }
        self.state = CapsuleState::Initializing;
        if let Some(rect) = valid_anchor(anchor) {
            self.anchor = Some(rect);
        }
        unsafe {
            KillTimer(self.hwnd, ANIMATION_TIMER_ID);
            KillTimer(self.hwnd, NOTICE_TIMER_ID);
        }
        self.render_present();
    }

    pub fn show_listening(&mut self, anchor: Option<&RECT>) {
        if self.hwnd.is_null() {
            return;
        }
        self.state = CapsuleState::Listening;
        if let Some(rect) = valid_anchor(anchor) {
            self.anchor = Some(rect);
        }
        self.target_level = 0.0;
        self.display_level = 0.0;
        self.phase = 0.0;
        unsafe {
            KillTimer(self.hwnd, NOTICE_TIMER_ID);
            SetTimer(self.hwnd, ANIMATION_TIMER_ID, ANIMATION_INTERVAL_MS, None);
        }
        self.render_present();
    }

    pub fn set_level(&mut self, level: u32) {
        if self.state != CapsuleState::Listening {
            return;
        }
        self.target_level = (level.min(1000) as f32 / 1000.0).clamp(0.0, 1.0);
    }

    pub fn set_anchor(&mut self, anchor: Option<&RECT>) {
        let Some(rect) = valid_anchor(anchor) else {
            return;
        };
        let rect = &rect;
        let changed = match self.anchor {
            Some(old) => {
                old.left != rect.left
                    || old.top != rect.top
                    || old.right != rect.right
                    || old.bottom != rect.bottom
            }
            None => true,
        };
        if !changed {
            return;
        }
        self.anchor = Some(*rect);
        if self.visible && self.state != CapsuleState::Hidden {
            self.render_present();
        }
    }

    pub fn clear_anchor(&mut self) {
        self.anchor = None;
    }

    pub fn is_visible(&self) -> bool {
        self.visible && self.state != CapsuleState::Hidden
    }

    pub fn show_preview(&mut self, anchor: Option<&RECT>, text: &str) {
        if self.hwnd.is_null() {
            return;
        }
        self.state = CapsuleState::Preview;
        if let Some(rect) = valid_anchor(anchor) {
            self.anchor = Some(rect);
        }
        self.preview_text = text.to_string();
        unsafe {
            KillTimer(self.hwnd, ANIMATION_TIMER_ID);
            KillTimer(self.hwnd, NOTICE_TIMER_ID);
        }
        self.render_present();
    }

    pub fn show_recognizing(&mut self, anchor: Option<&RECT>) {
        if self.hwnd.is_null() {
            return;
        }
        self.state = CapsuleState::Recognizing;
        if let Some(rect) = valid_anchor(anchor) {
            self.anchor = Some(rect);
        }
        unsafe {
            KillTimer(self.hwnd, ANIMATION_TIMER_ID);
            KillTimer(self.hwnd, NOTICE_TIMER_ID);
        }
        self.render_present();
    }

    pub fn show_notice(&mut self, anchor: Option<&RECT>, text: &str) {
        if self.hwnd.is_null() {
            return;
        }
        self.state = CapsuleState::Notice;
        if let Some(rect) = valid_anchor(anchor) {
            self.anchor = Some(rect);
        }
        self.notice_text = text.to_string();
        unsafe {
            KillTimer(self.hwnd, ANIMATION_TIMER_ID);
            KillTimer(self.hwnd, NOTICE_TIMER_ID);
            SetTimer(self.hwnd, NOTICE_TIMER_ID, NOTICE_DURATION_MS, None);
        }
        self.render_present();
    }

    pub fn hide(&mut self) {
        if self.hwnd.is_null() {
            return;
        }
        unsafe {
            KillTimer(self.hwnd, ANIMATION_TIMER_ID);
            KillTimer(self.hwnd, NOTICE_TIMER_ID);
            if self.visible {
                ShowWindow(self.hwnd, SW_HIDE);
            }
        }
        self.visible = false;
        self.state = CapsuleState::Hidden;
        self.target_level = 0.0;
        self.display_level = 0.0;
        self.committed_char_count = 0;
        self.commit_pulse = 0.0;
    }

    pub fn reload_settings(&mut self) {
        // Font family is resolved on the next frame; refresh the DPI too.
        if !self.hwnd.is_null() {
            let dpi = unsafe { GetDpiForWindow(self.hwnd) } as i32;
            self.dpi = if dpi > 0 { dpi } else { 96 };
        }
        self.font_family.clear();
        if self.visible {
            self.render_present();
        }
    }

    fn ensure_font(&mut self) -> bool {
        let family = config::load_candidate_font_family();
        let family = if family.is_empty() {
            config::DEFAULT_CANDIDATE_FONT_FAMILY.to_string()
        } else {
            family
        };
        let font_px = scale(14, self.dpi).max(10);
        if !self.font.is_null() && self.font_px == font_px && self.font_family == family {
            return true;
        }
        unsafe {
            if !self.font.is_null() {
                DeleteObject(self.font);
                self.font = ptr::null_mut();
            }
            let face = wide_nul(&family);
            self.font = CreateFontW(
                -font_px,
                0,
                0,
                0,
                FW_NORMAL as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                ANTIALIASED_QUALITY as u32,
                (DEFAULT_PITCH | FF_DONTCARE) as u32,
                face.as_ptr(),
            );
        }
        self.font_px = font_px;
        self.font_family = family;
        !self.font.is_null()
    }

    fn measure_text(&self, text: &[u16]) -> (i32, i32) {
        if text.is_empty() || self.font.is_null() {
            return (0, self.font_px.max(10));
        }
        unsafe {
            let screen = GetDC(ptr::null_mut());
            if screen.is_null() {
                return (self.font_px.max(10) * text.len() as i32, self.font_px.max(10));
            }
            let old = SelectObject(screen, self.font);
            let mut size = SIZE { cx: 0, cy: 0 };
            let ok = GetTextExtentPoint32W(screen, text.as_ptr(), text.len() as i32, &mut size);
            SelectObject(screen, old);
            ReleaseDC(ptr::null_mut(), screen);
            if ok != 0 {
                (size.cx, size.cy)
            } else {
                (self.font_px.max(10) * text.len() as i32, self.font_px.max(10))
            }
        }
    }

    fn ensure_buffer(&mut self, screen: HDC, width: i32, height: i32) -> bool {
        if width <= 0 || height <= 0 {
            return false;
        }
        unsafe {
            if self.mem_dc.is_null() {
                self.mem_dc = CreateCompatibleDC(screen);
                if self.mem_dc.is_null() {
                    return false;
                }
            }
            if self.mem_bitmap.is_null() || self.mem_width != width || self.mem_height != height {
                self.release_buffer();
                let (bitmap, bits) = create_dib(screen, width, height);
                if bitmap.is_null() || bits.is_null() {
                    if !bitmap.is_null() {
                        DeleteObject(bitmap);
                    }
                    return false;
                }
                self.mem_bitmap = bitmap;
                self.mem_bits = bits;
                self.old_bitmap = SelectObject(self.mem_dc, bitmap);
                self.mem_width = width;
                self.mem_height = height;
            }
        }
        true
    }

    fn placement(&self, width: i32, height: i32) -> (i32, i32) {
        let saved_anchor = valid_anchor(self.anchor.as_ref());
        unsafe {
            let monitor_rect = saved_anchor.unwrap_or(RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            });
            let monitor = MonitorFromRect(&monitor_rect, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            let mut work = RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
            };
            if !monitor.is_null() && GetMonitorInfoW(monitor, &mut info) != 0 {
                work = info.rcWork;
            }
            // Without a caret anchor, park the capsule at the bottom center of
            // the work area (system dictation style) instead of following the
            // mouse pointer.
            let anchor = saved_anchor.unwrap_or_else(|| fallback_anchor(&work));
            let offset = scale(18, self.dpi);
            let mut x = anchor.left;
            let mut y = anchor.bottom + offset;
            if y + height > work.bottom {
                y = anchor.top - height - offset;
            }
            if y < work.top {
                y = work.top;
            }
            if y + height > work.bottom {
                y = work.bottom - height;
            }
            if x + width > work.right {
                x = work.right - width;
            }
            if x < work.left {
                x = work.left;
            }
            (x, y)
        }
    }

    fn render_present(&mut self) {
        if self.hwnd.is_null() || self.state == CapsuleState::Hidden {
            return;
        }
        let dpi = unsafe {
            let value = GetDpiForWindow(self.hwnd) as i32;
            if value > 0 { value } else { self.dpi }
        };
        self.dpi = dpi;
        if !self.ensure_font() {
            return;
        }
        let committed = self.committed_char_count;
        let with_committed = |base: &str| -> String {
            if committed > 0 {
                format!("{} · 已上屏 {} 字", base, committed)
            } else {
                base.to_string()
            }
        };
        let text = match self.state {
            CapsuleState::Initializing => INITIALIZING_TEXT.to_string(),
            CapsuleState::Listening => with_committed(LISTENING_TEXT),
            CapsuleState::Preview => with_committed(&self.preview_text),
            CapsuleState::Recognizing => with_committed(RECOGNIZING_TEXT),
            CapsuleState::Notice => self.notice_text.clone(),
            CapsuleState::Hidden => return,
        };
        let text_u16 = wide(&text);
        let (text_w, text_h) = self.measure_text(&text_u16);

        let pad_x = scale(14, dpi);
        let pad_y = scale(8, dpi);
        let gap = scale(8, dpi);
        let accent_w = scale(3, dpi).max(2);
        let bar_w = scale(3, dpi).max(2);
        let bar_gap = scale(3, dpi).max(2);
        let bar_count = 5i32;
        let bars_w = bar_count * bar_w + (bar_count - 1) * bar_gap;

        let height = (text_h + pad_y * 2).max(scale(36, dpi));
        let width = match self.state {
            CapsuleState::Initializing => pad_x * 2 + accent_w + gap + text_w,
            CapsuleState::Listening => pad_x * 2 + text_w + gap + bars_w,
            CapsuleState::Preview => pad_x * 2 + text_w,
            CapsuleState::Recognizing => pad_x * 2 + text_w,
            CapsuleState::Notice => pad_x * 2 + accent_w + gap + text_w,
            CapsuleState::Hidden => return,
        }
        .max(scale(48, dpi));

        unsafe {
            let screen = GetDC(ptr::null_mut());
            if screen.is_null() {
                return;
            }
            if !self.ensure_buffer(screen, width, height) {
                ReleaseDC(ptr::null_mut(), screen);
                return;
            }
            let colors = palette();
            let full = RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            };
            let bg = CreateSolidBrush(colors.background);
            FillRect(self.mem_dc, &full, bg);
            if !bg.is_null() {
                DeleteObject(bg);
            }
            if self.commit_pulse > 0.0 {
                let green = rgb(64, 190, 96);
                let color = blend_rgb(colors.background, green, self.commit_pulse);
                let glow = CreateSolidBrush(color);
                let glow_w = scale(5, dpi).max(2);
                let glow_rect = RECT {
                    left: (width - glow_w).max(0),
                    top: 0,
                    right: width,
                    bottom: height,
                };
                FillRect(self.mem_dc, &glow_rect, glow);
                if !glow.is_null() {
                    DeleteObject(glow);
                }
            }

            let mut text_left = pad_x;
            match self.state {
                CapsuleState::Listening => {
                    let bars_left = pad_x + text_w + gap;
                    let max_bar = (height - pad_y * 2).max(1);
                    let min_bar = scale(4, dpi).max(2);
                    let track = CreateSolidBrush(colors.bar_track);
                    let accent = CreateSolidBrush(colors.accent);
                    let level = self.display_level.clamp(0.0, 1.0);
                    for index in 0..bar_count {
                        let left = bars_left + index * (bar_w + bar_gap);
                        let track_rect = RECT {
                            left,
                            top: (height - max_bar) / 2,
                            right: left + bar_w,
                            bottom: (height - max_bar) / 2 + max_bar,
                        };
                        FillRect(self.mem_dc, &track_rect, track);
                        let wave = 0.55
                            + 0.45 * (self.phase + index as f32 * 0.9).sin().abs();
                        let bar_h = (min_bar as f32
                            + (max_bar - min_bar) as f32 * level * wave)
                            .round()
                            .clamp(min_bar as f32, max_bar as f32) as i32;
                        let bar_rect = RECT {
                            left,
                            top: (height - bar_h) / 2,
                            right: left + bar_w,
                            bottom: (height - bar_h) / 2 + bar_h,
                        };
                        FillRect(self.mem_dc, &bar_rect, accent);
                    }
                    if !track.is_null() {
                        DeleteObject(track);
                    }
                    if !accent.is_null() {
                        DeleteObject(accent);
                    }
                }
                CapsuleState::Initializing | CapsuleState::Notice => {
                    let accent_color = if self.state == CapsuleState::Initializing {
                        colors.accent
                    } else {
                        colors.notice
                    };
                    let accent = CreateSolidBrush(accent_color);
                    let bar_h = (height - pad_y * 2 - scale(4, dpi)).max(scale(6, dpi));
                    let bar_rect = RECT {
                        left: pad_x,
                        top: (height - bar_h) / 2,
                        right: pad_x + accent_w,
                        bottom: (height - bar_h) / 2 + bar_h,
                    };
                    FillRect(self.mem_dc, &bar_rect, accent);
                    if !accent.is_null() {
                        DeleteObject(accent);
                    }
                    text_left = pad_x + accent_w + gap;
                }
                _ => {}
            }

            let old_font = SelectObject(self.mem_dc, self.font);
            SetBkMode(self.mem_dc, TRANSPARENT as i32);
            let color = if self.state == CapsuleState::Notice {
                colors.text
            } else {
                colors.text
            };
            SetTextColor(self.mem_dc, color);
            let mut text_rect = RECT {
                left: text_left,
                top: 0,
                right: width - pad_x,
                bottom: height,
            };
            DrawTextW(
                self.mem_dc,
                text_u16.as_ptr(),
                text_u16.len() as i32,
                &mut text_rect,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(self.mem_dc, old_font);

            let radius = height / 2;
            apply_rounded_alpha(self.mem_bits, width, height, radius, true, true);
            let (x, y) = self.placement(width, height);
            let presented = present_layered(self.hwnd, self.mem_dc, width, height, x, y, 255.0);
            ReleaseDC(ptr::null_mut(), screen);
            if presented && !self.visible {
                ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                self.visible = true;
            }
        }
    }

    unsafe extern "system" fn static_wnd_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == WM_NCCREATE {
            let create = &*(lparam as *const CREATESTRUCTW);
            let self_ptr = create.lpCreateParams as *mut VoiceCapsule;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, self_ptr as isize);
            if !self_ptr.is_null() {
                (*self_ptr).hwnd = hwnd;
            }
        }
        let self_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut VoiceCapsule;
        if !self_ptr.is_null() {
            return (*self_ptr).wnd_proc(message, wparam, lparam);
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }

    unsafe fn wnd_proc(&mut self, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match message {
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                let mut ps = std::mem::zeroed();
                let _dc = windows_sys::Win32::Graphics::Gdi::BeginPaint(self.hwnd, &mut ps);
                windows_sys::Win32::Graphics::Gdi::EndPaint(self.hwnd, &ps);
                0
            }
            WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
            WM_NCHITTEST => HTTRANSPARENT as LRESULT,
            WM_TIMER => {
                if wparam == ANIMATION_TIMER_ID {
                    if self.state == CapsuleState::Listening {
                        let delta = self.target_level - self.display_level;
                        self.display_level += delta * 0.38;
                        if delta.abs() < 0.005 {
                            self.display_level = self.target_level;
                        }
                        self.phase += 0.42;
                        if self.phase > 1000.0 {
                            self.phase -= 1000.0;
                        }
                        if self.commit_pulse > 0.0 {
                            // 33 ms tick x 9 = ~300 ms green pulse.
                            self.commit_pulse = (self.commit_pulse - 0.112).max(0.0);
                        }
                        self.render_present();
                    } else {
                        KillTimer(self.hwnd, ANIMATION_TIMER_ID);
                    }
                    return 0;
                }
                if wparam == NOTICE_TIMER_ID {
                    KillTimer(self.hwnd, NOTICE_TIMER_ID);
                    self.hide();
                    return 0;
                }
                0
            }
            _ => DefWindowProcW(self.hwnd, message, wparam, lparam),
        }
    }
}

impl Default for VoiceCapsuleWindow {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for VoiceCapsuleWindow {
    fn drop(&mut self) {
        self.destroy();
    }
}

/// Backwards-compatible name used by the TSF implementation.
pub type VoiceCapsule = VoiceCapsuleWindow;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_tracks_dpi() {
        assert_eq!(scale(14, 96), 14);
        assert_eq!(scale(14, 144), 21);
    }

    #[test]
    fn valid_anchor_rejects_empty_and_zero_rects() {
        let zero = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let empty = RECT { left: 10, top: 20, right: 10, bottom: 20 };
        let caret = RECT { left: 100, top: 200, right: 101, bottom: 201 };
        assert!(valid_anchor(Some(&zero)).is_none());
        assert!(valid_anchor(Some(&empty)).is_none());
        assert!(valid_anchor(None).is_none());
        let resolved = valid_anchor(Some(&caret)).expect("caret anchor is valid");
        assert_eq!((resolved.left, resolved.top, resolved.right, resolved.bottom), (100, 200, 101, 201));
    }

    #[test]
    fn fallback_anchor_is_bottom_center_of_work_area() {
        let work = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
        let anchor = fallback_anchor(&work);
        assert_eq!((anchor.left, anchor.top, anchor.right, anchor.bottom), (960, 1039, 961, 1040));
    }

    #[test]
    fn voice_anchor_priority_chain_skips_zero_rects() {
        let as_tuple = |rect: Option<RECT>| {
            rect.map(|r| (r.left, r.top, r.right, r.bottom))
        };
        let zero = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let caret = RECT { left: 10, top: 20, right: 12, bottom: 30 };
        let screen = RECT { left: 40, top: 50, right: 640, bottom: 450 };
        let host = RECT { left: 0, top: 0, right: 800, bottom: 600 };
        assert_eq!(
            as_tuple(resolve_voice_anchor(Some(zero), None, Some(screen), Some(host))),
            Some((40, 50, 640, 450))
        );
        assert_eq!(
            as_tuple(resolve_voice_anchor(Some(zero), Some(caret), Some(screen), Some(host))),
            Some((10, 20, 12, 30))
        );
        assert_eq!(
            as_tuple(resolve_voice_anchor(Some(zero), None, Some(zero), Some(host))),
            Some((400, 599, 401, 600))
        );
        assert_eq!(
            as_tuple(resolve_voice_anchor(Some(zero), None, Some(zero), Some(zero))),
            None
        );
    }
}
