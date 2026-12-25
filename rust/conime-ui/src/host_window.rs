//! Window creation helper that keeps IME windows visible above elevated-band
//! shell surfaces such as the Windows 11 Start menu and taskbar search.
//!
//! Normal topmost windows cannot rise above windows created in a higher
//! window band (`SearchHost`, `StartMenuExperienceHost`, ...). Because the UI
//! here is created inside the host process by the in-proc TSF DLL, we can use
//! the same band as the host's foreground window via the documented-by-usage
//! `GetWindowBand` / `CreateWindowInBand` exports of `user32.dll`, falling back
//! to a plain `CreateWindowExW` when those exports or the band are unavailable.

#![allow(non_snake_case)]

use std::ffi::c_void;

use windows_sys::Win32::Foundation::{BOOL, HMODULE, HWND};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, GetForegroundWindow, HMENU};

type GetWindowBandFn = unsafe extern "system" fn(HWND, *mut u32) -> BOOL;
type CreateWindowInBandFn = unsafe extern "system" fn(
    u32,
    *const u16,
    *const u16,
    u32,
    i32,
    i32,
    i32,
    i32,
    HWND,
    HMENU,
    *mut c_void,
    *const c_void,
    u32,
) -> HWND;

unsafe fn user32_module() -> HMODULE {
    let name: Vec<u16> = "user32.dll\0".encode_utf16().collect();
    GetModuleHandleW(name.as_ptr())
}

unsafe fn get_window_band_proc() -> Option<GetWindowBandFn> {
    let module = user32_module();
    if module.is_null() {
        return None;
    }
    let proc = GetProcAddress(module, b"GetWindowBand\0".as_ptr());
    proc.map(|p| {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, GetWindowBandFn>(p)
    })
}

unsafe fn create_window_in_band_proc() -> Option<CreateWindowInBandFn> {
    let module = user32_module();
    if module.is_null() {
        return None;
    }
    let proc = GetProcAddress(module, b"CreateWindowInBand\0".as_ptr());
    proc.map(|p| {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, CreateWindowInBandFn>(p)
    })
}

/// Returns the window band of the current foreground window, or 0 when the
/// foreground window is a regular desktop window or the export is absent.
pub fn foreground_window_band() -> u32 {
    unsafe {
        let foreground = GetForegroundWindow();
        if foreground.is_null() {
            return 0;
        }
        let Some(get_band) = get_window_band_proc() else {
            return 0;
        };
        let mut band: u32 = 0;
        if get_band(foreground, &mut band) != 0 {
            band
        } else {
            0
        }
    }
}

/// Creates an IME UI window in the foreground window's band when possible so it
/// is not covered by the Windows 11 Start menu / search flyout. Falls back to
/// `CreateWindowExW` for normal applications or older Windows versions.
pub fn create_ime_window(
    ex_style: u32,
    class_name: *const u16,
    window_name: *const u16,
    style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    parent: HWND,
    menu: HMENU,
    instance: *mut c_void,
    param: *const c_void,
) -> HWND {
    unsafe {
        let band = foreground_window_band();
        if band != 0 {
            if let Some(create_in_band) = create_window_in_band_proc() {
                let hwnd = create_in_band(
                    ex_style, class_name, window_name, style, x, y, width, height, parent, menu,
                    instance, param, band,
                );
                if !hwnd.is_null() {
                    return hwnd;
                }
            }
        }
        CreateWindowExW(
            ex_style, class_name, window_name, style, x, y, width, height, parent, menu, instance,
            param,
        )
    }
}
