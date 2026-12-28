#![cfg(windows)]

#[cfg(verus_keep_ghost)]
pub mod verified;

use std::collections::HashMap;
use std::ffi::c_void;
use std::fs::{self, File};
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_SUCCESS, HANDLE, HWND, LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    BuildTrusteeWithSidW, ConvertStringSidToSidW, EXPLICIT_ACCESS_W, GRANT_ACCESS,
    GetNamedSecurityInfoW, SE_FILE_OBJECT, SetEntriesInAclW, SetNamedSecurityInfoW,
};
use windows_sys::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SUB_CONTAINERS_AND_OBJECTS_INHERIT,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileAttributesW, MoveFileExW, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ,
    INVALID_FILE_ATTRIBUTES, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, SYNCHRONIZE,
};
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
const SETTINGS_SHARED_DIR: &str = "config";
const SETTINGS_SHARED_FILE: &str = "settings.ini";
const APPCONTAINER_ALL_APPLICATION_PACKAGES_SID: &str = "S-1-15-2-1";
const APPCONTAINER_ALL_RESTRICTED_APPLICATION_PACKAGES_SID: &str = "S-1-15-2-2";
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

/// Sentinel stored in settings until the user drags the floating status bar
/// to a concrete screen position.
pub const FLOATING_BAR_POSITION_UNSET: i32 = i32::MIN;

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
    pub show_floating_bar: bool,
    pub floating_bar_x: i32,
    pub floating_bar_y: i32,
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
            show_floating_bar: false,
            floating_bar_x: FLOATING_BAR_POSITION_UNSET,
            floating_bar_y: FLOATING_BAR_POSITION_UNSET,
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

fn read_string_registry(name: &str) -> Option<String> {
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

fn read_dword_registry(name: &str) -> Option<u32> {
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

/// Shared learned voice-correction word list path:
/// `%APPDATA%\Conime\config\user_hotwords.bin`.
pub fn voice_hotwords_file() -> Option<PathBuf> {
    let app_data = std::env::var_os("APPDATA")?;
    if app_data.is_empty() {
        return None;
    }
    Some(
        PathBuf::from(app_data)
            .join("Conime")
            .join(SETTINGS_SHARED_DIR)
            .join("user_hotwords.bin"),
    )
}

/// Delete the persisted learned word list (and any leftover atomic temp file).
/// Missing files count as success; permission errors are reported as failure.
pub fn clear_voice_hotwords_file() -> bool {
    let Some(path) = voice_hotwords_file() else {
        return false;
    };
    let mut ok = true;
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => ok = false,
    }
    let temp = path.with_file_name("user_hotwords.bin.tmp");
    match fs::remove_file(&temp) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => ok = false,
    }
    ok
}

fn settings_shared_directory() -> Option<PathBuf> {
    let app_data = std::env::var_os("APPDATA")?;
    if app_data.is_empty() {
        return None;
    }
    Some(
        PathBuf::from(app_data)
            .join("Conime")
            .join(SETTINGS_SHARED_DIR),
    )
}

fn settings_shared_file() -> Option<PathBuf> {
    settings_shared_directory().map(|dir| dir.join(SETTINGS_SHARED_FILE))
}

fn path_wide_nul(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

type SettingsSnapshot = HashMap<String, String>;

fn read_settings_snapshot() -> Option<SettingsSnapshot> {
    let path = settings_shared_file()?;
    let text = fs::read_to_string(path).ok()?;
    let mut values = HashMap::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            if !key.is_empty() {
                values.insert(key.to_string(), value.trim().to_string());
            }
        }
    }
    if values.is_empty() {
        None
    } else {
        Some(values)
    }
}

fn snapshot_string(snapshot: Option<&SettingsSnapshot>, name: &str) -> Option<String> {
    match snapshot {
        Some(values) => values.get(name).cloned(),
        None => read_string_registry(name),
    }
}

fn snapshot_dword(snapshot: Option<&SettingsSnapshot>, name: &str) -> Option<u32> {
    match snapshot {
        Some(values) => values
            .get(name)
            .and_then(|value| value.trim().parse::<u32>().ok()),
        None => read_dword_registry(name),
    }
}

fn setting_string(name: &str) -> Option<String> {
    let snapshot = read_settings_snapshot();
    snapshot_string(snapshot.as_ref(), name)
}

