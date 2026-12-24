#![cfg(windows)]

use std::ffi::c_void;
use std::ptr;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_SUCCESS, HANDLE, HWND,
};
use windows_sys::Win32::Storage::FileSystem::{GetFileAttributesW, INVALID_FILE_ATTRIBUTES, SYNCHRONIZE};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegGetValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_SET_VALUE, REG_DWORD, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};
use windows_sys::Win32::System::Threading::{
    CreateProcessW, OpenMutexW, PROCESS_INFORMATION, STARTUPINFOW, CREATE_NO_WINDOW,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, PostMessageW, RegisterWindowMessageW, SetForegroundWindow, ShowWindow,
    HWND_BROADCAST, SW_RESTORE, SW_SHOW, SW_SHOWNORMAL,
};

pub type ColorRef = u32;

const SETTINGS_KEY: &str = "Software\\Conime\\IME";
const SETTINGS_WINDOW_CLASS: &str = "ConimeSettingsWindowClass";
const SETTINGS_CHANGED_MESSAGE_NAME: &str = "ConimeSettingsChangedMessage";
const TRAY_MUTEX_NAME: &str = "Local\\ConimeTraySingleton";

pub const DEFAULT_CANDIDATE_FONT_SIZE: i32 = 21;
pub const MIN_CANDIDATE_FONT_SIZE: i32 = 14;
pub const MAX_CANDIDATE_FONT_SIZE: i32 = 30;
pub const LF_FACESIZE: usize = 32;
pub const DEFAULT_CANDIDATE_FONT_FAMILY: &str = "Microsoft JhengHei UI";
pub const DEFAULT_CANDIDATE_BADGE_COLOR: ColorRef = 0x0035_39E5; // RGB(229, 57, 53)

pub const DEFAULT_COLUMN_FILL_COLOR: ColorRef = 0x0035_39E5;
pub const DEFAULT_ROW_FILL_COLOR: ColorRef = 0x00D4_BC00; // RGB(0, 188, 212)
pub const DEFAULT_SELECTION_COLOR: ColorRef = 0x00FF_6B2F; // RGB(47, 107, 255)
pub const DEFAULT_COLUMN_FILL_DURATION_MS: i32 = 220;
pub const DEFAULT_ROW_FILL_DURATION_MS: i32 = 220;
pub const DEFAULT_COMMIT_DELAY_MS: i32 = 350;
pub const DEFAULT_SCALE_DURATION_MS: i32 = 100;
pub const DEFAULT_SCALE_PERCENT: i32 = 200;
pub const DEFAULT_PARABOLA_MIN_HEIGHT: i32 = 40;
pub const DEFAULT_PARABOLA_MAX_HEIGHT: i32 = 180;
pub const DEFAULT_FLIGHT_BASE_DURATION_MS: i32 = 420;
pub const DEFAULT_TYPING_SPEED_INFLUENCE: i32 = 100;

pub const MAX_FILL_DURATION_MS: i32 = 2000;
pub const MAX_COMMIT_DELAY_MS: i32 = 2000;
pub const MAX_SCALE_DURATION_MS: i32 = 1000;
pub const MIN_SCALE_PERCENT: i32 = 100;
pub const MAX_SCALE_PERCENT: i32 = 400;
pub const MAX_PARABOLA_HEIGHT: i32 = 800;
pub const MIN_FLIGHT_DURATION_MS: i32 = 100;
pub const MAX_FLIGHT_DURATION_MS: i32 = 2000;
pub const MAX_TYPING_SPEED_INFLUENCE: i32 = 100;

pub const VOICE_HOTKEY_RMENU: u32 = 0xA5;
pub const VOICE_HOTKEY_RCONTROL: u32 = 0xA3;
pub const VOICE_HOTKEY_F2: u32 = 0x71;
pub const VOICE_HOTKEY_F3: u32 = 0x72;
pub const DEFAULT_VOICE_HOTKEY_VK: u32 = VOICE_HOTKEY_RMENU;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnimationSettings {
    pub enabled: bool,
    pub column_fill_duration_ms: i32,
    pub row_fill_duration_ms: i32,
    pub column_fill_color: ColorRef,
    pub row_fill_color: ColorRef,
    pub selection_color: ColorRef,
    pub commit_delay_ms: i32,
    pub scale_duration_ms: i32,
    pub scale_percent: i32,
    pub parabola_min_height: i32,
    pub parabola_max_height: i32,
    pub flight_base_duration_ms: i32,
    pub typing_speed_influence: i32,
}

