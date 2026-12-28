//! Draggable desktop status bar showing the active input mode.
//!
//! The bar is enabled from the settings window and appears in the active
//! host's window band while that host owns the foreground focus. It uses the
//! same layered-window presentation as the candidate popup and voice capsule,
//! stays non-activating, and can be dragged anywhere on the virtual desktop;
//! the final position is persisted in the user settings.

use std::ffi::c_void;
use std::ptr;

use conime_config as config;
use crate::layered::{apply_rounded_alpha, create_dib, present_layered};
use crate::window_band::{create_ime_window_for_band, BandAwareWindow};

use windows_sys::Win32::Foundation::{
    GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateFontW, CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW,
    FillRect, GetDC, GetTextExtentPoint32W, ReleaseDC, SelectObject, SetBkMode, SetTextColor,
    ANTIALIASED_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DT_LEFT, DT_NOPREFIX,
    DT_SINGLELINE, DT_VCENTER, FF_DONTCARE, FW_NORMAL, HDC, HFONT, OUT_DEFAULT_PRECIS, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::System::Registry::{
    RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetDoubleClickTime, ReleaseCapture, SetCapture};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DefWindowProcW, DestroyMenu, DestroyWindow, GetCursorPos,
    GetSystemMetrics, GetWindowLongPtrW, GetWindowRect, KillTimer, LoadCursorW,
    PostMessageW, RegisterClassExW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, SystemParametersInfoW, TrackPopupMenu, UnregisterClassW, CREATESTRUCTW, CS_DBLCLKS,
    CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HTCLIENT, HWND_TOPMOST, IDC_ARROW, MA_NOACTIVATE,
    MF_CHECKED, MF_STRING, SM_CXSCREEN, SM_CXVIRTUALSCREEN, SM_CYSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_NOOWNERZORDER,
    SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TPM_TOPALIGN, WM_CAPTURECHANGED, WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_NCCREATE, WM_NCHITTEST, WM_NULL, WM_PAINT,
    WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};

const ERROR_CLASS_ALREADY_EXISTS: u32 = 1410;
const CLICK_TIMER_ID: usize = 0x4642_434C;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FloatingBarAction {
    ToggleEnglish,
    SetScriptMode(String),
    ToggleVoice,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClickTarget {
    Mode,
    Script,
    Voice,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FloatingBarState {
    pub english: bool,
    pub script_mode: String,
    pub voice_enabled: bool,
}

impl Default for FloatingBarState {
    fn default() -> Self {
        Self {
            english: false,
            script_mode: "tc".to_string(),
            voice_enabled: false,
        }
    }
}

#[derive(Clone, Copy)]
struct Palette {
    background: u32,
    text: u32,
    muted: u32,
    accent: u32,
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
            muted: rgb(116, 126, 143),
            accent: rgb(47, 107, 255),
        }
    } else {
        Palette {
            background: rgb(31, 34, 40),
            text: rgb(240, 244, 250),
            muted: rgb(148, 158, 176),
            accent: rgb(96, 152, 255),
        }
    }
}

fn script_label(mode: &str) -> &'static str {
    match config::normalize_script_mode(mode).as_str() {
        "sc" => "简体",
        "tc_sc" => "繁→简",
        "sc_tc" => "简→繁",
        _ => "繁体",
    }
}

