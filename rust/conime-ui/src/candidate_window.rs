use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use conime_config as config;
use conime_engine::{badge_column_for_index, badge_row_for_index, WindowState, GRID_COLS, GRID_ROWS, PAGE_SIZE};

use crate::animation::{
    blend_color, fill_settle, flight_path_progress, flight_scale_factor, highlight_move,
    popup_fade_factor, scale_phase_factor, selection_reveal, sweep_progress,
};
use crate::layered::{apply_rounded_alpha, create_dib, present_layered};
use crate::window_band::{
    create_ime_window_for_band, raise_overlay_topmost, BandAwareWindow, ZBID_DESKTOP,
};

use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, GetDC,
    GetMonitorInfoW, GetStockObject, InvalidateRect, MonitorFromRect, Rectangle, ReleaseDC,
    RoundRect, SelectObject, SetBkMode, SetTextColor, HBITMAP, HBRUSH, HDC, HFONT, HGDIOBJ,
    HPEN, MONITORINFO, PAINTSTRUCT, ANTIALIASED_QUALITY, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
    DEFAULT_CHARSET, DEFAULT_PITCH, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT,
    DT_SINGLELINE, DT_TOP, DT_VCENTER, FF_DONTCARE, FW_NORMAL, MONITOR_DEFAULTTONEAREST,
    NULL_BRUSH, OUT_DEFAULT_PRECIS, PS_SOLID, TRANSPARENT,
};
use windows_sys::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, GetCursorPos, GetSystemMetrics,
    GetWindowLongPtrW, IsWindowVisible, KillTimer, LoadCursorW, RegisterClassExW,
    SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, UnregisterClassW,
    UpdateLayeredWindow, CREATESTRUCTW, CS_HREDRAW, CS_IME, CS_VREDRAW, GWLP_USERDATA,
    HTCLIENT, HTTRANSPARENT, HWND_TOPMOST, IDC_ARROW, MA_NOACTIVATE, SM_CXSCREEN,
    SM_CYSCREEN, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_SHOWWINDOW, SW_HIDE, ULW_COLORKEY,
    WM_DPICHANGED,
    WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_NCCREATE, WM_NCHITTEST,
    WM_APP, WM_PAINT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

const ANIMATION_TIMER_ID: usize = 1;
const ANIMATION_TIMER_INTERVAL_MS: u32 = 4;
const BAND_RECHECK_TIMER_ID: usize = 0x4244_5243;
const BAND_RECHECK_DELAY_MS: u32 = 40;
const WINDOW_SHOW_DURATION_MS: f64 = 55.0;
const WINDOW_HIDE_DURATION_MS: f64 = 40.0;
const COMMIT_GRID_HIDE_DURATION_MS: f64 = 45.0;
const SELECTION_REVEAL_DURATION_MS: f64 = 90.0;
const FILL_SETTLE_DURATION_MS: f64 = 90.0;
const SELECTION_TRANSITION_DURATION_MS: f64 = 180.0;
const OVERLAY_KEY_COLOR: u32 = rgb(255, 0, 255);

/// Posted by the candidate query worker (via the UI bridge) when a streamed
/// candidate snapshot is ready to be drained on the UI thread.
pub const CANDIDATE_STREAM_MESSAGE: u32 = WM_APP + 0x41;

const BACKGROUND_COLOR: u32 = rgb(238, 242, 247);
const CELL_COLOR: u32 = rgb(255, 255, 255);
const BORDER_COLOR: u32 = rgb(220, 226, 234);
const TEXT_COLOR: u32 = rgb(31, 35, 40);
const HEADER_TEXT_COLOR: u32 = rgb(94, 104, 119);
const SELECTED_TEXT_COLOR: u32 = rgb(255, 255, 255);

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