impl Default for AnimationSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            column_fill_duration_ms: DEFAULT_COLUMN_FILL_DURATION_MS,
            row_fill_duration_ms: DEFAULT_ROW_FILL_DURATION_MS,
            column_fill_color: DEFAULT_COLUMN_FILL_COLOR,
            row_fill_color: DEFAULT_ROW_FILL_COLOR,
            selection_color: DEFAULT_SELECTION_COLOR,
            commit_delay_ms: DEFAULT_COMMIT_DELAY_MS,
            scale_duration_ms: DEFAULT_SCALE_DURATION_MS,
            scale_percent: DEFAULT_SCALE_PERCENT,
            parabola_min_height: DEFAULT_PARABOLA_MIN_HEIGHT,
            parabola_max_height: DEFAULT_PARABOLA_MAX_HEIGHT,
            flight_base_duration_ms: DEFAULT_FLIGHT_BASE_DURATION_MS,
            typing_speed_influence: DEFAULT_TYPING_SPEED_INFLUENCE,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppSettings {
    pub script_mode: String,
    pub candidate_font_size: i32,
    pub candidate_font_family: String,
    pub candidate_badge_color: ColorRef,
    pub show_virtual_keyboard: bool,
    pub full_width_symbols: bool,
    pub voice_enabled: bool,
    pub voice_hotkey_vk: u32,
    pub animation: AnimationSettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            script_mode: "tc".to_string(),
            candidate_font_size: DEFAULT_CANDIDATE_FONT_SIZE,
            candidate_font_family: DEFAULT_CANDIDATE_FONT_FAMILY.to_string(),
            candidate_badge_color: DEFAULT_CANDIDATE_BADGE_COLOR,
            show_virtual_keyboard: false,
            full_width_symbols: true,
            voice_enabled: false,
            voice_hotkey_vk: DEFAULT_VOICE_HOTKEY_VK,
            animation: AnimationSettings::default(),
        }
    }
}

pub fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

pub fn to_wide_nul(text: &str) -> Vec<u16> {
    let mut out = to_wide(text);
    out.push(0);
    out
}

pub fn from_wide(text: &[u16]) -> String {
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}

pub fn eq_wide_ignore_case(left: &[u16], right: &[u16]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.iter()
        .zip(right.iter())
        .all(|(&a, &b)| char::from_u32(a as u32)
            .map(|c| c.to_ascii_lowercase())
            .unwrap_or_else(|| char::from_u32(a as u32).unwrap_or('\0'))
            == char::from_u32(b as u32)
                .map(|c| c.to_ascii_lowercase())
                .unwrap_or_else(|| char::from_u32(b as u32).unwrap_or('\0')))
}

pub fn eq_str_ignore_case(left: &str, right: &str) -> bool {
    left.eq_ignore_ascii_case(right)
}

pub fn clamp_candidate_font_size(size: i32) -> i32 {
    size.clamp(MIN_CANDIDATE_FONT_SIZE, MAX_CANDIDATE_FONT_SIZE)
}
pub fn clamp_fill_duration_ms(value: i32) -> i32 {
    value.clamp(0, MAX_FILL_DURATION_MS)
}
pub fn clamp_commit_delay_ms(value: i32) -> i32 {
    value.clamp(0, MAX_COMMIT_DELAY_MS)
}
pub fn clamp_scale_duration_ms(value: i32) -> i32 {
    value.clamp(0, MAX_SCALE_DURATION_MS)
}
pub fn clamp_scale_percent(value: i32) -> i32 {
    value.clamp(MIN_SCALE_PERCENT, MAX_SCALE_PERCENT)
}
pub fn clamp_parabola_height(value: i32) -> i32 {
    value.clamp(0, MAX_PARABOLA_HEIGHT)
}
pub fn clamp_flight_duration_ms(value: i32) -> i32 {
    value.clamp(MIN_FLIGHT_DURATION_MS, MAX_FLIGHT_DURATION_MS)
}
pub fn clamp_typing_speed_influence(value: i32) -> i32 {
    value.clamp(0, MAX_TYPING_SPEED_INFLUENCE)
}