fn virtual_screen_bounds() -> (i32, i32, i32, i32) {
    unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

/// Keeps the whole bar inside the virtual desktop so it can always be grabbed
/// again after a monitor layout or DPI change.
fn clamp_position(x: i32, y: i32, width: i32, height: i32) -> (i32, i32) {
    let (vx, vy, vw, vh) = virtual_screen_bounds();
    let max_x = (vx + vw - width).max(vx);
    let max_y = (vy + vh - height).max(vy);
    (x.clamp(vx, max_x), y.clamp(vy, max_y))
}

pub struct FloatingBarWindow {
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
    state: FloatingBarState,
    visible: bool,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    dragging: bool,
    drag_offset_x: i32,
    drag_offset_y: i32,
    drag_moved: bool,
    mode_rect: RECT,
    script_rect: RECT,
    voice_rect: RECT,
    action_callback: Option<Box<dyn FnMut(FloatingBarAction)>>,
    pending_click: Option<ClickTarget>,
    click_timer_active: bool,
    font: HFONT,
    font_px: i32,
    font_family: String,
}

impl FloatingBarWindow {
    pub fn new() -> Self {
        let (x, y) = match config::load_floating_bar_position() {
            Some((x, y)) => (x, y),
            None => (
                config::FLOATING_BAR_POSITION_UNSET,
                config::FLOATING_BAR_POSITION_UNSET,
            ),
        };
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
            state: FloatingBarState::default(),
            visible: false,
            x,
            y,
            width: 0,
            height: 0,
            dragging: false,
            drag_offset_x: 0,
            drag_offset_y: 0,
            drag_moved: false,
            mode_rect: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            script_rect: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            voice_rect: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            action_callback: None,
            pending_click: None,
            click_timer_active: false,
            font: ptr::null_mut(),
            font_px: 0,
            font_family: String::new(),
        }
    }

    pub fn set_action_callback(&mut self, callback: Box<dyn FnMut(FloatingBarAction)>) {
        self.action_callback = Some(callback);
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
        self.destroy();
        self.create_for_band(instance, target_band)
    }

    fn create_for_band(&mut self, instance: *mut c_void, target_band: u32) -> bool {
        if !self.hwnd.is_null() {
            return true;
        }
        self.instance = instance;
        unsafe {
            let mut wc: WNDCLASSEXW = std::mem::zeroed();
            wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
            wc.style = CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS;
            wc.lpfnWndProc = Some(Self::static_wnd_proc);
            wc.hInstance = instance;
            wc.hCursor = LoadCursorW(ptr::null_mut(), IDC_ARROW);
            self.class_name = make_window_class("ConimeFloatingBarWindowClass", instance);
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
            self.band_window
                .adopt(self.hwnd, target_band, &self.class_name, instance);
            true
        }
    }

    pub fn destroy(&mut self) {
        unsafe {
            if !self.hwnd.is_null() && self.dragging {
                ReleaseCapture();
                self.dragging = false;
            }
            self.cancel_pending_click();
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
        self.visible = false;
        self.width = 0;
        self.height = 0;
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

    pub fn update(&mut self, state: FloatingBarState) {
        if self.hwnd.is_null() {
            return;
        }
        let changed = self.state != state || !self.visible;
        self.state = state;
        if changed {
            self.render_present();
        }
    }

    pub fn hide(&mut self) {
        self.cancel_pending_click();
        if self.dragging {
            unsafe {
                ReleaseCapture();
            }
            self.dragging = false;
            self.drag_moved = false;
        }
        if self.hwnd.is_null() {
            self.visible = false;
            return;
        }
        if self.visible {
            unsafe {
                ShowWindow(self.hwnd, SW_HIDE);
            }
        }
        self.visible = false;
    }

    pub fn reload_settings(&mut self) {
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
        let font_px = scale(13, self.dpi).max(10);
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

    fn default_position(&self, width: i32, height: i32) -> (i32, i32) {
        let mut work = RECT {
            left: 0,
            top: 0,
            right: unsafe { GetSystemMetrics(SM_CXSCREEN) },
            bottom: unsafe { GetSystemMetrics(SM_CYSCREEN) },
        };
        unsafe {
            let mut area = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                &mut area as *mut _ as *mut c_void,
                0,
            ) != 0
                && area.right > area.left
                && area.bottom > area.top
            {
                work = area;
            }
        }
        // Default to the bottom-right corner of the work area, just above the
        // taskbar. The work area already excludes the taskbar.
        let margin_x = scale(24, self.dpi);
        let margin_y = scale(16, self.dpi);
        let x = work.right - width - margin_x;
        let y = work.bottom - height - margin_y;
        clamp_position(x, y, width, height)
    }

    fn placement(&mut self, width: i32, height: i32) -> (i32, i32) {
        let (x, y) = if self.x != config::FLOATING_BAR_POSITION_UNSET
            && self.y != config::FLOATING_BAR_POSITION_UNSET
        {
            clamp_position(self.x, self.y, width, height)
        } else {
            self.default_position(width, height)
        };
        self.x = x;
        self.y = y;
        (x, y)
    }

    fn render_present(&mut self) {
        if self.hwnd.is_null() {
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
        let mode_text = if self.state.english { "英" } else { "中" };
        let script_text = script_label(&self.state.script_mode);
        let voice_text = if self.state.voice_enabled {
            "语音开"
        } else {
            "语音关"
        };
        let mode_u16 = wide(mode_text);
        let script_u16 = wide(script_text);
        let voice_u16 = wide(voice_text);
        let sep_u16 = wide("·");

        let (mode_w, text_h) = self.measure_text(&mode_u16);
        let (script_w, _) = self.measure_text(&script_u16);
        let (voice_w, _) = self.measure_text(&voice_u16);
        let (sep_w, _) = self.measure_text(&sep_u16);

        let pad_x = scale(12, dpi);
        let pad_y = scale(8, dpi);
        let grip_w = scale(8, dpi);
        let gap = scale(9, dpi);
        let sep_gap = scale(5, dpi);
        let height = (text_h + pad_y * 2).max(scale(34, dpi));
        let width = (pad_x * 2
            + grip_w
            + gap
            + mode_w
            + sep_gap
            + sep_w
            + sep_gap
            + script_w
            + sep_gap
            + sep_w
            + sep_gap
            + voice_w)
            .max(scale(72, dpi));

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

            // Drag grip: a 2x3 grid of dots.
            let dot = scale(2, dpi).max(2);
            let dot_gap_x = scale(3, dpi).max(2);
            let dot_gap_y = scale(3, dpi).max(2);
            let grip_h = dot * 3 + dot_gap_y * 2;
            let grip_top = (height - grip_h) / 2;
            let grip_brush = CreateSolidBrush(colors.muted);
            for col in 0..2 {
                for row in 0..3 {
                    let dot_rect = RECT {
                        left: pad_x + col * (dot + dot_gap_x),
                        top: grip_top + row * (dot + dot_gap_y),
                        right: pad_x + col * (dot + dot_gap_x) + dot,
                        bottom: grip_top + row * (dot + dot_gap_y) + dot,
                    };
                    FillRect(self.mem_dc, &dot_rect, grip_brush);
                }
            }
            if !grip_brush.is_null() {
                DeleteObject(grip_brush);
            }

            let old_font = SelectObject(self.mem_dc, self.font);
            SetBkMode(self.mem_dc, TRANSPARENT as i32);
            let mut x = pad_x + grip_w + gap;
            let hit_pad = scale(3, dpi);
            let mode_left = x;
            let mode_right = mode_left + mode_w + hit_pad;
            let script_left = mode_right + sep_gap + sep_w + sep_gap - hit_pad;
            let script_right = script_left + script_w + hit_pad * 2;
            let voice_left = script_right + sep_gap + sep_w + sep_gap - hit_pad;
            let voice_right = (width - pad_x + hit_pad).min(voice_left + voice_w + hit_pad * 2);
            self.mode_rect = RECT {
                left: mode_left - hit_pad,
                top: 0,
                right: mode_right,
                bottom: height,
            };
            self.script_rect = RECT {
                left: script_left,
                top: 0,
                right: script_right,
                bottom: height,
            };
            self.voice_rect = RECT {
                left: voice_left,
                top: 0,
                right: voice_right,
                bottom: height,
            };
            let dc = self.mem_dc;
            let draw = |text: &[u16], text_w: i32, color: u32, left: &mut i32| {
                SetTextColor(dc, color);
                let mut rect = RECT {
                    left: *left,
                    top: 0,
                    right: *left + text_w + 2,
                    bottom: height,
                };
                DrawTextW(
                    dc,
                    text.as_ptr(),
                    text.len() as i32,
                    &mut rect,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                *left += text_w;
            };
            draw(&mode_u16, mode_w, colors.accent, &mut x);
            x += sep_gap;
            draw(&sep_u16, sep_w, colors.muted, &mut x);
            x += sep_gap;
            draw(&script_u16, script_w, colors.text, &mut x);
            x += sep_gap;
            draw(&sep_u16, sep_w, colors.muted, &mut x);
            x += sep_gap;
            let voice_color = if self.state.voice_enabled {
                colors.text
            } else {
                colors.muted
            };
            draw(&voice_u16, voice_w, voice_color, &mut x);
            SelectObject(self.mem_dc, old_font);

            let radius = height / 2;
            apply_rounded_alpha(self.mem_bits, width, height, radius, true, true);
            let (px, py) = self.placement(width, height);
            self.width = width;
            self.height = height;
            let presented = present_layered(self.hwnd, self.mem_dc, width, height, px, py, 255.0);
            ReleaseDC(ptr::null_mut(), screen);
            if presented && !self.visible {
                ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                self.visible = true;
            }
        }
    }

    fn save_position(&self) {
        if self.x != config::FLOATING_BAR_POSITION_UNSET
            && self.y != config::FLOATING_BAR_POSITION_UNSET
        {
            let _ = config::save_floating_bar_position(self.x, self.y);
        }
    }

    fn cancel_pending_click(&mut self) {
        if self.click_timer_active && !self.hwnd.is_null() {
            unsafe {
                KillTimer(self.hwnd, CLICK_TIMER_ID);
            }
        }
        self.click_timer_active = false;
        self.pending_click = None;
    }

    fn hit_test(&self, x: i32, y: i32) -> Option<ClickTarget> {
        fn inside(rect: &RECT, x: i32, y: i32) -> bool {
            x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
        }
        if inside(&self.mode_rect, x, y) {
            Some(ClickTarget::Mode)
        } else if inside(&self.script_rect, x, y) {
            Some(ClickTarget::Script)
        } else if inside(&self.voice_rect, x, y) {
            Some(ClickTarget::Voice)
        } else {
            None
        }
    }

    fn emit_action(&mut self, action: FloatingBarAction) {
        if let Some(callback) = self.action_callback.as_mut() {
            callback(action);
        }
    }

    unsafe fn show_script_menu(&mut self) {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        let current = config::normalize_script_mode(&self.state.script_mode);
        let items = [
            ("简体", "sc"),
            ("繁体", "tc"),
            ("繁→简", "tc_sc"),
            ("简→繁", "sc_tc"),
        ];
        for (index, (label, mode)) in items.iter().enumerate() {
            let label_w = wide_nul(label);
            let flags = MF_STRING | if *mode == current { MF_CHECKED } else { 0 };
            AppendMenuW(menu, flags, index + 1, label_w.as_ptr());
        }
        let mut point = POINT { x: 0, y: 0 };
        GetCursorPos(&mut point);
        SetForegroundWindow(self.hwnd);
        let command = TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD,
            point.x,
            point.y,
            0,
            self.hwnd,
            ptr::null(),
        );
        PostMessageW(self.hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        if command > 0 {
            if let Some((_, mode)) = items.get((command - 1) as usize) {
                self.emit_action(FloatingBarAction::SetScriptMode((*mode).to_string()));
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
            let self_ptr = create.lpCreateParams as *mut FloatingBarWindow;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, self_ptr as isize);
            if !self_ptr.is_null() {
                (*self_ptr).hwnd = hwnd;
            }
        }
        let self_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut FloatingBarWindow;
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
                let _dc = windows_sys::Win32::Graphics::Gdi::BeginPaint(
                    self.hwnd,
                    &mut ps,
                );
                windows_sys::Win32::Graphics::Gdi::EndPaint(self.hwnd, &ps);
                0
            }
            WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
            WM_NCHITTEST => HTCLIENT as LRESULT,
            WM_LBUTTONDBLCLK => {
                self.cancel_pending_click();
                config::open_settings_app();
                0
            }
            WM_LBUTTONDOWN => {
                self.cancel_pending_click();
                let mut cursor = POINT { x: 0, y: 0 };
                let mut rect = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                if GetCursorPos(&mut cursor) != 0 && GetWindowRect(self.hwnd, &mut rect) != 0 {
                    self.drag_offset_x = cursor.x - rect.left;
                    self.drag_offset_y = cursor.y - rect.top;
                    self.drag_moved = false;
                    self.dragging = true;
                    SetCapture(self.hwnd);
                }
                0
            }
            WM_MOUSEMOVE => {
                if self.dragging {
                    let mut cursor = POINT { x: 0, y: 0 };
                    if GetCursorPos(&mut cursor) != 0 {
                        let x = cursor.x - self.drag_offset_x;
                        let y = cursor.y - self.drag_offset_y;
                        let width = if self.width > 0 { self.width } else { 1 };
                        let height = if self.height > 0 { self.height } else { 1 };
                        let (x, y) = clamp_position(x, y, width, height);
                        if x != self.x || y != self.y {
                            self.x = x;
                            self.y = y;
                            self.drag_moved = true;
                            SetWindowPos(
                                self.hwnd,
                                HWND_TOPMOST,
                                x,
                                y,
                                0,
                                0,
                                SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                            );
                        }
                    }
                }
                0
            }
            WM_LBUTTONUP => {
                if self.dragging {
                    self.dragging = false;
                    ReleaseCapture();
                    if self.drag_moved {
                        self.save_position();
                        self.drag_moved = false;
                    } else {
                        let x = (lparam & 0xFFFF) as i16 as i32;
                        let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                        if let Some(target) = self.hit_test(x, y) {
                            self.pending_click = Some(target);
                            let delay = GetDoubleClickTime().clamp(200, 1000);
                            SetTimer(self.hwnd, CLICK_TIMER_ID, delay, None);
                            self.click_timer_active = true;
                        }
                    }
                }
                0
            }
            WM_TIMER => {
                if wparam == CLICK_TIMER_ID {
                    if self.click_timer_active {
                        KillTimer(self.hwnd, CLICK_TIMER_ID);
                        self.click_timer_active = false;
                    }
                    match self.pending_click.take() {
                        Some(ClickTarget::Mode) => {
                            self.emit_action(FloatingBarAction::ToggleEnglish);
                        }
                        Some(ClickTarget::Script) => {
                            self.show_script_menu();
                        }
                        Some(ClickTarget::Voice) => {
                            self.emit_action(FloatingBarAction::ToggleVoice);
                        }
                        None => {}
                    }
                    0
                } else {
                    DefWindowProcW(self.hwnd, message, wparam, lparam)
                }
            }
            WM_CAPTURECHANGED => {
                if self.dragging {
                    self.dragging = false;
                    if self.drag_moved {
                        self.save_position();
                        self.drag_moved = false;
                    }
                }
                0
            }
            WM_DPICHANGED => {
                let dpi = (wparam & 0xFFFF) as i32;
                if dpi > 0 {
                    self.dpi = dpi;
                }
                self.font_family.clear();
                if self.visible {
                    self.render_present();
                }
                0
            }
            _ => DefWindowProcW(self.hwnd, message, wparam, lparam),
        }
    }
}

impl Default for FloatingBarWindow {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for FloatingBarWindow {
    fn drop(&mut self) {
        self.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_label_covers_all_modes() {
        assert_eq!(script_label("tc"), "繁体");
        assert_eq!(script_label("sc"), "简体");
        assert_eq!(script_label("tc_sc"), "繁→简");
        assert_eq!(script_label("sc_tc"), "简→繁");
        assert_eq!(script_label("unknown"), "繁体");
    }

    #[test]
    fn scale_tracks_dpi() {
        assert_eq!(scale(13, 96), 13);
        assert_eq!(scale(13, 144), 20);
    }
}