fn now_ms() -> f64 {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    ORIGIN.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

fn random_flight_height(mut min_height: i32, mut max_height: i32) -> i32 {
    if max_height < min_height {
        std::mem::swap(&mut min_height, &mut max_height);
    }
    if max_height <= min_height {
        return min_height.max(0);
    }
    static STATE: AtomicU64 = AtomicU64::new(0);
    let mut x = STATE.load(Ordering::Relaxed);
    if x == 0 {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        x = now ^ 0x9E37_79B9_7F4A_7C15;
    }
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    STATE.store(x, Ordering::Relaxed);
    let span = (max_height - min_height + 1) as u64;
    min_height + (x % span) as i32
}

fn scale(value: i32, dpi: i32) -> i32 {
    ((value as i64 * dpi as i64 + 48) / 96) as i32
}

fn same_animation_settings(left: &config::AnimationSettings, right: &config::AnimationSettings) -> bool {
    left == right
}

fn compute_flight_duration(base_ms: f64, influence_percent: i32, speed_factor: f64) -> f64 {
    let influence = influence_percent.clamp(0, 100) as f64 / 100.0;
    let factor = speed_factor.clamp(0.0, 1.0);
    let duration = base_ms * (1.0 - 0.75 * influence * factor);
    duration.max(40.0)
}

fn parabola_point(start: POINT, target: POINT, height: i32, t: f64) -> POINT {
    let u = t.clamp(0.0, 1.0);
    let x = start.x as f64 + (target.x - start.x) as f64 * u;
    let linear_y = start.y as f64 + (target.y - start.y) as f64 * u;
    let y = linear_y - 4.0 * height as f64 * u * (1.0 - u);
    POINT {
        x: x.round() as i32,
        y: y.round() as i32,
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
            .map(|c| c.to_lowercase().next().unwrap_or(c))
            .unwrap_or(char::REPLACEMENT_CHARACTER);
        hash ^= lower as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    let suffix = format!("_{:016X}", hash);
    result.extend(suffix.encode_utf16());
    result
}

fn point(x: i32, y: i32) -> POINT {
    POINT { x, y }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// Gently warms the GDI font cache for the candidate popup on a background
/// thread during activation, so the first keystroke does not pay the cold font
/// realization cost while painting the window.
pub fn prewarm_candidate_font(dpi: i32) {
    let dpi = if dpi > 0 { dpi } else { 96 };
    let size = config::load_candidate_font_size();
    let family = config::load_candidate_font_family();
    let family = if family.is_empty() {
        config::DEFAULT_CANDIDATE_FONT_FAMILY
    } else {
        &family
    };
    let candidate_face = wide_nul(family);
    let header_face = wide_nul("Microsoft JhengHei UI");
    let sample = wide("ㄅㄆㄇㄈㄉㄊㄋㄌㄍㄎㄏㄐㄑㄒㄓㄔㄕㄖㄗㄘㄙㄧㄨㄩㄚㄛㄜㄝㄞㄟㄠㄡㄢㄣㄤㄥㄦ一二三四五六七八九十中國臺灣繁體简");
    let scaled = scale(size, dpi);
    let faces = [
        (scaled, candidate_face.as_ptr()),
        (scale(12, dpi), header_face.as_ptr()),
    ];
    unsafe {
        let screen = GetDC(ptr::null_mut());
        if screen.is_null() {
            return;
        }
        let dc = CreateCompatibleDC(screen);
        if !dc.is_null() {
            for (height, face) in faces {
                let font = CreateFontW(
                    -height,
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
                    CLEARTYPE_QUALITY as u32,
                    (DEFAULT_PITCH | FF_DONTCARE) as u32,
                    face,
                );
                if font.is_null() {
                    continue;
                }
                let old = SelectObject(dc, font);
                let mut rect = RECT {
                    left: 0,
                    top: 0,
                    right: 1024,
                    bottom: height.max(16) + 8,
                };
                DrawTextW(
                    dc,
                    sample.as_ptr(),
                    sample.len() as i32,
                    &mut rect,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
                );
                SelectObject(dc, old);
                DeleteObject(font);
            }
            DeleteDC(dc);
        }
        ReleaseDC(ptr::null_mut(), screen);
    }
}

fn wide_nul(text: &str) -> Vec<u16> {
    let mut out = wide(text);
    out.push(0);
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowJoinEdge {
    None,
    Top,
    Bottom,
}

#[derive(Clone)]
struct CommitAnimation {
    active: bool,
    grid_hidden: bool,
    badge: bool,
    column: i32,
    row: i32,
    local_index: i32,
    text: Vec<u16>,
    title: Vec<u16>,
    items: Vec<Vec<u16>>,
    page: i32,
    page_count: i32,
    page_start: i32,
    item_count: i32,
    selected: i32,
    has_column_fill: bool,
    column_start_ms: f64,
    column_duration_ms: i32,
    start_ms: f64,
    row_duration_ms: i32,
    commit_delay_ms: i32,
    delay_notified: bool,
    scale_duration_ms: i32,
    scale_percent: i32,
    parabola_min_height: i32,
    parabola_max_height: i32,
    flight_base_duration_ms: i32,
    typing_speed_influence: i32,
    typing_speed_factor: f64,
    flight_height: i32,
    flight_duration_ms: f64,
    cell_rect: RECT,
    start_center_screen: POINT,
    target_screen: POINT,
    column_color: u32,
    row_color: u32,
    selection_color: u32,
    current_scale: f64,
    current_center_screen: POINT,
    overlay_shown: bool,
}

impl Default for CommitAnimation {
    fn default() -> Self {
        Self {
            active: false,
            grid_hidden: false,
            badge: false,
            column: 0,
            row: 0,
            local_index: 0,
            text: Vec::new(),
            title: Vec::new(),
            items: Vec::new(),
            page: 0,
            page_count: 0,
            page_start: 0,
            item_count: 0,
            selected: 0,
            has_column_fill: false,
            column_start_ms: 0.0,
            column_duration_ms: 0,
            start_ms: 0.0,
            row_duration_ms: 0,
            commit_delay_ms: 0,
            delay_notified: false,
            scale_duration_ms: 0,
            scale_percent: 200,
            parabola_min_height: 0,
            parabola_max_height: 0,
            flight_base_duration_ms: 420,
            typing_speed_influence: 100,
            typing_speed_factor: 0.0,
            flight_height: 0,
            flight_duration_ms: 0.0,
            cell_rect: RECT { left: 0, top: 0, right: 0, bottom: 0 },
            start_center_screen: point(0, 0),
            target_screen: point(0, 0),
            column_color: config::DEFAULT_COLUMN_FILL_COLOR,
            row_color: config::DEFAULT_ROW_FILL_COLOR,
            selection_color: config::DEFAULT_SELECTION_COLOR,
            current_scale: 1.0,
            current_center_screen: point(0, 0),
            overlay_shown: false,
        }
    }
}

pub struct CandidateWindow {
    class_name: Vec<u16>,
    hwnd: HWND,
    host_hwnd: HWND,
    band_recheck_pending: bool,
    band_window: BandAwareWindow,
    overlay_class_name: Vec<u16>,
    overlay_hwnd: HWND,
    overlay_band_window: BandAwareWindow,
    instance: *mut c_void,
    mem_dc: HDC,
    mem_bitmap: HBITMAP,
    mem_bits: *mut c_void,
    old_bitmap: HGDIOBJ,
    mem_width: i32,
    mem_height: i32,
    overlay_mem_dc: HDC,
    overlay_bitmap: HBITMAP,
    overlay_old_bitmap: HGDIOBJ,
    overlay_mem_width: i32,
    overlay_mem_height: i32,
    overlay_key_brush: HBRUSH,

    dpi: i32,
    candidate_font_size: i32,
    candidate_font_family: String,
    candidate_badge_color: u32,
    animation: config::AnimationSettings,
    width: i32,
    height: i32,
    pad: i32,
    gap: i32,
    cell_width: i32,
    cell_height: i32,
    header_height: i32,
    radius: i32,
    candidate_font: HFONT,
    header_font: HFONT,
    badge_font: HFONT,
    background_brush: HBRUSH,
    cell_brush: HBRUSH,
    selected_brush: HBRUSH,
    border_brush: HBRUSH,
    border_pen: HPEN,

    visible: bool,
    window_shown: bool,
    window_alpha: f64,
    window_fade_active: bool,
    window_fade_target_visible: bool,
    window_fade_start_ms: f64,
    window_fade_from_alpha: f64,
    window_fade_to_alpha: f64,
    window_fade_duration_ms: f64,
    placed_x: i32,
    placed_y: i32,
    placed_width: i32,
    placed_height: i32,
    header_visible: bool,
    reserved_above: i32,
    join_edge: WindowJoinEdge,
    symbols: bool,
    title: Vec<u16>,
    snapshot_items: Vec<Vec<u16>>,
    page: i32,
    page_count: i32,
    page_start: i32,
    item_count: i32,
    selected: i32,
    anchor: RECT,
    has_anchor: bool,
    settings_changed_callback: Option<Box<dyn FnMut()>>,
    item_clicked_callback: Option<Box<dyn FnMut(i32)>>,
    timer_callback: Option<Box<dyn FnMut(i32)>>,
    commit_delay_callback: Option<Box<dyn FnMut()>>,
    commit_grid_hidden_callback: Option<Box<dyn FnMut()>>,
    stream_update_callback: Option<Box<dyn FnMut()>>,
    band_recheck_callback: Option<Box<dyn FnMut()>>,

    pending_column: i32,
    column_start_ms: f64,
    column_fill_duration_ms: i32,
    selection_prev: i32,
    selection_change_ms: f64,
    selection_anim_active: bool,
    commit: CommitAnimation,
    commit_static_painted: bool,
    timer_running: bool,
    timer_period_active: bool,
}

impl CandidateWindow {
    pub fn new() -> Self {
        Self {
            class_name: Vec::new(),
            hwnd: ptr::null_mut(),
            host_hwnd: ptr::null_mut(),
            band_recheck_pending: false,
            band_window: BandAwareWindow::new(),
            overlay_class_name: Vec::new(),
            overlay_hwnd: ptr::null_mut(),
            overlay_band_window: BandAwareWindow::new(),
            instance: ptr::null_mut(),
            mem_dc: ptr::null_mut(),
            mem_bitmap: ptr::null_mut(),
            mem_bits: ptr::null_mut(),
            old_bitmap: ptr::null_mut(),
            mem_width: 0,
            mem_height: 0,
            overlay_mem_dc: ptr::null_mut(),
            overlay_bitmap: ptr::null_mut(),
            overlay_old_bitmap: ptr::null_mut(),
            overlay_mem_width: 0,
            overlay_mem_height: 0,
            overlay_key_brush: ptr::null_mut(),
            dpi: 96,
            candidate_font_size: config::DEFAULT_CANDIDATE_FONT_SIZE,
            candidate_font_family: config::DEFAULT_CANDIDATE_FONT_FAMILY.to_string(),
            candidate_badge_color: config::DEFAULT_CANDIDATE_BADGE_COLOR,
            animation: config::AnimationSettings::default(),
            width: 0,
            height: 0,
            pad: 0,
            gap: 0,
            cell_width: 0,
            cell_height: 0,
            header_height: 0,
            radius: 0,
            candidate_font: ptr::null_mut(),
            header_font: ptr::null_mut(),
            badge_font: ptr::null_mut(),
            background_brush: ptr::null_mut(),
            cell_brush: ptr::null_mut(),
            selected_brush: ptr::null_mut(),
            border_brush: ptr::null_mut(),
            border_pen: ptr::null_mut(),
            visible: false,
            window_shown: false,
            window_alpha: 0.0,
            window_fade_active: false,
            window_fade_target_visible: false,
            window_fade_start_ms: 0.0,
            window_fade_from_alpha: 0.0,
            window_fade_to_alpha: 0.0,
            window_fade_duration_ms: 0.0,
            placed_x: 0,
            placed_y: 0,
            placed_width: 0,
            placed_height: 0,
            header_visible: true,
            reserved_above: 0,
            join_edge: WindowJoinEdge::None,
            symbols: false,
            title: Vec::new(),
            snapshot_items: Vec::new(),
            page: 0,
            page_count: 0,
            page_start: 0,
            item_count: 0,
            selected: 0,
            anchor: RECT { left: 0, top: 0, right: 0, bottom: 0 },
            has_anchor: false,
            settings_changed_callback: None,
            item_clicked_callback: None,
            timer_callback: None,
            commit_delay_callback: None,
            commit_grid_hidden_callback: None,
            stream_update_callback: None,
            band_recheck_callback: None,
            pending_column: 0,
            column_start_ms: 0.0,
            column_fill_duration_ms: 0,
            selection_prev: -1,
            selection_change_ms: 0.0,
            selection_anim_active: false,
            commit: CommitAnimation::default(),
            commit_static_painted: false,
            timer_running: false,
            timer_period_active: false,
        }
    }

    pub fn create(&mut self, instance: *mut c_void, host_hwnd: HWND) -> bool {
        self.host_hwnd = host_hwnd;
        if !self.hwnd.is_null() {
            return true;
        }
        let target_band = BandAwareWindow::target_band_for_host(host_hwnd);
        self.create_for_band(instance, target_band)
    }

    pub fn ensure_created_for_host(&mut self, instance: *mut c_void, host_hwnd: HWND) -> bool {
        self.host_hwnd = host_hwnd;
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
        self.visible = false;
        self.window_shown = false;
        self.band_recheck_pending = target_band <= ZBID_DESKTOP;
        unsafe {
            self.background_brush = CreateSolidBrush(BACKGROUND_COLOR);
            self.cell_brush = CreateSolidBrush(CELL_COLOR);
            self.selected_brush = CreateSolidBrush(config::DEFAULT_SELECTION_COLOR);
            self.border_brush = CreateSolidBrush(BORDER_COLOR);
            self.border_pen = CreatePen(PS_SOLID as i32, 1, BORDER_COLOR);
            self.overlay_key_brush = CreateSolidBrush(OVERLAY_KEY_COLOR);

            let mut wc: WNDCLASSEXW = std::mem::zeroed();
            wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
            wc.style = CS_HREDRAW | CS_VREDRAW | CS_IME;
            wc.lpfnWndProc = Some(Self::static_wnd_proc);
            wc.hInstance = instance;
            wc.hCursor = LoadCursorW(ptr::null_mut(), IDC_ARROW);
            self.class_name = make_window_class("ConimeCandidateWindowClass", instance);
            let class_w = wide_nul(&String::from_utf16_lossy(&self.class_name));
            wc.lpszClassName = class_w.as_ptr();
            let registered = RegisterClassExW(&wc);
            if registered == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                self.destroy();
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
                0,
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                instance,
                self as *mut Self as *mut c_void,
            );
            if self.hwnd.is_null() {
                self.destroy();
                return false;
            }
            let mut owc: WNDCLASSEXW = std::mem::zeroed();
            owc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
            owc.style = CS_HREDRAW | CS_VREDRAW | CS_IME;
            owc.lpfnWndProc = Some(Self::static_overlay_wnd_proc);
            owc.hInstance = instance;
            owc.hCursor = LoadCursorW(ptr::null_mut(), IDC_ARROW);
            self.overlay_class_name = make_window_class("ConimeCommitOverlayWindowClass", instance);
            let overlay_class_w = wide_nul(&String::from_utf16_lossy(&self.overlay_class_name));
            owc.lpszClassName = overlay_class_w.as_ptr();
            let overlay_registered = RegisterClassExW(&owc);
            if overlay_registered != 0 || GetLastError() == ERROR_CLASS_ALREADY_EXISTS {
                self.overlay_hwnd = create_ime_window_for_band(
                    target_band,
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TRANSPARENT | WS_EX_LAYERED,
                    overlay_class_w.as_ptr(),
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
                if !self.overlay_hwnd.is_null() {
                    // The overlay is driven exclusively by UpdateLayeredWindow; keep it
                    // hidden until the first fully rendered frame is ready.
                    ShowWindow(self.overlay_hwnd, SW_HIDE);
                }
            }

            self.band_window.adopt(
                self.hwnd,
                target_band,
                &self.class_name,
                instance,
            );
            if !self.overlay_hwnd.is_null() {
                self.overlay_band_window.adopt(
                    self.overlay_hwnd,
                    target_band,
                    &self.overlay_class_name,
                    instance,
                );
            }
            self.candidate_font_size = config::load_candidate_font_size();
            self.candidate_font_family = config::load_candidate_font_family();
            self.candidate_badge_color = config::load_candidate_badge_color();
            self.animation = config::load_animation_settings();
            let dpi = GetDpiForWindow(self.hwnd) as i32;
            self.update_metrics(if dpi > 0 { dpi } else { 96 });
            true
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn current_band(&self) -> u32 {
        self.band_window.current_band()
    }

    pub fn destroy(&mut self) {
        unsafe {
            if !self.hwnd.is_null() {
                KillTimer(self.hwnd, ANIMATION_TIMER_ID);
                KillTimer(self.hwnd, BAND_RECHECK_TIMER_ID);
                self.timer_running = false;
            }
            self.band_recheck_pending = false;
            self.end_timer_resolution();
            self.commit = CommitAnimation::default();
            self.commit_delay_callback = None;
            self.commit_grid_hidden_callback = None;
            self.timer_callback = None;
            self.commit_static_painted = false;
            self.window_fade_active = false;
            self.window_shown = false;
            self.window_alpha = 0.0;
            self.pending_column = 0;
            if !self.overlay_hwnd.is_null() {
                DestroyWindow(self.overlay_hwnd);
                self.overlay_hwnd = ptr::null_mut();
            }
            self.overlay_band_window.clear();
            if !self.overlay_mem_dc.is_null() {
                if !self.overlay_old_bitmap.is_null() {
                    SelectObject(self.overlay_mem_dc, self.overlay_old_bitmap);
                }
                DeleteDC(self.overlay_mem_dc);
                self.overlay_mem_dc = ptr::null_mut();
            }
            if !self.overlay_bitmap.is_null() {
                DeleteObject(self.overlay_bitmap);
                self.overlay_bitmap = ptr::null_mut();
                self.overlay_old_bitmap = ptr::null_mut();
            }
            if !self.overlay_key_brush.is_null() {
                DeleteObject(self.overlay_key_brush);
                self.overlay_key_brush = ptr::null_mut();
            }
            if !self.hwnd.is_null() {
                DestroyWindow(self.hwnd);
                self.hwnd = ptr::null_mut();
            }
            self.band_window.clear();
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
            if !self.candidate_font.is_null() { DeleteObject(self.candidate_font); self.candidate_font = ptr::null_mut(); }
            if !self.header_font.is_null() { DeleteObject(self.header_font); self.header_font = ptr::null_mut(); }
            if !self.badge_font.is_null() { DeleteObject(self.badge_font); self.badge_font = ptr::null_mut(); }
            if !self.background_brush.is_null() { DeleteObject(self.background_brush); self.background_brush = ptr::null_mut(); }
            if !self.cell_brush.is_null() { DeleteObject(self.cell_brush); self.cell_brush = ptr::null_mut(); }
            if !self.selected_brush.is_null() { DeleteObject(self.selected_brush); self.selected_brush = ptr::null_mut(); }
            if !self.border_brush.is_null() { DeleteObject(self.border_brush); self.border_brush = ptr::null_mut(); }
            if !self.border_pen.is_null() { DeleteObject(self.border_pen); self.border_pen = ptr::null_mut(); }
            if !self.class_name.is_empty() && !self.instance.is_null() {
                let class_w = wide_nul(&String::from_utf16_lossy(&self.class_name));
                UnregisterClassW(class_w.as_ptr(), self.instance);
                self.class_name.clear();
            }
            if !self.overlay_class_name.is_empty() && !self.instance.is_null() {
                let class_w = wide_nul(&String::from_utf16_lossy(&self.overlay_class_name));
                UnregisterClassW(class_w.as_ptr(), self.instance);
                self.overlay_class_name.clear();
            }
        }
        self.join_edge = WindowJoinEdge::None;
        self.mem_width = 0;
        self.mem_height = 0;
    }

    fn update_metrics(&mut self, dpi: i32) {
        self.dpi = if dpi > 0 { dpi } else { 96 };
        let dpi = self.dpi;
        let scaled_font = scale(self.candidate_font_size, dpi);
        self.pad = scale(8, dpi);
        self.gap = scale(4, dpi);
        self.cell_width = scaled_font * 2 + scale(4, dpi);
        self.cell_height = scaled_font * 2 + scale(2, dpi);
        self.header_height = scale(24, dpi);
        self.radius = scale(12, dpi);
        self.width = self.pad * 2 + GRID_COLS * self.cell_width + (GRID_COLS - 1) * self.gap;
        self.height = self.pad * 2
            + if self.header_visible { self.header_height + self.gap } else { 0 }
            + GRID_ROWS * self.cell_height
            + (GRID_ROWS - 1) * self.gap;
        unsafe {
            if !self.candidate_font.is_null() { DeleteObject(self.candidate_font); self.candidate_font = ptr::null_mut(); }
            if !self.header_font.is_null() { DeleteObject(self.header_font); self.header_font = ptr::null_mut(); }
            if !self.badge_font.is_null() { DeleteObject(self.badge_font); self.badge_font = ptr::null_mut(); }
            let family = if self.candidate_font_family.is_empty() {
                config::DEFAULT_CANDIDATE_FONT_FAMILY
            } else {
                &self.candidate_font_family
            };
            let family_w = wide_nul(family);
            let header_face = wide_nul("Microsoft JhengHei UI");
            self.candidate_font = CreateFontW(
                -scaled_font, 0, 0, 0, FW_NORMAL as i32, 0, 0, 0,
                DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32, (DEFAULT_PITCH | FF_DONTCARE) as u32, family_w.as_ptr(),
            );
            self.header_font = CreateFontW(
                -scale(12, dpi), 0, 0, 0, FW_NORMAL as i32, 0, 0, 0,
                DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32, (DEFAULT_PITCH | FF_DONTCARE) as u32, header_face.as_ptr(),
            );
            self.badge_font = CreateFontW(
                -scale(9, dpi).max(scaled_font * 5 / 12), 0, 0, 0, FW_NORMAL as i32, 0, 0, 0,
                DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32, (DEFAULT_PITCH | FF_DONTCARE) as u32, header_face.as_ptr(),
            );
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

    fn grid_top(&self) -> i32 {
        self.pad + if self.header_visible { self.header_height + self.gap } else { 0 }
    }

    fn cell_rect(&self, local_index: i32) -> RECT {
        let col = local_index % GRID_COLS;
        let row = local_index / GRID_COLS;
        let left = self.pad + col * (self.cell_width + self.gap);
        let top = self.grid_top() + row * (self.cell_height + self.gap);
        RECT {
            left,
            top,
            right: left + self.cell_width,
            bottom: top + self.cell_height,
        }
    }

    pub fn set_header_visible(&mut self, visible: bool) {
        if self.header_visible == visible {
            return;
        }
        self.header_visible = visible;
        if self.hwnd.is_null() {
            return;
        }
        self.update_metrics(self.dpi);
        if self.visible && !self.position_and_show() {
            unsafe { self.render_surface_now(); }
        }
    }

    pub fn set_reserved_above(&mut self, pixels: i32) {
        let pixels = pixels.max(0);
        if self.reserved_above == pixels {
            return;
        }
        self.reserved_above = pixels;
        if self.visible {
            let _ = self.position_and_show();
        }
    }

    pub fn set_join_edge(&mut self, edge: WindowJoinEdge) {
        if self.join_edge == edge {
            return;
        }
        self.join_edge = edge;
        if self.hwnd.is_null() || self.width <= 0 || self.height <= 0 {
            return;
        }
        if self.visible && unsafe { IsWindowVisible(self.hwnd) } != 0 {
            unsafe { self.render_surface_now(); }
        }
    }

    pub fn update(&mut self, state: &WindowState, anchor: Option<&RECT>) {
        if !state.visible {
            self.hide();
            return;
        }
        if self.hwnd.is_null() {
            return;
        }
        if self.commit.active {
            self.finish_commit_animation();
        }
        let previous_selected = self.selected;
        let previous_page = self.page;
        let previous_symbols = self.symbols;
        let previous_item_count = self.item_count;
        let was_visible = self.visible && self.window_shown;
        self.visible = true;
        self.symbols = state.symbols;
        self.title = state.title.clone();
        self.snapshot_items.clear();
        if state.page_start >= 0 && state.page_start as usize <= state.items.len() {
            let available = state.items.len() - state.page_start as usize;
            let count = state.item_count.max(0).min(available as i32) as usize;
            let start = state.page_start as usize;
            self.snapshot_items
                .extend_from_slice(&state.items[start..start + count]);
        }
        self.page = state.page;
        self.page_count = state.page_count;
        self.page_start = 0;
        self.item_count = self.snapshot_items.len() as i32;
        self.selected = state.selected;
        if let Some(rect) = anchor {
            self.anchor = *rect;
            self.has_anchor = true;
        }
        self.reload_settings();
        let selection_present = state.selected >= 0 && state.selected < self.item_count;
        if self.animation.enabled
            && was_visible
            && self.pending_column == 0
            && selection_present
            && state.selected != previous_selected
            && state.page == previous_page
            && state.symbols == previous_symbols
            && self.item_count == previous_item_count
        {
            self.selection_prev = previous_selected;
            self.selection_change_ms = now_ms();
            self.selection_anim_active = true;
            self.ensure_timer();
        } else if state.selected != previous_selected || state.page != previous_page {
            self.selection_prev = -1;
            self.selection_anim_active = false;
        }
        let dpi = unsafe { GetDpiForWindow(self.hwnd) } as i32;
        if dpi > 0 && dpi != self.dpi {
            self.update_metrics(dpi);
        }
        if !self.position_and_show() {
            unsafe { self.render_surface_now(); }
        }
    }

    pub fn animations_enabled(&self) -> bool {
        self.animation.enabled
    }

    pub fn hide(&mut self) {
        self.pending_column = 0;
        self.selection_prev = -1;
        self.selection_anim_active = false;
        self.finish_commit_animation();
        self.visible = false;
        if self.hwnd.is_null() {
            return;
        }
        if !self.window_shown {
            self.window_fade_active = false;
            unsafe { KillTimer(self.hwnd, ANIMATION_TIMER_ID); }
            self.timer_running = false;
            self.end_timer_resolution();
            return;
        }
        if self.animation.enabled && self.window_alpha > 0.5 {
            if !(self.window_fade_active && !self.window_fade_target_visible) {
                self.start_window_fade(false, WINDOW_HIDE_DURATION_MS);
            }
            return;
        }
        self.hide_window_now();
        unsafe { KillTimer(self.hwnd, ANIMATION_TIMER_ID); }
        self.timer_running = false;
        self.end_timer_resolution();
    }

    pub fn reload_settings(&mut self) {
        let font_size = config::load_candidate_font_size();
        let font_family = config::load_candidate_font_family();
        let badge_color = config::load_candidate_badge_color();
        let animation = config::load_animation_settings();
        if font_size == self.candidate_font_size
            && font_family == self.candidate_font_family
            && badge_color == self.candidate_badge_color
            && same_animation_settings(&animation, &self.animation)
        {
            return;
        }
        let metrics_changed =
            font_size != self.candidate_font_size || font_family != self.candidate_font_family;
        self.candidate_font_size = font_size;
        self.candidate_font_family = font_family;
        self.candidate_badge_color = badge_color;
        self.animation = animation;
        if !self.animation.enabled {
            self.pending_column = 0;
            self.selection_prev = -1;
            self.selection_anim_active = false;
            if self.window_fade_active {
                let target_visible = self.window_fade_target_visible;
                self.window_fade_active = false;
                if target_visible {
                    self.window_alpha = 255.0;
                    self.apply_window_alpha();
                } else {
                    self.hide_window_now();
                }
            }
        }
        if self.hwnd.is_null() {
            return;
        }
        if metrics_changed {
            self.update_metrics(self.dpi);
        }
        if self.visible {
            let repainted = metrics_changed && self.position_and_show();
            if !repainted {
                unsafe { self.render_surface_now(); }
            }
        }
        self.stop_timer_if_idle();
    }

    pub fn set_settings_changed_callback(&mut self, callback: Box<dyn FnMut()>) {
        self.settings_changed_callback = Some(callback);
    }

    pub fn set_item_clicked_callback(&mut self, callback: Box<dyn FnMut(i32)>) {
        self.item_clicked_callback = Some(callback);
    }

    pub fn set_timer_callback(&mut self, callback: Box<dyn FnMut(i32)>) {
        self.timer_callback = Some(callback);
    }

    pub fn set_stream_update_callback(&mut self, callback: Box<dyn FnMut()>) {
        self.stream_update_callback = Some(callback);
    }

    pub fn set_band_recheck_callback(&mut self, callback: Box<dyn FnMut()>) {
        self.band_recheck_callback = Some(callback);
    }

    pub fn start_timer(&mut self, timer_id: i32, elapse_ms: u32) {
        if self.hwnd.is_null() || timer_id <= 0 {
            return;
        }
        unsafe { SetTimer(self.hwnd, timer_id as usize, elapse_ms, None); }
    }

    pub fn stop_timer(&mut self, timer_id: i32) {
        if self.hwnd.is_null() || timer_id <= 0 {
            return;
        }
        unsafe { KillTimer(self.hwnd, timer_id as usize); }
    }

    fn begin_timer_resolution(&mut self) {
        if !self.timer_period_active {
            unsafe { timeBeginPeriod(1); }
            self.timer_period_active = true;
        }
    }

    fn end_timer_resolution(&mut self) {
        if self.timer_period_active {
            unsafe { timeEndPeriod(1); }
            self.timer_period_active = false;
        }
    }

    fn ensure_timer(&mut self) {
        if self.hwnd.is_null() || self.timer_running {
            return;
        }
        self.begin_timer_resolution();
        unsafe {
            if SetTimer(self.hwnd, ANIMATION_TIMER_ID, ANIMATION_TIMER_INTERVAL_MS, None) != 0 {
                self.timer_running = true;
            } else {
                self.end_timer_resolution();
            }
        }
    }

    fn stop_timer_if_idle(&mut self) {
        if !self.timer_running || self.hwnd.is_null() {
            return;
        }
        let now = now_ms();
        let pending_animating = self.pending_column > 0
            && self.column_fill_duration_ms > 0
            && self.pending_column_progress(now) < 1.0;
        let selection_animating = self.selection_anim_active
            && now < self.selection_change_ms + SELECTION_TRANSITION_DURATION_MS;
        if !self.commit.active
            && !pending_animating
            && !self.window_fade_active
            && !selection_animating
        {
            unsafe { KillTimer(self.hwnd, ANIMATION_TIMER_ID); }
            self.timer_running = false;
            self.end_timer_resolution();
        }
    }

    fn apply_window_alpha(&self) {
        if self.hwnd.is_null() || self.mem_dc.is_null() || self.mem_bitmap.is_null() {
            return;
        }
        unsafe {
            present_layered(
                self.hwnd,
                self.mem_dc,
                self.width,
                self.height,
                self.placed_x,
                self.placed_y,
                self.window_alpha,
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

    fn start_window_fade(&mut self, target_visible: bool, duration_ms: f64) {
        if self.hwnd.is_null() {
            return;
        }
        let target_alpha = if target_visible { 255.0 } else { 0.0 };
        let remaining_fraction =
            ((target_alpha - self.window_alpha).abs() / 255.0).clamp(0.0, 1.0);
        if remaining_fraction <= 0.001 {
            self.window_fade_active = false;
            self.window_alpha = target_alpha;
            self.apply_window_alpha();
            if !target_visible {
                self.hide_window_now();
            }
            return;
        }
        self.window_fade_active = true;
        self.window_fade_target_visible = target_visible;
        self.window_fade_start_ms = now_ms();
        self.window_fade_from_alpha = self.window_alpha;
        self.window_fade_to_alpha = target_alpha;
        self.window_fade_duration_ms = (duration_ms * remaining_fraction).max(30.0);
        self.ensure_timer();
    }

    fn hide_window_now(&mut self) {
        self.window_fade_active = false;
        self.window_shown = false;
        self.window_alpha = 0.0;
        if !self.hwnd.is_null() && unsafe { IsWindowVisible(self.hwnd) } != 0 {
            unsafe { ShowWindow(self.hwnd, SW_HIDE); }
        }
        self.set_join_edge(WindowJoinEdge::None);
    }

    fn tick_window_fade(&mut self, now: f64) {
        if !self.window_fade_active {
            return;
        }
        let raw = ((now - self.window_fade_start_ms) / self.window_fade_duration_ms.max(1.0))
            .clamp(0.0, 1.0);
        let factor = popup_fade_factor(raw, self.window_fade_target_visible);
        self.window_alpha = self.window_fade_from_alpha
            + (self.window_fade_to_alpha - self.window_fade_from_alpha) * factor;
        self.apply_window_alpha();
        if raw >= 1.0 {
            let target_visible = self.window_fade_target_visible;
            self.window_fade_active = false;
            self.window_alpha = self.window_fade_to_alpha;
            self.apply_window_alpha();
            if !target_visible {
                self.hide_window_now();
            }
        }
    }

    fn pending_column_progress(&self, now_ms: f64) -> f64 {
        if self.pending_column <= 0 {
            return 0.0;
        }
        if self.column_fill_duration_ms <= 0 {
            return 1.0;
        }
        let raw = ((now_ms - self.column_start_ms) / self.column_fill_duration_ms as f64)
            .clamp(0.0, 1.0);
        sweep_progress(raw)
    }

    fn commit_column_progress(&self, now_ms: f64) -> f64 {
        if !self.commit.has_column_fill {
            return 0.0;
        }
        if self.commit.column_duration_ms <= 0 {
            return 1.0;
        }
        let raw = ((now_ms - self.commit.column_start_ms) / self.commit.column_duration_ms as f64)
            .clamp(0.0, 1.0);
        sweep_progress(raw)
    }

    fn commit_row_progress(&self, now_ms: f64) -> f64 {
        if !self.commit.badge {
            return 1.0;
        }
        if self.commit.row_duration_ms <= 0 {
            return 1.0;
        }
        let raw = ((now_ms - self.commit.start_ms) / self.commit.row_duration_ms as f64)
            .clamp(0.0, 1.0);
        sweep_progress(raw)
    }

    pub fn start_column_fill(&mut self, column: i32) {
        if !self.animation.enabled || column < 1 || column > GRID_COLS {
            self.pending_column = 0;
            return;
        }
        self.selection_prev = -1;
        self.selection_anim_active = false;
        self.pending_column = column;
        self.column_start_ms = now_ms();
        self.column_fill_duration_ms = self.animation.column_fill_duration_ms;
        if self.column_fill_duration_ms > 0 {
            self.ensure_timer();
        }
        if self.visible && !self.hwnd.is_null() {
            unsafe { InvalidateRect(self.hwnd, ptr::null(), 0); }
        }
    }

    pub fn cancel_pending_selection(&mut self) {
        if self.pending_column == 0 {
            return;
        }
        self.pending_column = 0;
        if self.visible && !self.hwnd.is_null() {
            unsafe { InvalidateRect(self.hwnd, ptr::null(), 0); }
        }
        self.stop_timer_if_idle();
    }

    pub fn start_commit_animation(
        &mut self,
        local_index: i32,
        badge_column: i32,
        badge_row: i32,
        typing_speed_factor: f64,
    ) -> bool {
        if !self.animation.enabled
            || !self.visible
            || self.hwnd.is_null()
            || local_index < 0
            || local_index >= self.item_count
        {
            self.pending_column = 0;
            return false;
        }
        if self.commit.active {
            self.finish_commit_animation();
        }
        self.selection_prev = -1;
        self.selection_anim_active = false;
        let captured_pending_column = self.pending_column;
        let captured_column_start = self.column_start_ms;
        let captured_column_duration = self.column_fill_duration_ms;
        self.pending_column = 0;

        let start_ms = now_ms();
        let mut commit = CommitAnimation::default();
        commit.active = true;
        commit.local_index = local_index;
        commit.badge = (1..=GRID_COLS).contains(&badge_column) && (1..=GRID_ROWS).contains(&badge_row);
        commit.column = badge_column;
        commit.row = badge_row;
        commit.title = self.title.clone();
        commit.items = self.snapshot_items.clone();
        commit.page = self.page;
        commit.page_count = self.page_count;
        commit.page_start = 0;
        commit.item_count = commit.items.len() as i32;
        commit.selected = self.selected;
        if local_index >= 0 && (local_index as usize) < commit.items.len() {
            commit.text = commit.items[local_index as usize].clone();
        }
        commit.start_ms = start_ms;
        commit.row_duration_ms = if commit.badge { self.animation.row_fill_duration_ms } else { 0 };
        commit.commit_delay_ms = if commit.badge { self.animation.commit_delay_ms } else { 0 };
        commit.delay_notified = commit.commit_delay_ms <= 0;
        if commit.badge {
            commit.has_column_fill = true;
            if captured_pending_column == commit.column {
                commit.column_start_ms = captured_column_start;
                commit.column_duration_ms = captured_column_duration;
            } else {
                commit.column_start_ms = commit.start_ms;
                commit.column_duration_ms = 0;
            }
        }
        commit.scale_duration_ms = self.animation.scale_duration_ms;
        commit.scale_percent = self.animation.scale_percent;
        commit.parabola_min_height = self.animation.parabola_min_height;
        commit.parabola_max_height = self.animation.parabola_max_height;
        commit.flight_base_duration_ms = self.animation.flight_base_duration_ms;
        commit.typing_speed_influence = self.animation.typing_speed_influence;
        commit.typing_speed_factor = typing_speed_factor.clamp(0.0, 1.0);
        commit.flight_duration_ms = compute_flight_duration(
            commit.flight_base_duration_ms as f64,
            commit.typing_speed_influence,
            commit.typing_speed_factor,
        );
        commit.column_color = self.animation.column_fill_color;
        commit.row_color = self.animation.row_fill_color;
        commit.selection_color = self.animation.selection_color;
        commit.cell_rect = self.cell_rect(local_index);
        let mut center = POINT {
            x: (commit.cell_rect.left + commit.cell_rect.right) / 2,
            y: (commit.cell_rect.top + commit.cell_rect.bottom) / 2,
        };
        unsafe { ClientToScreen(self.hwnd, &mut center); }
        commit.start_center_screen = center;
        commit.current_center_screen = center;
        commit.current_scale = 1.0;
        if self.has_anchor {
            commit.target_screen = POINT {
                x: self.anchor.left,
                y: (self.anchor.top + self.anchor.bottom) / 2,
            };
        } else {
            let mut cursor = point(0, 0);
            unsafe { GetCursorPos(&mut cursor); }
            commit.target_screen = cursor;
        }
        commit.flight_height = random_flight_height(
            scale(commit.parabola_min_height, self.dpi),
            scale(commit.parabola_max_height, self.dpi),
        );
        commit.overlay_shown = false;
        self.commit = commit;
        self.commit_static_painted = false;
        self.hide_overlay_window();
        self.ensure_timer();
        if unsafe { IsWindowVisible(self.hwnd) } != 0 {
            unsafe { InvalidateRect(self.hwnd, ptr::null(), 0); }
        }
        self.commit.active && self.commit.commit_delay_ms > 0
    }

    pub fn set_commit_animation_target(&mut self, caret_screen: Option<&RECT>) {
        if !self.commit.active {
            return;
        }
        if let Some(caret) = caret_screen {
            if caret.right > caret.left || caret.bottom > caret.top {
                self.commit.target_screen = POINT {
                    x: caret.left,
                    y: (caret.top + caret.bottom) / 2,
                };
            } else {
                let mut cursor = point(0, 0);
                unsafe { GetCursorPos(&mut cursor); }
                self.commit.target_screen = cursor;
            }
        } else {
            let mut cursor = point(0, 0);
            unsafe { GetCursorPos(&mut cursor); }
            self.commit.target_screen = cursor;
        }
        self.commit.flight_height = random_flight_height(
            scale(self.commit.parabola_min_height, self.dpi),
            scale(self.commit.parabola_max_height, self.dpi),
        );
    }

    pub fn set_commit_delay_callback(&mut self, callback: Box<dyn FnMut()>) {
        self.commit_delay_callback = Some(callback);
    }

    pub fn set_commit_grid_hidden_callback(&mut self, callback: Box<dyn FnMut()>) {
        self.commit_grid_hidden_callback = Some(callback);
    }

    pub fn is_commit_animating(&self) -> bool {
        self.commit.active
    }

    pub fn clear_callbacks(&mut self) {
        self.settings_changed_callback = None;
        self.item_clicked_callback = None;
        self.timer_callback = None;
        self.commit_delay_callback = None;
        self.commit_grid_hidden_callback = None;
        self.stream_update_callback = None;
        self.band_recheck_callback = None;
    }

    fn hide_overlay_window(&mut self) {
        if !self.overlay_hwnd.is_null() && unsafe { IsWindowVisible(self.overlay_hwnd) } != 0 {
            unsafe { ShowWindow(self.overlay_hwnd, SW_HIDE); }
        }
    }

    fn overlay_buffer_size(&self) -> (i32, i32) {
        let max_scale = 1.0f64.max(self.commit.scale_percent as f64 / 100.0);
        let margin = scale(4, self.dpi) + 2;
        let width = (self.cell_width as f64 * max_scale).ceil() as i32 + margin * 2;
        let height = (self.cell_height as f64 * max_scale).ceil() as i32 + margin * 2;
        (width.max(1), height.max(1))
    }

    // Renders the flying sprite into a small offscreen buffer and presents it with a
    // single UpdateLayeredWindow call. Position, size and pixels are committed
    // atomically, so the sprite never flashes a stale frame or an unpainted surface.
    fn render_overlay_frame(&mut self) {
        if self.overlay_hwnd.is_null() || !self.commit.active {
            return;
        }
        let (buffer_w, buffer_h) = self.overlay_buffer_size();
        let center = self.commit.current_center_screen;
        let scale_factor = self.commit.current_scale;
        let selection_color = self.commit.selection_color;
        let text = self.commit.text.clone();
        let was_shown = self.commit.overlay_shown;
        unsafe {
            let screen_dc = GetDC(ptr::null_mut());
            if screen_dc.is_null() {
                return;
            }
            self.recreate_overlay_back_buffer(screen_dc, buffer_w, buffer_h);
            if self.overlay_mem_dc.is_null() || self.overlay_bitmap.is_null() {
                ReleaseDC(ptr::null_mut(), screen_dc);
                return;
            }
            let full = RECT { left: 0, top: 0, right: buffer_w, bottom: buffer_h };
            FillRect(self.overlay_mem_dc, &full, self.overlay_key_brush);
            if !text.is_empty() && scale_factor > 0.001 {
                let sprite_w = ((self.cell_width as f64 * scale_factor).round() as i32).max(1);
                let sprite_h = ((self.cell_height as f64 * scale_factor).round() as i32).max(1);
                let left = (buffer_w - sprite_w) / 2;
                let top = (buffer_h - sprite_h) / 2;
                let mut box_rect = RECT {
                    left,
                    top,
                    right: left + sprite_w,
                    bottom: top + sprite_h,
                };
                let fill_brush = CreateSolidBrush(selection_color);
                let fill_pen = CreatePen(PS_SOLID as i32, 1, selection_color);
                let old_brush = SelectObject(self.overlay_mem_dc, fill_brush);
                let old_pen = SelectObject(self.overlay_mem_dc, fill_pen);
                let corner = 2.max(sprite_w.min(sprite_h) / 6);
                RoundRect(
                    self.overlay_mem_dc,
                    box_rect.left,
                    box_rect.top,
                    box_rect.right,
                    box_rect.bottom,
                    corner * 2,
                    corner * 2,
                );
                let base_font_px = scale(self.candidate_font_size, self.dpi);
                let scaled_font_px =
                    ((base_font_px as f64 * scale_factor).round() as i32).max(1);
                let family = if self.candidate_font_family.is_empty() {
                    config::DEFAULT_CANDIDATE_FONT_FAMILY
                } else {
                    &self.candidate_font_family
                };
                let family_w = wide_nul(family);
                let font = CreateFontW(
                    -scaled_font_px, 0, 0, 0, FW_NORMAL as i32, 0, 0, 0,
                    DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32,
                    ANTIALIASED_QUALITY as u32, (DEFAULT_PITCH | FF_DONTCARE) as u32, family_w.as_ptr(),
                );
                let old_font = if !font.is_null() {
                    SelectObject(self.overlay_mem_dc, font)
                } else {
                    ptr::null_mut()
                };
                SetBkMode(self.overlay_mem_dc, TRANSPARENT as i32);
                SetTextColor(self.overlay_mem_dc, SELECTED_TEXT_COLOR);
                DrawTextW(
                    self.overlay_mem_dc,
                    text.as_ptr(),
                    text.len() as i32,
                    &mut box_rect,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                if !font.is_null() {
                    SelectObject(self.overlay_mem_dc, old_font);
                    DeleteObject(font);
                }
                SelectObject(self.overlay_mem_dc, old_pen);
                SelectObject(self.overlay_mem_dc, old_brush);
                DeleteObject(fill_pen);
                DeleteObject(fill_brush);
            }
            let destination = POINT {
                x: center.x - buffer_w / 2,
                y: center.y - buffer_h / 2,
            };
            let size = SIZE { cx: buffer_w, cy: buffer_h };
            let source = POINT { x: 0, y: 0 };
            let updated = UpdateLayeredWindow(
                self.overlay_hwnd,
                screen_dc,
                &destination,
                &size,
                self.overlay_mem_dc,
                &source,
                OVERLAY_KEY_COLOR,
                ptr::null(),
                ULW_COLORKEY,
            );
            ReleaseDC(ptr::null_mut(), screen_dc);
            if updated != 0 {
                self.commit.overlay_shown = true;
                if !was_shown {
                    SetWindowPos(
                        self.overlay_hwnd,
                        HWND_TOPMOST,
                        destination.x,
                        destination.y,
                        buffer_w,
                        buffer_h,
                        SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                }
            }
        }
    }

    fn update_commit_visual(&mut self, now_ms: f64) {
        let row_end = self.commit.start_ms + self.commit.row_duration_ms as f64;
        let launch_start = row_end + self.commit.commit_delay_ms as f64;
        let scale_end = launch_start + self.commit.scale_duration_ms as f64;
        let max_scale = 1.0f64.max(self.commit.scale_percent as f64 / 100.0);
        if now_ms < launch_start {
            self.commit.current_scale = 1.0;
            self.commit.current_center_screen = self.commit.start_center_screen;
            return;
        }
        if now_ms < scale_end {
            let raw = if self.commit.scale_duration_ms > 0 {
                (now_ms - launch_start) / self.commit.scale_duration_ms as f64
            } else {
                1.0
            };
            let t = raw.clamp(0.0, 1.0);
            let factor = scale_phase_factor(t);
            self.commit.current_scale = 1.0 + (max_scale - 1.0) * factor;
            self.commit.current_center_screen = self.commit.start_center_screen;
            return;
        }
        let u = ((now_ms - scale_end) / self.commit.flight_duration_ms).clamp(0.0, 1.0);
        let path = flight_path_progress(u);
        self.commit.current_center_screen = parabola_point(
            self.commit.start_center_screen,
            self.commit.target_screen,
            self.commit.flight_height,
            path,
        );
        self.commit.current_scale = flight_scale_factor(u, max_scale);
    }

    fn finish_commit_animation(&mut self) {
        self.hide_overlay_window();
        self.commit = CommitAnimation::default();
        self.commit_static_painted = false;
        self.stop_timer_if_idle();
    }

    fn tick_animation(&mut self) {
        let now = now_ms();
        self.tick_window_fade(now);
        if self.commit.active {
            let row_end = self.commit.start_ms + self.commit.row_duration_ms as f64;
            let settle_end = row_end
                + SELECTION_REVEAL_DURATION_MS.max(FILL_SETTLE_DURATION_MS);
            let launch_start = row_end + self.commit.commit_delay_ms as f64;
            let scale_end = launch_start + self.commit.scale_duration_ms as f64;
            let flight_end = scale_end + self.commit.flight_duration_ms;
            if !self.commit.delay_notified && now >= launch_start {
                self.commit.delay_notified = true;
                if let Some(callback) = self.commit_delay_callback.as_mut() {
                    callback();
                }
            }
            if now >= flight_end {
                self.finish_commit_animation();
                self.hide_overlay_window();
                self.hide_window_now();
                self.visible = false;
                self.stop_timer_if_idle();
                return;
            }
            if now < row_end {
                unsafe {
                    if !self.hwnd.is_null() && IsWindowVisible(self.hwnd) != 0 {
                        InvalidateRect(self.hwnd, ptr::null(), 0);
                    }
                }
            } else if now < launch_start {
                if now < settle_end {
                    unsafe {
                        if !self.hwnd.is_null() && IsWindowVisible(self.hwnd) != 0 {
                            InvalidateRect(self.hwnd, ptr::null(), 0);
                        }
                    }
                } else if !self.commit_static_painted {
                    self.commit_static_painted = true;
                    unsafe {
                        if !self.hwnd.is_null() && IsWindowVisible(self.hwnd) != 0 {
                            InvalidateRect(self.hwnd, ptr::null(), 0);
                        }
                    }
                }
            } else if now < scale_end {
                self.update_commit_visual(now);
                if now < settle_end {
                    unsafe {
                        if !self.hwnd.is_null() && IsWindowVisible(self.hwnd) != 0 {
                            InvalidateRect(self.hwnd, ptr::null(), 0);
                        }
                    }
                } else if !self.commit_static_painted {
                    self.commit_static_painted = true;
                    unsafe {
                        if !self.hwnd.is_null() && IsWindowVisible(self.hwnd) != 0 {
                            InvalidateRect(self.hwnd, ptr::null(), 0);
                        }
                    }
                }
                self.render_overlay_frame();
            } else {
                self.update_commit_visual(now);
                if !self.commit.grid_hidden {
                    self.commit.grid_hidden = true;
                    self.visible = false;
                    if self.animation.enabled && self.window_shown && self.window_alpha > 0.5 {
                        self.start_window_fade(false, COMMIT_GRID_HIDE_DURATION_MS);
                    } else {
                        self.hide_window_now();
                    }
                    if let Some(callback) = self.commit_grid_hidden_callback.as_mut() {
                        callback();
                    }
                }
                self.render_overlay_frame();
            }
        } else if self.pending_column > 0 {
            unsafe {
                if !self.hwnd.is_null() && IsWindowVisible(self.hwnd) != 0 {
                    InvalidateRect(self.hwnd, ptr::null(), 0);
                }
            }
        } else if self.selection_anim_active {
            if now < self.selection_change_ms + SELECTION_TRANSITION_DURATION_MS {
                unsafe {
                    if !self.hwnd.is_null() && IsWindowVisible(self.hwnd) != 0 {
                        InvalidateRect(self.hwnd, ptr::null(), 0);
                    }
                }
            } else {
                self.selection_anim_active = false;
                self.selection_prev = -1;
                unsafe {
                    if !self.hwnd.is_null() && IsWindowVisible(self.hwnd) != 0 {
                        InvalidateRect(self.hwnd, ptr::null(), 0);
                    }
                }
            }
        }
        self.stop_timer_if_idle();
    }

    fn position_and_show(&mut self) -> bool {
        if self.hwnd.is_null() || !self.visible {
            return false;
        }
        let anchor = if self.has_anchor {
            self.anchor
        } else {
            let mut cursor = point(0, 0);
            unsafe { GetCursorPos(&mut cursor); }
            RECT { left: cursor.x, top: cursor.y, right: cursor.x, bottom: cursor.y }
        };
        unsafe {
            let monitor = MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST);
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
            let offset = scale(4, self.dpi);
            let min_top = work.top + self.reserved_above;
            let mut x = anchor.left;
            let mut y = anchor.bottom + offset;
            if y + self.height > work.bottom {
                y = anchor.top - self.height - offset;
            }
            if y < min_top {
                y = min_top;
            }
            if x + self.width > work.right {
                x = work.right - self.width;
            }
            if x < work.left {
                x = work.left;
            }
            if y + self.height > work.bottom && work.bottom - self.height >= min_top {
                y = work.bottom - self.height;
            }
            if y < work.top {
                y = work.top;
            }
            let starting_show = !self.window_shown;
            let placement_changed = starting_show
                || self.placed_x != x
                || self.placed_y != y
                || self.placed_width != self.width
                || self.placed_height != self.height;
            let reversing_fade =
                !starting_show && self.window_fade_active && !self.window_fade_target_visible;
            if starting_show {
                self.window_alpha = if self.animation.enabled { 0.0 } else { 255.0 };
                self.window_fade_active = false;
                self.window_shown = true;
            } else if reversing_fade && !self.animation.enabled {
                self.window_fade_active = false;
                self.window_alpha = 255.0;
            } else if !reversing_fade && !self.animation.enabled && self.window_alpha < 255.0 {
                self.window_fade_active = false;
                self.window_alpha = 255.0;
            }
            self.placed_x = x;
            self.placed_y = y;
            self.placed_width = self.width;
            self.placed_height = self.height;
            let mut painted = false;
            if placement_changed {
                if !self.hwnd.is_null() {
                    // Compose and commit the frame into the layered surface
                    // before moving/showing the window, so no blank, resized or
                    // stale surface is ever presented.
                    self.render_surface_now();
                    painted = true;
                }
                SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    x,
                    y,
                    self.width,
                    self.height,
                    SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
                );
            } else if self.window_shown {
                raise_overlay_topmost(self.hwnd, true);
            }
            if starting_show {
                if self.band_recheck_pending {
                    self.band_recheck_pending = false;
                    SetTimer(
                        self.hwnd,
                        BAND_RECHECK_TIMER_ID,
                        BAND_RECHECK_DELAY_MS,
                        None,
                    );
                }
                if self.animation.enabled {
                    self.start_window_fade(true, WINDOW_SHOW_DURATION_MS);
                } else {
                    self.window_alpha = 255.0;
                    self.apply_window_alpha();
                }
            } else if reversing_fade {
                if self.animation.enabled {
                    self.start_window_fade(true, WINDOW_SHOW_DURATION_MS);
                } else {
                    self.apply_window_alpha();
                }
            } else if !self.animation.enabled && self.window_alpha < 255.0 {
                self.apply_window_alpha();
            }
            painted
        }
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

    unsafe fn recreate_overlay_back_buffer(&mut self, reference: HDC, width: i32, height: i32) {
        if self.overlay_mem_dc.is_null() {
            self.overlay_mem_dc = CreateCompatibleDC(reference);
            if self.overlay_mem_dc.is_null() {
                return;
            }
        }
        if self.overlay_bitmap.is_null()
            || self.overlay_mem_width != width
            || self.overlay_mem_height != height
        {
            if !self.overlay_old_bitmap.is_null() {
                SelectObject(self.overlay_mem_dc, self.overlay_old_bitmap);
                self.overlay_old_bitmap = ptr::null_mut();
            }
            if !self.overlay_bitmap.is_null() {
                DeleteObject(self.overlay_bitmap);
                self.overlay_bitmap = ptr::null_mut();
            }
            self.overlay_bitmap = CreateCompatibleBitmap(reference, width, height);
            if self.overlay_bitmap.is_null() {
                return;
            }
            self.overlay_old_bitmap = SelectObject(self.overlay_mem_dc, self.overlay_bitmap);
            self.overlay_mem_width = width;
            self.overlay_mem_height = height;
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
        if self.commit.active {
            let now = now_ms();
            let row_end = self.commit.start_ms + self.commit.row_duration_ms as f64;
            let badge = self.commit.badge;
            let row_progress = self.commit_row_progress(now);
            let column_progress = self.commit_column_progress(now);
            let selection_active = !badge || now >= row_end;
            let reveal_raw = if badge {
                if now < row_end {
                    0.0
                } else {
                    ((now - row_end) / SELECTION_REVEAL_DURATION_MS).clamp(0.0, 1.0)
                }
            } else {
                ((now - self.commit.start_ms) / SELECTION_REVEAL_DURATION_MS).clamp(0.0, 1.0)
            };
            let selection_fade = if selection_active {
                selection_reveal(reveal_raw)
            } else {
                0.0
            };
            let settle_alpha = if badge {
                if selection_active {
                    1.0 - fill_settle(
                        ((now - row_end) / FILL_SETTLE_DURATION_MS).clamp(0.0, 1.0),
                    )
                } else {
                    1.0
                }
            } else {
                0.0
            };
            let effective_selected = if selection_active { self.commit.local_index } else { -1 };
            let column_fill = if self.commit.has_column_fill
                && (!selection_active || settle_alpha > 0.001)
            {
                self.commit.column
            } else {
                0
            };
            let effective_column_progress = if selection_active { 1.0 } else { column_progress };
            let row_fill = if badge && (!selection_active || settle_alpha > 0.001) {
                self.commit.row
            } else {
                0
            };
            let effective_row_progress = if selection_active { 1.0 } else { row_progress };
            let column_alpha = if self.commit.has_column_fill { settle_alpha } else { 0.0 };
            let row_alpha = if badge { settle_alpha } else { 0.0 };
            let commit = self.commit.clone();
            self.paint_grid(
                self.mem_dc,
                &commit.title,
                &commit.items,
                commit.page,
                commit.page_count,
                0,
                commit.item_count,
                effective_selected,
                column_fill,
                effective_column_progress,
                column_alpha,
                row_fill,
                effective_row_progress,
                row_alpha,
                commit.column_color,
                commit.row_color,
                commit.selection_color,
                selection_fade,
                -1,
                0.0,
            );
        } else {
            let now = now_ms();
            let column_progress = if self.pending_column > 0 {
                self.pending_column_progress(now)
            } else {
                0.0
            };
            let (effective_selected, previous_selected, selection_fade, previous_fade) =
                if self.pending_column > 0 {
                    (-1, -1, 0.0, 0.0)
                } else if self.selection_anim_active && self.animation.enabled {
                    let raw = ((now - self.selection_change_ms)
                        / SELECTION_TRANSITION_DURATION_MS)
                        .clamp(0.0, 1.0);
                    let moved = highlight_move(raw);
                    (self.selected, self.selection_prev, moved, 1.0 - moved)
                } else {
                    (self.selected, -1, 1.0, 0.0)
                };
            let column_alpha = if self.pending_column > 0 { 1.0 } else { 0.0 };
            self.paint_grid(
                self.mem_dc,
                &self.title,
                &self.snapshot_items,
                self.page,
                self.page_count,
                self.page_start,
                self.item_count,
                effective_selected,
                self.pending_column,
                column_progress,
                column_alpha,
                0,
                0.0,
                0.0,
                self.animation.column_fill_color,
                self.animation.row_fill_color,
                self.animation.selection_color,
                selection_fade,
                previous_selected,
                previous_fade,
            );
        }
        apply_rounded_alpha(
            self.mem_bits,
            self.width,
            self.height,
            self.radius,
            self.join_edge != WindowJoinEdge::Top,
            self.join_edge != WindowJoinEdge::Bottom,
        );
        self.apply_window_alpha();
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn paint_grid(
        &self,
        dc: HDC,
        title: &[u16],
        items: &[Vec<u16>],
        page: i32,
        page_count: i32,
        page_start: i32,
        item_count: i32,
        selected: i32,
        column_fill: i32,
        column_progress: f64,
        column_alpha: f64,
        row_fill: i32,
        row_progress: f64,
        row_alpha: f64,
        column_color: u32,
        row_color: u32,
        selection_color: u32,
        selection_fade: f64,
        previous_selected: i32,
        previous_fade: f64,
    ) {
        let full = RECT { left: 0, top: 0, right: self.width, bottom: self.height };
        FillRect(dc, &full, self.background_brush);
        SetBkMode(dc, TRANSPARENT as i32);
        if self.header_visible {
            if !self.header_font.is_null() {
                SelectObject(dc, self.header_font);
            }
            SetTextColor(dc, HEADER_TEXT_COLOR);
            let mut header_left = RECT {
                left: self.pad + scale(2, self.dpi),
                top: self.pad,
                right: self.width - self.pad - scale(44, self.dpi),
                bottom: self.pad + self.header_height,
            };
            DrawTextW(
                dc,
                title.as_ptr(),
                title.len() as i32,
                &mut header_left,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            let page_text = format!("{}/{}", page + 1, page_count.max(1));
            let page_w = wide(&page_text);
            let mut header_right = RECT {
                left: self.width - self.pad - scale(48, self.dpi),
                top: self.pad,
                right: self.width - self.pad,
                bottom: self.pad + self.header_height,
            };
            DrawTextW(
                dc,
                page_w.as_ptr(),
                page_w.len() as i32,
                &mut header_right,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }

        let grid_left = self.pad;
        let grid_top = self.grid_top();
        let grid_right = self.width - self.pad;
        let grid_bottom = grid_top + GRID_ROWS * self.cell_height + (GRID_ROWS - 1) * self.gap;

        let draws_column_fill = (1..=GRID_COLS).contains(&column_fill)
            && column_progress > 0.0
            && column_alpha > 0.001;
        let draws_row_fill = (1..=GRID_ROWS).contains(&row_fill)
            && row_progress > 0.0
            && row_alpha > 0.001;
        let column_left = if draws_column_fill {
            self.pad + (column_fill - 1) * (self.cell_width + self.gap)
        } else {
            0
        };
        let column_right = if draws_column_fill { column_left + self.cell_width } else { 0 };
        let column_fill_bottom = if draws_column_fill {
            grid_top
                + (((grid_bottom - grid_top) as f64) * column_progress.clamp(0.0, 1.0)).round() as i32
        } else {
            grid_top
        };
        let row_top = if draws_row_fill {
            grid_top + (row_fill - 1) * (self.cell_height + self.gap)
        } else {
            0
        };
        let row_bottom = if draws_row_fill { row_top + self.cell_height } else { 0 };
        let row_fill_right = if draws_row_fill {
            grid_left
                + (((grid_right - grid_left) as f64) * row_progress.clamp(0.0, 1.0)).round() as i32
        } else {
            grid_left
        };

        for index in 0..PAGE_SIZE {
            let col = index % GRID_COLS;
            let row = index / GRID_COLS;
            let left = self.pad + col * (self.cell_width + self.gap);
            let top = grid_top + row * (self.cell_height + self.gap);
            let cell = RECT {
                left,
                top,
                right: left + self.cell_width,
                bottom: top + self.cell_height,
            };
            FillRect(dc, &cell, self.cell_brush);
        }

        let column_alpha = column_alpha.clamp(0.0, 1.0);
        let row_alpha = row_alpha.clamp(0.0, 1.0);
        let selection_fade = selection_fade.clamp(0.0, 1.0);
        let previous_fade = previous_fade.clamp(0.0, 1.0);
        let column_brush = CreateSolidBrush(blend_color(CELL_COLOR, column_color, column_alpha));
        let row_brush = CreateSolidBrush(blend_color(CELL_COLOR, row_color, row_alpha));
        if draws_column_fill && column_fill_bottom > grid_top {
            let fill = RECT { left: column_left, top: grid_top, right: column_right, bottom: column_fill_bottom };
            FillRect(dc, &fill, column_brush);
        }
        if draws_row_fill && row_fill_right > grid_left {
            let fill = RECT { left: grid_left, top: row_top, right: row_fill_right, bottom: row_bottom };
            FillRect(dc, &fill, row_brush);
        }
        let highlight_base = |col: i32, row: i32, cell: &RECT| -> u32 {
            let mut base = CELL_COLOR;
            if draws_column_fill
                && column_fill == col + 1
                && column_fill_bottom >= cell.bottom
            {
                base = blend_color(base, column_color, column_alpha);
            }
            if draws_row_fill && row_fill == row + 1 && row_fill_right >= cell.right {
                base = blend_color(base, row_color, row_alpha);
            }
            base
        };
        if previous_selected >= 0
            && previous_selected < item_count
            && (previous_selected as usize) < items.len()
            && previous_selected != selected
            && previous_fade > 0.001
        {
            let col = previous_selected % GRID_COLS;
            let row = previous_selected / GRID_COLS;
            let left = self.pad + col * (self.cell_width + self.gap);
            let top = grid_top + row * (self.cell_height + self.gap);
            let cell = RECT {
                left,
                top,
                right: left + self.cell_width,
                bottom: top + self.cell_height,
            };
            let base = highlight_base(col, row, &cell);
            let brush = CreateSolidBrush(blend_color(base, selection_color, previous_fade));
            if !brush.is_null() {
                FillRect(dc, &cell, brush);
                DeleteObject(brush);
            }
        }
        if selected >= 0
            && selected < item_count
            && (selected as usize) < items.len()
            && selection_fade > 0.001
        {
            let col = selected % GRID_COLS;
            let row = selected / GRID_COLS;
            let left = self.pad + col * (self.cell_width + self.gap);
            let top = grid_top + row * (self.cell_height + self.gap);
            let cell = RECT {
                left,
                top,
                right: left + self.cell_width,
                bottom: top + self.cell_height,
            };
            let base = highlight_base(col, row, &cell);
            let brush = CreateSolidBrush(blend_color(base, selection_color, selection_fade));
            if !brush.is_null() {
                FillRect(dc, &cell, brush);
                DeleteObject(brush);
            }
        }

        if !self.candidate_font.is_null() {
            SelectObject(dc, self.candidate_font);
        }
        for index in 0..PAGE_SIZE {
            let col = index % GRID_COLS;
            let row = index / GRID_COLS;
            let left = self.pad + col * (self.cell_width + self.gap);
            let top = grid_top + row * (self.cell_height + self.gap);
            let mut cell = RECT {
                left,
                top,
                right: left + self.cell_width,
                bottom: top + self.cell_height,
            };
            let has_item = index < item_count && (index as usize) < items.len();
            if !has_item {
                continue;
            }
            let is_selected = selected >= 0 && index == selected;
            let is_previous = previous_selected >= 0
                && index == previous_selected
                && previous_selected != selected;
            let mut fill_light = 0.0f64;
            if draws_column_fill && column_fill == col + 1 && column_fill_bottom >= cell.bottom {
                fill_light = fill_light.max(column_alpha);
            }
            if draws_row_fill && row_fill == row + 1 && row_fill_right >= cell.right {
                fill_light = fill_light.max(row_alpha);
            }
            let selection_light = if is_selected {
                selection_fade
            } else if is_previous {
                previous_fade
            } else {
                0.0
            };
            let light_text = (1.0 - (1.0 - fill_light) * (1.0 - selection_light)).clamp(0.0, 1.0);
            if !self.candidate_font.is_null() {
                SelectObject(dc, self.candidate_font);
            }
            let text = &items[(page_start + index) as usize];
            SetTextColor(dc, blend_color(TEXT_COLOR, SELECTED_TEXT_COLOR, light_text));
            DrawTextW(
                dc,
                text.as_ptr(),
                text.len() as i32,
                &mut cell,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            if !self.badge_font.is_null() {
                SelectObject(dc, self.badge_font);
            }
            SetTextColor(
                dc,
                blend_color(self.candidate_badge_color, SELECTED_TEXT_COLOR, light_text),
            );
            let badge = [
                (b'0' as u16) + badge_column_for_index(index) as u16,
                (b'0' as u16) + badge_row_for_index(index) as u16,
            ];
            let mut badge_rect = RECT {
                left: cell.left + scale(2, self.dpi),
                top: cell.top + scale(1, self.dpi),
                right: cell.right - scale(3, self.dpi),
                bottom: cell.top + scale(16, self.dpi),
            };
            DrawTextW(
                dc,
                badge.as_ptr(),
                2,
                &mut badge_rect,
                DT_RIGHT | DT_TOP | DT_SINGLELINE | DT_NOPREFIX,
            );
        }

        if !column_brush.is_null() { DeleteObject(column_brush); }
        if !row_brush.is_null() { DeleteObject(row_brush); }

        let old_pen = SelectObject(dc, self.border_pen);
        let old_brush = SelectObject(dc, GetStockObject(NULL_BRUSH as i32));
        Rectangle(dc, 0, 0, self.width, self.height);
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
    }

    unsafe extern "system" fn static_wnd_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if message == WM_NCCREATE {
            let create = &*(lparam as *const CREATESTRUCTW);
            let self_ptr = create.lpCreateParams as *mut CandidateWindow;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, self_ptr as isize);
            if !self_ptr.is_null() {
                (*self_ptr).hwnd = hwnd;
            }
        }
        let self_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut CandidateWindow;
        if !self_ptr.is_null() {
            return (*self_ptr).wnd_proc(message, wparam, lparam);
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }

    unsafe extern "system" fn static_overlay_wnd_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == WM_NCCREATE {
            let create = &*(lparam as *const CREATESTRUCTW);
            let self_ptr = create.lpCreateParams as *mut CandidateWindow;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, self_ptr as isize);
            if !self_ptr.is_null() {
                (*self_ptr).overlay_hwnd = hwnd;
            }
        }
        let self_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut CandidateWindow;
        if !self_ptr.is_null() {
            return (*self_ptr).overlay_wnd_proc(message, wparam, lparam);
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }

    unsafe fn overlay_wnd_proc(&mut self, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match message {
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let _dc = BeginPaint(self.overlay_hwnd, &mut ps);
                EndPaint(self.overlay_hwnd, &mut ps);
                0
            }
            WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
            WM_NCHITTEST => HTTRANSPARENT as LRESULT,
            _ => DefWindowProcW(self.overlay_hwnd, message, wparam, lparam),
        }
    }

    unsafe fn wnd_proc(&mut self, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let settings_message = config::settings_changed_message();
        if settings_message != 0 && message == settings_message {
            self.reload_settings();
            if let Some(callback) = self.settings_changed_callback.as_mut() {
                callback();
            }
            return 0;
        }
        if message == CANDIDATE_STREAM_MESSAGE {
            if let Some(callback) = self.stream_update_callback.as_mut() {
                callback();
            }
            return 0;
        }
        match message {
            WM_ERASEBKGND => return 1,
            WM_TIMER => {
                if wparam == ANIMATION_TIMER_ID {
                    self.tick_animation();
                    return 0;
                }
                if wparam == BAND_RECHECK_TIMER_ID {
                    KillTimer(self.hwnd, BAND_RECHECK_TIMER_ID);
                    let mut callback = self.band_recheck_callback.take();
                    if let Some(callback) = callback.as_mut() {
                        callback();
                    }
                    if self.band_recheck_callback.is_none() {
                        self.band_recheck_callback = callback;
                    }
                    if self.visible && !self.hwnd.is_null() {
                        raise_overlay_topmost(self.hwnd, true);
                    }
                    return 0;
                }
                if let Some(callback) = self.timer_callback.as_mut() {
                    callback(wparam as i32);
                    return 0;
                }
            }
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(self.hwnd, &mut ps);
                self.paint(dc);
                EndPaint(self.hwnd, &mut ps);
                return 0;
            }
            WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
            WM_LBUTTONDOWN => return 0,
            WM_LBUTTONUP => {
                if !self.visible {
                    return 0;
                }
                let x = (lparam & 0xFFFF) as u16 as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32;
                let grid_top = self.grid_top();
                for index in 0..self.item_count.min(PAGE_SIZE) {
                    let col = index % GRID_COLS;
                    let row = index / GRID_COLS;
                    let left = self.pad + col * (self.cell_width + self.gap);
                    let top = grid_top + row * (self.cell_height + self.gap);
                    let cell = RECT {
                        left,
                        top,
                        right: left + self.cell_width,
                        bottom: top + self.cell_height,
                    };
                    if x >= cell.left && x < cell.right && y >= cell.top && y < cell.bottom {
                        if let Some(callback) = self.item_clicked_callback.as_mut() {
                            callback(index);
                        }
                        break;
                    }
                }
                return 0;
            }
            WM_RBUTTONDOWN => return 0,
            WM_RBUTTONUP => {
                if self.visible {
                    config::open_settings_app();
                }
                return 0;
            }
            WM_DPICHANGED => {
                let dpi = (wparam & 0xFFFF) as i32;
                self.update_metrics(dpi);
                if self.visible && !self.position_and_show() {
                    self.render_surface_now();
                }
                return 0;
            }
            WM_NCHITTEST => return HTCLIENT as LRESULT,
            _ => {}
        }
        DefWindowProcW(self.hwnd, message, wparam, lparam)
    }
}

impl Default for CandidateWindow {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for CandidateWindow {
    fn drop(&mut self) {
        self.destroy();
    }
}

const ERROR_CLASS_ALREADY_EXISTS: u32 = 1410;
