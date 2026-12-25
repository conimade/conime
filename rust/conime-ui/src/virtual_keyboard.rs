use std::ffi::c_void;
use std::ptr;
use std::sync::OnceLock;
use std::time::Instant;

use conime_config as config;

use crate::animation::{
    arrow_draw_progress, blend_color, key_color_mix, key_pop_scale, popup_fade_factor,
};
use crate::layered::{apply_rounded_alpha, create_dib, present_layered};
use crate::window_band::{create_ime_window_for_band, BandAwareWindow};

use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateCompatibleDC, CreateFontW, CreatePen, CreateSolidBrush, DeleteDC,
    DeleteObject, DrawTextW, EndPaint, FillRect, GetDC, GetMonitorInfoW, GetStockObject,
    InvalidateRect, LineTo, MonitorFromRect, MoveToEx, Polygon, Rectangle, ReleaseDC, RoundRect,
    SelectObject, SetBkMode, SetTextColor, HBITMAP, HBRUSH, HDC, HFONT, HGDIOBJ, HPEN,
    MONITORINFO, PAINTSTRUCT, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, DEFAULT_CHARSET,
    DEFAULT_PITCH, DT_BOTTOM, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT,
    DT_SINGLELINE, DT_VCENTER, FF_DONTCARE, FW_NORMAL, MONITOR_DEFAULTTONEAREST, NULL_BRUSH,
    OUT_DEFAULT_PRECIS, PS_SOLID, TRANSPARENT,
};
use windows_sys::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, GetSystemMetrics, GetWindowLongPtrW,
    IsWindowVisible, KillTimer, LoadCursorW, RegisterClassExW,
    SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, UnregisterClassW,
    CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HTCLIENT, HWND_TOPMOST, IDC_ARROW,
    MA_NOACTIVATE, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE,
    WM_DPICHANGED, WM_ERASEBKGND, WM_MOUSEACTIVATE, WM_NCCREATE, WM_NCHITTEST, WM_PAINT,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

pub const VIRTUAL_KEY_COLOR_COUNT: i32 = 7;

const FADE_TIMER_ID: usize = 1;
const FADE_TIMER_INTERVAL_MS: u32 = 4;
const WINDOW_SHOW_DURATION_MS: f64 = 55.0;
const WINDOW_HIDE_DURATION_MS: f64 = 40.0;
const KEY_ANIM_DURATION_MS: f64 = 120.0;
const ARROW_ANIM_DURATION_MS: f64 = 140.0;