fn setting_dword(name: &str) -> Option<u32> {
    let snapshot = read_settings_snapshot();
    snapshot_dword(snapshot.as_ref(), name)
}

fn sanitize_snapshot_value(value: &str) -> String {
    value
        .chars()
        .map(|c| if c == '\r' || c == '\n' { ' ' } else { c })
        .collect()
}

fn serialize_settings_snapshot(settings: &AppSettings) -> String {
    fn push_line(out: &mut String, key: &str, value: &str) {
        out.push_str(key);
        out.push('=');
        out.push_str(&sanitize_snapshot_value(value));
        out.push('\n');
    }
    let mut animation = settings.animation.clone();
    normalize_animation_settings(&mut animation);
    let mut out = String::from("# Conime IME settings snapshot (generated automatically)\n");
    push_line(
        &mut out,
        "ScriptMode",
        &normalize_script_mode(&settings.script_mode),
    );
    push_line(
        &mut out,
        "CandidateFontSize",
        &clamp_candidate_font_size(settings.candidate_font_size).to_string(),
    );
    push_line(
        &mut out,
        "CandidateFontFamily",
        &normalize_candidate_font_family(&settings.candidate_font_family),
    );
    push_line(
        &mut out,
        "CandidateBadgeColor",
        &normalize_candidate_badge_color(settings.candidate_badge_color).to_string(),
    );
    push_line(
        &mut out,
        "ShowVirtualKeyboard",
        if settings.show_virtual_keyboard { "1" } else { "0" },
    );
    push_line(
        &mut out,
        "ShowFloatingBar",
        if settings.show_floating_bar { "1" } else { "0" },
    );
    push_line(
        &mut out,
        "FloatingBarX",
        &(settings.floating_bar_x as u32).to_string(),
    );
    push_line(
        &mut out,
        "FloatingBarY",
        &(settings.floating_bar_y as u32).to_string(),
    );
    push_line(
        &mut out,
        "FullWidthSymbols",
        if settings.full_width_symbols { "1" } else { "0" },
    );
    push_line(
        &mut out,
        "VoiceEnabled",
        if settings.voice_enabled { "1" } else { "0" },
    );
    push_line(
        &mut out,
        "VoiceHotkeyVk",
        &normalize_voice_hotkey_vk(settings.voice_hotkey_vk).to_string(),
    );
    push_line(
        &mut out,
        "AnimationsEnabled",
        if animation.enabled { "1" } else { "0" },
    );
    push_line(
        &mut out,
        "ColumnFillDurationMs",
        &animation.column_fill_duration_ms.to_string(),
    );
    push_line(
        &mut out,
        "RowFillDurationMs",
        &animation.row_fill_duration_ms.to_string(),
    );
    push_line(
        &mut out,
        "ColumnFillColor",
        &animation.column_fill_color.to_string(),
    );
    push_line(
        &mut out,
        "RowFillColor",
        &animation.row_fill_color.to_string(),
    );
    push_line(
        &mut out,
        "SelectionColor",
        &animation.selection_color.to_string(),
    );
    push_line(
        &mut out,
        "CommitDelayMs",
        &animation.commit_delay_ms.to_string(),
    );
    push_line(
        &mut out,
        "ScaleDurationMs",
        &animation.scale_duration_ms.to_string(),
    );
    push_line(
        &mut out,
        "ScalePercent",
        &animation.scale_percent.to_string(),
    );
    push_line(
        &mut out,
        "ParabolaMinHeight",
        &animation.parabola_min_height.to_string(),
    );
    push_line(
        &mut out,
        "ParabolaMaxHeight",
        &animation.parabola_max_height.to_string(),
    );
    push_line(
        &mut out,
        "FlightBaseDurationMs",
        &animation.flight_base_duration_ms.to_string(),
    );
    push_line(
        &mut out,
        "TypingSpeedInfluence",
        &animation.typing_speed_influence.to_string(),
    );
    out
}

