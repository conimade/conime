#![cfg(windows)]
#![windows_subsystem = "windows"]
#![allow(non_snake_case)]

use std::ffi::c_void;
use std::mem::zeroed;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use conime_config::{open_settings_app, to_wide, to_wide_nul};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, COLORREF, ERROR_ALREADY_EXISTS, ERROR_CLASS_ALREADY_EXISTS,
    HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateCompatibleDC, CreateDIBSection, CreateFontW, CreateSolidBrush, DeleteDC,
    DeleteObject, DrawTextW, FillRect, GdiFlush, GetDC, ReleaseDC, SelectObject, SetBkMode,
    SetTextColor, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE,
    DT_VCENTER, FF_DONTCARE, FW_BOLD, OUT_DEFAULT_PRECIS, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, CreateWindowExW, DefWindowProcW, DestroyIcon, DispatchMessageW,
    GetMessageW, LoadIconW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW,
    TranslateMessage, HICON, ICONINFO, IDI_APPLICATION, MSG, WNDCLASSEXW, WM_APP, WM_CONTEXTMENU, WM_DESTROY,
    WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WS_OVERLAPPED,
};

const TRAY_WINDOW_CLASS: &str = "ConimeTrayWindowClass";
const TRAY_MUTEX_NAME: &str = "Local\\ConimeTraySingleton";
const TRAY_CALLBACK_MESSAGE: u32 = WM_APP + 1;
const TRAY_ICON_ID: u32 = 1;

static mut ICON: HICON = ptr::null_mut();
static ICON_OWNED: AtomicBool = AtomicBool::new(false);
static mut NID: NOTIFYICONDATAW = unsafe { zeroed() };
static ICON_ADDED: AtomicBool = AtomicBool::new(false);
static TASKBAR_CREATED_MESSAGE: AtomicU64 = AtomicU64::new(0);
static LAST_OPEN_TICK: AtomicU64 = AtomicU64::new(0);

fn rgb(r: u32, g: u32, b: u32) -> COLORREF {
    r | (g << 8) | (b << 16)
}

fn copy_wide_z(dest: &mut [u16], text: &str) {
    let mut index = 0usize;
    for unit in text.encode_utf16() {
        if index + 1 >= dest.len() {
            break;
        }
        dest[index] = unit;
        index += 1;
    }
    dest[index] = 0;
}

unsafe fn create_tray_icon(mut size: i32) -> HICON {
    if size < 8 {
        size = 16;
    }
    let mut bmi: BITMAPINFO = zeroed();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = size;
    bmi.bmiHeader.biHeight = -size;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;

    let screen = GetDC(ptr::null_mut());
    let dc = CreateCompatibleDC(screen);
    let mut bits: *mut c_void = ptr::null_mut();
    let color = CreateDIBSection(
        dc,
        &bmi,
        DIB_RGB_COLORS,
        &mut bits,
        ptr::null_mut(),
        0,
    );
    if screen.is_null() || dc.is_null() || color.is_null() || bits.is_null() {
        if !color.is_null() {
            DeleteObject(color);
        }
        if !dc.is_null() {
            DeleteDC(dc);
        }
        if !screen.is_null() {
            ReleaseDC(ptr::null_mut(), screen);
        }
        return ptr::null_mut();
    }

    let old_bitmap = SelectObject(dc, color);
    let mut full: RECT = RECT {
        left: 0,
        top: 0,
        right: size,
        bottom: size,
    };
    let background = CreateSolidBrush(rgb(47, 107, 255));
    FillRect(dc, &full, background);
    DeleteObject(background);

    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, rgb(255, 255, 255));
    let face = to_wide_nul("Microsoft YaHei UI");
    let font = CreateFontW(
        -((size * 70) / 100),
        0,
        0,
        0,
        FW_BOLD as i32,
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
    let old_font = SelectObject(dc, font);
    let label = to_wide("注");
    DrawTextW(
        dc,
        label.as_ptr(),
        1,
        &mut full,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
    );
    SelectObject(dc, old_font);
    if !font.is_null() {
        DeleteObject(font);
    }
    SelectObject(dc, old_bitmap);
    GdiFlush();

    let radius = size / 5;
    let pixels = bits as *mut u32;
    let row_words = (size + 15) / 16;
    let mask_stride = row_words * 2;
    let mut mask = vec![0u8; (mask_stride * size) as usize];
    for y in 0..size {
        for x in 0..size {
            let mut inside = true;
            let mut in_corner = false;
            let mut corner_x = 0;
            let mut corner_y = 0;
            if x < radius && y < radius {
                in_corner = true;
                corner_x = radius;
                corner_y = radius;
            } else if x >= size - radius && y < radius {
                in_corner = true;
                corner_x = size - radius;
                corner_y = radius;
            } else if x < radius && y >= size - radius {
                in_corner = true;
                corner_x = radius;
                corner_y = size - radius;
            } else if x >= size - radius && y >= size - radius {
                in_corner = true;
                corner_x = size - radius;
                corner_y = size - radius;
            }
            if in_corner {
                let dx = (2 * x + 1) - 2 * corner_x;
                let dy = (2 * y + 1) - 2 * corner_y;
                inside = dx * dx + dy * dy <= (2 * radius) * (2 * radius);
            }
            let pixel = pixels.offset((y * size + x) as isize);
            if inside {
                *pixel |= 0xFF00_0000;
            } else {
                *pixel = 0;
                mask[(y * mask_stride + x / 8) as usize] |= (0x80u16 >> (x % 8)) as u8;
            }
        }
    }

    let mask_bitmap = CreateBitmap(size, size, 1, 1, mask.as_ptr() as *const c_void);
    let mut info: ICONINFO = zeroed();
    info.fIcon = 1;
    info.hbmMask = mask_bitmap;
    info.hbmColor = color;
    let icon = CreateIconIndirect(&info);
    if !mask_bitmap.is_null() {
        DeleteObject(mask_bitmap);
    }
    DeleteObject(color);
    DeleteDC(dc);
    ReleaseDC(ptr::null_mut(), screen);
    icon
}

