//! Band-aware window creation and lifecycle management for IME overlays.
//!
//! Windows 11 shell surfaces such as `SearchHost` and the Start menu live in
//! elevated window bands. Normal topmost windows cannot rise above them. The
//! TSF implementation DLL runs inside the host process, so it can ask for the
//! host window's band through the undocumented-but-stable `GetWindowBand` /
//! `CreateWindowInBand` exports of `user32.dll`.
//!
//! All lookups of those optional exports are resolved once through
//! [`OnceLock`]. When an export is missing, the host has no usable band, or the
//! band is the regular desktop band, creation falls back to `CreateWindowExW`.

#![allow(non_snake_case)]

use std::ffi::c_void;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{BOOL, GetLastError, HMODULE, HWND};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetAncestor, GetForegroundWindow, IsWindow, SetWindowPos,
    GA_ROOT, HMENU, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
    SWP_SHOWWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

/// Default / invalid band returned by some Windows builds.
pub const ZBID_DEFAULT: u32 = 0;
/// Regular desktop window band (`ZBID_DESKTOP`).
pub const ZBID_DESKTOP: u32 = 1;
/// Band reserved for UIAccess processes.
pub const ZBID_UIACCESS: u32 = 2;
/// Immersive (UWP) application band.
pub const ZBID_IMMERSIVE_INAPP: u32 = 8;
/// Immersive system surface band.
pub const ZBID_IMMERSIVE_SYSTEM: u32 = 9;
/// Shell / system-tools band (Start menu, search flyout, etc.).
pub const ZBID_SYSTEM_TOOLS: u32 = 16;

/// Overlay styles shared by every IME window created through this module.
pub const IME_OVERLAY_EX_STYLE: u32 =
    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;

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

struct BandApi {
    get_window_band: Option<GetWindowBandFn>,
    create_window_in_band: Option<CreateWindowInBandFn>,
}

fn band_api() -> &'static BandApi {
    static API: OnceLock<BandApi> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let name: Vec<u16> = "user32.dll\0".encode_utf16().collect();
        let module: HMODULE = GetModuleHandleW(name.as_ptr());
        if module.is_null() {
            return BandApi {
                get_window_band: None,
                create_window_in_band: None,
            };
        }
        let get_proc = |name: &[u8]| -> Option<unsafe extern "system" fn() -> isize> {
            let proc = GetProcAddress(module, name.as_ptr());
            proc.map(|p| std::mem::transmute::<unsafe extern "system" fn() -> isize, _>(p))
        };
        let get_window_band = get_proc(b"GetWindowBand\0").map(|p| {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, GetWindowBandFn>(p)
        });
        let create_window_in_band = get_proc(b"CreateWindowInBand\0").map(|p| {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, CreateWindowInBandFn>(p)
        });
        BandApi {
            get_window_band,
            create_window_in_band,
        }
    })
}

/// Normalizes a raw band value: missing/failed/zero values mean desktop.
pub fn normalize_band(raw_band: u32) -> u32 {
    if raw_band == ZBID_DEFAULT {
        ZBID_DESKTOP
    } else {
        raw_band
    }
}

fn query_window_band_opt(hwnd: HWND) -> Option<u32> {
    if hwnd.is_null() {
        return None;
    }
    let get_window_band = band_api().get_window_band?;
    let mut band: u32 = ZBID_DEFAULT;
    let ok = unsafe { get_window_band(hwnd, &mut band) };
    if ok != 0 {
        Some(normalize_band(band))
    } else {
        None
    }
}

/// Returns the normalized window band of `hwnd`.
///
/// A null or invalid handle, an unavailable export, a failed query, or a raw
/// band of `0` all normalize to [`ZBID_DESKTOP`].
pub fn query_window_band(hwnd: HWND) -> u32 {
    query_window_band_opt(hwnd).unwrap_or(ZBID_DESKTOP)
}

/// Alias kept for callers that prefer the shorter name.
pub fn window_band(hwnd: HWND) -> u32 {
    query_window_band(hwnd)
}

/// Returns the window band of the current foreground window, or
/// [`ZBID_DESKTOP`] when unavailable.
pub fn foreground_window_band() -> u32 {
    unsafe { query_window_band(GetForegroundWindow()) }
}