pub fn normalize_animation_settings(settings: &mut AnimationSettings) {
    settings.column_fill_duration_ms = clamp_fill_duration_ms(settings.column_fill_duration_ms);
    settings.row_fill_duration_ms = clamp_fill_duration_ms(settings.row_fill_duration_ms);
    settings.column_fill_color = normalize_candidate_badge_color(settings.column_fill_color);
    settings.row_fill_color = normalize_candidate_badge_color(settings.row_fill_color);
    settings.selection_color = normalize_candidate_badge_color(settings.selection_color);
    settings.commit_delay_ms = clamp_commit_delay_ms(settings.commit_delay_ms);
    settings.scale_duration_ms = clamp_scale_duration_ms(settings.scale_duration_ms);
    settings.scale_percent = clamp_scale_percent(settings.scale_percent);
    settings.parabola_min_height = clamp_parabola_height(settings.parabola_min_height);
    settings.parabola_max_height = clamp_parabola_height(settings.parabola_max_height);
    if settings.parabola_min_height > settings.parabola_max_height {
        std::mem::swap(
            &mut settings.parabola_min_height,
            &mut settings.parabola_max_height,
        );
    }
    settings.flight_base_duration_ms = clamp_flight_duration_ms(settings.flight_base_duration_ms);
    settings.typing_speed_influence =
        clamp_typing_speed_influence(settings.typing_speed_influence);
}

pub fn normalize_script_mode(value: &str) -> String {
    if value.eq_ignore_ascii_case("sc") {
        "sc".to_string()
    } else if value.eq_ignore_ascii_case("tc") {
        "tc".to_string()
    } else if value.eq_ignore_ascii_case("tc_sc") {
        "tc_sc".to_string()
    } else if value.eq_ignore_ascii_case("sc_tc") {
        "sc_tc".to_string()
    } else {
        "tc".to_string()
    }
}

pub fn normalize_candidate_badge_color(value: ColorRef) -> ColorRef {
    value & 0x00FF_FFFF
}

pub fn normalize_voice_hotkey_vk(value: u32) -> u32 {
    match value {
        VOICE_HOTKEY_RMENU | VOICE_HOTKEY_RCONTROL | VOICE_HOTKEY_F2 | VOICE_HOTKEY_F3 => value,
        _ => DEFAULT_VOICE_HOTKEY_VK,
    }
}

pub fn normalize_candidate_font_family(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return DEFAULT_CANDIDATE_FONT_FAMILY.to_string();
    }
    let mut units: Vec<u16> = trimmed.encode_utf16().collect();
    if units.len() >= LF_FACESIZE {
        units.truncate(LF_FACESIZE - 1);
    }
    String::from_utf16_lossy(&units)
}

fn read_string(name: &str) -> Option<String> {
    let key = to_wide_nul(SETTINGS_KEY);
    let value = to_wide_nul(name);
    let mut value_type: u32 = 0;
    let mut bytes: u32 = 0;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            &mut value_type,
            ptr::null_mut(),
            &mut bytes,
        )
    };
    if status != ERROR_SUCCESS || bytes == 0 {
        return None;
    }
    let mut buffer = vec![0u16; (bytes as usize + 1) / 2];
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            &mut value_type,
            buffer.as_mut_ptr() as *mut c_void,
            &mut bytes,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    Some(from_wide(&buffer))
}