unsafe fn add_tray_icon(hwnd: HWND) {
    let mut nid: NOTIFYICONDATAW = zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ICON_ID;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = TRAY_CALLBACK_MESSAGE;
    nid.hIcon = ICON;
    copy_wide_z(&mut nid.szTip, "Conime 注音输入法（右键打开设置）");
    NID = nid;
    if Shell_NotifyIconW(NIM_ADD, &nid) != 0 {
        ICON_ADDED.store(true, Ordering::SeqCst);
    }
}

unsafe fn remove_tray_icon() {
    if !ICON_ADDED.swap(false, Ordering::SeqCst) {
        return;
    }
    Shell_NotifyIconW(NIM_DELETE, std::ptr::addr_of!(NID));
}

fn open_settings_from_tray() {
    let now = unsafe { GetTickCount64() };
    let last = LAST_OPEN_TICK.load(Ordering::SeqCst);
    if now.saturating_sub(last) < 400 {
        return;
    }
    LAST_OPEN_TICK.store(now, Ordering::SeqCst);
    let _ = open_settings_app();
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let taskbar = TASKBAR_CREATED_MESSAGE.load(Ordering::SeqCst);
    if taskbar != 0 && message as u64 == taskbar {
        ICON_ADDED.store(false, Ordering::SeqCst);
        add_tray_icon(hwnd);
        return 0;
    }
    match message {
        TRAY_CALLBACK_MESSAGE => {
            if wparam as u32 != TRAY_ICON_ID {
                return 0;
            }
            let event = (lparam as u32) & 0xFFFF;
            if event == WM_RBUTTONUP
                || event == WM_CONTEXTMENU
                || event == WM_LBUTTONUP
                || event == WM_LBUTTONDBLCLK
            {
                open_settings_from_tray();
            }
            0
        }
        WM_DESTROY => {
            remove_tray_icon();
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

fn main() {
    unsafe {
        let mutex_name = to_wide_nul(TRAY_MUTEX_NAME);
        let mutex = CreateMutexW(ptr::null(), 1, mutex_name.as_ptr());
        if mutex.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
            if !mutex.is_null() {
                CloseHandle(mutex);
            }
            return;
        }

        let instance: HINSTANCE = GetModuleHandleW(ptr::null());
        let class_name = to_wide_nul(TRAY_WINDOW_CLASS);
        let mut wc: WNDCLASSEXW = zeroed();
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(wnd_proc);
        wc.hInstance = instance;
        wc.lpszClassName = class_name.as_ptr();
        if RegisterClassExW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            CloseHandle(mutex);
            return;
        }

        let title = to_wide_nul("Conime Tray");
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            ptr::null(),
        );
        if hwnd.is_null() {
            CloseHandle(mutex);
            return;
        }

        let taskbar_name = to_wide_nul("TaskbarCreated");
        TASKBAR_CREATED_MESSAGE.store(
            RegisterWindowMessageW(taskbar_name.as_ptr()) as u64,
            Ordering::SeqCst,
        );
        ICON = create_tray_icon(32);
        if !ICON.is_null() {
            ICON_OWNED.store(true, Ordering::SeqCst);
        } else {
            ICON = LoadIconW(ptr::null_mut(), IDI_APPLICATION);
        }
        add_tray_icon(hwnd);

        // The voice engine lives inside this tray process (never inside the
        // injected TSF DLL); it talks to the TSF through a named pipe.
        let _voice_host = conime_voice::resolve_assets_root()
            .and_then(|root| conime_voice::start_voice_host(&root));

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if ICON_OWNED.load(Ordering::SeqCst) && !ICON.is_null() {
            DestroyIcon(ICON);
        }
        ICON = ptr::null_mut();
        CloseHandle(mutex);
    }
}
