use std::ffi::c_void;
use std::ptr;
use std::sync::OnceLock;
use std::time::Instant;

use conime_config as config;

use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CombineRgn, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW,
    CreatePen, CreateRectRgn, CreateRoundRectRgn, CreateSolidBrush, DeleteDC, DeleteObject,
    DrawTextW, EndPaint, FillRect, GetMonitorInfoW, GetStockObject, InvalidateRect, LineTo,
    MonitorFromRect, MoveToEx, Polygon, Rectangle, RoundRect, SelectObject, SetBkMode,
    SetTextColor, SetWindowRgn, HBITMAP, HBRUSH, HDC, HFONT, HGDIOBJ, HPEN, MONITORINFO,
    PAINTSTRUCT, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, DEFAULT_CHARSET, DEFAULT_PITCH,
    DT_BOTTOM, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE,
    DT_VCENTER, FF_DONTCARE, FW_NORMAL, MONITOR_DEFAULTTONEAREST, NULL_BRUSH, OUT_DEFAULT_PRECIS,
    PS_SOLID, RGN_OR, SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetSystemMetrics, GetWindowLongPtrW,
    IsWindowVisible, KillTimer, LoadCursorW, RegisterClassExW, SetLayeredWindowAttributes,
    SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, UnregisterClassW, CREATESTRUCTW,
    CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HTCLIENT, HWND_TOPMOST, IDC_ARROW, LWA_ALPHA,
    MA_NOACTIVATE, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE,
    WM_DPICHANGED, WM_ERASEBKGND, WM_MOUSEACTIVATE, WM_NCCREATE, WM_NCHITTEST, WM_PAINT,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

pub const VIRTUAL_KEY_COLOR_COUNT: i32 = 7;

const FADE_TIMER_ID: usize = 1;
const FADE_TIMER_INTERVAL_MS: u32 = 8;
const WINDOW_SHOW_DURATION_MS: f64 = 140.0;
const WINDOW_HIDE_DURATION_MS: f64 = 100.0;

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

unsafe fn draw_arrow(dc: HDC, from_rect: &RECT, to_rect: &RECT, color_index: i32, dpi: i32) {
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
    let tip = rect_edge_toward(to_rect, to_center, from_center);
    let dx = (tip.x - tail.x) as f64;
    let dy = (tip.y - tail.y) as f64;
    let length = (dx * dx + dy * dy).sqrt();
    if length < 2.0 {
        return;
    }
    let ux = dx / length;
    let uy = dy / length;
    let head_length = 4.max(scale(8, dpi).min((length * 0.55) as i32));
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
}

pub struct VirtualKeyboard {
    class_name: Vec<u16>,
    hwnd: HWND,
    instance: *mut c_void,
    mem_dc: HDC,
    mem_bitmap: HBITMAP,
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
    window_x: i32,
    window_y: i32,
    window_width: i32,
    window_height: i32,
    region_width: i32,
    region_height: i32,
    region_radius: i32,
    region_attachment: Attachment,
}

impl VirtualKeyboard {
    pub fn new() -> Self {
        Self {
            class_name: Vec::new(),
            hwnd: ptr::null_mut(),
            instance: ptr::null_mut(),
            mem_dc: ptr::null_mut(),
            mem_bitmap: ptr::null_mut(),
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
            window_x: 0,
            window_y: 0,
            window_width: 0,
            window_height: 0,
            region_width: 0,
            region_height: 0,
            region_radius: 0,
            region_attachment: Attachment::None,
        }
    }