fn read_dword(name: &str) -> Option<u32> {
    let key = to_wide_nul(SETTINGS_KEY);
    let value = to_wide_nul(name);
    let mut result: u32 = 0;
    let mut bytes: u32 = std::mem::size_of::<u32>() as u32;
    let mut value_type: u32 = 0;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            &mut value_type,
            &mut result as *mut u32 as *mut c_void,
            &mut bytes,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    Some(result)
}

struct WriteFlags {
    script: bool,
    font_size: bool,
    font_family: bool,
    badge_color: bool,
    virtual_keyboard: bool,
    animation: bool,
    full_width_symbols: bool,
    voice: bool,
}

fn write_values(settings: &AppSettings, flags: WriteFlags) -> bool {
    let subkey = to_wide_nul(SETTINGS_KEY);
    let mut key: HKEY = ptr::null_mut();
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            ptr::null(),
            0,
            KEY_SET_VALUE,
            ptr::null(),
            &mut key,
            ptr::null_mut(),
        )
    };
    if status != ERROR_SUCCESS {
        return false;
    }
    fn write_dword(key: HKEY, name: &str, value: u32) -> bool {
        let name_w = to_wide_nul(name);
        let result = unsafe {
            RegSetValueExW(
                key,
                name_w.as_ptr(),
                0,
                REG_DWORD,
                &value as *const u32 as *const u8,
                std::mem::size_of::<u32>() as u32,
            )
        };
        result == ERROR_SUCCESS
    }
    fn write_string(key: HKEY, name: &str, value: &str) -> bool {
        let name_w = to_wide_nul(name);
        let value_w = to_wide_nul(value);
        let result = unsafe {
            RegSetValueExW(
                key,
                name_w.as_ptr(),
                0,
                REG_SZ,
                value_w.as_ptr() as *const u8,
                (value_w.len() * 2) as u32,
            )
        };
        result == ERROR_SUCCESS
    }
    let mut ok = true;
    if flags.script {
        ok &= write_string(key, "ScriptMode", &normalize_script_mode(&settings.script_mode));
    }
    if flags.font_size {
        ok &= write_dword(
            key,
            "CandidateFontSize",
            clamp_candidate_font_size(settings.candidate_font_size) as u32,
        );
    }
    if flags.font_family {
        ok &= write_string(
            key,
            "CandidateFontFamily",
            &normalize_candidate_font_family(&settings.candidate_font_family),
        );
    }
    if flags.badge_color {
        ok &= write_dword(
            key,
            "CandidateBadgeColor",
            normalize_candidate_badge_color(settings.candidate_badge_color),
        );
    }
    if flags.virtual_keyboard {
        ok &= write_dword(
            key,
            "ShowVirtualKeyboard",
            if settings.show_virtual_keyboard { 1 } else { 0 },
        );
    }
    if flags.full_width_symbols {
        ok &= write_dword(
            key,
            "FullWidthSymbols",
            if settings.full_width_symbols { 1 } else { 0 },
        );
    }
    if flags.voice {
        ok &= write_dword(key, "VoiceEnabled", if settings.voice_enabled { 1 } else { 0 });
        ok &= write_dword(
            key,
            "VoiceHotkeyVk",
            normalize_voice_hotkey_vk(settings.voice_hotkey_vk),
        );
    }
    if flags.animation {
        let mut animation = settings.animation.clone();
        normalize_animation_settings(&mut animation);
        ok &= write_dword(key, "AnimationsEnabled", if animation.enabled { 1 } else { 0 });
        ok &= write_dword(key, "ColumnFillDurationMs", animation.column_fill_duration_ms as u32);
        ok &= write_dword(key, "RowFillDurationMs", animation.row_fill_duration_ms as u32);
        ok &= write_dword(key, "ColumnFillColor", animation.column_fill_color);
        ok &= write_dword(key, "RowFillColor", animation.row_fill_color);
        ok &= write_dword(key, "SelectionColor", animation.selection_color);
        ok &= write_dword(key, "CommitDelayMs", animation.commit_delay_ms as u32);
        ok &= write_dword(key, "ScaleDurationMs", animation.scale_duration_ms as u32);
        ok &= write_dword(key, "ScalePercent", animation.scale_percent as u32);
        ok &= write_dword(key, "ParabolaMinHeight", animation.parabola_min_height as u32);
        ok &= write_dword(key, "ParabolaMaxHeight", animation.parabola_max_height as u32);
        ok &= write_dword(key, "FlightBaseDurationMs", animation.flight_base_duration_ms as u32);
        ok &= write_dword(key, "TypingSpeedInfluence", animation.typing_speed_influence as u32);
    }
    unsafe {
        RegCloseKey(key);
    }
    ok
}