fn now_ms() -> f64 {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    ORIGIN.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

pub fn next_virtual_key_color(current: i32) -> i32 {
    if current < 0 || current >= VIRTUAL_KEY_COLOR_COUNT - 1 {
        0
    } else {
        current + 1
    }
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
            .map(|c| c.to_ascii_lowercase() as u16)
            .unwrap_or(0);
        hash ^= lower as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    let suffix = format!("_{:016X}", hash);
    result.extend(suffix.encode_utf16());
    result
}

fn scale(value: i32, dpi: i32) -> i32 {
    (value * dpi + 48) / 96
}

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

const BACKGROUND_COLOR_RGB: u32 = rgb(238, 242, 247);
const KEY_COLOR_RGB: u32 = rgb(255, 255, 255);
const DISABLED_KEY_COLOR_RGB: u32 = rgb(233, 236, 240);
const BORDER_COLOR_RGB: u32 = rgb(203, 211, 221);
const TEXT_COLOR_RGB: u32 = rgb(31, 35, 40);
const MUTED_TEXT_COLOR_RGB: u32 = rgb(140, 148, 160);
const HEADER_TEXT_COLOR_RGB: u32 = rgb(94, 104, 119);
const ACTIVE_TEXT_COLOR_RGB: u32 = rgb(255, 255, 255);
const ACTIVE_DARK_TEXT_COLOR_RGB: u32 = rgb(64, 52, 0);
const COLOR_TABLE_RGB: [u32; 7] = [
    rgb(229, 57, 53),
    rgb(251, 140, 0),
    rgb(253, 216, 53),
    rgb(67, 160, 71),
    rgb(0, 172, 193),
    rgb(30, 136, 229),
    rgb(142, 36, 170),
];

struct KeyDef {
    vk: u32,
    latin: &'static str,
    zhuyin: Option<&'static str>,
}

const ROW0: &[KeyDef] = &[
    KeyDef { vk: b'1' as u32, latin: "1", zhuyin: Some("\u{3105}") },
    KeyDef { vk: b'2' as u32, latin: "2", zhuyin: Some("\u{3109}") },
    KeyDef { vk: b'3' as u32, latin: "3", zhuyin: Some("\u{02C7}") },
    KeyDef { vk: b'4' as u32, latin: "4", zhuyin: Some("\u{02CB}") },
    KeyDef { vk: b'5' as u32, latin: "5", zhuyin: Some("\u{3113}") },
    KeyDef { vk: b'6' as u32, latin: "6", zhuyin: Some("\u{02CA}") },
    KeyDef { vk: b'7' as u32, latin: "7", zhuyin: Some("\u{02D9}") },
    KeyDef { vk: b'8' as u32, latin: "8", zhuyin: Some("\u{311A}") },
    KeyDef { vk: b'9' as u32, latin: "9", zhuyin: Some("\u{311E}") },
    KeyDef { vk: b'0' as u32, latin: "0", zhuyin: Some("\u{3122}") },
    KeyDef { vk: VK_OEM_MINUS, latin: "-", zhuyin: Some("\u{3126}") },
    KeyDef { vk: VK_OEM_PLUS, latin: "=", zhuyin: None },
];

const ROW1: &[KeyDef] = &[
    KeyDef { vk: b'Q' as u32, latin: "Q", zhuyin: Some("\u{3106}") },
    KeyDef { vk: b'W' as u32, latin: "W", zhuyin: Some("\u{310A}") },
    KeyDef { vk: b'E' as u32, latin: "E", zhuyin: Some("\u{310D}") },
    KeyDef { vk: b'R' as u32, latin: "R", zhuyin: Some("\u{3110}") },
    KeyDef { vk: b'T' as u32, latin: "T", zhuyin: Some("\u{3114}") },
    KeyDef { vk: b'Y' as u32, latin: "Y", zhuyin: Some("\u{3117}") },
    KeyDef { vk: b'U' as u32, latin: "U", zhuyin: Some("\u{3127}") },
    KeyDef { vk: b'I' as u32, latin: "I", zhuyin: Some("\u{311B}") },
    KeyDef { vk: b'O' as u32, latin: "O", zhuyin: Some("\u{311F}") },
    KeyDef { vk: b'P' as u32, latin: "P", zhuyin: Some("\u{3123}") },
    KeyDef { vk: VK_OEM_5, latin: "\\", zhuyin: Some("\u{3126}") },
];

const ROW2: &[KeyDef] = &[
    KeyDef { vk: b'A' as u32, latin: "A", zhuyin: Some("\u{3107}") },
    KeyDef { vk: b'S' as u32, latin: "S", zhuyin: Some("\u{310B}") },
    KeyDef { vk: b'D' as u32, latin: "D", zhuyin: Some("\u{310E}") },
    KeyDef { vk: b'F' as u32, latin: "F", zhuyin: Some("\u{3111}") },
    KeyDef { vk: b'G' as u32, latin: "G", zhuyin: Some("\u{3115}") },
    KeyDef { vk: b'H' as u32, latin: "H", zhuyin: Some("\u{3118}") },
    KeyDef { vk: b'J' as u32, latin: "J", zhuyin: Some("\u{3128}") },
    KeyDef { vk: b'K' as u32, latin: "K", zhuyin: Some("\u{311C}") },
    KeyDef { vk: b'L' as u32, latin: "L", zhuyin: Some("\u{3120}") },
    KeyDef { vk: VK_OEM_1, latin: ";", zhuyin: Some("\u{3124}") },
];

const ROW3: &[KeyDef] = &[
    KeyDef { vk: b'Z' as u32, latin: "Z", zhuyin: Some("\u{3108}") },
    KeyDef { vk: b'X' as u32, latin: "X", zhuyin: Some("\u{310C}") },
    KeyDef { vk: b'C' as u32, latin: "C", zhuyin: Some("\u{310F}") },
    KeyDef { vk: b'V' as u32, latin: "V", zhuyin: Some("\u{3112}") },
    KeyDef { vk: b'B' as u32, latin: "B", zhuyin: Some("\u{3116}") },
    KeyDef { vk: b'N' as u32, latin: "N", zhuyin: Some("\u{3119}") },
    KeyDef { vk: b'M' as u32, latin: "M", zhuyin: Some("\u{3129}") },
    KeyDef { vk: VK_OEM_COMMA, latin: ",", zhuyin: Some("\u{311D}") },
    KeyDef { vk: VK_OEM_PERIOD, latin: ".", zhuyin: Some("\u{3121}") },
    KeyDef { vk: VK_OEM_2, latin: "/", zhuyin: Some("\u{3125}") },
];

const ROWS: [&[KeyDef]; 4] = [ROW0, ROW1, ROW2, ROW3];
const MAX_COLUMNS: i32 = 12;

const VK_OEM_1: u32 = 0xBA;
const VK_OEM_PLUS: u32 = 0xBB;
const VK_OEM_COMMA: u32 = 0xBC;
const VK_OEM_MINUS: u32 = 0xBD;
const VK_OEM_PERIOD: u32 = 0xBE;
const VK_OEM_2: u32 = 0xBF;
const VK_OEM_5: u32 = 0xDC;

fn compute_keyboard_height(width: i32, dpi: i32) -> i32 {
    let resolved_width = width.max(scale(240, dpi));
    let pad = scale(8, dpi);
    let gap = scale(3, dpi);
    let content = resolved_width - pad * 2;
    let key_width = scale(14, dpi).max((content - (MAX_COLUMNS - 1) * gap) / MAX_COLUMNS);
    let key_height = (key_width * 11 / 10).clamp(scale(22, dpi), scale(38, dpi));
    let header_height = scale(24, dpi);
    let header_gap = scale(4, dpi);
    pad * 2 + header_height + header_gap + 4 * key_height + 3 * gap
}

fn key_center(rect: &RECT) -> POINT {
    POINT {
        x: (rect.left + rect.right) / 2,
        y: (rect.top + rect.bottom) / 2,
    }
}

fn rect_edge_toward(rect: &RECT, center: POINT, target: POINT) -> POINT {
    let dx = (target.x - center.x) as f64;
    let dy = (target.y - center.y) as f64;
    if dx == 0.0 && dy == 0.0 {
        return center;
    }
    let half_w = (((rect.right - rect.left) as f64) / 2.0).max(1.0);
    let half_h = (((rect.bottom - rect.top) as f64) / 2.0).max(1.0);
    let tx = if dx != 0.0 { half_w / dx.abs() } else { 1e30 };
    let ty = if dy != 0.0 { half_h / dy.abs() } else { 1e30 };
    let t = tx.min(ty).min(1.0);
    POINT {
        x: (center.x as f64 + dx * t).round() as i32,
        y: (center.y as f64 + dy * t).round() as i32,
    }
}

fn arrow_color(color_index: i32) -> u32 {
    if color_index == 2 {
        return rgb(196, 148, 0);
    }
    if color_index < 0 || color_index >= 7 {
        return COLOR_TABLE_RGB[0];
    }
    COLOR_TABLE_RGB[color_index as usize]
}

unsafe fn draw_arrow(
    dc: HDC,
    from_rect: &RECT,
    to_rect: &RECT,
    color_index: i32,
    dpi: i32,
    progress: f64,
) {
    let progress = progress.clamp(0.0, 1.0);
    if progress <= 0.001 {
        return;
    }
    let from_center = key_center(from_rect);
    let to_center = key_center(to_rect);
    if from_center.x == to_center.x && from_center.y == to_center.y {
        return;
    }
    let from_edge = rect_edge_toward(from_rect, from_center, to_center);
    let tail = POINT {
        x: (from_center.x as f64 + (from_edge.x - from_center.x) as f64 * 0.5).round() as i32,
        y: (from_center.y as f64 + (from_edge.y - from_center.y) as f64 * 0.5).round() as i32,
    };
    let tip_full = rect_edge_toward(to_rect, to_center, from_center);
    let full_dx = (tip_full.x - tail.x) as f64;
    let full_dy = (tip_full.y - tail.y) as f64;
    let full_length = (full_dx * full_dx + full_dy * full_dy).sqrt();
    if full_length < 2.0 {
        return;
    }
    let ux = full_dx / full_length;
    let uy = full_dy / full_length;
    let traveled = full_length * progress;
    let head_length = 4.max(scale(8, dpi).min((full_length * 0.55) as i32));
    if traveled < head_length as f64 {
        return;
    }
    let tip = POINT {
        x: (tail.x as f64 + ux * traveled).round() as i32,
        y: (tail.y as f64 + uy * traveled).round() as i32,
    };
    let head_half = 2.max(head_length * 5 / 10);
    let base = POINT {
        x: (tip.x as f64 - ux * head_length as f64).round() as i32,
        y: (tip.y as f64 - uy * head_length as f64).round() as i32,
    };
    let wing_a = POINT {
        x: (base.x as f64 - uy * head_half as f64).round() as i32,
        y: (base.y as f64 + ux * head_half as f64).round() as i32,
    };
    let wing_b = POINT {
        x: (base.x as f64 + uy * head_half as f64).round() as i32,
        y: (base.y as f64 - ux * head_half as f64).round() as i32,
    };
    let color = arrow_color(color_index);
    let pen = CreatePen(PS_SOLID as i32, scale(2, dpi).max(1), color);
    let brush = CreateSolidBrush(color);
    if pen.is_null() || brush.is_null() {
        if !pen.is_null() { DeleteObject(pen); }
        if !brush.is_null() { DeleteObject(brush); }
        return;
    }
    let old_pen = SelectObject(dc, pen);
    let old_brush = SelectObject(dc, brush);
    MoveToEx(dc, tail.x, tail.y, ptr::null_mut());
    LineTo(dc, base.x, base.y);
    let head = [wing_a, wing_b, tip];
    Polygon(dc, head.as_ptr(), 3);
    SelectObject(dc, old_brush);
    SelectObject(dc, old_pen);
    DeleteObject(brush);
    DeleteObject(pen);
}

fn find_key(vk: u32) -> Option<&'static KeyDef> {
    for row in ROWS {
        for key in row {
            if key.vk == vk {
                return Some(key);
            }
        }
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Attachment {
    None,
    Above,
}

#[derive(Clone)]
struct HighlightStep {
    vk: u32,
    color: i32,
    born_ms: f64,
}

#[derive(Clone, Copy)]
struct KeyAnim {
    active: bool,
    start_ms: f64,
    from_fill: u32,
    to_fill: u32,
    from_text: u32,
    to_text: u32,
    from_active: bool,
    to_active: bool,
}

impl KeyAnim {
    const IDLE: Self = Self {
        active: false,
        start_ms: 0.0,
        from_fill: 0,
        to_fill: 0,
        from_text: 0,
        to_text: 0,
        from_active: false,
        to_active: false,
    };
}

fn key_is_mapped(vk: u32) -> bool {
    find_key(vk).map(|key| key.zhuyin.is_some()).unwrap_or(false)
}

fn base_fill_color(vk: u32) -> u32 {
    if key_is_mapped(vk) {
        KEY_COLOR_RGB
    } else {
        DISABLED_KEY_COLOR_RGB
    }
}

fn base_text_color(vk: u32) -> u32 {
    if key_is_mapped(vk) {
        TEXT_COLOR_RGB
    } else {
        MUTED_TEXT_COLOR_RGB
    }
}

fn active_text_color(color_index: i32) -> u32 {
    if color_index == 2 {
        ACTIVE_DARK_TEXT_COLOR_RGB
    } else {
        ACTIVE_TEXT_COLOR_RGB
    }
}

fn fill_color_for_index(color_index: i32) -> u32 {
    if color_index >= 0 && (color_index as usize) < COLOR_TABLE_RGB.len() {
        COLOR_TABLE_RGB[color_index as usize]
    } else {
        KEY_COLOR_RGB
    }
}

fn scale_rect_about_center(rect: &RECT, scale: f64) -> RECT {
    if (scale - 1.0).abs() < 0.001 {
        return *rect;
    }
    let center_x = (rect.left + rect.right) as f64 / 2.0;
    let center_y = (rect.top + rect.bottom) as f64 / 2.0;
    let half_w = (rect.right - rect.left) as f64 / 2.0 * scale;
    let half_h = (rect.bottom - rect.top) as f64 / 2.0 * scale;
    RECT {
        left: (center_x - half_w).round() as i32,
        top: (center_y - half_h).round() as i32,
        right: (center_x + half_w).round() as i32,
        bottom: (center_y + half_h).round() as i32,
    }
}

pub struct VirtualKeyboard {
    class_name: Vec<u16>,
    hwnd: HWND,
    band_window: BandAwareWindow,
    instance: *mut c_void,
    mem_dc: HDC,
    mem_bitmap: HBITMAP,
    mem_bits: *mut c_void,
    old_bitmap: HGDIOBJ,
    mem_width: i32,
    mem_height: i32,
    dpi: i32,
    width: i32,
    height: i32,
    pad: i32,
    gap: i32,
    key_width: i32,
    key_height: i32,
    key_radius: i32,
    radius: i32,
    header_height: i32,
    header_gap: i32,
    key_font: HFONT,
    label_font: HFONT,
    header_font: HFONT,
    background_brush: HBRUSH,
    key_brush: HBRUSH,
    disabled_brush: HBRUSH,
    color_brushes: [HBRUSH; 7],
    border_pen: HPEN,
    key_pen: HPEN,
    color_index: i32,
    key_colors: [i32; 256],
    highlight_steps: Vec<HighlightStep>,
    title: Vec<u16>,
    page: i32,
    page_count: i32,
    candidate_rect: RECT,
    has_candidate_rect: bool,
    visible: bool,
    attachment: Attachment,
    animation_enabled: bool,
    shown: bool,
    alpha: f64,
    fade_active: bool,
    fade_target_visible: bool,
    fade_start_ms: f64,
    fade_from_alpha: f64,
    fade_to_alpha: f64,
    fade_duration_ms: f64,
    fade_timer_running: bool,
    fade_timer_period_active: bool,
    key_anims: [KeyAnim; 256],
    highlight_anim_active: bool,
    window_x: i32,
    window_y: i32,
    window_width: i32,
    window_height: i32,
}

impl VirtualKeyboard {
    pub fn new() -> Self {
        Self {
            class_name: Vec::new(),
            hwnd: ptr::null_mut(),
            band_window: BandAwareWindow::new(),
            instance: ptr::null_mut(),
            mem_dc: ptr::null_mut(),
            mem_bitmap: ptr::null_mut(),
            mem_bits: ptr::null_mut(),
            old_bitmap: ptr::null_mut(),
            mem_width: 0,
            mem_height: 0,
            dpi: 96,
            width: 0,
            height: 0,
            pad: 0,
            gap: 0,
            key_width: 0,
            key_height: 0,
            key_radius: 0,
            radius: 0,
            header_height: 0,
            header_gap: 0,
            key_font: ptr::null_mut(),
            label_font: ptr::null_mut(),
            header_font: ptr::null_mut(),
            background_brush: ptr::null_mut(),
            key_brush: ptr::null_mut(),
            disabled_brush: ptr::null_mut(),
            color_brushes: [ptr::null_mut(); 7],
            border_pen: ptr::null_mut(),
            key_pen: ptr::null_mut(),
            color_index: -1,
            key_colors: [-1; 256],
            highlight_steps: Vec::new(),
            title: Vec::new(),
            page: 0,
            page_count: 0,
            candidate_rect: RECT { left: 0, top: 0, right: 0, bottom: 0 },
            has_candidate_rect: false,
            visible: false,
            attachment: Attachment::None,
            animation_enabled: true,
            shown: false,
            alpha: 0.0,
            fade_active: false,
            fade_target_visible: false,
            fade_start_ms: 0.0,
            fade_from_alpha: 0.0,
            fade_to_alpha: 0.0,
            fade_duration_ms: 0.0,
            fade_timer_running: false,
            fade_timer_period_active: false,
            key_anims: [KeyAnim::IDLE; 256],
            highlight_anim_active: false,
            window_x: 0,
            window_y: 0,
            window_width: 0,
            window_height: 0,
        }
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
            wc.style = CS_HREDRAW | CS_VREDRAW;
            wc.lpfnWndProc = Some(Self::static_wnd_proc);
            wc.hInstance = instance;
            wc.hCursor = LoadCursorW(ptr::null_mut(), IDC_ARROW);
            self.class_name = make_window_class("ConimeVirtualKeyboardWindowClass", instance);
            let mut class_w = self.class_name.clone();
            class_w.push(0);
            wc.lpszClassName = class_w.as_ptr();
            if RegisterClassExW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                self.class_name.clear();
                return false;
            }
            self.background_brush = CreateSolidBrush(BACKGROUND_COLOR_RGB);
            self.key_brush = CreateSolidBrush(KEY_COLOR_RGB);
            self.disabled_brush = CreateSolidBrush(DISABLED_KEY_COLOR_RGB);
            for index in 0..7 {
                self.color_brushes[index] = CreateSolidBrush(COLOR_TABLE_RGB[index]);
            }
            self.border_pen = CreatePen(PS_SOLID as i32, 1, BORDER_COLOR_RGB);
            self.key_pen = CreatePen(PS_SOLID as i32, 1, BORDER_COLOR_RGB);
            let hwnd = create_ime_window_for_band(
                target_band,
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_LAYERED,
                class_w.as_ptr(),
                wide_nul("").as_ptr(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                instance,
                self as *mut Self as *mut c_void,
            );
            if hwnd.is_null() {
                self.destroy();
                return false;
            }
            self.hwnd = hwnd;
            self.band_window.adopt(
                hwnd,
                target_band,
                &self.class_name,
                instance,
            );
            self.update_metrics(96, scale(412, 96));
            true
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn current_band(&self) -> u32 {
        self.band_window.current_band()
    }

    fn start_key_anim(&mut self, vk: u32, from_index: i32, to_index: i32, now: f64) {
        if (vk as usize) >= self.key_anims.len() || !self.animation_enabled || self.hwnd.is_null() {
            return;
        }
        let from_active = from_index >= 0;
        let to_active = to_index >= 0;
        let from_fill = if from_active {
            fill_color_for_index(from_index)
        } else {
            base_fill_color(vk)
        };
        let to_fill = if to_active {
            fill_color_for_index(to_index)
        } else {
            base_fill_color(vk)
        };
        let from_text = if from_active {
            active_text_color(from_index)
        } else {
            base_text_color(vk)
        };
        let to_text = if to_active {
            active_text_color(to_index)
        } else {
            base_text_color(vk)
        };
        if from_active == to_active && from_fill == to_fill && from_text == to_text {
            self.key_anims[vk as usize] = KeyAnim::IDLE;
            return;
        }
        self.key_anims[vk as usize] = KeyAnim {
            active: true,
            start_ms: now,
            from_fill,
            to_fill,
            from_text,
            to_text,
            from_active,
            to_active,
        };
        self.highlight_anim_active = true;
        self.ensure_fade_timer();
    }

    fn clear_key_anims(&mut self) {
        self.key_anims = [KeyAnim::IDLE; 256];
        self.highlight_anim_active = false;
    }

    pub fn reset_highlights(&mut self) {
        let now = now_ms();
        let animate = self.animation_enabled && !self.hwnd.is_null() && self.visible;
        if animate {
            for vk in 0..self.key_colors.len() {
                let old_index = self.key_colors[vk];
                if old_index >= 0 {
                    self.start_key_anim(vk as u32, old_index, -1, now);
                }
            }
        } else {
            self.clear_key_anims();
        }
        self.color_index = -1;
        self.key_colors = [-1; 256];
        self.highlight_steps.clear();
        if !self.hwnd.is_null() && self.visible {
            unsafe { self.render_surface_now(); }
        }
        self.stop_timer_if_idle();
    }

    pub fn remove_highlight(&mut self, vk: u32) -> bool {
        let Some(index) = self.highlight_steps.iter().position(|step| step.vk == vk) else {
            return false;
        };
        let now = now_ms();
        let old_index = self.key_colors.get(vk as usize).copied().unwrap_or(-1);
        let animate = self.animation_enabled && !self.hwnd.is_null() && self.visible;
        self.highlight_steps.remove(index);
        self.key_colors = [-1; 256];
        for step in &self.highlight_steps {
            if (step.vk as usize) < self.key_colors.len() {
                self.key_colors[step.vk as usize] = step.color;
            }
        }
        self.color_index = self.highlight_steps.last().map(|s| s.color).unwrap_or(-1);
        if animate && old_index >= 0 {
            self.start_key_anim(vk, old_index, -1, now);
        }
        if !self.hwnd.is_null() && self.visible {
            unsafe { self.render_surface_now(); }
        }
        true
    }

    pub fn destroy(&mut self) {
        self.clear_key_anims();
        self.stop_fade_timer();
        unsafe {
            if !self.hwnd.is_null() {
                DestroyWindow(self.hwnd);
                self.hwnd = ptr::null_mut();
            }
            if !self.mem_dc.is_null() {
                if !self.old_bitmap.is_null() {
                    SelectObject(self.mem_dc, self.old_bitmap);
                }
                DeleteDC(self.mem_dc);
                self.mem_dc = ptr::null_mut();
            }
            if !self.mem_bitmap.is_null() {
                DeleteObject(self.mem_bitmap);
                self.mem_bitmap = ptr::null_mut();
                self.mem_bits = ptr::null_mut();
                self.old_bitmap = ptr::null_mut();
            }
            if !self.key_font.is_null() { DeleteObject(self.key_font); self.key_font = ptr::null_mut(); }
            if !self.label_font.is_null() { DeleteObject(self.label_font); self.label_font = ptr::null_mut(); }
            if !self.header_font.is_null() { DeleteObject(self.header_font); self.header_font = ptr::null_mut(); }
            if !self.background_brush.is_null() { DeleteObject(self.background_brush); self.background_brush = ptr::null_mut(); }
            if !self.key_brush.is_null() { DeleteObject(self.key_brush); self.key_brush = ptr::null_mut(); }
            if !self.disabled_brush.is_null() { DeleteObject(self.disabled_brush); self.disabled_brush = ptr::null_mut(); }
            for brush in self.color_brushes.iter_mut() {
                if !brush.is_null() { DeleteObject(*brush); *brush = ptr::null_mut(); }
            }
            if !self.border_pen.is_null() { DeleteObject(self.border_pen); self.border_pen = ptr::null_mut(); }
            if !self.key_pen.is_null() { DeleteObject(self.key_pen); self.key_pen = ptr::null_mut(); }
            if !self.class_name.is_empty() && !self.instance.is_null() {
                let mut class_w = self.class_name.clone();
                class_w.push(0);
                UnregisterClassW(class_w.as_ptr(), self.instance);
                self.class_name.clear();
            }
        }
        self.band_window.clear();
        self.attachment = Attachment::None;
        self.window_width = 0;
        self.window_height = 0;
        self.shown = false;
        self.visible = false;
        self.fade_active = false;
        self.alpha = 0.0;
        self.reset_highlights();
        self.mem_width = 0;
        self.mem_height = 0;
    }

    fn update_metrics(&mut self, dpi: i32, width: i32) {
        self.dpi = if dpi > 0 { dpi } else { 96 };
        let dpi = self.dpi;
        self.width = width.max(scale(240, dpi));
        self.pad = scale(8, dpi);
        self.gap = scale(3, dpi);
        self.key_radius = scale(4, dpi);
        self.radius = scale(12, dpi);
        let content = self.width - self.pad * 2;
        self.key_width = scale(14, dpi).max((content - (MAX_COLUMNS - 1) * self.gap) / MAX_COLUMNS);
        self.key_height = (self.key_width * 11 / 10).clamp(scale(22, dpi), scale(38, dpi));
        self.header_height = scale(24, dpi);
        self.header_gap = scale(4, dpi);
        self.height = compute_keyboard_height(self.width, dpi);
        unsafe {
            if !self.key_font.is_null() { DeleteObject(self.key_font); self.key_font = ptr::null_mut(); }
            if !self.label_font.is_null() { DeleteObject(self.label_font); self.label_font = ptr::null_mut(); }
            if !self.header_font.is_null() { DeleteObject(self.header_font); self.header_font = ptr::null_mut(); }
            let zhuyin_size = scale(9, dpi).max(self.key_width * 5 / 12);
            let label_size = scale(7, dpi).max(self.key_width * 3 / 10);
            let face = wide_nul("Microsoft JhengHei UI");
            self.key_font = CreateFontW(
                -zhuyin_size, 0, 0, 0, FW_NORMAL as i32, 0, 0, 0,
                DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32, (DEFAULT_PITCH | FF_DONTCARE) as u32, face.as_ptr(),
            );
            self.label_font = CreateFontW(
                -label_size, 0, 0, 0, FW_NORMAL as i32, 0, 0, 0,
                DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32, (DEFAULT_PITCH | FF_DONTCARE) as u32, face.as_ptr(),
            );
            self.header_font = CreateFontW(
                -scale(12, dpi), 0, 0, 0, FW_NORMAL as i32, 0, 0, 0,
                DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32, (DEFAULT_PITCH | FF_DONTCARE) as u32, face.as_ptr(),
            );
        }
        unsafe {
            if !self.mem_bitmap.is_null() {
                if !self.mem_dc.is_null() && !self.old_bitmap.is_null() {
                    SelectObject(self.mem_dc, self.old_bitmap);
                    self.old_bitmap = ptr::null_mut();
                }
                DeleteObject(self.mem_bitmap);
                self.mem_bitmap = ptr::null_mut();
                self.mem_bits = ptr::null_mut();
                self.mem_width = 0;
                self.mem_height = 0;
            }
        }
    }

    pub fn height_for(&self, candidate_width: i32, dpi: i32) -> i32 {
        let resolved_dpi = if dpi > 0 { dpi } else { self.dpi };
        if candidate_width <= 0 {
            return 0;
        }
        compute_keyboard_height(candidate_width, resolved_dpi)
    }

    pub fn set_animation_enabled(&mut self, enabled: bool) {
        if self.animation_enabled == enabled {
            return;
        }
        self.animation_enabled = enabled;
        if !enabled {
            self.clear_key_anims();
            if self.fade_active {
                let target_visible = self.fade_target_visible;
                self.fade_active = false;
                if target_visible {
                    self.alpha = 255.0;
                    self.apply_alpha();
                } else {
                    self.hide_now();
                    return;
                }
            } else if self.shown && self.alpha < 255.0 {
                self.alpha = 255.0;
                self.apply_alpha();
            }
            if !self.hwnd.is_null() && self.visible {
                unsafe { InvalidateRect(self.hwnd, ptr::null(), 0); }
            }
            self.stop_timer_if_idle();
        }
    }

    fn apply_alpha(&mut self) {
        if self.hwnd.is_null() || self.mem_dc.is_null() || self.mem_bitmap.is_null() {
            return;
        }
        unsafe {
            present_layered(
                self.hwnd,
                self.mem_dc,
                self.width,
                self.height,
                self.window_x,
                self.window_y,
                self.alpha,
            );
        }
    }

    unsafe fn render_surface_now(&mut self) {
        let dc = GetDC(ptr::null_mut());
        if dc.is_null() {
            return;
        }
        self.paint(dc);
        ReleaseDC(ptr::null_mut(), dc);
    }

    fn begin_fade_timer_resolution(&mut self) {
        if !self.fade_timer_period_active {
            unsafe { timeBeginPeriod(1); }
            self.fade_timer_period_active = true;
        }
    }

    fn end_fade_timer_resolution(&mut self) {
        if self.fade_timer_period_active {
            unsafe { timeEndPeriod(1); }
            self.fade_timer_period_active = false;
        }
    }

    fn ensure_fade_timer(&mut self) {
        if self.hwnd.is_null() || self.fade_timer_running {
            return;
        }
        self.begin_fade_timer_resolution();
        unsafe {
            if SetTimer(self.hwnd, FADE_TIMER_ID, FADE_TIMER_INTERVAL_MS, None) != 0 {
                self.fade_timer_running = true;
            } else {
                self.end_fade_timer_resolution();
            }
        }
    }

    fn stop_fade_timer(&mut self) {
        if !self.hwnd.is_null() && self.fade_timer_running {
            unsafe { KillTimer(self.hwnd, FADE_TIMER_ID); }
            self.fade_timer_running = false;
        }
        self.end_fade_timer_resolution();
    }

    fn stop_timer_if_idle(&mut self) {
        if self.fade_active || self.highlight_anim_active {
            return;
        }
        self.stop_fade_timer();
    }

    fn start_fade(&mut self, target_visible: bool, duration_ms: f64) {
        if self.hwnd.is_null() {
            return;
        }
        let target_alpha = if target_visible { 255.0 } else { 0.0 };
        let remaining_fraction = ((target_alpha - self.alpha).abs() / 255.0).clamp(0.0, 1.0);
        if remaining_fraction <= 0.001 {
            self.fade_active = false;
            self.alpha = target_alpha;
            self.apply_alpha();
            if target_visible {
                self.stop_timer_if_idle();
            } else {
                self.hide_now();
            }
            return;
        }
        self.fade_active = true;
        self.fade_target_visible = target_visible;
        self.fade_start_ms = now_ms();
        self.fade_from_alpha = self.alpha;
        self.fade_to_alpha = target_alpha;
        self.fade_duration_ms = (duration_ms * remaining_fraction).max(30.0);
        self.ensure_fade_timer();
    }

    fn tick_fade(&mut self) {
        if !self.fade_active {
            return;
        }
        let now = now_ms();
        let raw = ((now - self.fade_start_ms) / self.fade_duration_ms.max(1.0)).clamp(0.0, 1.0);
        let factor = popup_fade_factor(raw, self.fade_target_visible);
        self.alpha = self.fade_from_alpha + (self.fade_to_alpha - self.fade_from_alpha) * factor;
        self.apply_alpha();
        if raw >= 1.0 {
            let target_visible = self.fade_target_visible;
            self.fade_active = false;
            self.alpha = self.fade_to_alpha;
            self.apply_alpha();
            if target_visible {
                self.stop_timer_if_idle();
            } else {
                self.hide_now();
            }
        }
    }

    fn tick_highlight_animations(&mut self) {
        if !self.highlight_anim_active {
            return;
        }
        let now = now_ms();
        let mut still_active = false;
        for anim in self.key_anims.iter_mut() {
            if anim.active {
                if now - anim.start_ms >= KEY_ANIM_DURATION_MS {
                    anim.active = false;
                } else {
                    still_active = true;
                }
            }
        }
        for step in &self.highlight_steps {
            if now < step.born_ms + ARROW_ANIM_DURATION_MS {
                still_active = true;
            }
        }
        if !self.hwnd.is_null() && self.visible {
            unsafe { InvalidateRect(self.hwnd, ptr::null(), 0); }
        }
        if !still_active {
            self.highlight_anim_active = false;
            self.stop_timer_if_idle();
        }
    }

    fn hide_now(&mut self) {
        self.fade_active = false;
        self.shown = false;
        self.alpha = 0.0;
        self.clear_key_anims();
        unsafe {
            if !self.hwnd.is_null() && IsWindowVisible(self.hwnd) != 0 {
                ShowWindow(self.hwnd, SW_HIDE);
            }
        }
        self.stop_fade_timer();
    }

    pub fn show(&mut self, candidate_rect: &RECT, dpi: i32, title: &[u16], page: i32, page_count: i32) {
        if self.hwnd.is_null() {
            return;
        }
        let candidate_width = candidate_rect.right - candidate_rect.left;
        if candidate_width <= 0 {
            self.hide();
            return;
        }
        self.candidate_rect = *candidate_rect;
        self.has_candidate_rect = true;
        self.title = title.to_vec();
        self.page = page;
        self.page_count = page_count;
        let resolved_dpi = if dpi > 0 { dpi } else { self.dpi };
        if resolved_dpi != self.dpi || candidate_width != self.width {
            self.update_metrics(resolved_dpi, candidate_width);
        }
        unsafe {
            let monitor = MonitorFromRect(candidate_rect, MONITOR_DEFAULTTONEAREST);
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
            let mut x = candidate_rect.left;
            let mut y = candidate_rect.top - self.height;
            self.attachment = Attachment::Above;
            if x + self.width > work.right {
                x = work.right - self.width;
            }
            if x < work.left {
                x = work.left;
            }
            if y + self.height > work.bottom {
                y = work.bottom - self.height;
            }
            if y < work.top {
                y = work.top;
            }
            let starting_show = !self.shown;
            let placement_changed = starting_show
                || self.window_x != x
                || self.window_y != y
                || self.window_width != self.width
                || self.window_height != self.height;
            let reversing_fade =
                !starting_show && self.fade_active && !self.fade_target_visible;
            if starting_show {
                self.alpha = if self.animation_enabled { 0.0 } else { 255.0 };
                self.fade_active = false;
                self.shown = true;
            } else if reversing_fade && !self.animation_enabled {
                self.fade_active = false;
                self.alpha = 255.0;
            } else if !reversing_fade && !self.animation_enabled && self.alpha < 255.0 {
                self.fade_active = false;
                self.alpha = 255.0;
            }
            self.window_x = x;
            self.window_y = y;
            self.window_width = self.width;
            self.window_height = self.height;
            let mut painted = false;
            if placement_changed {
                // Compose and commit the frame into the layered surface before
                // moving or showing the window, so no blank/resized surface is
                // presented.
                self.render_surface_now();
                painted = true;
                SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, self.width, self.height,
                             SWP_NOACTIVATE | SWP_SHOWWINDOW);
            }
            if starting_show {
                if self.animation_enabled {
                    self.start_fade(true, WINDOW_SHOW_DURATION_MS);
                } else {
                    self.alpha = 255.0;
                    self.apply_alpha();
                    self.stop_timer_if_idle();
                }
            } else if reversing_fade {
                if self.animation_enabled {
                    self.start_fade(true, WINDOW_SHOW_DURATION_MS);
                } else {
                    self.apply_alpha();
                    self.stop_timer_if_idle();
                }
            } else if !self.animation_enabled && self.alpha < 255.0 {
                self.apply_alpha();
                self.stop_timer_if_idle();
            }
            self.visible = true;
            if !painted {
                self.render_surface_now();
            }
        }
    }

    pub fn hide(&mut self) {
        self.visible = false;
        self.attachment = Attachment::None;
        if self.hwnd.is_null() {
            return;
        }
        if self.animation_enabled && self.shown && self.alpha > 0.5 {
            if !(self.fade_active && !self.fade_target_visible) {
                self.start_fade(false, WINDOW_HIDE_DURATION_MS);
            }
            return;
        }
        self.hide_now();
    }

    pub fn highlight(&mut self, vk: u32) -> bool {
        if find_key(vk).is_none() {
            return false;
        }
        let now = now_ms();
        let old_index = self.key_colors.get(vk as usize).copied().unwrap_or(-1);
        self.color_index = next_virtual_key_color(self.color_index);
        if (vk as usize) < self.key_colors.len() {
            self.key_colors[vk as usize] = self.color_index;
        }
        self.highlight_steps.retain(|step| step.vk != vk);
        self.highlight_steps.push(HighlightStep {
            vk,
            color: self.color_index,
            born_ms: now,
        });
        let animate = self.animation_enabled && !self.hwnd.is_null();
        if animate {
            self.start_key_anim(vk, old_index, self.color_index, now);
            self.highlight_anim_active = true;
            self.ensure_fade_timer();
        }
        if !self.hwnd.is_null() && self.visible {
            unsafe { self.render_surface_now(); }
        }
        true
    }

    pub fn attachment(&self) -> Attachment {
        self.attachment
    }

    unsafe fn recreate_back_buffer(&mut self, reference: HDC) {
        if self.mem_dc.is_null() {
            self.mem_dc = CreateCompatibleDC(reference);
            if self.mem_dc.is_null() {
                return;
            }
        }
        if self.mem_bitmap.is_null() || self.mem_width != self.width || self.mem_height != self.height {
            if !self.old_bitmap.is_null() {
                SelectObject(self.mem_dc, self.old_bitmap);
                self.old_bitmap = ptr::null_mut();
            }
            if !self.mem_bitmap.is_null() {
                DeleteObject(self.mem_bitmap);
                self.mem_bitmap = ptr::null_mut();
                self.mem_bits = ptr::null_mut();
            }
            let (bitmap, bits) = create_dib(reference, self.width, self.height);
            self.mem_bitmap = bitmap;
            self.mem_bits = bits;
            if self.mem_bitmap.is_null() || self.mem_bits.is_null() {
                return;
            }
            self.old_bitmap = SelectObject(self.mem_dc, self.mem_bitmap);
            self.mem_width = self.width;
            self.mem_height = self.height;
        }
    }

    unsafe fn paint(&mut self, target: HDC) {
        if target.is_null() || self.width <= 0 || self.height <= 0 {
            return;
        }
        self.recreate_back_buffer(target);
        if self.mem_dc.is_null() || self.mem_bitmap.is_null() {
            return;
        }
        let full = RECT { left: 0, top: 0, right: self.width, bottom: self.height };
        FillRect(self.mem_dc, &full, self.background_brush);
        SetBkMode(self.mem_dc, TRANSPARENT as i32);
        if !self.header_font.is_null() {
            SelectObject(self.mem_dc, self.header_font);
        }
        SetTextColor(self.mem_dc, HEADER_TEXT_COLOR_RGB);
        let mut header_left = RECT {
            left: self.pad + scale(2, self.dpi),
            top: self.pad,
            right: self.width - self.pad - scale(44, self.dpi),
            bottom: self.pad + self.header_height,
        };
        DrawTextW(
            self.mem_dc,
            self.title.as_ptr(),
            self.title.len() as i32,
            &mut header_left,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        let page_text = format!("{}/{}", self.page + 1, self.page_count.max(1));
        let page_w = wide(&page_text);
        let mut header_right = RECT {
            left: self.width - self.pad - scale(48, self.dpi),
            top: self.pad,
            right: self.width - self.pad,
            bottom: self.pad + self.header_height,
        };
        DrawTextW(
            self.mem_dc,
            page_w.as_ptr(),
            page_w.len() as i32,
            &mut header_right,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        let now = now_ms();
        let keys_top = self.pad + self.header_height + self.header_gap;
        let mut key_rects = [RECT { left: 0, top: 0, right: 0, bottom: 0 }; 256];
        let mut has_key_rect = [false; 256];
        for (row_index, row) in ROWS.iter().enumerate() {
            let row_width = row.len() as i32 * self.key_width + (row.len() as i32 - 1) * self.gap;
            let left = self.pad + (self.width - self.pad * 2 - row_width) / 2;
            let top = keys_top + row_index as i32 * (self.key_height + self.gap);
            for (col, key) in row.iter().enumerate() {
                let rect = RECT {
                    left: left + col as i32 * (self.key_width + self.gap),
                    top,
                    right: left + col as i32 * (self.key_width + self.gap) + self.key_width,
                    bottom: top + self.key_height,
                };
                if (key.vk as usize) < key_rects.len() {
                    key_rects[key.vk as usize] = rect;
                    has_key_rect[key.vk as usize] = true;
                }
                let mapped = key.zhuyin.is_some();
                let key_color = if (key.vk as usize) < self.key_colors.len() {
                    self.key_colors[key.vk as usize]
                } else {
                    -1
                };
                let active = key_color >= 0;
                let active_text = if key_color == 2 {
                    ACTIVE_DARK_TEXT_COLOR_RGB
                } else {
                    ACTIVE_TEXT_COLOR_RGB
                };
                let anim = self.key_anims.get(key.vk as usize).copied().unwrap_or(KeyAnim::IDLE);
                let mut mix = 1.0f64;
                let mut display_rect = rect;
                if anim.active {
                    let t = ((now - anim.start_ms) / KEY_ANIM_DURATION_MS).clamp(0.0, 1.0);
                    mix = key_color_mix(t);
                    if anim.to_active {
                        display_rect = scale_rect_about_center(&rect, key_pop_scale(t));
                    }
                }
                let mut transient_brush: HBRUSH = ptr::null_mut();
                let fill = if anim.active {
                    let color = blend_color(anim.from_fill, anim.to_fill, mix);
                    transient_brush = CreateSolidBrush(color);
                    if transient_brush.is_null() {
                        if mapped { self.key_brush } else { self.disabled_brush }
                    } else {
                        transient_brush
                    }
                } else if active {
                    self.color_brushes[key_color as usize]
                } else if mapped {
                    self.key_brush
                } else {
                    self.disabled_brush
                };
                let resolve_text = |base: u32, active_color: u32| -> u32 {
                    if anim.active {
                        if anim.from_active && anim.to_active {
                            blend_color(anim.from_text, anim.to_text, mix)
                        } else if anim.to_active {
                            blend_color(base, anim.to_text, mix)
                        } else if anim.from_active {
                            blend_color(anim.from_text, base, mix)
                        } else {
                            base
                        }
                    } else if active {
                        active_color
                    } else {
                        base
                    }
                };
                let zhuyin_text = resolve_text(TEXT_COLOR_RGB, active_text);
                let label_text = resolve_text(MUTED_TEXT_COLOR_RGB, active_text);
                let old_pen = SelectObject(self.mem_dc, self.key_pen);
                let old_brush = SelectObject(self.mem_dc, fill);
                RoundRect(
                    self.mem_dc,
                    display_rect.left,
                    display_rect.top,
                    display_rect.right,
                    display_rect.bottom,
                    self.key_radius * 2,
                    self.key_radius * 2,
                );
                SelectObject(self.mem_dc, old_brush);
                SelectObject(self.mem_dc, old_pen);
                if !transient_brush.is_null() {
                    DeleteObject(transient_brush);
                }
                if !mapped {
                    if !self.label_font.is_null() {
                        SelectObject(self.mem_dc, self.label_font);
                    }
                    SetTextColor(self.mem_dc, label_text);
                    let latin = wide(key.latin);
                    let mut label_rect = rect;
                    DrawTextW(self.mem_dc, latin.as_ptr(), latin.len() as i32, &mut label_rect,
                              DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                    continue;
                }
                if !self.key_font.is_null() {
                    SelectObject(self.mem_dc, self.key_font);
                }
                SetTextColor(self.mem_dc, zhuyin_text);
                let zhuyin = wide(key.zhuyin.unwrap());
                let mut zhuyin_rect = rect;
                zhuyin_rect.top -= scale(2, self.dpi);
                DrawTextW(self.mem_dc, zhuyin.as_ptr(), zhuyin.len() as i32, &mut zhuyin_rect,
                          DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                if !self.label_font.is_null() {
                    SelectObject(self.mem_dc, self.label_font);
                }
                SetTextColor(self.mem_dc, label_text);
                let latin = wide(key.latin);
                let mut label_rect = rect;
                label_rect.left += scale(2, self.dpi);
                label_rect.right -= scale(3, self.dpi);
                label_rect.top += scale(1, self.dpi);
                label_rect.bottom -= scale(2, self.dpi);
                DrawTextW(self.mem_dc, latin.as_ptr(), latin.len() as i32, &mut label_rect,
                          DT_RIGHT | DT_BOTTOM | DT_SINGLELINE | DT_NOPREFIX);
            }
        }
        for index in 1..self.highlight_steps.len() {
            let from_vk = self.highlight_steps[index - 1].vk;
            let to_vk = self.highlight_steps[index].vk;
            if (from_vk as usize) >= key_rects.len() || (to_vk as usize) >= key_rects.len() {
                continue;
            }
            if !has_key_rect[from_vk as usize] || !has_key_rect[to_vk as usize] {
                continue;
            }
            let raw = if self.animation_enabled {
                ((now - self.highlight_steps[index].born_ms) / ARROW_ANIM_DURATION_MS)
                    .clamp(0.0, 1.0)
            } else {
                1.0
            };
            let progress = arrow_draw_progress(raw);
            draw_arrow(self.mem_dc, &key_rects[from_vk as usize], &key_rects[to_vk as usize],
                       self.highlight_steps[index - 1].color, self.dpi, progress);
        }
        let old_pen = SelectObject(self.mem_dc, self.border_pen);
        let old_brush = SelectObject(self.mem_dc, GetStockObject(NULL_BRUSH as i32));
        Rectangle(self.mem_dc, 0, 0, self.width, self.height);
        SelectObject(self.mem_dc, old_brush);
        SelectObject(self.mem_dc, old_pen);
        apply_rounded_alpha(
            self.mem_bits,
            self.width,
            self.height,
            self.radius,
            true,
            self.attachment == Attachment::None,
        );
        self.apply_alpha();
    }

    unsafe extern "system" fn static_wnd_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if message == WM_NCCREATE {
            let create = &*(lparam as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut VirtualKeyboard;
        if !ptr.is_null() {
            return (*ptr).wnd_proc(hwnd, message, wparam, lparam);
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }

    unsafe fn wnd_proc(&mut self, hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match message {
            WM_ERASEBKGND => 1,
            WM_TIMER => {
                if wparam == FADE_TIMER_ID {
                    self.tick_fade();
                    self.tick_highlight_animations();
                }
                0
            }
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                self.paint(dc);
                EndPaint(hwnd, &mut ps);
                0
            }
            WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
            WM_DPICHANGED => {
                let dpi = (wparam & 0xFFFF) as i32;
                if self.has_candidate_rect {
                    let rect = self.candidate_rect;
                    let title = self.title.clone();
                    let page = self.page;
                    let count = self.page_count;
                    self.show(&rect, dpi, &title, page, count);
                } else {
                    self.update_metrics(dpi, self.width);
                    InvalidateRect(hwnd, ptr::null(), 0);
                }
                0
            }
            WM_RBUTTONUP => {
                if self.visible {
                    config::open_settings_app();
                }
                0
            }
            WM_NCHITTEST => HTCLIENT as LRESULT,
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

impl Default for VirtualKeyboard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for VirtualKeyboard {
    fn drop(&mut self) {
        self.destroy();
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn wide_nul(text: &str) -> Vec<u16> {
    let mut out = wide(text);
    out.push(0);
    out
}

const ERROR_CLASS_ALREADY_EXISTS: u32 = 1410;