    pub fn create(&mut self, instance: *mut c_void) -> bool {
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
            let hwnd = CreateWindowExW(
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
            SetLayeredWindowAttributes(self.hwnd, 0, 0, LWA_ALPHA);
            self.update_metrics(96, scale(412, 96));
            true
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn reset_highlights(&mut self) {
        self.color_index = -1;
        self.key_colors = [-1; 256];
        self.highlight_steps.clear();
        if !self.hwnd.is_null() && self.visible {
            unsafe { InvalidateRect(self.hwnd, ptr::null(), 0); }
        }
    }

    pub fn remove_highlight(&mut self, vk: u32) -> bool {
        let Some(index) = self.highlight_steps.iter().position(|step| step.vk == vk) else {
            return false;
        };
        self.highlight_steps.remove(index);
        self.key_colors = [-1; 256];
        for step in &self.highlight_steps {
            if (step.vk as usize) < self.key_colors.len() {
                self.key_colors[step.vk as usize] = step.color;
            }
        }
        self.color_index = self.highlight_steps.last().map(|s| s.color).unwrap_or(-1);
        if !self.hwnd.is_null() && self.visible {
            unsafe { InvalidateRect(self.hwnd, ptr::null(), 0); }
        }
        true
    }

    pub fn destroy(&mut self) {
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
        self.attachment = Attachment::None;
        self.region_attachment = Attachment::None;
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
        self.update_region();
        unsafe {
            if !self.mem_bitmap.is_null() {
                if !self.mem_dc.is_null() && !self.old_bitmap.is_null() {
                    SelectObject(self.mem_dc, self.old_bitmap);
                    self.old_bitmap = ptr::null_mut();
                }
                DeleteObject(self.mem_bitmap);
                self.mem_bitmap = ptr::null_mut();
                self.mem_width = 0;
                self.mem_height = 0;
            }
        }
    }

    fn update_region(&mut self) {
        if self.hwnd.is_null() || self.width <= 0 || self.height <= 0 {
            return;
        }
        if self.region_width == self.width
            && self.region_height == self.height
            && self.region_radius == self.radius
            && self.region_attachment == self.attachment
        {
            return;
        }
        unsafe {
            let region = CreateRoundRectRgn(0, 0, self.width + 1, self.height + 1,
                                            self.radius * 2, self.radius * 2);
            if region.is_null() {
                return;
            }
            if self.attachment != Attachment::None && self.radius > 0 {
                let radius = self.radius.min(self.width).min(self.height);
                let strip = CreateRectRgn(0, self.height - radius, self.width + 1, self.height + 1);
                if !strip.is_null() {
                    CombineRgn(region, region, strip, RGN_OR);
                    DeleteObject(strip);
                }
            }
            if SetWindowRgn(self.hwnd, region, 1) == 0 {
                DeleteObject(region);
                self.region_width = 0;
                self.region_height = 0;
                self.region_attachment = Attachment::None;
                return;
            }
            self.region_width = self.width;
            self.region_height = self.height;
            self.region_radius = self.radius;
            self.region_attachment = self.attachment;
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
            if self.fade_active {
                let target_visible = self.fade_target_visible;
                self.fade_active = false;
                if target_visible {
                    self.alpha = 255.0;
                    self.apply_alpha();
                    self.stop_fade_timer();
                } else {
                    self.hide_now();
                }
            } else if self.shown && self.alpha < 255.0 {
                self.alpha = 255.0;
                self.apply_alpha();
                self.stop_fade_timer();
            }
        }
    }

    fn apply_alpha(&mut self) {
        if self.hwnd.is_null() {
            return;
        }
        let alpha = self.alpha.round().clamp(0.0, 255.0) as u8;
        unsafe { SetLayeredWindowAttributes(self.hwnd, 0, alpha, LWA_ALPHA); }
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
                self.stop_fade_timer();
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
        let eased = 1.0 - (1.0 - raw) * (1.0 - raw) * (1.0 - raw);
        self.alpha = self.fade_from_alpha + (self.fade_to_alpha - self.fade_from_alpha) * eased;
        self.apply_alpha();
        if raw >= 1.0 {
            let target_visible = self.fade_target_visible;
            self.fade_active = false;
            self.alpha = self.fade_to_alpha;
            self.apply_alpha();
            if target_visible {
                self.stop_fade_timer();
            } else {
                self.hide_now();
            }
        }
    }

    fn hide_now(&mut self) {
        self.fade_active = false;
        self.shown = false;
        self.alpha = 0.0;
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
            self.update_region();
            let was_shown = self.shown;
            if !self.shown {
                if self.animation_enabled {
                    self.alpha = 0.0;
                    self.apply_alpha();
                    self.fade_active = false;
                    self.start_fade(true, WINDOW_SHOW_DURATION_MS);
                } else {
                    self.fade_active = false;
                    self.alpha = 255.0;
                    self.apply_alpha();
                    self.stop_fade_timer();
                }
                self.shown = true;
            } else if self.fade_active && !self.fade_target_visible {
                if self.animation_enabled {
                    self.start_fade(true, WINDOW_SHOW_DURATION_MS);
                } else {
                    self.fade_active = false;
                    self.alpha = 255.0;
                    self.apply_alpha();
                    self.stop_fade_timer();
                }
            } else if !self.animation_enabled && self.alpha < 255.0 {
                self.fade_active = false;
                self.alpha = 255.0;
                self.apply_alpha();
                self.stop_fade_timer();
            }
            if !was_shown
                || self.window_x != x
                || self.window_y != y
                || self.window_width != self.width
                || self.window_height != self.height
            {
                SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, self.width, self.height,
                             SWP_NOACTIVATE | SWP_SHOWWINDOW);
                self.window_x = x;
                self.window_y = y;
                self.window_width = self.width;
                self.window_height = self.height;
            }
            self.visible = true;
            InvalidateRect(self.hwnd, ptr::null(), 0);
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
        self.color_index = next_virtual_key_color(self.color_index);
        if (vk as usize) < self.key_colors.len() {
            self.key_colors[vk as usize] = self.color_index;
        }
        self.highlight_steps.retain(|step| step.vk != vk);
        self.highlight_steps.push(HighlightStep { vk, color: self.color_index });
        if !self.hwnd.is_null() && self.visible {
            unsafe { InvalidateRect(self.hwnd, ptr::null(), 0); }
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
            }
            self.mem_bitmap = CreateCompatibleBitmap(reference, self.width, self.height);
            if self.mem_bitmap.is_null() {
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
                let active_text = if key_color == 2 { ACTIVE_DARK_TEXT_COLOR_RGB } else { ACTIVE_TEXT_COLOR_RGB };
                let fill = if active {
                    self.color_brushes[key_color as usize]
                } else if mapped {
                    self.key_brush
                } else {
                    self.disabled_brush
                };
                let old_pen = SelectObject(self.mem_dc, self.key_pen);
                let old_brush = SelectObject(self.mem_dc, fill);
                RoundRect(self.mem_dc, rect.left, rect.top, rect.right, rect.bottom,
                          self.key_radius * 2, self.key_radius * 2);
                SelectObject(self.mem_dc, old_brush);
                SelectObject(self.mem_dc, old_pen);
                if !mapped {
                    if !self.label_font.is_null() {
                        SelectObject(self.mem_dc, self.label_font);
                    }
                    SetTextColor(self.mem_dc, if active { active_text } else { MUTED_TEXT_COLOR_RGB });
                    let latin = wide(key.latin);
                    let mut label_rect = rect;
                    DrawTextW(self.mem_dc, latin.as_ptr(), latin.len() as i32, &mut label_rect,
                              DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                    continue;
                }
                if !self.key_font.is_null() {
                    SelectObject(self.mem_dc, self.key_font);
                }
                SetTextColor(self.mem_dc, if active { active_text } else { TEXT_COLOR_RGB });
                let zhuyin = wide(key.zhuyin.unwrap());
                let mut zhuyin_rect = rect;
                zhuyin_rect.top -= scale(2, self.dpi);
                DrawTextW(self.mem_dc, zhuyin.as_ptr(), zhuyin.len() as i32, &mut zhuyin_rect,
                          DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                if !self.label_font.is_null() {
                    SelectObject(self.mem_dc, self.label_font);
                }
                SetTextColor(self.mem_dc, if active { active_text } else { MUTED_TEXT_COLOR_RGB });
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
            draw_arrow(self.mem_dc, &key_rects[from_vk as usize], &key_rects[to_vk as usize],
                       self.highlight_steps[index - 1].color, self.dpi);
        }
        let old_pen = SelectObject(self.mem_dc, self.border_pen);
        let old_brush = SelectObject(self.mem_dc, GetStockObject(NULL_BRUSH as i32));
        Rectangle(self.mem_dc, 0, 0, self.width, self.height);
        SelectObject(self.mem_dc, old_brush);
        SelectObject(self.mem_dc, old_pen);
        BitBlt(target, 0, 0, self.width, self.height, self.mem_dc, 0, 0, SRCCOPY);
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