pub fn load_settings() -> AppSettings {
    let mut settings = AppSettings::default();
    if let Some(script) = read_string("ScriptMode") {
        settings.script_mode = normalize_script_mode(&script);
    }
    if let Some(font) = read_dword("CandidateFontSize") {
        if font > MAX_CANDIDATE_FONT_SIZE as u32 {
            settings.candidate_font_size = MAX_CANDIDATE_FONT_SIZE;
        } else {
            settings.candidate_font_size = clamp_candidate_font_size(font as i32);
        }
    }
    if let Some(family) = read_string("CandidateFontFamily") {
        settings.candidate_font_family = normalize_candidate_font_family(&family);
    }
    if let Some(color) = read_dword("CandidateBadgeColor") {
        settings.candidate_badge_color = normalize_candidate_badge_color(color);
    }
    if let Some(show) = read_dword("ShowVirtualKeyboard") {
        settings.show_virtual_keyboard = show != 0;
    }
    if let Some(full) = read_dword("FullWidthSymbols") {
        settings.full_width_symbols = full != 0;
    }
    if let Some(enabled) = read_dword("VoiceEnabled") {
        settings.voice_enabled = enabled != 0;
    }
    if let Some(hotkey) = read_dword("VoiceHotkeyVk") {
        settings.voice_hotkey_vk = normalize_voice_hotkey_vk(hotkey);
    }
    settings.animation = load_animation_settings();
    settings
}

pub fn load_candidate_font_size() -> i32 {
    match read_dword("CandidateFontSize") {
        None => DEFAULT_CANDIDATE_FONT_SIZE,
        Some(font) if font > MAX_CANDIDATE_FONT_SIZE as u32 => MAX_CANDIDATE_FONT_SIZE,
        Some(font) => clamp_candidate_font_size(font as i32),
    }
}

pub fn load_candidate_font_family() -> String {
    match read_string("CandidateFontFamily") {
        None => DEFAULT_CANDIDATE_FONT_FAMILY.to_string(),
        Some(family) => normalize_candidate_font_family(&family),
    }
}

pub fn load_candidate_badge_color() -> ColorRef {
    match read_dword("CandidateBadgeColor") {
        None => DEFAULT_CANDIDATE_BADGE_COLOR,
        Some(value) => normalize_candidate_badge_color(value),
    }
}

pub fn load_show_virtual_keyboard() -> bool {
    read_dword("ShowVirtualKeyboard").unwrap_or(0) != 0
}

pub fn load_full_width_symbols() -> bool {
    read_dword("FullWidthSymbols").unwrap_or(1) != 0
}

pub fn load_voice_enabled() -> bool {
    read_dword("VoiceEnabled").unwrap_or(0) != 0
}

pub fn load_voice_hotkey_vk() -> u32 {
    read_dword("VoiceHotkeyVk")
        .map(normalize_voice_hotkey_vk)
        .unwrap_or(DEFAULT_VOICE_HOTKEY_VK)
}