fn resolve_root_band(hwnd: HWND) -> Option<u32> {
    if hwnd.is_null() {
        return None;
    }
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    let target = if root.is_null() { hwnd } else { root };
    query_window_band_opt(target)
}

/// Returns the window band of the host window, falling back to the foreground
/// window when no explicit host HWND is available.
///
/// The band query walks up to the root window (`GA_ROOT`) so nested TSF host
/// controls (XAML islands, CoreWindow children) inherit the start menu / search
/// host band instead of reporting the desktop band.
pub fn host_window_band(host_hwnd: HWND) -> u32 {
    let host_band = resolve_root_band(host_hwnd).unwrap_or(ZBID_DESKTOP);
    let fg_band = resolve_root_band(unsafe { GetForegroundWindow() }).unwrap_or(ZBID_DESKTOP);
    // When a child control reports desktop but the foreground root already
    // sits in a higher band (for example the Start menu), use the higher one.
    host_band.max(fg_band)
}

/// Refreshes the overlay Z-order by explicitly raising it to topmost without
/// activating it. When `show` is true the window is also shown.
pub fn raise_overlay_topmost(hwnd: HWND, show: bool) {
    if hwnd.is_null() {
        return;
    }
    let mut flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    if show {
        flags |= SWP_SHOWWINDOW;
    }
    unsafe {
        SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags);
    }
}

#[allow(clippy::too_many_arguments)]
fn create_window_with_api(
    api: &BandApi,
    target_band: u32,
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
) -> Result<(HWND, u32), u32> {
    let target_band = normalize_band(target_band);
    let ex_style = ex_style | IME_OVERLAY_EX_STYLE;
    if target_band > ZBID_DESKTOP {
        if let Some(create_in_band) = api.create_window_in_band {
            let hwnd = unsafe {
                create_in_band(
                    ex_style, class_name, window_name, style, x, y, width, height, parent, menu,
                    instance, param, target_band,
                )
            };
            if !hwnd.is_null() {
                let actual_band = api.get_window_band.and_then(|get_band| unsafe {
                    let mut band = ZBID_DEFAULT;
                    if get_band(hwnd, &mut band) != 0 {
                        Some(normalize_band(band))
                    } else {
                        None
                    }
                });
                if actual_band != Some(ZBID_DESKTOP) {
                    return Ok((hwnd, target_band));
                }
                // The system placed the window on the desktop layer anyway;
                // rebuild through the documented fallback path and report the
                // desktop band truthfully.
                unsafe {
                    DestroyWindow(hwnd);
                }
            }
        }
    }
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style, class_name, window_name, style, x, y, width, height, parent, menu,
            instance, param,
        )
    };
    if hwnd.is_null() {
        Err(unsafe { GetLastError() })
    } else {
        Ok((hwnd, ZBID_DESKTOP))
    }
}

/// Creates a window in the host's band.
///
/// Returns the created HWND together with the band it was actually created in
/// (`ZBID_DESKTOP` when the fallback path was used).
#[allow(clippy::too_many_arguments)]
pub fn create_window_matching_host_band(
    host_hwnd: HWND,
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
) -> Result<(HWND, u32), u32> {
    let target_band = host_window_band(host_hwnd);
    create_window_with_api(
        band_api(),
        target_band,
        ex_style,
        class_name,
        window_name,
        style,
        x,
        y,
        width,
        height,
        parent,
        menu,
        instance,
        param,
    )
}

/// Creates a window directly in `target_band`, falling back to `CreateWindowExW`
/// for the desktop band or when `CreateWindowInBand` is unavailable/fails.
#[allow(clippy::too_many_arguments)]
pub fn create_ime_window_for_band(
    target_band: u32,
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
    create_window_with_api(
        band_api(),
        target_band,
        ex_style,
        class_name,
        window_name,
        style,
        x,
        y,
        width,
        height,
        parent,
        menu,
        instance,
        param,
    )
    .map(|(hwnd, _)| hwnd)
    .unwrap_or(std::ptr::null_mut())
}

