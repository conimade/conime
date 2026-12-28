#![cfg(windows)]
#![windows_subsystem = "windows"]
#![allow(non_snake_case)]

use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::zeroed;
use std::ptr;

use conime_core::{VoiceCorrectionLearner, VoiceLearnerEntry};
use conime_config::{
    clamp_candidate_font_size, clamp_commit_delay_ms, clamp_fill_duration_ms,
    clamp_flight_duration_ms, clamp_parabola_height, clamp_scale_duration_ms,
    clamp_scale_percent, clamp_typing_speed_influence, ensure_tray_running, eq_wide_ignore_case,
    from_wide, load_settings, normalize_animation_settings, normalize_candidate_badge_color,
    normalize_candidate_font_family, normalize_script_mode, notify_settings_changed,
    save_settings, to_wide_nul, AnimationSettings, AppSettings, ColorRef,
    DEFAULT_CANDIDATE_BADGE_COLOR, DEFAULT_CANDIDATE_FONT_FAMILY, DEFAULT_COLUMN_FILL_COLOR,
    DEFAULT_COLUMN_FILL_DURATION_MS, DEFAULT_COMMIT_DELAY_MS, DEFAULT_FLIGHT_BASE_DURATION_MS,
    DEFAULT_PARABOLA_MAX_HEIGHT, DEFAULT_PARABOLA_MIN_HEIGHT, DEFAULT_ROW_FILL_COLOR,
    DEFAULT_ROW_FILL_DURATION_MS, DEFAULT_SCALE_DURATION_MS, DEFAULT_SCALE_PERCENT,
    DEFAULT_SELECTION_COLOR, DEFAULT_TYPING_SPEED_INFLUENCE, MAX_CANDIDATE_FONT_SIZE,
    MIN_CANDIDATE_FONT_SIZE,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, COLORREF, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT,
    RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    CreateFontIndirectW, CreateFontW, CreateSolidBrush, DeleteObject, EnumFontFamiliesExW,
    GetDC, GetDeviceCaps, GetStockObject, GetSysColorBrush, InvalidateRect, ReleaseDC, SetBkColor,
    SetBkMode, SetTextColor, UpdateWindow, COLOR_BTNFACE, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DEFAULT_PITCH, FF_DONTCARE, FW_NORMAL, HBRUSH, HDC, HFONT, LOGFONTW,
    LOGPIXELSX, OPAQUE, OUT_DEFAULT_PRECIS, TEXTMETRICW, TRANSPARENT, WHITE_BRUSH,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::{
    SS_CENTER, SS_CENTERIMAGE, SS_LEFT,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Controls::Dialogs::{
    ChooseColorW, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW,
};
use windows_sys::Win32::UI::Controls::{
    InitCommonControlsEx, BST_CHECKED, BST_UNCHECKED, ICC_BAR_CLASSES, ICC_LISTVIEW_CLASSES,
    INITCOMMONCONTROLSEX, LVCF_SUBITEM, LVCF_TEXT, LVCF_WIDTH, LVCOLUMNW, LVIF_TEXT,
    LVITEMW, LVM_DELETEALLITEMS, LVM_DELETEITEM,
    LVM_GETCOUNTPERPAGE, LVM_GETNEXTITEM, LVM_GETTOPINDEX, LVM_INSERTCOLUMNW, LVM_INSERTITEMW,
    LVM_SETEXTENDEDLISTVIEWSTYLE, LVM_SETITEMTEXTW, LVNI_SELECTED, LVN_ENDSCROLL,
    LVS_EX_DOUBLEBUFFER, LVS_EX_FULLROWSELECT, LVS_EX_GRIDLINES, LVS_REPORT, LVS_SHOWSELALWAYS,
    LVS_SINGLESEL, NMHDR, TBM_SETLINESIZE, TBM_SETPAGESIZE, TBM_SETPOS, TBM_SETRANGE,
    TBM_SETTICFREQ, TBS_AUTOTICKS, TBS_HORZ,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    FindWindowW, GetDlgCtrlID, GetMessageW, GetWindowTextW, IsDialogMessageW, IsIconic,
    LoadCursorW, LoadIconW, MessageBoxW, PostQuitMessage, RegisterClassExW, SendMessageW,
    SetForegroundWindow, SetProcessDPIAware, SetWindowTextW, ShowWindow, SystemParametersInfoW,
    TranslateMessage, BM_GETCHECK, BM_SETCHECK, BN_CLICKED, BS_AUTOCHECKBOX,
    BS_AUTORADIOBUTTON, BS_DEFPUSHBUTTON, BS_GROUPBOX, BS_PUSHBUTTON, CB_ADDSTRING, CB_GETCURSEL,
    CB_SETCURSEL, CBN_SELCHANGE, CBS_DROPDOWNLIST, ES_AUTOHSCROLL, ES_NUMBER, IDC_ARROW,
    IDCANCEL, IDI_APPLICATION, IDOK, IDYES, MB_ICONERROR, MB_ICONQUESTION, MB_OK, MB_YESNO, MSG,
    NONCLIENTMETRICSW, SW_RESTORE,
    SW_SHOW, SW_SHOWNORMAL, WM_CLOSE, WM_COMMAND, WM_CTLCOLORSTATIC, WM_DESTROY, WM_HSCROLL,
    WM_KEYDOWN, WM_NOTIFY, WM_SETFONT, WNDCLASSEXW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_GROUP,
    WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
    SPI_GETNONCLIENTMETRICS, SPI_GETWORKAREA,
};

const WINDOW_CLASS: &str = "ConimeSettingsWindowClass";
const LEARNER_WINDOW_CLASS: &str = "ConimeVoiceLearnerWindowClass";
const WINDOW_TITLE: &str = "Conime 注音输入法设置";
const LEARNER_WINDOW_TITLE: &str = "语音纠错学习词库";
const LEARNER_PAGE_SIZE: usize = 30;
const TBM_GETPOS: u32 = 1024;

const IDC_SCRIPT_SC: i32 = 1001;
const IDC_SCRIPT_TC: i32 = 1002;
const IDC_SCRIPT_TC_SC: i32 = 1003;
const IDC_SCRIPT_SC_TC: i32 = 1004;
const IDC_FONT_SLIDER: i32 = 1010;
const IDC_FONT_VALUE: i32 = 1011;
const IDC_PREVIEW: i32 = 1012;
const IDC_STATUS: i32 = 1013;
const IDC_FONT_FAMILY: i32 = 1014;
const IDC_VIRTUAL_KEYBOARD: i32 = 1015;
const IDC_BADGE_COLOR: i32 = 1016;
const IDC_BADGE_SWATCH: i32 = 1017;
const IDC_SYMBOL_FULL: i32 = 1018;
const IDC_SYMBOL_HALF: i32 = 1019;
const IDC_ANIM_ENABLED: i32 = 1020;
const IDC_COLUMN_COLOR: i32 = 1021;
const IDC_COLUMN_SWATCH: i32 = 1022;
const IDC_ROW_COLOR: i32 = 1023;
const IDC_ROW_SWATCH: i32 = 1024;
const IDC_SELECTION_COLOR: i32 = 1025;
const IDC_SELECTION_SWATCH: i32 = 1026;
const IDC_COLUMN_DURATION: i32 = 1027;
const IDC_ROW_DURATION: i32 = 1028;
const IDC_SCALE_DURATION: i32 = 1029;
const IDC_SCALE_PERCENT: i32 = 1030;
const IDC_PARABOLA_MIN: i32 = 1031;
const IDC_PARABOLA_MAX: i32 = 1032;
const IDC_FLIGHT_DURATION: i32 = 1033;
const IDC_SPEED_INFLUENCE: i32 = 1034;
const IDC_COMMIT_DELAY: i32 = 1035;
const IDC_VOICE_ENABLED: i32 = 1036;
const IDC_VOICE_HOTKEY: i32 = 1037;
const IDC_FLOATING_BAR: i32 = 1038;
const IDC_VOICE_RESET: i32 = 1039;
const IDC_VOICE_VIEW: i32 = 1040;
const IDC_LEARNER_LIST: i32 = 1041;
const IDC_LEARNER_DELETE: i32 = 1042;
const IDC_LEARNER_REFRESH: i32 = 1043;
const IDC_LEARNER_CLOSE: i32 = 1044;
const IDC_LEARNER_STATUS: i32 = 1045;

const VOICE_HOTKEYS: &[(&str, u32)] = &[
    ("右 Alt（默认）", conime_config::VOICE_HOTKEY_RMENU),
    ("右 Ctrl", conime_config::VOICE_HOTKEY_RCONTROL),
    ("F2", conime_config::VOICE_HOTKEY_F2),
    ("F3", conime_config::VOICE_HOTKEY_F3),
];

struct AppState {
    instance: HINSTANCE,
    window: HWND,
    radio_sc: HWND,
    radio_tc: HWND,
    radio_tc_sc: HWND,
    radio_sc_tc: HWND,
    slider: HWND,
    font_value: HWND,
    font_combo: HWND,
    preview: HWND,
    virtual_keyboard_check: HWND,
    floating_bar_check: HWND,
    floating_bar_x: i32,
    floating_bar_y: i32,
    voice_enabled_check: HWND,
    voice_hotkey_combo: HWND,
    full_symbol_radio: HWND,
    half_symbol_radio: HWND,
    badge_color_button: HWND,
    badge_swatch: HWND,
    anim_enabled_check: HWND,
    column_color_button: HWND,
    column_swatch: HWND,
    row_color_button: HWND,
    row_swatch: HWND,
    selection_color_button: HWND,
    selection_swatch: HWND,
    column_duration_edit: HWND,
    row_duration_edit: HWND,
    commit_delay_edit: HWND,
    scale_duration_edit: HWND,
    scale_percent_edit: HWND,
    parabola_min_edit: HWND,
    parabola_max_edit: HWND,
    flight_duration_edit: HWND,
    speed_influence_edit: HWND,
    status: HWND,
    ui_font: HFONT,
    preview_font: HFONT,
    badge_brush: HBRUSH,
    column_brush: HBRUSH,
    row_brush: HBRUSH,
    selection_brush: HBRUSH,
    badge_color: ColorRef,
    column_fill_color: ColorRef,
    row_fill_color: ColorRef,
    selection_color: ColorRef,
    custom_colors: [u32; 16],
    dpi: i32,
    font_families: Vec<Vec<u16>>,
    learner_window: HWND,
    learner_list: HWND,
    learner_status: HWND,
    learner: Option<VoiceCorrectionLearner>,
    learner_entries: Vec<VoiceLearnerEntry>,
    learner_end_reached: bool,
}

fn new_app() -> AppState {
    AppState {
        instance: ptr::null_mut(),
        window: ptr::null_mut(),
        radio_sc: ptr::null_mut(),
        radio_tc: ptr::null_mut(),
        radio_tc_sc: ptr::null_mut(),
        radio_sc_tc: ptr::null_mut(),
        slider: ptr::null_mut(),
        font_value: ptr::null_mut(),
        font_combo: ptr::null_mut(),
        preview: ptr::null_mut(),
        virtual_keyboard_check: ptr::null_mut(),
        floating_bar_check: ptr::null_mut(),
        floating_bar_x: conime_config::FLOATING_BAR_POSITION_UNSET,
        floating_bar_y: conime_config::FLOATING_BAR_POSITION_UNSET,
        voice_enabled_check: ptr::null_mut(),
        voice_hotkey_combo: ptr::null_mut(),
        full_symbol_radio: ptr::null_mut(),
        half_symbol_radio: ptr::null_mut(),
        badge_color_button: ptr::null_mut(),
        badge_swatch: ptr::null_mut(),
        anim_enabled_check: ptr::null_mut(),
        column_color_button: ptr::null_mut(),
        column_swatch: ptr::null_mut(),
        row_color_button: ptr::null_mut(),
        row_swatch: ptr::null_mut(),
        selection_color_button: ptr::null_mut(),
        selection_swatch: ptr::null_mut(),
        column_duration_edit: ptr::null_mut(),
        row_duration_edit: ptr::null_mut(),
        commit_delay_edit: ptr::null_mut(),
        scale_duration_edit: ptr::null_mut(),
        scale_percent_edit: ptr::null_mut(),
        parabola_min_edit: ptr::null_mut(),
        parabola_max_edit: ptr::null_mut(),
        flight_duration_edit: ptr::null_mut(),
        speed_influence_edit: ptr::null_mut(),
        status: ptr::null_mut(),
        ui_font: ptr::null_mut(),
        preview_font: ptr::null_mut(),
        badge_brush: ptr::null_mut(),
        column_brush: ptr::null_mut(),
        row_brush: ptr::null_mut(),
        selection_brush: ptr::null_mut(),
        badge_color: DEFAULT_CANDIDATE_BADGE_COLOR,
        column_fill_color: DEFAULT_COLUMN_FILL_COLOR,
        row_fill_color: DEFAULT_ROW_FILL_COLOR,
        selection_color: DEFAULT_SELECTION_COLOR,
        custom_colors: [0; 16],
        dpi: 96,
        font_families: Vec::new(),
        learner_window: ptr::null_mut(),
        learner_list: ptr::null_mut(),
        learner_status: ptr::null_mut(),
        learner: None,
        learner_entries: Vec::new(),
        learner_end_reached: false,
    }
}

static mut APP: *mut AppState = ptr::null_mut();

fn rgb(r: u32, g: u32, b: u32) -> COLORREF {
    r | (g << 8) | (b << 16)
}

fn red(color: u32) -> u32 {
    color & 0xFF
}
fn green(color: u32) -> u32 {
    (color >> 8) & 0xFF
}
fn blue(color: u32) -> u32 {
    (color >> 16) & 0xFF
}

fn scale(value: i32, dpi: i32) -> i32 {
    (value * dpi) / 96
}

fn make_lparam(low: i32, high: i32) -> LPARAM {
    ((low as isize) & 0xFFFF) | (((high as isize) & 0xFFFF) << 16)
}

unsafe fn set_window_text(hwnd: HWND, text: &str) {
    if hwnd.is_null() {
        return;
    }
    let wide = to_wide_nul(text);
    SetWindowTextW(hwnd, wide.as_ptr());
}

unsafe fn set_control_font(control: HWND, font: HFONT) {
    if !control.is_null() && !font.is_null() {
        SendMessageW(control, WM_SETFONT, font as usize, 1);
    }
}

unsafe extern "system" fn collect_font_family(
    log_font: *const LOGFONTW,
    _text_metric: *const TEXTMETRICW,
    _font_type: u32,
    lparam: LPARAM,
) -> i32 {
    if log_font.is_null() || lparam == 0 {
        return 1;
    }
    let families = &mut *(lparam as *mut Vec<Vec<u16>>);
    let face = &(*log_font).lfFaceName;
    let mut name: Vec<u16> = Vec::new();
    for &unit in face.iter() {
        if unit == 0 {
            break;
        }
        name.push(unit);
    }
    if name.is_empty() || name[0] == b'@' as u16 {
        return 1;
    }
    name.push(0);
    for existing in families.iter() {
        if eq_wide_ignore_case(existing, &name) {
            return 1;
        }
    }
    families.push(name);
    1
}

fn compare_family(left: &[u16], right: &[u16]) -> std::cmp::Ordering {
    let l = String::from_utf16_lossy(left);
    let r = String::from_utf16_lossy(right);
    l.to_lowercase().cmp(&r.to_lowercase())
}

unsafe fn selected_voice_hotkey() -> u32 {
    let app = APP;
    if (*app).voice_hotkey_combo.is_null() {
        return conime_config::DEFAULT_VOICE_HOTKEY_VK;
    }
    let index = SendMessageW((*app).voice_hotkey_combo, CB_GETCURSEL, 0, 0) as i32;
    if index >= 0 && (index as usize) < VOICE_HOTKEYS.len() {
        VOICE_HOTKEYS[index as usize].1
    } else {
        conime_config::DEFAULT_VOICE_HOTKEY_VK
    }
}

unsafe fn selected_script_mode() -> &'static str {
    let app = APP;
    if (*app).radio_sc.is_null() == false
        && SendMessageW((*app).radio_sc, BM_GETCHECK, 0, 0) as u32 == BST_CHECKED
    {
        return "sc";
    }
    if (*app).radio_tc.is_null() == false
        && SendMessageW((*app).radio_tc, BM_GETCHECK, 0, 0) as u32 == BST_CHECKED
    {
        return "tc";
    }
    if (*app).radio_tc_sc.is_null() == false
        && SendMessageW((*app).radio_tc_sc, BM_GETCHECK, 0, 0) as u32 == BST_CHECKED
    {
        return "tc_sc";
    }
    if (*app).radio_sc_tc.is_null() == false
        && SendMessageW((*app).radio_sc_tc, BM_GETCHECK, 0, 0) as u32 == BST_CHECKED
    {
        return "sc_tc";
    }
    "tc"
}

unsafe fn slider_value() -> i32 {
    let slider = (*APP).slider;
    if slider.is_null() {
        return 21;
    }
    SendMessageW(slider, TBM_GETPOS, 0, 0) as i32
}

unsafe fn selected_font_family() -> Vec<u16> {
    let app = APP;
    if (*app).font_combo.is_null() {
        return to_wide_nul(DEFAULT_CANDIDATE_FONT_FAMILY);
    }
    let index = SendMessageW((*app).font_combo, CB_GETCURSEL, 0, 0) as i32;
    if index >= 0 && (index as usize) < (*app).font_families.len() {
        return (&(*app).font_families)[index as usize].clone();
    }
    to_wide_nul(DEFAULT_CANDIDATE_FONT_FAMILY)
}

unsafe fn populate_font_families(selected: &str) {
    let app = APP;
    let window = (*app).window;
    let families_ptr = &mut (*app).font_families as *mut Vec<Vec<u16>>;
    let families = &mut *families_ptr;
    families.clear();
    if !window.is_null() {
        let dc = GetDC(window);
        if !dc.is_null() {
            let mut filter: LOGFONTW = zeroed();
            filter.lfCharSet = DEFAULT_CHARSET;
            EnumFontFamiliesExW(
                dc,
                &filter,
                Some(collect_font_family),
                families_ptr as isize,
                0,
            );
            ReleaseDC(window, dc);
        }
    }
    families.sort_by(|left, right| compare_family(left, right));
    let wanted = to_wide_nul(&normalize_candidate_font_family(selected));
    let mut selected_index = -1i32;
    for (i, family) in families.iter().enumerate() {
        if eq_wide_ignore_case(family, &wanted) {
            selected_index = i as i32;
            break;
        }
    }
    if selected_index < 0 {
        families.insert(0, wanted);
        selected_index = 0;
    }
    let combo = (*app).font_combo;
    if combo.is_null() {
        return;
    }
    for family in families.iter() {
        SendMessageW(combo, CB_ADDSTRING, 0, family.as_ptr() as isize);
    }
    SendMessageW(combo, CB_SETCURSEL, selected_index as usize, 0);
}

fn color_text(color: COLORREF) -> String {
    format!("#{:02X}{:02X}{:02X}", red(color), green(color), blue(color))
}

unsafe fn update_swatch(swatch: HWND, old_brush: HBRUSH, color: COLORREF) -> HBRUSH {
    if !swatch.is_null() {
        set_window_text(swatch, &color_text(color));
    }
    if !old_brush.is_null() {
        DeleteObject(old_brush);
    }
    let brush = CreateSolidBrush(color);
    if !swatch.is_null() {
        InvalidateRect(swatch, ptr::null(), 1);
    }
    brush
}

unsafe fn update_badge_swatch() {
    let app = APP;
    (*app).badge_brush =
        update_swatch((*app).badge_swatch, (*app).badge_brush, (*app).badge_color);
}

unsafe fn update_animation_swatches() {
    let app = APP;
    (*app).column_brush =
        update_swatch((*app).column_swatch, (*app).column_brush, (*app).column_fill_color);
    (*app).row_brush = update_swatch((*app).row_swatch, (*app).row_brush, (*app).row_fill_color);
    (*app).selection_brush = update_swatch(
        (*app).selection_swatch,
        (*app).selection_brush,
        (*app).selection_color,
    );
}

unsafe fn choose_color_for(owner: HWND, color: &mut COLORREF, custom_colors: *mut [u32; 16]) -> bool {
    let mut chooser: CHOOSECOLORW = zeroed();
    chooser.lStructSize = std::mem::size_of::<CHOOSECOLORW>() as u32;
    chooser.hwndOwner = owner;
    chooser.rgbResult = *color;
    chooser.lpCustColors = (*custom_colors).as_mut_ptr();
    chooser.Flags = CC_FULLOPEN | CC_RGBINIT;
    if ChooseColorW(&mut chooser) == 0 {
        return false;
    }
    *color = normalize_candidate_badge_color(chooser.rgbResult);
    true
}

unsafe fn choose_badge_color(owner: HWND) {
    let app = APP;
    let mut color = (*app).badge_color;
    if choose_color_for(owner, &mut color, &mut (*app).custom_colors) {
        (*app).badge_color = color;
        update_badge_swatch();
    }
}

unsafe fn choose_column_color(owner: HWND) {
    let app = APP;
    let mut color = (*app).column_fill_color;
    if choose_color_for(owner, &mut color, &mut (*app).custom_colors) {
        (*app).column_fill_color = color;
        (*app).column_brush = update_swatch(
            (*app).column_swatch,
            (*app).column_brush,
            (*app).column_fill_color,
        );
    }
}

unsafe fn choose_row_color(owner: HWND) {
    let app = APP;
    let mut color = (*app).row_fill_color;
    if choose_color_for(owner, &mut color, &mut (*app).custom_colors) {
        (*app).row_fill_color = color;
        (*app).row_brush =
            update_swatch((*app).row_swatch, (*app).row_brush, (*app).row_fill_color);
    }
}

unsafe fn choose_selection_color(owner: HWND) {
    let app = APP;
    let mut color = (*app).selection_color;
    if choose_color_for(owner, &mut color, &mut (*app).custom_colors) {
        (*app).selection_color = color;
        (*app).selection_brush = update_swatch(
            (*app).selection_swatch,
            (*app).selection_brush,
            (*app).selection_color,
        );
    }
}

unsafe fn read_edit_int(edit: HWND, fallback: i32) -> i32 {
    if edit.is_null() {
        return fallback;
    }
    let mut buffer = [0u16; 32];
    let length = GetWindowTextW(edit, buffer.as_mut_ptr(), buffer.len() as i32);
    if length <= 0 {
        return fallback;
    }
    let units = &buffer[..length as usize];
    let mut index = 0usize;
    while index < units.len() && (units[index] as u32) <= 0x20 {
        index += 1;
    }
    let mut sign = 1i64;
    if index < units.len() && (units[index] == b'-' as u16 || units[index] == b'+' as u16) {
        if units[index] == b'-' as u16 {
            sign = -1;
        }
        index += 1;
    }
    let start = index;
    let mut value = 0i64;
    while index < units.len() && units[index] >= b'0' as u16 && units[index] <= b'9' as u16 {
        value = value * 10 + (units[index] - b'0' as u16) as i64;
        index += 1;
    }
    if index == start {
        return fallback;
    }
    (value * sign) as i32
}

unsafe fn set_edit_int(edit: HWND, value: i32) {
    if !edit.is_null() {
        set_window_text(edit, &value.to_string());
    }
}

unsafe fn update_preview() {
    let app = APP;
    if (*app).slider.is_null() || (*app).preview.is_null() {
        return;
    }
    let size = clamp_candidate_font_size(slider_value());
    set_window_text((*app).font_value, &format!("{} px", size));

    let family = selected_font_family();
    let face = to_wide_nul(&from_wide(&family));
    let new_font = CreateFontW(
        -scale(size, (*app).dpi),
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
        face.as_ptr(),
    );
    if !new_font.is_null() {
        let old_font = (*app).preview_font;
        (*app).preview_font = new_font;
        set_control_font((*app).preview, new_font);
        if !old_font.is_null() {
            DeleteObject(old_font);
        }
    }

    let mode = selected_script_mode();
    let traditional_display = mode == "tc" || mode == "tc_sc";
    set_window_text(
        (*app).preview,
        if traditional_display {
            "物 務 誤 無 五"
        } else {
            "物 务 误 无 五"
        },
    );
    InvalidateRect((*app).preview, ptr::null(), 1);
}

unsafe fn save_current_settings() {
    let app = APP;
    let mut settings = AppSettings::default();
    settings.script_mode = selected_script_mode().to_string();
    settings.candidate_font_size = clamp_candidate_font_size(slider_value());
    settings.candidate_font_family = normalize_candidate_font_family(&from_wide(&selected_font_family()));
    settings.candidate_badge_color = normalize_candidate_badge_color((*app).badge_color);
    settings.show_virtual_keyboard = !(*app).virtual_keyboard_check.is_null()
        && SendMessageW((*app).virtual_keyboard_check, BM_GETCHECK, 0, 0) as u32 == BST_CHECKED;
    settings.show_floating_bar = !(*app).floating_bar_check.is_null()
        && SendMessageW((*app).floating_bar_check, BM_GETCHECK, 0, 0) as u32 == BST_CHECKED;
    let floating_bar_position = conime_config::load_floating_bar_position()
        .unwrap_or(((*app).floating_bar_x, (*app).floating_bar_y));
    settings.floating_bar_x = floating_bar_position.0;
    settings.floating_bar_y = floating_bar_position.1;
    settings.full_width_symbols = (*app).full_symbol_radio.is_null()
        || SendMessageW((*app).full_symbol_radio, BM_GETCHECK, 0, 0) as u32 == BST_CHECKED;
    settings.voice_enabled = !(*app).voice_enabled_check.is_null()
        && SendMessageW((*app).voice_enabled_check, BM_GETCHECK, 0, 0) as u32 == BST_CHECKED;
    settings.voice_hotkey_vk = selected_voice_hotkey();
    let mut animation = AnimationSettings::default();
    animation.enabled = (*app).anim_enabled_check.is_null()
        || SendMessageW((*app).anim_enabled_check, BM_GETCHECK, 0, 0) as u32 == BST_CHECKED;
    animation.column_fill_duration_ms = clamp_fill_duration_ms(read_edit_int(
        (*app).column_duration_edit,
        DEFAULT_COLUMN_FILL_DURATION_MS,
    ));
    animation.row_fill_duration_ms = clamp_fill_duration_ms(read_edit_int(
        (*app).row_duration_edit,
        DEFAULT_ROW_FILL_DURATION_MS,
    ));
    animation.column_fill_color = (*app).column_fill_color;
    animation.row_fill_color = (*app).row_fill_color;
    animation.selection_color = (*app).selection_color;
    animation.commit_delay_ms = clamp_commit_delay_ms(read_edit_int(
        (*app).commit_delay_edit,
        DEFAULT_COMMIT_DELAY_MS,
    ));
    animation.scale_duration_ms = clamp_scale_duration_ms(read_edit_int(
        (*app).scale_duration_edit,
        DEFAULT_SCALE_DURATION_MS,
    ));
    animation.scale_percent =
        clamp_scale_percent(read_edit_int((*app).scale_percent_edit, DEFAULT_SCALE_PERCENT));
    animation.parabola_min_height = clamp_parabola_height(read_edit_int(
        (*app).parabola_min_edit,
        DEFAULT_PARABOLA_MIN_HEIGHT,
    ));
    animation.parabola_max_height = clamp_parabola_height(read_edit_int(
        (*app).parabola_max_edit,
        DEFAULT_PARABOLA_MAX_HEIGHT,
    ));
    animation.flight_base_duration_ms = clamp_flight_duration_ms(read_edit_int(
        (*app).flight_duration_edit,
        DEFAULT_FLIGHT_BASE_DURATION_MS,
    ));
    animation.typing_speed_influence = clamp_typing_speed_influence(read_edit_int(
        (*app).speed_influence_edit,
        DEFAULT_TYPING_SPEED_INFLUENCE,
    ));
    normalize_animation_settings(&mut animation);
    settings.animation = animation;
    if save_settings(&settings) {
        notify_settings_changed();
        set_window_text((*app).status, "已保存，设置立即生效。");
    } else {
        let text = to_wide_nul("无法写入用户配置文件，请检查当前用户权限。");
        let title = to_wide_nul(WINDOW_TITLE);
        MessageBoxW(
            (*app).window,
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

unsafe fn reset_voice_learner(hwnd: HWND) {
    let title = to_wide_nul(WINDOW_TITLE);
    let question = to_wide_nul(
        "确定要清空已学习的语音纠错词库吗？\n\n此操作会删除本机保存的纠错词对且无法恢复，之后可重新学习。",
    );
    let answer = MessageBoxW(
        hwnd,
        question.as_ptr(),
        title.as_ptr(),
        MB_YESNO | MB_ICONQUESTION,
    );
    if answer != IDYES {
        return;
    }
    if conime_config::clear_voice_hotwords_file() {
        conime_config::notify_settings_changed();
        let app = APP;
        set_window_text((*app).status, "已清空语音纠错学习词库。");
        if !(*app).learner_window.is_null() {
            learner_reload_from_disk();
        }
    } else {
        let text = to_wide_nul("无法清空语音纠错学习词库，请检查当前用户权限。");
        MessageBoxW(
            hwnd,
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

unsafe fn learner_insert_row(list: HWND, index: usize, entry: &VoiceLearnerEntry, dpi: i32) {
    let label = format!("{}  →  {}", entry.wrong, entry.correct);
    let mut label_w = to_wide_nul(&label);
    let mut item: LVITEMW = zeroed();
    item.mask = LVIF_TEXT;
    item.iItem = index as i32;
    item.iSubItem = 0;
    item.pszText = label_w.as_mut_ptr();
    SendMessageW(
        list,
        LVM_INSERTITEMW,
        0,
        &item as *const _ as isize,
    );
    let extras = [
        (1, entry.weight.to_string()),
        (2, format!("#{}", entry.last_seq)),
    ];
    let _ = dpi;
    for (sub_item, text) in extras {
        let mut text_w = to_wide_nul(&text);
        let mut sub: LVITEMW = zeroed();
        sub.iSubItem = sub_item;
        sub.pszText = text_w.as_mut_ptr();
        SendMessageW(
            list,
            LVM_SETITEMTEXTW,
            index,
            &sub as *const _ as isize,
        );
    }
}

unsafe fn update_learner_status() {
    let app = APP;
    let status = (*app).learner_status;
    if status.is_null() {
        return;
    }
    let total = (*app)
        .learner
        .as_ref()
        .map(|learner| learner.entry_count())
        .unwrap_or(0);
    let loaded = (*app).learner_entries.len();
    let text = if total == 0 {
        "暂无已学习的纠错词条".to_string()
    } else if (*app).learner_end_reached && loaded >= total {
        format!("共 {} 条纠错记录（已全部加载）", total)
    } else {
        format!("共 {} 条，已加载 {} 条；继续下滑可加载更多，选中一条后点击“删除选中”", total, loaded)
    };
    set_window_text(status, &text);
}

unsafe fn load_more_learner_entries() {
    let app = APP;
    if (*app).learner_end_reached {
        update_learner_status();
        return;
    }
    let offset = (*app).learner_entries.len();
    let (page, total) = match (*app).learner.as_ref() {
        Some(learner) => (
            learner.entries_page(offset, LEARNER_PAGE_SIZE),
            learner.entry_count(),
        ),
        None => return,
    };
    if page.is_empty() {
        (*app).learner_end_reached = true;
        update_learner_status();
        return;
    }
    let list = (*app).learner_list;
    let dpi = (*app).dpi;
    let mut added = 0usize;
    for entry in page {
        let index = (*app).learner_entries.len();
        if !list.is_null() {
            learner_insert_row(list, index, &entry, dpi);
        }
        (*app).learner_entries.push(entry);
        added += 1;
    }
    if added == 0 || (*app).learner_entries.len() >= total {
        (*app).learner_end_reached = true;
    }
    update_learner_status();
}

unsafe fn maybe_load_more_learner_entries() {
    let app = APP;
    if (*app).learner_end_reached {
        return;
    }
    let list = (*app).learner_list;
    if list.is_null() {
        return;
    }
    let loaded = (*app).learner_entries.len() as i32;
    if loaded == 0 {
        load_more_learner_entries();
        return;
    }
    let top = SendMessageW(list, LVM_GETTOPINDEX, 0, 0) as i32;
    let visible = SendMessageW(list, LVM_GETCOUNTPERPAGE, 0, 0) as i32;
    if top + visible.max(1) >= loaded - 2 {
        load_more_learner_entries();
    }
}

unsafe fn learner_reload_from_disk() {
    let app = APP;
    let mut learner = VoiceCorrectionLearner::from_lookup(HashMap::new());
    if let Some(path) = conime_config::voice_hotwords_file() {
        let _ = learner.load_from_file(&path);
    }
    (*app).learner = Some(learner);
    (*app).learner_entries.clear();
    (*app).learner_end_reached = false;
    if !(*app).learner_list.is_null() {
        SendMessageW((*app).learner_list, LVM_DELETEALLITEMS, 0, 0);
    }
    load_more_learner_entries();
}

unsafe fn delete_selected_learner_entry(owner: HWND) {
    let app = APP;
    let list = (*app).learner_list;
    if list.is_null() {
        return;
    }
    let index = SendMessageW(
        list,
        LVM_GETNEXTITEM,
        (-1isize) as usize,
        LVNI_SELECTED as isize,
    ) as i32;
    if index < 0 || index as usize >= (*app).learner_entries.len() {
        let text = to_wide_nul("请先在列表中选中一条纠错记录。");
        let title = to_wide_nul(LEARNER_WINDOW_TITLE);
        MessageBoxW(owner, text.as_ptr(), title.as_ptr(), MB_OK);
        return;
    }
    let entry = (&(*app).learner_entries)[index as usize].clone();
    let title = to_wide_nul(LEARNER_WINDOW_TITLE);
    let question = to_wide_nul(&format!(
        "确定要删除这条语音纠错记录吗？\n\n“{} → {}”\n\n删除后不再自动应用这条纠错。",
        entry.wrong, entry.correct
    ));
    if MessageBoxW(
        owner,
        question.as_ptr(),
        title.as_ptr(),
        MB_YESNO | MB_ICONQUESTION,
    ) != IDYES
    {
        return;
    }
    let Some(mut learner) = (*app).learner.take() else {
        return;
    };
    if !learner.remove_entry(&entry.wrong) {
        (*app).learner = Some(learner);
        learner_reload_from_disk();
        return;
    }
    let saved = if learner.is_empty() {
        conime_config::clear_voice_hotwords_file()
    } else {
        conime_config::voice_hotwords_file()
            .map(|path| learner.save_to_file(&path))
            .unwrap_or(false)
    };
    if !saved {
        (*app).learner = Some(learner);
        learner_reload_from_disk();
        let text = to_wide_nul("无法保存词库文件，请检查当前用户权限。");
        MessageBoxW(owner, text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
        return;
    }
    (*app).learner = Some(learner);
    conime_config::notify_settings_changed();
    (*app).learner_entries.remove(index as usize);
    SendMessageW(list, LVM_DELETEITEM, index as usize, 0);
    if (*app).learner_end_reached {
        update_learner_status();
    } else {
        load_more_learner_entries();
    }
}

unsafe fn create_learner_controls(hwnd: HWND) {
    let app = APP;
    let dpi = (*app).dpi;
    let ui_font = (*app).ui_font;
    let instance = (*app).instance;
    let add = |class_name: &str,
               text: &str,
               style: u32,
               id: i32,
               x: i32,
               y: i32,
               width: i32,
               height: i32|
     -> HWND {
        let class_w = to_wide_nul(class_name);
        let text_w = to_wide_nul(text);
        let control = CreateWindowExW(
            0,
            class_w.as_ptr(),
            text_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            scale(x, dpi),
            scale(y, dpi),
            scale(width, dpi),
            scale(height, dpi),
            hwnd,
            (id as isize) as *mut c_void,
            instance,
            ptr::null(),
        );
        if !control.is_null() {
            set_control_font(control, ui_font);
        }
        control
    };

    let list = add(
        "SysListView32",
        "",
        WS_BORDER | WS_TABSTOP | WS_VSCROLL | LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS,
        IDC_LEARNER_LIST,
        16,
        16,
        548,
        340,
    );
    (*app).learner_list = list;
    if !list.is_null() {
        SendMessageW(
            list,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            (LVS_EX_FULLROWSELECT | LVS_EX_GRIDLINES | LVS_EX_DOUBLEBUFFER) as isize,
        );
        let columns = [("误识别 → 纠正", 330), ("权重", 70), ("最近学习", 120)];
        for (index, (text, width)) in columns.iter().enumerate() {
            let mut label_w = to_wide_nul(text);
            let mut column: LVCOLUMNW = zeroed();
            column.mask = LVCF_TEXT | LVCF_WIDTH | LVCF_SUBITEM;
            column.cx = scale(*width, dpi);
            column.pszText = label_w.as_mut_ptr();
            column.iSubItem = index as i32;
            SendMessageW(
                list,
                LVM_INSERTCOLUMNW,
                index,
                &column as *const _ as isize,
            );
        }
    }
    (*app).learner_status = add(
        "STATIC",
        "正在加载词库…",
        SS_LEFT as u32,
        IDC_LEARNER_STATUS,
        16,
        362,
        548,
        22,
    );
    add(
        "BUTTON",
        "删除选中",
        BS_PUSHBUTTON as u32 | WS_TABSTOP,
        IDC_LEARNER_DELETE,
        16,
        392,
        104,
        30,
    );
    add(
        "BUTTON",
        "刷新",
        BS_PUSHBUTTON as u32 | WS_TABSTOP,
        IDC_LEARNER_REFRESH,
        128,
        392,
        80,
        30,
    );
    add(
        "BUTTON",
        "关闭",
        BS_PUSHBUTTON as u32 | WS_TABSTOP,
        IDC_LEARNER_CLOSE,
        464,
        392,
        100,
        30,
    );
}

unsafe fn open_learner_window(owner: HWND) {
    let app = APP;
    if !(*app).learner_window.is_null() {
        learner_reload_from_disk();
        ShowWindow((*app).learner_window, SW_SHOWNORMAL);
        SetForegroundWindow((*app).learner_window);
        return;
    }
    let dpi = (*app).dpi;
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: scale(580, dpi),
        bottom: scale(438, dpi),
    };
    AdjustWindowRectEx(&mut rect, style, 0, 0);
    let mut work: RECT = zeroed();
    SystemParametersInfoW(
        SPI_GETWORKAREA,
        0,
        &mut work as *mut _ as *mut c_void,
        0,
    );
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    let x = work.left + ((work.right - work.left) - width) / 2;
    let y = work.top + ((work.bottom - work.top) - height) / 2;
    let class_name = to_wide_nul(LEARNER_WINDOW_CLASS);
    let title = to_wide_nul(LEARNER_WINDOW_TITLE);
    let hwnd = CreateWindowExW(
        0,
        class_name.as_ptr(),
        title.as_ptr(),
        style,
        x,
        y,
        width,
        height,
        owner,
        ptr::null_mut(),
        (*app).instance,
        ptr::null(),
    );
    if hwnd.is_null() {
        return;
    }
    (*app).learner_window = hwnd;
    create_learner_controls(hwnd);
    learner_reload_from_disk();
    ShowWindow(hwnd, SW_SHOWNORMAL);
    UpdateWindow(hwnd);
}

unsafe extern "system" fn learner_wnd_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let app = APP;
    match message {
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            (*app).learner_window = ptr::null_mut();
            (*app).learner_list = ptr::null_mut();
            (*app).learner_status = ptr::null_mut();
            (*app).learner = None;
            (*app).learner_entries.clear();
            0
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as i32;
            let code = ((wparam >> 16) & 0xFFFF) as u32;
            if code == BN_CLICKED {
                if id == IDC_LEARNER_DELETE {
                    delete_selected_learner_entry(hwnd);
                    return 0;
                }
                if id == IDC_LEARNER_REFRESH {
                    learner_reload_from_disk();
                    return 0;
                }
                if id == IDC_LEARNER_CLOSE || id == IDCANCEL {
                    DestroyWindow(hwnd);
                    return 0;
                }
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        WM_NOTIFY => {
            if lparam != 0 {
                let header = &*(lparam as *const NMHDR);
                if header.hwndFrom == (*app).learner_list && header.code == LVN_ENDSCROLL {
                    maybe_load_more_learner_entries();
                    return 0;
                }
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        WM_KEYDOWN => {
            if wparam as u32 == VK_ESCAPE as u32 {
                DestroyWindow(hwnd);
                return 0;
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

unsafe fn create_controls(hwnd: HWND, initial: &AppSettings) {
    let app = APP;
    let dpi = (*app).dpi;
    let ui_font = (*app).ui_font;
    let instance = (*app).instance;
    let add = |class_name: &str,
               text: &str,
               style: u32,
               id: i32,
               x: i32,
               y: i32,
               width: i32,
               height: i32|
     -> HWND {
        let class_w = to_wide_nul(class_name);
        let text_w = to_wide_nul(text);
        let control = CreateWindowExW(
            0,
            class_w.as_ptr(),
            text_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            scale(x, dpi),
            scale(y, dpi),
            scale(width, dpi),
            scale(height, dpi),
            hwnd,
            (id as isize) as *mut c_void,
            instance,
            ptr::null(),
        );
        if !control.is_null() {
            set_control_font(control, ui_font);
        }
        control
    };

    add(
        "BUTTON",
        "中文简繁模式",
        BS_GROUPBOX as u32,
        0,
        16,
        12,
        448,
        132,
    );
    (*app).radio_sc = add(
        "BUTTON",
        "简体（候选显示简体，上屏简体）",
        BS_AUTORADIOBUTTON as u32 | WS_GROUP | WS_TABSTOP,
        IDC_SCRIPT_SC,
        30,
        38,
        420,
        22,
    );
    (*app).radio_tc = add(
        "BUTTON",
        "繁体（候选显示繁体，上屏繁体，默认）",
        BS_AUTORADIOBUTTON as u32 | WS_TABSTOP,
        IDC_SCRIPT_TC,
        30,
        62,
        420,
        22,
    );
    (*app).radio_tc_sc = add(
        "BUTTON",
        "繁简（候选显示繁体，上屏转简体）",
        BS_AUTORADIOBUTTON as u32 | WS_TABSTOP,
        IDC_SCRIPT_TC_SC,
        30,
        86,
        420,
        22,
    );
    (*app).radio_sc_tc = add(
        "BUTTON",
        "简繁（候选显示简体，上屏转繁体）",
        BS_AUTORADIOBUTTON as u32 | WS_TABSTOP,
        IDC_SCRIPT_SC_TC,
        30,
        110,
        420,
        22,
    );

    add(
        "STATIC",
        "提示：默认“繁体”模式不显示简体候选，因此找不到“务”等字；需要输入简体请选择“简体”或“繁简”。",
        SS_LEFT as u32,
        0,
        20,
        150,
        440,
        34,
    );

    add(
        "BUTTON",
        "候选字外观",
        BS_GROUPBOX as u32,
        0,
        16,
        192,
        448,
        214,
    );
    add("STATIC", "候选字体：", SS_LEFT as u32, 0, 30, 220, 80, 20);
    (*app).font_combo = add(
        "COMBOBOX",
        "",
        CBS_DROPDOWNLIST as u32 | WS_VSCROLL | WS_TABSTOP,
        IDC_FONT_FAMILY,
        112,
        216,
        336,
        240,
    );
    add(
        "STATIC",
        "候选字大小：",
        SS_LEFT as u32,
        0,
        30,
        260,
        100,
        20,
    );
    (*app).slider = add(
        "msctls_trackbar32",
        "",
        TBS_HORZ | TBS_AUTOTICKS | WS_TABSTOP,
        IDC_FONT_SLIDER,
        128,
        252,
        250,
        32,
    );
    (*app).font_value = add(
        "STATIC",
        "21 px",
        SS_LEFT as u32,
        IDC_FONT_VALUE,
        386,
        260,
        60,
        20,
    );
    (*app).preview = add(
        "STATIC",
        "",
        (SS_CENTER | SS_CENTERIMAGE) as u32 | WS_BORDER,
        IDC_PREVIEW,
        30,
        296,
        420,
        64,
    );
    add("STATIC", "候选角标颜色：", SS_LEFT as u32, 0, 30, 370, 108, 20);
    (*app).badge_color_button = add(
        "BUTTON",
        "选择颜色…",
        BS_PUSHBUTTON as u32 | WS_TABSTOP,
        IDC_BADGE_COLOR,
        144,
        364,
        100,
        26,
    );
    (*app).badge_swatch = add(
        "STATIC",
        "",
        (SS_CENTER | SS_CENTERIMAGE) as u32 | WS_BORDER,
        IDC_BADGE_SWATCH,
        254,
        366,
        72,
        22,
    );
    add(
        "STATIC",
        "经纬角标 1–8 × 1–8",
        SS_LEFT as u32,
        0,
        330,
        370,
        126,
        20,
    );
    (*app).virtual_keyboard_check = add(
        "BUTTON",
        "展示虚拟键盘（候选窗上方显示按键，按键按色表循环高亮）",
        BS_AUTOCHECKBOX as u32 | WS_TABSTOP,
        IDC_VIRTUAL_KEYBOARD,
        30,
        414,
        420,
        24,
    );

    add(
        "BUTTON",
        "符号宽度与桌面悬浮栏",
        BS_GROUPBOX as u32,
        0,
        16,
        446,
        448,
        76,
    );
    (*app).full_symbol_radio = add(
        "BUTTON",
        "全角符号（默认）",
        BS_AUTORADIOBUTTON as u32 | WS_GROUP | WS_TABSTOP,
        IDC_SYMBOL_FULL,
        30,
        470,
        190,
        22,
    );
    (*app).half_symbol_radio = add(
        "BUTTON",
        "半角符号",
        BS_AUTORADIOBUTTON as u32 | WS_TABSTOP,
        IDC_SYMBOL_HALF,
        230,
        470,
        190,
        22,
    );
    (*app).floating_bar_check = add(
        "BUTTON",
        "显示可拖动悬浮状态栏（中/英、简繁与语音状态）",
        BS_AUTOCHECKBOX as u32 | WS_TABSTOP,
        IDC_FLOATING_BAR,
        30,
        495,
        420,
        22,
    );

    add(
        "BUTTON",
        "本地离线语音输入",
        BS_GROUPBOX as u32,
        0,
        16,
        528,
        448,
        104,
    );
    (*app).voice_enabled_check = add(
        "BUTTON",
        "启用本地离线语音输入（按住说话，松开上屏）",
        BS_AUTOCHECKBOX as u32 | WS_TABSTOP,
        IDC_VOICE_ENABLED,
        30,
        552,
        420,
        22,
    );
    add("STATIC", "按住说话快捷键：", SS_LEFT as u32, 0, 30, 582, 120, 18);
    (*app).voice_hotkey_combo = add(
        "COMBOBOX",
        "",
        CBS_DROPDOWNLIST as u32 | WS_VSCROLL | WS_TABSTOP,
        IDC_VOICE_HOTKEY,
        150,
        578,
        180,
        160,
    );
    add(
        "BUTTON",
        "查看语音纠错学习词库",
        BS_PUSHBUTTON as u32 | WS_TABSTOP,
        IDC_VOICE_VIEW,
        30,
        604,
        170,
        24,
    );
    add(
        "BUTTON",
        "清空语音纠错学习词库",
        BS_PUSHBUTTON as u32 | WS_TABSTOP,
        IDC_VOICE_RESET,
        212,
        604,
        170,
        24,
    );

    add(
        "BUTTON",
        "选字动效",
        BS_GROUPBOX as u32,
        0,
        476,
        12,
        228,
        190,
    );
    (*app).anim_enabled_check = add(
        "BUTTON",
        "启用选字与上屏动效",
        BS_AUTOCHECKBOX as u32 | WS_TABSTOP,
        IDC_ANIM_ENABLED,
        490,
        36,
        204,
        22,
    );

    add("STATIC", "列填充颜色：", SS_LEFT as u32, 0, 490, 66, 84, 18);
    (*app).column_color_button = add(
        "BUTTON",
        "选择…",
        BS_PUSHBUTTON as u32 | WS_TABSTOP,
        IDC_COLUMN_COLOR,
        576,
        61,
        52,
        24,
    );
    (*app).column_swatch = add(
        "STATIC",
        "",
        (SS_CENTER | SS_CENTERIMAGE) as u32 | WS_BORDER,
        IDC_COLUMN_SWATCH,
        634,
        63,
        62,
        20,
    );

    add(
        "STATIC",
        "列填充时长(ms)：",
        SS_LEFT as u32,
        0,
        490,
        92,
        112,
        18,
    );
    (*app).column_duration_edit = add(
        "EDIT",
        "",
        (ES_AUTOHSCROLL | ES_NUMBER) as u32 | WS_TABSTOP,
        IDC_COLUMN_DURATION,
        606,
        88,
        58,
        22,
    );

    add("STATIC", "行填充颜色：", SS_LEFT as u32, 0, 490, 115, 84, 18);
    (*app).row_color_button = add(
        "BUTTON",
        "选择…",
        BS_PUSHBUTTON as u32 | WS_TABSTOP,
        IDC_ROW_COLOR,
        576,
        110,
        52,
        24,
    );
    (*app).row_swatch = add(
        "STATIC",
        "",
        (SS_CENTER | SS_CENTERIMAGE) as u32 | WS_BORDER,
        IDC_ROW_SWATCH,
        634,
        112,
        62,
        20,
    );

    add(
        "STATIC",
        "行填充时长(ms)：",
        SS_LEFT as u32,
        0,
        490,
        141,
        112,
        18,
    );
    (*app).row_duration_edit = add(
        "EDIT",
        "",
        (ES_AUTOHSCROLL | ES_NUMBER) as u32 | WS_TABSTOP,
        IDC_ROW_DURATION,
        606,
        137,
        58,
        22,
    );

    add("STATIC", "选中底色：", SS_LEFT as u32, 0, 490, 165, 84, 18);
    (*app).selection_color_button = add(
        "BUTTON",
        "选择…",
        BS_PUSHBUTTON as u32 | WS_TABSTOP,
        IDC_SELECTION_COLOR,
        576,
        160,
        52,
        24,
    );
    (*app).selection_swatch = add(
        "STATIC",
        "",
        (SS_CENTER | SS_CENTERIMAGE) as u32 | WS_BORDER,
        IDC_SELECTION_SWATCH,
        634,
        162,
        62,
        20,
    );

    add(
        "BUTTON",
        "上屏抛射动效",
        BS_GROUPBOX as u32,
        0,
        476,
        206,
        228,
        306,
    );
    add(
        "STATIC",
        "选字后上屏延迟(ms)：",
        SS_LEFT as u32,
        0,
        490,
        236,
        136,
        18,
    );
    (*app).commit_delay_edit = add(
        "EDIT",
        "",
        (ES_AUTOHSCROLL | ES_NUMBER) as u32 | WS_TABSTOP,
        IDC_COMMIT_DELAY,
        630,
        232,
        60,
        22,
    );
    add("STATIC", "放大时长(ms)：", SS_LEFT as u32, 0, 490, 264, 118, 18);
    (*app).scale_duration_edit = add(
        "EDIT",
        "",
        (ES_AUTOHSCROLL | ES_NUMBER) as u32 | WS_TABSTOP,
        IDC_SCALE_DURATION,
        610,
        260,
        80,
        22,
    );
    add("STATIC", "放大比例(%)：", SS_LEFT as u32, 0, 490, 292, 118, 18);
    (*app).scale_percent_edit = add(
        "EDIT",
        "",
        (ES_AUTOHSCROLL | ES_NUMBER) as u32 | WS_TABSTOP,
        IDC_SCALE_PERCENT,
        610,
        288,
        80,
        22,
    );
    add(
        "STATIC",
        "抛物最低高度(px)：",
        SS_LEFT as u32,
        0,
        490,
        320,
        136,
        18,
    );
    (*app).parabola_min_edit = add(
        "EDIT",
        "",
        (ES_AUTOHSCROLL | ES_NUMBER) as u32 | WS_TABSTOP,
        IDC_PARABOLA_MIN,
        630,
        316,
        60,
        22,
    );
    add(
        "STATIC",
        "抛物最高高度(px)：",
        SS_LEFT as u32,
        0,
        490,
        348,
        136,
        18,
    );
    (*app).parabola_max_edit = add(
        "EDIT",
        "",
        (ES_AUTOHSCROLL | ES_NUMBER) as u32 | WS_TABSTOP,
        IDC_PARABOLA_MAX,
        630,
        344,
        60,
        22,
    );
    add(
        "STATIC",
        "抛射基础时长(ms)：",
        SS_LEFT as u32,
        0,
        490,
        376,
        136,
        18,
    );
    (*app).flight_duration_edit = add(
        "EDIT",
        "",
        (ES_AUTOHSCROLL | ES_NUMBER) as u32 | WS_TABSTOP,
        IDC_FLIGHT_DURATION,
        630,
        372,
        60,
        22,
    );
    add(
        "STATIC",
        "打字速度影响(%)：",
        SS_LEFT as u32,
        0,
        490,
        404,
        136,
        18,
    );
    (*app).speed_influence_edit = add(
        "EDIT",
        "",
        (ES_AUTOHSCROLL | ES_NUMBER) as u32 | WS_TABSTOP,
        IDC_SPEED_INFLUENCE,
        630,
        400,
        60,
        22,
    );
    add(
        "STATIC",
        "说明：SHIFT 选字后先停留指定延迟再上屏；打字越快抛射越快，影响为 0 时速度固定；抛射高度在最低与最高之间随机。",
        SS_LEFT as u32,
        0,
        490,
        432,
        204,
        72,
    );

    (*app).status = add(
        "STATIC",
        "设置保存后立即生效。",
        SS_LEFT as u32,
        IDC_STATUS,
        16,
        644,
        488,
        22,
    );
    add(
        "BUTTON",
        "保存",
        BS_DEFPUSHBUTTON as u32 | WS_TABSTOP,
        IDOK,
        520,
        638,
        88,
        30,
    );
    add(
        "BUTTON",
        "关闭",
        BS_PUSHBUTTON as u32 | WS_TABSTOP,
        IDCANCEL,
        616,
        638,
        88,
        30,
    );
    let version_text = format!("版本 v{}", env!("CARGO_PKG_VERSION"));
    add(
        "STATIC",
        &version_text,
        SS_CENTER as u32,
        0,
        476,
        606,
        228,
        20,
    );

    if !(*app).slider.is_null() {
        SendMessageW(
            (*app).slider,
            TBM_SETRANGE,
            1,
            make_lparam(MIN_CANDIDATE_FONT_SIZE, MAX_CANDIDATE_FONT_SIZE),
        );
        SendMessageW((*app).slider, TBM_SETTICFREQ, 2, 0);
        SendMessageW((*app).slider, TBM_SETLINESIZE, 0, 1);
        SendMessageW((*app).slider, TBM_SETPAGESIZE, 0, 2);
        SendMessageW(
            (*app).slider,
            TBM_SETPOS,
            1,
            initial.candidate_font_size as isize,
        );
    }

    let mode = normalize_script_mode(&initial.script_mode);
    let selected = match mode.as_str() {
        "sc" => (*app).radio_sc,
        "tc_sc" => (*app).radio_tc_sc,
        "sc_tc" => (*app).radio_sc_tc,
        _ => (*app).radio_tc,
    };
    if !selected.is_null() {
        SendMessageW(selected, BM_SETCHECK, BST_CHECKED as usize, 0);
    }

    populate_font_families(&initial.candidate_font_family);
    if !(*app).virtual_keyboard_check.is_null() {
        SendMessageW(
            (*app).virtual_keyboard_check,
            BM_SETCHECK,
            if initial.show_virtual_keyboard {
                BST_CHECKED
            } else {
                BST_UNCHECKED
            } as usize,
            0,
        );
    }
    if !(*app).floating_bar_check.is_null() {
        SendMessageW(
            (*app).floating_bar_check,
            BM_SETCHECK,
            if initial.show_floating_bar {
                BST_CHECKED
            } else {
                BST_UNCHECKED
            } as usize,
            0,
        );
    }
    (*app).floating_bar_x = initial.floating_bar_x;
    (*app).floating_bar_y = initial.floating_bar_y;
    if !(*app).voice_enabled_check.is_null() {
        SendMessageW(
            (*app).voice_enabled_check,
            BM_SETCHECK,
            if initial.voice_enabled {
                BST_CHECKED
            } else {
                BST_UNCHECKED
            } as usize,
            0,
        );
    }
    if !(*app).voice_hotkey_combo.is_null() {
        let combo = (*app).voice_hotkey_combo;
        for (label, _) in VOICE_HOTKEYS {
            let text = to_wide_nul(label);
            SendMessageW(combo, CB_ADDSTRING, 0, text.as_ptr() as isize);
        }
        let selected_hotkey = conime_config::normalize_voice_hotkey_vk(initial.voice_hotkey_vk);
        let selected_index = VOICE_HOTKEYS
            .iter()
            .position(|(_, vk)| *vk == selected_hotkey)
            .unwrap_or(0);
        SendMessageW(combo, CB_SETCURSEL, selected_index, 0);
    }
    let symbol_selected = if initial.full_width_symbols {
        (*app).full_symbol_radio
    } else {
        (*app).half_symbol_radio
    };
    if !symbol_selected.is_null() {
        SendMessageW(symbol_selected, BM_SETCHECK, BST_CHECKED as usize, 0);
    }
    if !(*app).anim_enabled_check.is_null() {
        SendMessageW(
            (*app).anim_enabled_check,
            BM_SETCHECK,
            if initial.animation.enabled {
                BST_CHECKED
            } else {
                BST_UNCHECKED
            } as usize,
            0,
        );
    }
    set_edit_int(
        (*app).column_duration_edit,
        initial.animation.column_fill_duration_ms,
    );
    set_edit_int(
        (*app).row_duration_edit,
        initial.animation.row_fill_duration_ms,
    );
    set_edit_int((*app).commit_delay_edit, initial.animation.commit_delay_ms);
    set_edit_int(
        (*app).scale_duration_edit,
        initial.animation.scale_duration_ms,
    );
    set_edit_int((*app).scale_percent_edit, initial.animation.scale_percent);
    set_edit_int(
        (*app).parabola_min_edit,
        initial.animation.parabola_min_height,
    );
    set_edit_int(
        (*app).parabola_max_edit,
        initial.animation.parabola_max_height,
    );
    set_edit_int(
        (*app).flight_duration_edit,
        initial.animation.flight_base_duration_ms,
    );
    set_edit_int(
        (*app).speed_influence_edit,
        initial.animation.typing_speed_influence,
    );

    (*app).badge_color = normalize_candidate_badge_color(initial.candidate_badge_color);
    (*app).column_fill_color =
        normalize_candidate_badge_color(initial.animation.column_fill_color);
    (*app).row_fill_color = normalize_candidate_badge_color(initial.animation.row_fill_color);
    (*app).selection_color = normalize_candidate_badge_color(initial.animation.selection_color);
    update_badge_swatch();
    update_animation_swatches();
    update_preview();
}

unsafe fn cleanup_resources() {
    let app = APP;
    if !(*app).preview_font.is_null() {
        DeleteObject((*app).preview_font);
        (*app).preview_font = ptr::null_mut();
    }
    if !(*app).ui_font.is_null() {
        DeleteObject((*app).ui_font);
        (*app).ui_font = ptr::null_mut();
    }
    if !(*app).badge_brush.is_null() {
        DeleteObject((*app).badge_brush);
        (*app).badge_brush = ptr::null_mut();
    }
    if !(*app).column_brush.is_null() {
        DeleteObject((*app).column_brush);
        (*app).column_brush = ptr::null_mut();
    }
    if !(*app).row_brush.is_null() {
        DeleteObject((*app).row_brush);
        (*app).row_brush = ptr::null_mut();
    }
    if !(*app).selection_brush.is_null() {
        DeleteObject((*app).selection_brush);
        (*app).selection_brush = ptr::null_mut();
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let app = APP;
    match message {
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            cleanup_resources();
            PostQuitMessage(0);
            0
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as i32;
            let code = ((wparam >> 16) & 0xFFFF) as u32;
            if id >= IDC_SCRIPT_SC && id <= IDC_SCRIPT_SC_TC {
                if code == BN_CLICKED {
                    update_preview();
                }
                return 0;
            }
            if id == IDC_FONT_FAMILY {
                if code == CBN_SELCHANGE {
                    update_preview();
                }
                return 0;
            }
            if id == IDC_BADGE_COLOR && code == BN_CLICKED {
                choose_badge_color(hwnd);
                return 0;
            }
            if id == IDC_COLUMN_COLOR && code == BN_CLICKED {
                choose_column_color(hwnd);
                return 0;
            }
            if id == IDC_ROW_COLOR && code == BN_CLICKED {
                choose_row_color(hwnd);
                return 0;
            }
            if id == IDC_SELECTION_COLOR && code == BN_CLICKED {
                choose_selection_color(hwnd);
                return 0;
            }
            if id == IDC_VOICE_VIEW && code == BN_CLICKED {
                open_learner_window(hwnd);
                return 0;
            }
            if id == IDC_VOICE_RESET && code == BN_CLICKED {
                reset_voice_learner(hwnd);
                return 0;
            }
            if id == IDOK {
                save_current_settings();
                return 0;
            }
            if id == IDCANCEL {
                DestroyWindow(hwnd);
                return 0;
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        WM_HSCROLL => {
            if lparam == (*app).slider as isize {
                update_preview();
            }
            0
        }
        WM_CTLCOLORSTATIC => {
            let dc = wparam as *mut c_void as HDC;
            let control = lparam as *mut c_void as HWND;
            if !control.is_null() && GetDlgCtrlID(control) == IDC_PREVIEW {
                SetBkMode(dc, OPAQUE as i32);
                SetBkColor(dc, rgb(255, 255, 255));
                return GetStockObject(WHITE_BRUSH) as isize;
            }
            if !control.is_null() {
                let id = GetDlgCtrlID(control);
                let mut swatch_color = 0u32;
                let mut swatch_brush: HBRUSH = ptr::null_mut();
                let mut is_swatch = true;
                if id == IDC_BADGE_SWATCH {
                    swatch_color = (*app).badge_color;
                    swatch_brush = (*app).badge_brush;
                } else if id == IDC_COLUMN_SWATCH {
                    swatch_color = (*app).column_fill_color;
                    swatch_brush = (*app).column_brush;
                } else if id == IDC_ROW_SWATCH {
                    swatch_color = (*app).row_fill_color;
                    swatch_brush = (*app).row_brush;
                } else if id == IDC_SELECTION_SWATCH {
                    swatch_color = (*app).selection_color;
                    swatch_brush = (*app).selection_brush;
                } else {
                    is_swatch = false;
                }
                if is_swatch && !swatch_brush.is_null() {
                    let luminance = (red(swatch_color) * 299
                        + green(swatch_color) * 587
                        + blue(swatch_color) * 114)
                        / 1000;
                    SetBkMode(dc, OPAQUE as i32);
                    SetBkColor(dc, swatch_color);
                    SetTextColor(
                        dc,
                        if luminance > 150 {
                            rgb(0, 0, 0)
                        } else {
                            rgb(255, 255, 255)
                        },
                    );
                    return swatch_brush as isize;
                }
            }
            SetBkMode(dc, TRANSPARENT as i32);
            GetSysColorBrush(COLOR_BTNFACE) as isize
        }
        WM_KEYDOWN => {
            if wparam as u32 == VK_ESCAPE as u32 {
                DestroyWindow(hwnd);
                return 0;
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

fn main() {
    unsafe {
        let mutex_name = to_wide_nul("Local\\ConimeSettingsSingleton");
        let settings_mutex = CreateMutexW(ptr::null(), 1, mutex_name.as_ptr());
        if !settings_mutex.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
            let class_name = to_wide_nul(WINDOW_CLASS);
            let existing = FindWindowW(class_name.as_ptr(), ptr::null());
            if !existing.is_null() {
                if IsIconic(existing) != 0 {
                    ShowWindow(existing, SW_RESTORE);
                } else {
                    ShowWindow(existing, SW_SHOW);
                }
                SetForegroundWindow(existing);
            }
            CloseHandle(settings_mutex);
            return;
        }

        let _ = conime_config::ensure_settings_snapshot();
        let _ = ensure_tray_running();
        SetProcessDPIAware();
        let mut icc: INITCOMMONCONTROLSEX = zeroed();
        icc.dwSize = std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32;
        icc.dwICC = ICC_BAR_CLASSES | ICC_LISTVIEW_CLASSES;
        InitCommonControlsEx(&icc);

        APP = Box::into_raw(Box::new(new_app()));
        let app = APP;
        let instance = GetModuleHandleW(ptr::null());
        (*app).instance = instance;

        let screen = GetDC(ptr::null_mut());
        let mut dpi = if !screen.is_null() {
            GetDeviceCaps(screen, LOGPIXELSX as i32)
        } else {
            96
        };
        if !screen.is_null() {
            ReleaseDC(ptr::null_mut(), screen);
        }
        if dpi <= 0 {
            dpi = 96;
        }
        (*app).dpi = dpi;

        let mut metrics: NONCLIENTMETRICSW = zeroed();
        metrics.cbSize = std::mem::size_of::<NONCLIENTMETRICSW>() as u32;
        if SystemParametersInfoW(
            SPI_GETNONCLIENTMETRICS,
            metrics.cbSize,
            &mut metrics as *mut _ as *mut c_void,
            0,
        ) != 0
        {
            (*app).ui_font = CreateFontIndirectW(&metrics.lfMessageFont);
        }
        if (*app).ui_font.is_null() {
            let face = to_wide_nul("Microsoft YaHei UI");
            (*app).ui_font = CreateFontW(
                -scale(13, dpi),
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
                face.as_ptr(),
            );
        }

        let class_name = to_wide_nul(WINDOW_CLASS);
        let mut wc: WNDCLASSEXW = zeroed();
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(wnd_proc);
        wc.hInstance = instance;
        wc.hCursor = LoadCursorW(ptr::null_mut(), IDC_ARROW);
        wc.hIcon = LoadIconW(ptr::null_mut(), IDI_APPLICATION);
        wc.hbrBackground = (COLOR_BTNFACE + 1) as usize as *mut c_void;
        wc.lpszClassName = class_name.as_ptr();
        if RegisterClassExW(&wc) == 0 {
            if !settings_mutex.is_null() {
                CloseHandle(settings_mutex);
            }
            return;
        }
        let learner_class_name = to_wide_nul(LEARNER_WINDOW_CLASS);
        let mut learner_wc: WNDCLASSEXW = zeroed();
        learner_wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        learner_wc.lpfnWndProc = Some(learner_wnd_proc);
        learner_wc.hInstance = instance;
        learner_wc.hCursor = LoadCursorW(ptr::null_mut(), IDC_ARROW);
        learner_wc.hIcon = LoadIconW(ptr::null_mut(), IDI_APPLICATION);
        learner_wc.hbrBackground = (COLOR_BTNFACE + 1) as usize as *mut c_void;
        learner_wc.lpszClassName = learner_class_name.as_ptr();
        if RegisterClassExW(&learner_wc) == 0 {
            if !settings_mutex.is_null() {
                CloseHandle(settings_mutex);
            }
            return;
        }

        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: scale(720, dpi),
            bottom: scale(682, dpi),
        };
        AdjustWindowRectEx(&mut rect, style, 0, 0);
        let mut work: RECT = zeroed();
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            &mut work as *mut _ as *mut c_void,
            0,
        );
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let x = work.left + ((work.right - work.left) - width) / 2;
        let y = work.top + ((work.bottom - work.top) - height) / 2;

        let initial = load_settings();
        let title = to_wide_nul(WINDOW_TITLE);
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            style,
            x,
            y,
            width,
            height,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            ptr::null(),
        );
        if hwnd.is_null() {
            if !settings_mutex.is_null() {
                CloseHandle(settings_mutex);
            }
            return;
        }
        (*app).window = hwnd;
        create_controls(hwnd, &initial);

        ShowWindow(hwnd, SW_SHOWNORMAL);
        UpdateWindow(hwnd);

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if !settings_mutex.is_null() {
            CloseHandle(settings_mutex);
        }
    }
}