pub fn load_animation_settings() -> AnimationSettings {
    let mut settings = AnimationSettings::default();
    if let Some(value) = read_dword("AnimationsEnabled") {
        settings.enabled = value != 0;
    }
    if let Some(value) = read_dword("ColumnFillDurationMs") {
        settings.column_fill_duration_ms = clamp_fill_duration_ms(value as i32);
    }
    if let Some(value) = read_dword("RowFillDurationMs") {
        settings.row_fill_duration_ms = clamp_fill_duration_ms(value as i32);
    }
    if let Some(value) = read_dword("ColumnFillColor") {
        settings.column_fill_color = normalize_candidate_badge_color(value);
    }
    if let Some(value) = read_dword("RowFillColor") {
        settings.row_fill_color = normalize_candidate_badge_color(value);
    }
    if let Some(value) = read_dword("SelectionColor") {
        settings.selection_color = normalize_candidate_badge_color(value);
    }
    if let Some(value) = read_dword("CommitDelayMs") {
        settings.commit_delay_ms = clamp_commit_delay_ms(value as i32);
    }
    if let Some(value) = read_dword("ScaleDurationMs") {
        settings.scale_duration_ms = clamp_scale_duration_ms(value as i32);
    }
    if let Some(value) = read_dword("ScalePercent") {
        settings.scale_percent = clamp_scale_percent(value as i32);
    }
    if let Some(value) = read_dword("ParabolaMinHeight") {
        settings.parabola_min_height = clamp_parabola_height(value as i32);
    }
    if let Some(value) = read_dword("ParabolaMaxHeight") {
        settings.parabola_max_height = clamp_parabola_height(value as i32);
    }
    if let Some(value) = read_dword("FlightBaseDurationMs") {
        settings.flight_base_duration_ms = clamp_flight_duration_ms(value as i32);
    }
    if let Some(value) = read_dword("TypingSpeedInfluence") {
        settings.typing_speed_influence = clamp_typing_speed_influence(value as i32);
    }
    normalize_animation_settings(&mut settings);
    settings
}

fn empty_flags() -> WriteFlags {
    WriteFlags {
        script: false,
        font_size: false,
        font_family: false,
        badge_color: false,
        virtual_keyboard: false,
        animation: false,
        full_width_symbols: false,
        voice: false,
    }
}

pub fn save_script_mode(value: &str) -> bool {
    let mut settings = AppSettings::default();
    settings.script_mode = value.to_string();
    let mut flags = empty_flags();
    flags.script = true;
    write_values(&settings, flags)
}

pub fn save_candidate_font_size(size: i32) -> bool {
    let mut settings = AppSettings::default();
    settings.candidate_font_size = size;
    let mut flags = empty_flags();
    flags.font_size = true;
    write_values(&settings, flags)
}

pub fn save_candidate_font_family(family: &str) -> bool {
    let mut settings = AppSettings::default();
    settings.candidate_font_family = family.to_string();
    let mut flags = empty_flags();
    flags.font_family = true;
    write_values(&settings, flags)
}

pub fn save_candidate_badge_color(color: ColorRef) -> bool {
    let mut settings = AppSettings::default();
    settings.candidate_badge_color = color;
    let mut flags = empty_flags();
    flags.badge_color = true;
    write_values(&settings, flags)
}

pub fn save_show_virtual_keyboard(show: bool) -> bool {
    let mut settings = AppSettings::default();
    settings.show_virtual_keyboard = show;
    let mut flags = empty_flags();
    flags.virtual_keyboard = true;
    write_values(&settings, flags)
}

pub fn save_voice_settings(enabled: bool, hotkey_vk: u32) -> bool {
    let mut settings = AppSettings::default();
    settings.voice_enabled = enabled;
    settings.voice_hotkey_vk = normalize_voice_hotkey_vk(hotkey_vk);
    let mut flags = empty_flags();
    flags.voice = true;
    write_values(&settings, flags)
}

pub fn save_settings(settings: &AppSettings) -> bool {
    let flags = WriteFlags {
        script: true,
        font_size: true,
        font_family: true,
        badge_color: true,
        virtual_keyboard: true,
        animation: true,
        full_width_symbols: true,
        voice: true,
    };
    write_values(settings, flags)
}

pub fn settings_changed_message() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    *MESSAGE.get_or_init(|| {
        let name = to_wide_nul(SETTINGS_CHANGED_MESSAGE_NAME);
        unsafe { RegisterWindowMessageW(name.as_ptr()) }
    })
}

pub fn notify_settings_changed() {
    let message = settings_changed_message();
    if message != 0 {
        unsafe {
            PostMessageW(HWND_BROADCAST, message, 0, 0);
        }
    }
}