/// Creates an IME UI window in the host window's band when possible so it is
/// not covered by the Windows 11 Start menu / search flyout.
#[allow(clippy::too_many_arguments)]
pub fn create_ime_window(
    host_hwnd: HWND,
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
    create_window_matching_host_band(
        host_hwnd, ex_style, class_name, window_name, style, x, y, width, height, parent, menu,
        instance, param,
    )
    .map(|(hwnd, _)| hwnd)
    .unwrap_or(std::ptr::null_mut())
}

/// Result of ensuring a window exists for a host band.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BandWindowAction {
    Reused,
    Created,
    Failed,
}

/// Lifecycle state for a window bound to a host window band.
///
/// `current_band` records the band the window was requested for, not the band
/// the OS assigned when `CreateWindowInBand` was unavailable and creation fell
/// back to `CreateWindowExW`. This prevents an endless destroy/recreate loop on
/// systems where the fallback is used for an elevated host.
#[derive(Debug)]
pub struct BandAwareWindow {
    hwnd: Option<HWND>,
    current_band: u32,
    class_name: Vec<u16>,
    instance: *mut c_void,
}

impl BandAwareWindow {
    pub fn new() -> Self {
        Self {
            hwnd: None,
            current_band: ZBID_DESKTOP,
            class_name: Vec::new(),
            instance: std::ptr::null_mut(),
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd.unwrap_or(std::ptr::null_mut())
    }

    pub fn current_band(&self) -> u32 {
        self.current_band
    }

    pub fn class_name(&self) -> &[u16] {
        &self.class_name
    }

    pub fn instance(&self) -> *mut c_void {
        self.instance
    }

    pub fn target_band_for_host(host_hwnd: HWND) -> u32 {
        host_window_band(host_hwnd)
    }

    /// True when the owned HWND is alive and its requested band matches.
    pub fn matches_target(&self, target_band: u32) -> bool {
        match self.hwnd {
            Some(hwnd) => {
                !hwnd.is_null()
                    && self.current_band == normalize_band(target_band)
                    && unsafe { IsWindow(hwnd) != 0 }
            }
            None => false,
        }
    }

    pub fn matches_host(&self, host_hwnd: HWND) -> bool {
        self.matches_target(Self::target_band_for_host(host_hwnd))
    }

    pub fn adopt(
        &mut self,
        hwnd: HWND,
        requested_band: u32,
        class_name: &[u16],
        instance: *mut c_void,
    ) {
        self.hwnd = if hwnd.is_null() { None } else { Some(hwnd) };
        self.current_band = normalize_band(requested_band);
        self.class_name.clear();
        self.class_name.extend_from_slice(class_name);
        self.instance = instance;
    }

    /// Forgets the current window without touching it. Owners call this after
    /// destroying their own windows/resources.
    pub fn clear(&mut self) {
        self.hwnd = None;
        self.current_band = ZBID_DESKTOP;
        self.class_name.clear();
        self.instance = std::ptr::null_mut();
    }

    /// Destroys the owned HWND (if alive) and forgets it.
    pub fn destroy(&mut self) {
        if let Some(hwnd) = self.hwnd.take() {
            if !hwnd.is_null() {
                unsafe {
                    DestroyWindow(hwnd);
                }
            }
        }
        self.current_band = ZBID_DESKTOP;
        self.class_name.clear();
        self.instance = std::ptr::null_mut();
    }

    /// Ensures a simple single-window component is created in the host band.
    /// When the host band differs, the old HWND is destroyed and `create` is
    /// called with the new target band. `create` must return a live HWND or
    /// null on failure.
    pub fn ensure_created_for_host<F>(
        &mut self,
        host_hwnd: HWND,
        class_name: &[u16],
        instance: *mut c_void,
        create: F,
    ) -> BandWindowAction
    where
        F: FnOnce(u32) -> HWND,
    {
        let target = Self::target_band_for_host(host_hwnd);
        if self.matches_target(target) {
            return BandWindowAction::Reused;
        }
        self.destroy();
        let hwnd = create(target);
        if hwnd.is_null() {
            return BandWindowAction::Failed;
        }
        self.adopt(hwnd, target, class_name, instance);
        BandWindowAction::Created
    }
}

impl Default for BandAwareWindow {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for BandAwareWindow {
    fn drop(&mut self) {
        self.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::ptr;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use windows_sys::Win32::UI::WindowsAndMessaging::WS_POPUP;

    static IN_BAND_ATTEMPTS: AtomicUsize = AtomicUsize::new(0);

    #[allow(clippy::too_many_arguments)]
    unsafe extern "system" fn failing_create_in_band(
        _ex_style: u32,
        _class_name: *const u16,
        _window_name: *const u16,
        _style: u32,
        _x: i32,
        _y: i32,
        _width: i32,
        _height: i32,
        _parent: HWND,
        _menu: HMENU,
        _instance: *mut c_void,
        _param: *const c_void,
        _band: u32,
    ) -> HWND {
        IN_BAND_ATTEMPTS.fetch_add(1, Ordering::SeqCst);
        ptr::null_mut()
    }

    fn wide_nul(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn create_static_for_band(band: u32) -> HWND {
        let class = wide_nul("STATIC");
        let title = wide_nul("");
        create_ime_window_for_band(
            band,
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null(),
        )
    }

    #[test]
    fn band_normalization_maps_zero_to_desktop() {
        assert_eq!(normalize_band(ZBID_DEFAULT), ZBID_DESKTOP);
        assert_eq!(normalize_band(ZBID_DESKTOP), ZBID_DESKTOP);
        assert_eq!(normalize_band(ZBID_UIACCESS), ZBID_UIACCESS);
        assert_eq!(normalize_band(ZBID_IMMERSIVE_INAPP), ZBID_IMMERSIVE_INAPP);
        assert_eq!(normalize_band(ZBID_IMMERSIVE_SYSTEM), ZBID_IMMERSIVE_SYSTEM);
        assert_eq!(normalize_band(ZBID_SYSTEM_TOOLS), ZBID_SYSTEM_TOOLS);
    }

    #[test]
    fn query_window_band_falls_back_for_null_and_invalid_handles() {
        assert_eq!(query_window_band(ptr::null_mut()), ZBID_DESKTOP);
        assert_eq!(query_window_band(0x1234 as HWND), ZBID_DESKTOP);
        assert_eq!(host_window_band(ptr::null_mut()), host_window_band(ptr::null_mut()));
    }

    #[test]
    fn create_window_without_band_api_falls_back_to_create_window_ex() {
        let api = BandApi {
            get_window_band: None,
            create_window_in_band: None,
        };
        let class = wide_nul("STATIC");
        let title = wide_nul("");
        let (hwnd, actual_band) = create_window_with_api(
            &api,
            ZBID_IMMERSIVE_INAPP,
            WS_EX_LAYERED,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null(),
        )
        .expect("desktop fallback window");
        assert!(!hwnd.is_null());
        assert_eq!(actual_band, ZBID_DESKTOP);
        assert_eq!(query_window_band(hwnd), ZBID_DESKTOP);
        unsafe { DestroyWindow(hwnd) };
    }

    #[test]
    fn create_window_falls_back_when_create_window_in_band_fails_or_is_desktop() {
        let api = BandApi {
            get_window_band: None,
            create_window_in_band: Some(failing_create_in_band),
        };
        let class = wide_nul("STATIC");
        let title = wide_nul("");

        // High-band request whose CreateWindowInBand returns NULL falls back.
        IN_BAND_ATTEMPTS.store(0, Ordering::SeqCst);
        let (hwnd, actual_band) = create_window_with_api(
            &api,
            ZBID_IMMERSIVE_INAPP,
            WS_EX_LAYERED,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null(),
        )
        .expect("fallback window after failed in-band creation");
        assert!(!hwnd.is_null());
        assert_eq!(actual_band, ZBID_DESKTOP);
        assert_eq!(IN_BAND_ATTEMPTS.load(Ordering::SeqCst), 1);
        unsafe { DestroyWindow(hwnd) };

        // Desktop targets never call CreateWindowInBand at all.
        IN_BAND_ATTEMPTS.store(0, Ordering::SeqCst);
        let (hwnd, actual_band) = create_window_with_api(
            &api,
            ZBID_DESKTOP,
            WS_EX_LAYERED,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null(),
        )
        .expect("desktop window");
        assert!(!hwnd.is_null());
        assert_eq!(actual_band, ZBID_DESKTOP);
        assert_eq!(IN_BAND_ATTEMPTS.load(Ordering::SeqCst), 0);
        unsafe { DestroyWindow(hwnd) };
    }

    #[test]
    fn requested_band_is_remembered_when_creation_falls_back_to_desktop() {
        let hwnd = create_static_for_band(ZBID_DESKTOP);
        assert!(!hwnd.is_null());
        assert_eq!(query_window_band(hwnd), ZBID_DESKTOP);
        // Simulate a window created through the desktop fallback for a
        // high-band host: the fallback HWND reports desktop, but the requested
        // band is retained so repeated syncs do not churn the window.
        let class_full = wide_nul("STATIC");
        let class = &class_full[..class_full.len() - 1];
        let mut window = BandAwareWindow::new();
        window.adopt(hwnd, ZBID_SYSTEM_TOOLS, class, ptr::null_mut());
        assert!(window.matches_target(ZBID_SYSTEM_TOOLS));
        assert!(!window.matches_target(ZBID_DESKTOP));
        window.destroy();
        assert_eq!(unsafe { IsWindow(hwnd) }, 0);
    }

    #[test]
    fn band_aware_window_reuses_and_rebuilds_across_bands() {
        let created = Cell::new(0u32);
        let class_full = wide_nul("STATIC");
        let class = &class_full[..class_full.len() - 1];
        let mut window = BandAwareWindow::new();

        let first = window.ensure_created_for_host(
            ptr::null_mut(),
            class,
            ptr::null_mut(),
            |target| {
                created.set(created.get() + 1);
                create_static_for_band(target)
            },
        );
        assert_eq!(first, BandWindowAction::Created);
        let first_hwnd = window.hwnd();
        let first_band = window.current_band();
        assert!(!first_hwnd.is_null());
        assert_eq!(created.get(), 1);

        let second = window.ensure_created_for_host(
            ptr::null_mut(),
            class,
            ptr::null_mut(),
            |target| {
                created.set(created.get() + 1);
                create_static_for_band(target)
            },
        );
        assert_eq!(second, BandWindowAction::Reused);
        assert_eq!(window.hwnd(), first_hwnd);
        assert_eq!(created.get(), 1);

        // Force a different stored band so the next ensure must rebuild.
        let other_band = if first_band == ZBID_DESKTOP {
            ZBID_SYSTEM_TOOLS
        } else {
            ZBID_DESKTOP
        };
        window.adopt(first_hwnd, other_band, class, ptr::null_mut());
        let third = window.ensure_created_for_host(
            ptr::null_mut(),
            class,
            ptr::null_mut(),
            |target| {
                created.set(created.get() + 1);
                create_static_for_band(target)
            },
        );
        assert_eq!(third, BandWindowAction::Created);
        assert_ne!(window.hwnd(), first_hwnd);
        assert_eq!(created.get(), 2);
        assert_eq!(unsafe { IsWindow(first_hwnd) }, 0);

        let second_hwnd = window.hwnd();
        window.destroy();
        assert!(window.hwnd().is_null());
        assert_eq!(unsafe { IsWindow(second_hwnd) }, 0);
    }

    #[test]
    fn band_aware_window_failure_is_reported_without_stale_hwnd() {
        let class_full = wide_nul("STATIC");
        let class = &class_full[..class_full.len() - 1];
        let mut window = BandAwareWindow::new();
        let action = window.ensure_created_for_host(
            ptr::null_mut(),
            class,
            ptr::null_mut(),
            |_| ptr::null_mut(),
        );
        assert_eq!(action, BandWindowAction::Failed);
        assert!(window.hwnd().is_null());
        assert!(!window.matches_target(window.current_band()));
    }

    #[test]
    fn band_aware_window_drop_destroys_owned_hwnd() {
        let class_full = wide_nul("STATIC");
        let class = &class_full[..class_full.len() - 1];
        let hwnd;
        {
            let mut window = BandAwareWindow::new();
            let action = window.ensure_created_for_host(
                ptr::null_mut(),
                class,
                ptr::null_mut(),
                |target| create_static_for_band(target),
            );
            assert_eq!(action, BandWindowAction::Created);
            hwnd = window.hwnd();
            assert!(!hwnd.is_null());
        }
        assert_eq!(unsafe { IsWindow(hwnd) }, 0);
    }
}