fn grant_app_packages_read_access(path: &Path, inherit_to_children: bool) -> bool {
    let path_w = path_wide_nul(path);
    let mut old_dacl: *mut ACL = ptr::null_mut();
    let mut security_descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
    let status = unsafe {
        GetNamedSecurityInfoW(
            path_w.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut old_dacl,
            ptr::null_mut(),
            &mut security_descriptor,
        )
    };
    if status != ERROR_SUCCESS {
        return false;
    }

    let sid_names = [
        to_wide_nul(APPCONTAINER_ALL_APPLICATION_PACKAGES_SID),
        to_wide_nul(APPCONTAINER_ALL_RESTRICTED_APPLICATION_PACKAGES_SID),
    ];
    let mut sids: [PSID; 2] = [ptr::null_mut(); 2];
    let mut sid_count = 0usize;
    for name in sid_names.iter() {
        let mut sid: PSID = ptr::null_mut();
        if unsafe { ConvertStringSidToSidW(name.as_ptr(), &mut sid) } != 0 && !sid.is_null() {
            sids[sid_count] = sid;
            sid_count += 1;
        }
    }

    let mut ok = false;
    if sid_count > 0 {
        let mut entries: [EXPLICIT_ACCESS_W; 2] = unsafe { std::mem::zeroed() };
        let inherit_flags = if inherit_to_children {
            SUB_CONTAINERS_AND_OBJECTS_INHERIT
        } else {
            0
        };
        for (index, sid) in sids.iter().take(sid_count).enumerate() {
            entries[index].grfAccessPermissions =
                (FILE_GENERIC_READ | FILE_GENERIC_EXECUTE) as u32;
            entries[index].grfAccessMode = GRANT_ACCESS;
            entries[index].grfInheritance = inherit_flags;
            unsafe {
                BuildTrusteeWithSidW(&mut entries[index].Trustee, *sid);
            }
        }
        let mut new_dacl: *mut ACL = ptr::null_mut();
        let merge_status = unsafe {
            SetEntriesInAclW(
                sid_count as u32,
                entries.as_ptr(),
                old_dacl,
                &mut new_dacl,
            )
        };
        if merge_status == ERROR_SUCCESS && !new_dacl.is_null() {
            let set_status = unsafe {
                SetNamedSecurityInfoW(
                    path_w.as_ptr(),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    new_dacl,
                    ptr::null_mut(),
                )
            };
            ok = set_status == ERROR_SUCCESS;
            unsafe {
                LocalFree(new_dacl as *mut c_void);
            }
        }
    }

    unsafe {
        for sid in sids.iter().take(sid_count) {
            LocalFree(*sid as *mut c_void);
        }
        if !security_descriptor.is_null() {
            LocalFree(security_descriptor as *mut c_void);
        }
    }
    ok
}

fn ensure_settings_shared_directory() -> Option<PathBuf> {
    let dir = settings_shared_directory()?;
    if fs::create_dir_all(&dir).is_err() {
        return None;
    }
    let _ = grant_app_packages_read_access(&dir, true);
    Some(dir)
}