fn module_directory(address: *const c_void) -> Option<Vec<u16>> {
    let mut module = ptr::null_mut();
    unsafe {
        if GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            address as *const u16,
            &mut module,
        ) == 0
        {
            return None;
        }
    }
    let mut buffer = vec![0u16; 1024];
    let length = unsafe {
        GetModuleFileNameW(
            module,
            buffer.as_mut_ptr(),
            buffer.len() as u32,
        )
    };
    if length == 0 || length as usize >= buffer.len() {
        return None;
    }
    buffer.truncate(length as usize);
    let slash = buffer.iter().rposition(|&c| c == b'\\' as u16 || c == b'/' as u16);
    match slash {
        Some(index) => {
            buffer.truncate(index);
            Some(buffer)
        }
        None => Some(buffer),
    }
}

fn path_exists_file(path: &[u16]) -> bool {
    let mut nul = path.to_vec();
    nul.push(0);
    let attrs = unsafe { GetFileAttributesW(nul.as_ptr()) };
    attrs != INVALID_FILE_ATTRIBUTES && (attrs & 0x10) == 0
}

fn join_path(directory: &[u16], name: &str) -> Vec<u16> {
    let mut path = directory.to_vec();
    path.push(b'\\' as u16);
    path.extend(name.encode_utf16());
    path
}

pub fn open_settings_app() -> bool {
    let class_w = to_wide_nul(SETTINGS_WINDOW_CLASS);
    let existing = unsafe { FindWindowW(class_w.as_ptr(), ptr::null()) };
    if !existing.is_null() {
        unsafe {
            if IsIconic(existing) != 0 {
                ShowWindow(existing, SW_RESTORE);
            } else {
                ShowWindow(existing, SW_SHOW);
            }
            SetForegroundWindow(existing);
        }
        return true;
    }
    let Some(directory) = module_directory(open_settings_app as *const () as *const c_void) else {
        return false;
    };
    let exe = join_path(&directory, "conime_settings.exe");
    if !path_exists_file(&exe) {
        return false;
    }
    let mut exe_nul = exe.clone();
    exe_nul.push(0);
    let mut dir_nul = directory.clone();
    dir_nul.push(0);
    let result = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            to_wide_nul("open").as_ptr(),
            exe_nul.as_ptr(),
            ptr::null(),
            dir_nul.as_ptr(),
            SW_SHOWNORMAL,
        )
    };
    (result as isize) > 32
}

pub fn ensure_tray_running() -> bool {
    let mutex_name = to_wide_nul(TRAY_MUTEX_NAME);
    let mutex = unsafe { OpenMutexW(SYNCHRONIZE, 0, mutex_name.as_ptr()) };
    if !mutex.is_null() {
        unsafe {
            CloseHandle(mutex);
        }
        return true;
    }
    let Some(directory) = module_directory(ensure_tray_running as *const () as *const c_void) else {
        return false;
    };
    let exe = join_path(&directory, "conime_tray.exe");
    if !path_exists_file(&exe) {
        return false;
    }
    let mut exe_nul = exe.clone();
    exe_nul.push(0);
    let mut command: Vec<u16> = Vec::new();
    command.push(b'"' as u16);
    command.extend_from_slice(&exe);
    command.push(b'"' as u16);
    command.push(0);
    let mut dir_nul = directory.clone();
    dir_nul.push(0);
    let mut startup: STARTUPINFOW = unsafe { std::mem::zeroed() };
    startup.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    let mut process: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    let created = unsafe {
        CreateProcessW(
            exe_nul.as_ptr(),
            command.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            0,
            CREATE_NO_WINDOW,
            ptr::null(),
            dir_nul.as_ptr(),
            &startup,
            &mut process,
        )
    };
    if created == 0 {
        return false;
    }
    unsafe {
        CloseHandle(process.hThread);
        CloseHandle(process.hProcess);
    }
    true
}

#[allow(dead_code)]
fn _unused(_: HANDLE, _: HWND) {}