fn write_settings_snapshot(settings: &AppSettings) -> bool {
    let Some(dir) = ensure_settings_shared_directory() else {
        return false;
    };
    let final_path = dir.join(SETTINGS_SHARED_FILE);
    let temp_path = dir.join(format!("settings.ini.{}.tmp", std::process::id()));
    let content = serialize_settings_snapshot(settings);
    let write_result = (|| -> std::io::Result<()> {
        let mut file = File::create(&temp_path)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        Ok(())
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(&temp_path);
        return false;
    }
    let _ = grant_app_packages_read_access(&temp_path, false);
    let temp_w = path_wide_nul(&temp_path);
    let final_w = path_wide_nul(&final_path);
    let moved = unsafe {
        MoveFileExW(
            temp_w.as_ptr(),
            final_w.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if moved == 0 {
        let _ = fs::remove_file(&temp_path);
        return false;
    }
    true
}

/// Writes the current settings snapshot to `%APPDATA%\Conime\config\settings.ini`
/// so sandboxed hosts (for example the Windows 11 Start menu SearchHost) can read
/// it even when they cannot access HKCU. Safe to call from any process.
pub fn ensure_settings_snapshot() -> bool {
    let settings = load_settings();
    let content = serialize_settings_snapshot(&settings);
    if let Some(path) = settings_shared_file() {
        if let Ok(existing) = fs::read_to_string(&path) {
            if existing == content {
                let _ = ensure_settings_shared_directory();
                let _ = grant_app_packages_read_access(&path, false);
                return true;
            }
        }
    }
    write_settings_snapshot(&settings)
}

struct WriteFlags {
    script: bool,
    font_size: bool,
    font_family: bool,
    badge_color: bool,
    virtual_keyboard: bool,
    floating_bar: bool,
    floating_bar_position: bool,
    animation: bool,
    full_width_symbols: bool,
    voice: bool,
}

fn overlay_written_settings(current: &mut AppSettings, updated: &AppSettings, flags: &WriteFlags) {
    if flags.script {
        current.script_mode = normalize_script_mode(&updated.script_mode);
    }
    if flags.font_size {
        current.candidate_font_size = clamp_candidate_font_size(updated.candidate_font_size);
    }
    if flags.font_family {
        current.candidate_font_family =
            normalize_candidate_font_family(&updated.candidate_font_family);
    }
    if flags.badge_color {
        current.candidate_badge_color = normalize_candidate_badge_color(updated.candidate_badge_color);
    }
    if flags.virtual_keyboard {
        current.show_virtual_keyboard = updated.show_virtual_keyboard;
    }
    if flags.floating_bar {
        current.show_floating_bar = updated.show_floating_bar;
    }
    if flags.floating_bar_position {
        current.floating_bar_x = updated.floating_bar_x;
        current.floating_bar_y = updated.floating_bar_y;
    }
    if flags.full_width_symbols {
        current.full_width_symbols = updated.full_width_symbols;
    }
    if flags.voice {
        current.voice_enabled = updated.voice_enabled;
        current.voice_hotkey_vk = normalize_voice_hotkey_vk(updated.voice_hotkey_vk);
    }
    if flags.animation {
        let mut animation = updated.animation.clone();
        normalize_animation_settings(&mut animation);
        current.animation = animation;
    }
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
    let mut registry_ok = false;
    if status == ERROR_SUCCESS {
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
        if flags.floating_bar {
            ok &= write_dword(
                key,
                "ShowFloatingBar",
                if settings.show_floating_bar { 1 } else { 0 },
            );
        }
        if flags.floating_bar_position {
            ok &= write_dword(key, "FloatingBarX", settings.floating_bar_x as u32);
            ok &= write_dword(key, "FloatingBarY", settings.floating_bar_y as u32);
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
        registry_ok = ok;
    }

    let mut snapshot_settings = load_settings();
    overlay_written_settings(&mut snapshot_settings, settings, &flags);
    let snapshot_ok = write_settings_snapshot(&snapshot_settings);
    if settings_shared_file().is_some() {
        snapshot_ok
    } else {
        registry_ok
    }
}

pub fn load_settings() -> AppSettings {
    let snapshot = read_settings_snapshot();
    let source = snapshot.as_ref();
    let mut settings = AppSettings::default();
    if let Some(script) = snapshot_string(source, "ScriptMode") {
        settings.script_mode = normalize_script_mode(&script);
    }
    if let Some(font) = snapshot_dword(source, "CandidateFontSize") {
        if font > MAX_CANDIDATE_FONT_SIZE as u32 {
            settings.candidate_font_size = MAX_CANDIDATE_FONT_SIZE;
        } else {
            settings.candidate_font_size = clamp_candidate_font_size(font as i32);
        }
    }
    if let Some(family) = snapshot_string(source, "CandidateFontFamily") {
        settings.candidate_font_family = normalize_candidate_font_family(&family);
    }
    if let Some(color) = snapshot_dword(source, "CandidateBadgeColor") {
        settings.candidate_badge_color = normalize_candidate_badge_color(color);
    }
    if let Some(show) = snapshot_dword(source, "ShowVirtualKeyboard") {
        settings.show_virtual_keyboard = show != 0;
    }
    if let Some(show) = snapshot_dword(source, "ShowFloatingBar") {
        settings.show_floating_bar = show != 0;
    }
    if let Some(x) = snapshot_dword(source, "FloatingBarX") {
        settings.floating_bar_x = x as i32;
    }
    if let Some(y) = snapshot_dword(source, "FloatingBarY") {
        settings.floating_bar_y = y as i32;
    }
    if let Some(full) = snapshot_dword(source, "FullWidthSymbols") {
        settings.full_width_symbols = full != 0;
    }
    if let Some(enabled) = snapshot_dword(source, "VoiceEnabled") {
        settings.voice_enabled = enabled != 0;
    }
    if let Some(hotkey) = snapshot_dword(source, "VoiceHotkeyVk") {
        settings.voice_hotkey_vk = normalize_voice_hotkey_vk(hotkey);
    }
    settings.animation = load_animation_settings_from(source);
    settings
}

pub fn load_candidate_font_size() -> i32 {
    match setting_dword("CandidateFontSize") {
        None => DEFAULT_CANDIDATE_FONT_SIZE,
        Some(font) if font > MAX_CANDIDATE_FONT_SIZE as u32 => MAX_CANDIDATE_FONT_SIZE,
        Some(font) => clamp_candidate_font_size(font as i32),
    }
}

pub fn load_candidate_font_family() -> String {
    match setting_string("CandidateFontFamily") {
        None => DEFAULT_CANDIDATE_FONT_FAMILY.to_string(),
        Some(family) => normalize_candidate_font_family(&family),
    }
}

pub fn load_candidate_badge_color() -> ColorRef {
    match setting_dword("CandidateBadgeColor") {
        None => DEFAULT_CANDIDATE_BADGE_COLOR,
        Some(value) => normalize_candidate_badge_color(value),
    }
}

pub fn load_show_virtual_keyboard() -> bool {
    setting_dword("ShowVirtualKeyboard").unwrap_or(0) != 0
}

pub fn load_show_floating_bar() -> bool {
    setting_dword("ShowFloatingBar").unwrap_or(0) != 0
}

pub fn load_floating_bar_position() -> Option<(i32, i32)> {
    let snapshot = read_settings_snapshot();
    let read = |name: &str| {
        snapshot_dword(snapshot.as_ref(), name).or_else(|| read_dword_registry(name))
    };
    let x = read("FloatingBarX").map(|value| value as i32);
    let y = read("FloatingBarY").map(|value| value as i32);
    match (x, y) {
        (Some(x), Some(y))
            if x != FLOATING_BAR_POSITION_UNSET && y != FLOATING_BAR_POSITION_UNSET =>
        {
            Some((x, y))
        }
        _ => None,
    }
}

pub fn load_full_width_symbols() -> bool {
    setting_dword("FullWidthSymbols").unwrap_or(1) != 0
}

pub fn load_voice_enabled() -> bool {
    setting_dword("VoiceEnabled").unwrap_or(0) != 0
}

pub fn load_voice_hotkey_vk() -> u32 {
    setting_dword("VoiceHotkeyVk")
        .map(normalize_voice_hotkey_vk)
        .unwrap_or(DEFAULT_VOICE_HOTKEY_VK)
}

fn load_animation_settings_from(snapshot: Option<&SettingsSnapshot>) -> AnimationSettings {
    let mut settings = AnimationSettings::default();
    if let Some(value) = snapshot_dword(snapshot, "AnimationsEnabled") {
        settings.enabled = value != 0;
    }
    if let Some(value) = snapshot_dword(snapshot, "ColumnFillDurationMs") {
        settings.column_fill_duration_ms = clamp_fill_duration_ms(value as i32);
    }
    if let Some(value) = snapshot_dword(snapshot, "RowFillDurationMs") {
        settings.row_fill_duration_ms = clamp_fill_duration_ms(value as i32);
    }
    if let Some(value) = snapshot_dword(snapshot, "ColumnFillColor") {
        settings.column_fill_color = normalize_candidate_badge_color(value);
    }
    if let Some(value) = snapshot_dword(snapshot, "RowFillColor") {
        settings.row_fill_color = normalize_candidate_badge_color(value);
    }
    if let Some(value) = snapshot_dword(snapshot, "SelectionColor") {
        settings.selection_color = normalize_candidate_badge_color(value);
    }
    if let Some(value) = snapshot_dword(snapshot, "CommitDelayMs") {
        settings.commit_delay_ms = clamp_commit_delay_ms(value as i32);
    }
    if let Some(value) = snapshot_dword(snapshot, "ScaleDurationMs") {
        settings.scale_duration_ms = clamp_scale_duration_ms(value as i32);
    }
    if let Some(value) = snapshot_dword(snapshot, "ScalePercent") {
        settings.scale_percent = clamp_scale_percent(value as i32);
    }
    if let Some(value) = snapshot_dword(snapshot, "ParabolaMinHeight") {
        settings.parabola_min_height = clamp_parabola_height(value as i32);
    }
    if let Some(value) = snapshot_dword(snapshot, "ParabolaMaxHeight") {
        settings.parabola_max_height = clamp_parabola_height(value as i32);
    }
    if let Some(value) = snapshot_dword(snapshot, "FlightBaseDurationMs") {
        settings.flight_base_duration_ms = clamp_flight_duration_ms(value as i32);
    }
    if let Some(value) = snapshot_dword(snapshot, "TypingSpeedInfluence") {
        settings.typing_speed_influence = clamp_typing_speed_influence(value as i32);
    }
    normalize_animation_settings(&mut settings);
    settings
}

pub fn load_animation_settings() -> AnimationSettings {
    let snapshot = read_settings_snapshot();
    load_animation_settings_from(snapshot.as_ref())
}

fn empty_flags() -> WriteFlags {
    WriteFlags {
        script: false,
        font_size: false,
        font_family: false,
        badge_color: false,
        virtual_keyboard: false,
        floating_bar: false,
        floating_bar_position: false,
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

pub fn save_show_floating_bar(show: bool) -> bool {
    let mut settings = AppSettings::default();
    settings.show_floating_bar = show;
    let mut flags = empty_flags();
    flags.floating_bar = true;
    write_values(&settings, flags)
}

pub fn save_floating_bar_position(x: i32, y: i32) -> bool {
    let mut settings = AppSettings::default();
    settings.floating_bar_x = x;
    settings.floating_bar_y = y;
    let mut flags = empty_flags();
    flags.floating_bar_position = true;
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
        floating_bar: true,
        floating_bar_position: true,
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
    command.extend(" --autostart".encode_utf16());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_snapshot_round_trips_without_registry() {
        let root = std::env::temp_dir().join(format!(
            "conime-config-snapshot-test-{}",
            std::process::id()
        ));
        let previous = std::env::var_os("APPDATA");
        let _ = fs::remove_dir_all(&root);
        std::env::set_var("APPDATA", &root);

        let mut expected = AppSettings::default();
        expected.script_mode = "sc".to_string();
        expected.candidate_font_size = 28;
        expected.candidate_font_family = "Microsoft YaHei UI".to_string();
        expected.candidate_badge_color = 0x0012_3456;
        expected.show_virtual_keyboard = true;
        expected.show_floating_bar = true;
        expected.floating_bar_x = 640;
        expected.floating_bar_y = 120;
        expected.full_width_symbols = false;
        expected.voice_enabled = true;
        expected.voice_hotkey_vk = VOICE_HOTKEY_F2;
        expected.animation.enabled = false;
        expected.animation.commit_delay_ms = 410;
        expected.animation.typing_speed_influence = 35;

        assert!(write_settings_snapshot(&expected));
        let loaded = load_settings();
        assert_eq!(loaded, expected);
        assert_eq!(load_candidate_font_size(), 28);
        assert_eq!(load_candidate_font_family(), "Microsoft YaHei UI");
        assert_eq!(load_candidate_badge_color(), 0x0012_3456);
        assert!(load_show_virtual_keyboard());
        assert!(load_show_floating_bar());
        assert_eq!(load_floating_bar_position(), Some((640, 120)));
        assert!(!load_full_width_symbols());
        assert!(load_voice_enabled());
        assert_eq!(load_voice_hotkey_vk(), VOICE_HOTKEY_F2);
        assert!(!load_animation_settings().enabled);
        assert_eq!(load_animation_settings().commit_delay_ms, 410);

        let snapshot = read_settings_snapshot().expect("snapshot should be readable");
        let sanitized = sanitize_snapshot_value("line1\nline2\rline3");
        assert_eq!(sanitized, "line1 line2 line3");
        let mut fields = snapshot;
        fields.remove("ScriptMode");
        let serialized = serialize_settings_snapshot(&expected);
        assert!(!serialized.contains('\r'));
        assert!(serialized.contains("ScriptMode=sc\n"));

        let _ = fs::remove_dir_all(&root);
        match previous {
            Some(value) => std::env::set_var("APPDATA", value),
            None => std::env::remove_var("APPDATA"),
        }
    }
}
