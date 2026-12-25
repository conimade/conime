#![allow(non_snake_case)]
#![allow(clippy::missing_safety_doc)]

use std::cell::Cell;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicI32, AtomicPtr, Ordering};
use std::sync::Mutex;

use conime_com::*;
use conime_config as config;
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::{
    BOOL, ERROR_CLASS_ALREADY_EXISTS, ERROR_SUCCESS, FreeLibrary, GetLastError, HMODULE, HWND,
    LPARAM, LRESULT, WPARAM,
};
use windows_sys::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows_sys::Win32::System::LibraryLoader::{
    DisableThreadLibraryCalls, GetModuleFileNameW, GetModuleHandleExW, GetProcAddress,
    LoadLibraryExW, LoadLibraryW,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, KEY_WRITE,
    REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW,
    RegDeleteTreeW, RegDeleteValueW, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA,
    GetWindowLongPtrW, RegisterClassExW, SetWindowLongPtrW, UnregisterClassW, WM_NCCREATE,
    WM_NCDESTROY, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_OVERLAPPED,
};

static LIVE_OBJECTS: AtomicI32 = AtomicI32::new(0);
static SHELL_MODULE: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
static RETIRED_MODULES: Mutex<Vec<usize>> = Mutex::new(Vec::new());

const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 0x0000_0002;
const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x0000_0004;
const LOAD_WITH_ALTERED_SEARCH_PATH: u32 = 0x0000_0008;

const PROCESSOR_OFFSET: usize = 0;
const KEY_OFFSET: usize = std::mem::size_of::<usize>();
const THREAD_OFFSET: usize = std::mem::size_of::<usize>() * 2;
const SINK_OFFSET: usize = std::mem::size_of::<usize>() * 3;

type ConimeImplAbiVersionFn = unsafe extern "system" fn() -> u32;
type ConimeImplCreateFn = unsafe extern "system" fn(*mut RawCom) -> HRESULT;
type ConimeImplCanUnloadNowFn = unsafe extern "system" fn() -> HRESULT;
type InstallLayoutOrTipFn = unsafe extern "system" fn(*const u16, u32) -> BOOL;

unsafe fn module_handle() -> HMODULE {
    let stored = SHELL_MODULE.load(Ordering::Relaxed);
    if !stored.is_null() {
        return stored;
    }
    let mut module: HMODULE = ptr::null_mut();
    if GetModuleHandleExW(
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        module_handle as *const u16,
        &mut module,
    ) != 0
    {
        SHELL_MODULE.store(module, Ordering::Relaxed);
    }
    module
}

unsafe fn module_path() -> Vec<u16> {
    let module = module_handle();
    let mut buffer = vec![0u16; 2048];
    let length = GetModuleFileNameW(module, buffer.as_mut_ptr(), buffer.len() as u32);
    if length == 0 || length as usize >= buffer.len() {
        return Vec::new();
    }
    buffer.truncate(length as usize);
    buffer
}

fn shell_directory_from_path(path: &[u16]) -> Vec<u16> {
    match path.iter().rposition(|&c| c == b'\\' as u16 || c == b'/' as u16) {
        Some(index) => path[..index].to_vec(),
        None => Vec::new(),
    }
}

fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn to_wide_nul(text: &str) -> Vec<u16> {
    let mut out = to_wide(text);
    out.push(0);
    out
}

fn guid_to_string(guid: &GUID) -> String {
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        guid.data1,
        guid.data2,
        guid.data3,
        guid.data4[0],
        guid.data4[1],
        guid.data4[2],
        guid.data4[3],
        guid.data4[4],
        guid.data4[5],
        guid.data4[6],
        guid.data4[7]
    )
}

fn lang_id_to_key(langid: u16) -> String {
    format!("0x{:08X}", langid as u32)
}

struct ProfileDefinition {
    langid: u16,
    guid: &'static GUID,
    description: &'static str,
}

fn profiles() -> [ProfileDefinition; 1] {
    [ProfileDefinition {
        langid: 0x0804,
        guid: &PROFILE_GUID_PRC,
        description: "Conime 注音输入法",
    }]
}

fn legacy_profiles() -> [ProfileDefinition; 1] {
    [ProfileDefinition {
        langid: 0x0404,
        guid: &PROFILE_GUID_TAIWAN,
        description: "Conime 注音輸入法",
    }]
}

unsafe fn proc_address(module: HMODULE, name: &[u8]) -> Option<unsafe extern "system" fn() -> isize> {
    GetProcAddress(module, name.as_ptr())
}

unsafe fn can_unload_proc(module: HMODULE) -> Option<ConimeImplCanUnloadNowFn> {
    let p = proc_address(module, b"ConimeImplCanUnloadNow\0")?;
    Some(std::mem::transmute::<
        unsafe extern "system" fn() -> isize,
        ConimeImplCanUnloadNowFn,
    >(p))
}

unsafe fn abi_version_proc(module: HMODULE) -> Option<ConimeImplAbiVersionFn> {
    let p = proc_address(module, b"ConimeImplAbiVersion\0")?;
    Some(std::mem::transmute::<
        unsafe extern "system" fn() -> isize,
        ConimeImplAbiVersionFn,
    >(p))
}

unsafe fn create_impl_proc(module: HMODULE) -> Option<ConimeImplCreateFn> {
    let p = proc_address(module, b"ConimeImplCreate\0")?;
    Some(std::mem::transmute::<
        unsafe extern "system" fn() -> isize,
        ConimeImplCreateFn,
    >(p))
}

// ---------------------------------------------------------------- retired modules

pub unsafe fn cleanup_retired_modules() {
    let pending = {
        let mut lock = match RETIRED_MODULES.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        std::mem::take(&mut *lock)
    };
    if pending.is_empty() {
        return;
    }
    let mut keep = Vec::new();
    for raw in pending {
        if raw == 0 {
            continue;
        }
        let module = raw as HMODULE;
        match can_unload_proc(module) {
            Some(can_unload) => {
                if can_unload() == S_OK {
                    FreeLibrary(module);
                } else {
                    keep.push(raw);
                }
            }
            None => {
                FreeLibrary(module);
            }
        }
    }
    if !keep.is_empty() {
        let mut lock = match RETIRED_MODULES.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        lock.extend(keep);
    }
}

pub fn has_retired_modules() -> bool {
    let lock = match RETIRED_MODULES.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    };
    !lock.is_empty()
}

// ---------------------------------------------------------------- shell state

struct ShellState {
    thread_mgr: RawCom,
    keystroke_mgr: RawCom,
    client_id: TfClientId,
    key_sink_advised: bool,
    thread_sink_cookie: u32,
    active: bool,
    reload_pending: bool,
    current_impl_path: Vec<u16>,
    failed_impl_path: Vec<u16>,
    last_failed_tick: u64,
    impl_module: HMODULE,
    impl_ptr: RawCom,
    watcher: HWND,
}

impl ShellState {
    fn new() -> Self {
        ShellState {
            thread_mgr: ptr::null_mut(),
            keystroke_mgr: ptr::null_mut(),
            client_id: TF_CLIENTID_NULL,
            key_sink_advised: false,
            thread_sink_cookie: TF_INVALID_COOKIE,
            active: false,
            reload_pending: false,
            current_impl_path: Vec::new(),
            failed_impl_path: Vec::new(),
            last_failed_tick: 0,
            impl_module: ptr::null_mut(),
            impl_ptr: ptr::null_mut(),
            watcher: ptr::null_mut(),
        }
    }

    unsafe fn ensure_watcher(&mut self, owner: *mut ShellObject) -> bool {
        if !self.watcher.is_null() {
            return true;
        }
        let class_w = to_wide_nul("ConimeTsfShellWatcherClass");
        let mut wc: WNDCLASSEXW = std::mem::zeroed();
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(watcher_wnd_proc);
        wc.hInstance = module_handle();
        wc.lpszClassName = class_w.as_ptr();
        if RegisterClassExW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return false;
        }
        let title = to_wide_nul("");
        let watcher = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class_w.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            module_handle(),
            owner as *const c_void,
        );
        self.watcher = watcher;
        !watcher.is_null()
    }

    unsafe fn destroy_watcher(&mut self) {
        if !self.watcher.is_null() {
            DestroyWindow(self.watcher);
            self.watcher = ptr::null_mut();
            let class_w = to_wide_nul("ConimeTsfShellWatcherClass");
            UnregisterClassW(class_w.as_ptr(), module_handle());
        }
    }

    unsafe fn read_implementation_file_name() -> Option<Vec<u16>> {
        let subkey = to_wide_nul("Software\\Conime\\IME");
        let value = to_wide_nul("ImplementationDll");
        let mut reg_type: u32 = 0;
        let mut bytes: u32 = 0;
        let status = RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            &mut reg_type,
            ptr::null_mut(),
            &mut bytes,
        );
        if status != ERROR_SUCCESS || bytes == 0 {
            return None;
        }
        let mut buffer = vec![0u16; (bytes as usize + 1) / 2];
        let status = RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            &mut reg_type,
            buffer.as_mut_ptr() as *mut c_void,
            &mut bytes,
        );
        if status != ERROR_SUCCESS {
            return None;
        }
        let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        buffer.truncate(end);
        if buffer.is_empty() {
            return None;
        }
        let text = String::from_utf16_lossy(&buffer);
        if text == "." || text == ".." {
            return None;
        }
        if text.contains('\\') || text.contains('/') || text.contains(':') {
            return None;
        }
        Some(buffer)
    }

    unsafe fn is_file(path: &[u16]) -> bool {
        let mut path_nul = path.to_vec();
        path_nul.push(0);
        let attrs = windows_sys::Win32::Storage::FileSystem::GetFileAttributesW(path_nul.as_ptr());
        attrs != u32::MAX && (attrs & 0x10) == 0
    }

    unsafe fn try_resolve_module_path(
        directory: &[u16],
        name: &[u16],
    ) -> Option<Vec<u16>> {
        if directory.is_empty() || name.is_empty() {
            return None;
        }
        let mut candidate = directory.to_vec();
        candidate.push(b'\\' as u16);
        candidate.extend_from_slice(name);
        if !Self::is_file(&candidate) {
            return None;
        }
        Some(candidate)
    }

    unsafe fn resolve_current_implementation_path() -> Option<Vec<u16>> {
        let directory = shell_directory_from_path(&module_path());
        if directory.is_empty() {
            return None;
        }
        if let Some(name) = Self::read_implementation_file_name() {
            if let Some(path) = Self::try_resolve_module_path(&directory, &name) {
                return Some(path);
            }
        }
        let default_name = to_wide("conime_tsf_impl.dll");
        Self::try_resolve_module_path(&directory, &default_name)
    }

    unsafe fn load_and_activate_impl(
        &mut self,
        path: &[u16],
        module_out: &mut HMODULE,
        impl_out: &mut RawCom,
    ) -> bool {
        *module_out = ptr::null_mut();
        *impl_out = ptr::null_mut();
        let mut path_nul = path.to_vec();
        path_nul.push(0);
        let module = LoadLibraryExW(path_nul.as_ptr(), ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH);
        if module.is_null() {
            return false;
        }
        let abi = abi_version_proc(module);
        let create = create_impl_proc(module);
        let can_unload = can_unload_proc(module);
        if abi.is_none()
            || create.is_none()
            || can_unload.is_none()
            || abi.unwrap()() != CONIME_IMPL_ABI_VERSION
        {
            FreeLibrary(module);
            return false;
        }
        let mut impl_ptr: RawCom = ptr::null_mut();
        let create_fn = create.unwrap();
        let hr = create_fn(&mut impl_ptr);
        if !succeeded(hr) || impl_ptr.is_null() {
            FreeLibrary(module);
            return false;
        }
        let activate_hr = {
            let vt = &*vtbl_of::<IConimeImplVtbl>(impl_ptr);
            (vt.activate)(impl_ptr, self.thread_mgr, self.client_id)
        };
        if !succeeded(activate_hr) {
            com_release(impl_ptr);
            Self::release_module(module);
            return false;
        }
        *module_out = module;
        *impl_out = impl_ptr;
        true
    }

    unsafe fn release_module(module: HMODULE) {
        if module.is_null() {
            return;
        }
        match can_unload_proc(module) {
            Some(can_unload) => {
                if can_unload() == S_OK {
                    FreeLibrary(module);
                } else {
                    let mut lock = match RETIRED_MODULES.lock() {
                        Ok(g) => g,
                        Err(p) => p.into_inner(),
                    };
                    lock.push(module as usize);
                }
            }
            None => {
                FreeLibrary(module);
            }
        }
    }

    unsafe fn deactivate_impl(&mut self) {
        if !self.impl_ptr.is_null() {
            let vt = &*vtbl_of::<IConimeImplVtbl>(self.impl_ptr);
            let _ = (vt.deactivate)(self.impl_ptr);
            com_release(self.impl_ptr);
            self.impl_ptr = ptr::null_mut();
        }
        if !self.impl_module.is_null() {
            let module = self.impl_module;
            self.impl_module = ptr::null_mut();
            Self::release_module(module);
        }
        self.current_impl_path.clear();
    }

    unsafe fn maybe_reload(&mut self) {
        if !self.active || self.impl_ptr.is_null() || !self.reload_pending {
            return;
        }
        let target = match Self::resolve_current_implementation_path() {
            Some(p) => p,
            None => return,
        };
        if config::eq_wide_ignore_case(&target, &self.current_impl_path) {
            self.reload_pending = false;
            self.failed_impl_path.clear();
            self.last_failed_tick = 0;
            return;
        }
        let composing = {
            let vt = &*vtbl_of::<IConimeImplVtbl>(self.impl_ptr);
            (vt.is_composing)(self.impl_ptr) != 0
        };
        if composing {
            return;
        }
        let now = GetTickCount64();
        if !self.failed_impl_path.is_empty()
            && config::eq_wide_ignore_case(&self.failed_impl_path, &target)
            && now.saturating_sub(self.last_failed_tick) < 5000
        {
            return;
        }
        let mut new_module: HMODULE = ptr::null_mut();
        let mut new_impl: RawCom = ptr::null_mut();
        if !self.load_and_activate_impl(&target, &mut new_module, &mut new_impl) {
            self.failed_impl_path = target;
            self.last_failed_tick = now;
            return;
        }
        let old_impl = self.impl_ptr;
        let old_module = self.impl_module;
        self.impl_ptr = new_impl;
        self.impl_module = new_module;
        self.current_impl_path = target;
        self.reload_pending = false;
        self.failed_impl_path.clear();
        self.last_failed_tick = 0;

        if !old_impl.is_null() {
            let vt = &*vtbl_of::<IConimeImplVtbl>(old_impl);
            let _ = (vt.deactivate)(old_impl);
            com_release(old_impl);
        }
        if !old_module.is_null() {
            Self::release_module(old_module);
        }
        cleanup_retired_modules();
    }

    unsafe fn activate_internal(
        &mut self,
        owner: *mut ShellObject,
        thread_mgr: RawCom,
        client_id: TfClientId,
    ) -> HRESULT {
        if self.active {
            self.deactivate();
        }
        if thread_mgr.is_null() {
            return E_INVALIDARG;
        }
        com_add_ref(thread_mgr);
        self.thread_mgr = thread_mgr;
        self.client_id = client_id;
        self.active = true;
        self.ensure_watcher(owner);

        let path = match Self::resolve_current_implementation_path() {
            Some(p) => p,
            None => {
                self.deactivate();
                return E_FAIL;
            }
        };
        let mut module: HMODULE = ptr::null_mut();
        let mut impl_ptr: RawCom = ptr::null_mut();
        if !self.load_and_activate_impl(&path, &mut module, &mut impl_ptr) {
            self.deactivate();
            return E_FAIL;
        }
        self.impl_module = module;
        self.impl_ptr = impl_ptr;
        self.current_impl_path = path;

        let keystroke_mgr = match com_query_interface(thread_mgr, &IID_ITF_KEYSTROKE_MGR) {
            Ok(p) => p,
            Err(hr) => {
                self.deactivate();
                return hr;
            }
        };
        let hr = {
            let vt = &*vtbl_of::<ITfKeystrokeMgrVtbl>(keystroke_mgr);
            (vt.advise_key_event_sink)(keystroke_mgr, client_id, key_ptr(owner), 1)
        };
        if !succeeded(hr) {
            com_release(keystroke_mgr);
            self.deactivate();
            return hr;
        }
        self.keystroke_mgr = keystroke_mgr;
        self.key_sink_advised = true;

        let source = match com_query_interface(thread_mgr, &IID_ITF_SOURCE) {
            Ok(p) => p,
            Err(_) => {
                self.deactivate();
                return E_FAIL;
            }
        };
        let mut cookie: u32 = TF_INVALID_COOKIE;
        let hr = {
            let vt = &*vtbl_of::<ITfSourceVtbl>(source);
            (vt.advise_sink)(source, &IID_ITF_THREADMGR_EVENT_SINK, thread_ptr(owner), &mut cookie)
        };
        if succeeded(hr) {
            self.thread_sink_cookie = cookie;
        } else {
            self.thread_sink_cookie = TF_INVALID_COOKIE;
        }
        com_release(source);
        S_OK
    }

    unsafe fn deactivate(&mut self) -> HRESULT {
        if !self.active && self.thread_mgr.is_null() && self.impl_ptr.is_null() {
            return S_OK;
        }
        self.active = false;
        self.deactivate_impl();
        self.reload_pending = false;
        self.failed_impl_path.clear();
        self.last_failed_tick = 0;

        if self.key_sink_advised
            && !self.keystroke_mgr.is_null()
            && self.client_id != TF_CLIENTID_NULL
        {
            let vt = &*vtbl_of::<ITfKeystrokeMgrVtbl>(self.keystroke_mgr);
            let _ = (vt.unadvise_key_event_sink)(self.keystroke_mgr, self.client_id);
        }
        self.key_sink_advised = false;
        if !self.keystroke_mgr.is_null() {
            com_release(self.keystroke_mgr);
            self.keystroke_mgr = ptr::null_mut();
        }

        if !self.thread_mgr.is_null() && self.thread_sink_cookie != TF_INVALID_COOKIE {
            if let Ok(source) = com_query_interface(self.thread_mgr, &IID_ITF_SOURCE) {
                let vt = &*vtbl_of::<ITfSourceVtbl>(source);
                let _ = (vt.unadvise_sink)(source, self.thread_sink_cookie);
                com_release(source);
            }
        }
        self.thread_sink_cookie = TF_INVALID_COOKIE;
        self.destroy_watcher();
        if !self.thread_mgr.is_null() {
            com_release(self.thread_mgr);
            self.thread_mgr = ptr::null_mut();
        }
        self.client_id = TF_CLIENTID_NULL;
        cleanup_retired_modules();
        S_OK
    }

    unsafe fn handle_settings_changed(&mut self, owner: *mut ShellObject) {
        if !self.active {
            return;
        }
        self.reload_pending = true;
        self.failed_impl_path.clear();
        self.last_failed_tick = 0;
        self.maybe_reload();
        let _ = owner;
    }

    unsafe fn request_reload_check(&mut self) {
        if !self.active {
            return;
        }
        self.reload_pending = true;
    }

    unsafe fn on_set_focus(&mut self, foreground: BOOL) -> HRESULT {
        self.request_reload_check();
        self.maybe_reload();
        if !self.active || self.impl_ptr.is_null() {
            return S_OK;
        }
        let vt = &*vtbl_of::<IConimeImplVtbl>(self.impl_ptr);
        (vt.on_set_focus)(self.impl_ptr, foreground)
    }

    unsafe fn on_test_key_down(
        &mut self,
        context: RawCom,
        wparam: WPARAM,
        lparam: LPARAM,
        eaten: *mut BOOL,
    ) -> HRESULT {
        if eaten.is_null() {
            return E_POINTER;
        }
        *eaten = 0;
        if !self.active || self.impl_ptr.is_null() {
            return S_OK;
        }
        let vt = &*vtbl_of::<IConimeImplVtbl>(self.impl_ptr);
        (vt.on_test_key_down)(self.impl_ptr, context, wparam, lparam, eaten)
    }

    unsafe fn on_test_key_up(
        &mut self,
        context: RawCom,
        wparam: WPARAM,
        lparam: LPARAM,
        eaten: *mut BOOL,
    ) -> HRESULT {
        if eaten.is_null() {
            return E_POINTER;
        }
        *eaten = 0;
        if !self.active || self.impl_ptr.is_null() {
            return S_OK;
        }
        let vt = &*vtbl_of::<IConimeImplVtbl>(self.impl_ptr);
        (vt.on_test_key_up)(self.impl_ptr, context, wparam, lparam, eaten)
    }

    unsafe fn on_key_down(
        &mut self,
        context: RawCom,
        wparam: WPARAM,
        lparam: LPARAM,
        eaten: *mut BOOL,
    ) -> HRESULT {
        if eaten.is_null() {
            return E_POINTER;
        }
        *eaten = 0;
        self.request_reload_check();
        self.maybe_reload();
        if !self.active || self.impl_ptr.is_null() {
            return S_OK;
        }
        let vt = &*vtbl_of::<IConimeImplVtbl>(self.impl_ptr);
        (vt.on_key_down)(self.impl_ptr, context, wparam, lparam, eaten)
    }

    unsafe fn on_key_up(
        &mut self,
        context: RawCom,
        wparam: WPARAM,
        lparam: LPARAM,
        eaten: *mut BOOL,
    ) -> HRESULT {
        if eaten.is_null() {
            return E_POINTER;
        }
        *eaten = 0;
        if !self.active || self.impl_ptr.is_null() {
            return S_OK;
        }
        let vt = &*vtbl_of::<IConimeImplVtbl>(self.impl_ptr);
        let hr = (vt.on_key_up)(self.impl_ptr, context, wparam, lparam, eaten);
        if self.reload_pending {
            self.maybe_reload();
        }
        hr
    }

    unsafe fn on_preserved_key(
        &mut self,
        context: RawCom,
        guid: *const GUID,
        eaten: *mut BOOL,
    ) -> HRESULT {
        if eaten.is_null() {
            return E_POINTER;
        }
        *eaten = 0;
        if !self.active || self.impl_ptr.is_null() {
            return S_OK;
        }
        let vt = &*vtbl_of::<IConimeImplVtbl>(self.impl_ptr);
        (vt.on_preserved_key)(self.impl_ptr, context, guid, eaten)
    }

    unsafe fn on_init_document_mgr(&mut self, document_mgr: RawCom) -> HRESULT {
        if !self.active || self.impl_ptr.is_null() {
            return S_OK;
        }
        let vt = &*vtbl_of::<IConimeImplVtbl>(self.impl_ptr);
        (vt.on_init_document_mgr)(self.impl_ptr, document_mgr)
    }

    unsafe fn on_uninit_document_mgr(&mut self, document_mgr: RawCom) -> HRESULT {
        if !self.active || self.impl_ptr.is_null() {
            return S_OK;
        }
        let vt = &*vtbl_of::<IConimeImplVtbl>(self.impl_ptr);
        (vt.on_uninit_document_mgr)(self.impl_ptr, document_mgr)
    }

    unsafe fn on_thread_set_focus(&mut self, focus: RawCom, previous: RawCom) -> HRESULT {
        if !self.active || self.impl_ptr.is_null() {
            return S_OK;
        }
        let vt = &*vtbl_of::<IConimeImplVtbl>(self.impl_ptr);
        (vt.on_thread_set_focus)(self.impl_ptr, focus, previous)
    }

    unsafe fn on_push_context(&mut self, context: RawCom) -> HRESULT {
        if !self.active || self.impl_ptr.is_null() {
            return S_OK;
        }
        let vt = &*vtbl_of::<IConimeImplVtbl>(self.impl_ptr);
        (vt.on_push_context)(self.impl_ptr, context)
    }

    unsafe fn on_pop_context(&mut self, context: RawCom) -> HRESULT {
        if !self.active || self.impl_ptr.is_null() {
            return S_OK;
        }
        let vt = &*vtbl_of::<IConimeImplVtbl>(self.impl_ptr);
        (vt.on_pop_context)(self.impl_ptr, context)
    }

    unsafe fn on_composition_terminated(&mut self, ec: TfEditCookie, composition: RawCom) -> HRESULT {
        if !self.active || self.impl_ptr.is_null() {
            return S_OK;
        }
        let vt = &*vtbl_of::<IConimeImplVtbl>(self.impl_ptr);
        (vt.on_composition_terminated)(self.impl_ptr, ec, composition)
    }
}

#[repr(C)]
struct ShellObject {
    proc_vtbl: *const ITfTextInputProcessorExVtbl,
    key_vtbl: *const ITfKeyEventSinkVtbl,
    thread_vtbl: *const ITfThreadMgrEventSinkVtbl,
    sink_vtbl: *const ITfCompositionSinkVtbl,
    refs: Cell<u32>,
    state: std::cell::UnsafeCell<ShellState>,
}

impl ShellObject {
    unsafe fn state(&self) -> &mut ShellState {
        &mut *self.state.get()
    }
}

fn key_ptr(object: *mut ShellObject) -> RawCom {
    (object as *mut u8).wrapping_add(KEY_OFFSET) as RawCom
}

fn thread_ptr(object: *mut ShellObject) -> RawCom {
    (object as *mut u8).wrapping_add(THREAD_OFFSET) as RawCom
}

fn shell_sink_ptr(object: *mut ShellObject) -> RawCom {
    (object as *mut u8).wrapping_add(SINK_OFFSET) as RawCom
}

unsafe fn object_from_offset(this: RawCom, offset: usize) -> *mut ShellObject {
    (this as *mut u8).sub(offset) as *mut ShellObject
}

unsafe fn add_ref_shell(object: *mut ShellObject) -> u32 {
    if object.is_null() {
        return 0;
    }
    let count = (*object).refs.get().wrapping_add(1);
    (*object).refs.set(count);
    count
}

unsafe fn release_shell(object: *mut ShellObject) -> u32 {
    if object.is_null() {
        return 0;
    }
    let current = (*object).refs.get();
    if current == 0 {
        return 0;
    }
    let count = current - 1;
    (*object).refs.set(count);
    if count == 0 {
        (*object).state().deactivate();
        LIVE_OBJECTS.fetch_sub(1, Ordering::SeqCst);
        drop(Box::from_raw(object));
    }
    count
}

unsafe extern "system" fn watcher_wnd_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        let create = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
    }
    let raw = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if raw != 0 {
        let object = raw as *mut ShellObject;
        if !object.is_null() {
            let state = (*object).state();
            let settings_message = config::settings_changed_message();
            if settings_message != 0 && message == settings_message {
                state.handle_settings_changed(object);
                return 0;
            }
            if message == WM_NCDESTROY {
                if state.watcher == hwnd {
                    state.watcher = ptr::null_mut();
                }
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
        }
    }
    DefWindowProcW(hwnd, message, wparam, lparam)
}

unsafe fn shell_query_interface_raw(
    this: RawCom,
    riid: *const GUID,
    ppv: *mut RawCom,
) -> HRESULT {
    shell_query_interface_at(this, PROCESSOR_OFFSET, riid, ppv)
}

unsafe fn shell_query_interface_at(
    this: RawCom,
    offset: usize,
    riid: *const GUID,
    ppv: *mut RawCom,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = ptr::null_mut();
    if riid.is_null() {
        return E_POINTER;
    }
    let iid = &*riid;
    let object = object_from_offset(this, offset);
    if guid_eq(iid, &IID_IUNKNOWN)
        || guid_eq(iid, &IID_ITF_TEXT_INPUT_PROCESSOR_EX)
        || guid_eq(iid, &IID_ITF_TEXT_INPUT_PROCESSOR)
    {
        add_ref_shell(object);
        *ppv = object as RawCom;
        S_OK
    } else if guid_eq(iid, &IID_ITF_KEY_EVENT_SINK) {
        add_ref_shell(object);
        *ppv = key_ptr(object);
        S_OK
    } else if guid_eq(iid, &IID_ITF_THREADMGR_EVENT_SINK) {
        add_ref_shell(object);
        *ppv = thread_ptr(object);
        S_OK
    } else if guid_eq(iid, &IID_ITF_COMPOSITION_SINK) {
        add_ref_shell(object);
        *ppv = shell_sink_ptr(object);
        S_OK
    } else {
        E_NOINTERFACE
    }
}

unsafe extern "system" fn shell_qi(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT {
    shell_query_interface_at(this, PROCESSOR_OFFSET, riid, ppv)
}

unsafe extern "system" fn shell_key_qi(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT {
    shell_query_interface_at(this, KEY_OFFSET, riid, ppv)
}

unsafe extern "system" fn shell_thread_qi(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT {
    shell_query_interface_at(this, THREAD_OFFSET, riid, ppv)
}

unsafe extern "system" fn shell_sink_qi(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT {
    shell_query_interface_at(this, SINK_OFFSET, riid, ppv)
}

unsafe extern "system" fn shell_add_ref(this: RawCom) -> u32 {
    add_ref_shell(object_from_offset(this, PROCESSOR_OFFSET))
}

unsafe extern "system" fn shell_release(this: RawCom) -> u32 {
    release_shell(object_from_offset(this, PROCESSOR_OFFSET))
}

unsafe extern "system" fn shell_key_add_ref(this: RawCom) -> u32 {
    add_ref_shell(object_from_offset(this, KEY_OFFSET))
}

unsafe extern "system" fn shell_key_release(this: RawCom) -> u32 {
    release_shell(object_from_offset(this, KEY_OFFSET))
}

unsafe extern "system" fn shell_thread_add_ref(this: RawCom) -> u32 {
    add_ref_shell(object_from_offset(this, THREAD_OFFSET))
}

unsafe extern "system" fn shell_thread_release(this: RawCom) -> u32 {
    release_shell(object_from_offset(this, THREAD_OFFSET))
}

unsafe extern "system" fn shell_sink_add_ref(this: RawCom) -> u32 {
    add_ref_shell(object_from_offset(this, SINK_OFFSET))
}

unsafe extern "system" fn shell_sink_release(this: RawCom) -> u32 {
    release_shell(object_from_offset(this, SINK_OFFSET))
}

unsafe extern "system" fn shell_activate(
    this: RawCom,
    thread_mgr: RawCom,
    client_id: TfClientId,
) -> HRESULT {
    let object = object_from_offset(this, PROCESSOR_OFFSET);
    (*object).state().activate_internal(object, thread_mgr, client_id)
}

unsafe extern "system" fn shell_deactivate(this: RawCom) -> HRESULT {
    let object = object_from_offset(this, PROCESSOR_OFFSET);
    (*object).state().deactivate()
}

unsafe extern "system" fn shell_activate_ex(
    this: RawCom,
    thread_mgr: RawCom,
    client_id: TfClientId,
    _flags: u32,
) -> HRESULT {
    let object = object_from_offset(this, PROCESSOR_OFFSET);
    (*object).state().activate_internal(object, thread_mgr, client_id)
}

// ---------------------------------------------------------------- ITfKeyEventSink

unsafe extern "system" fn key_on_set_focus(this: RawCom, foreground: BOOL) -> HRESULT {
    let object = object_from_offset(this, KEY_OFFSET);
    (*object).state().on_set_focus(foreground)
}

unsafe extern "system" fn key_on_test_key_down(
    this: RawCom,
    context: RawCom,
    wparam: WPARAM,
    lparam: LPARAM,
    eaten: *mut BOOL,
) -> HRESULT {
    let object = object_from_offset(this, KEY_OFFSET);
    (*object).state().on_test_key_down(context, wparam, lparam, eaten)
}

unsafe extern "system" fn key_on_test_key_up(
    this: RawCom,
    context: RawCom,
    wparam: WPARAM,
    lparam: LPARAM,
    eaten: *mut BOOL,
) -> HRESULT {
    let object = object_from_offset(this, KEY_OFFSET);
    (*object).state().on_test_key_up(context, wparam, lparam, eaten)
}

unsafe extern "system" fn key_on_key_down(
    this: RawCom,
    context: RawCom,
    wparam: WPARAM,
    lparam: LPARAM,
    eaten: *mut BOOL,
) -> HRESULT {
    let object = object_from_offset(this, KEY_OFFSET);
    (*object).state().on_key_down(context, wparam, lparam, eaten)
}

unsafe extern "system" fn key_on_key_up(
    this: RawCom,
    context: RawCom,
    wparam: WPARAM,
    lparam: LPARAM,
    eaten: *mut BOOL,
) -> HRESULT {
    let object = object_from_offset(this, KEY_OFFSET);
    (*object).state().on_key_up(context, wparam, lparam, eaten)
}

unsafe extern "system" fn key_on_preserved_key(
    this: RawCom,
    context: RawCom,
    guid: *const GUID,
    eaten: *mut BOOL,
) -> HRESULT {
    let object = object_from_offset(this, KEY_OFFSET);
    (*object).state().on_preserved_key(context, guid, eaten)
}

static KEY_VTBL: ITfKeyEventSinkVtbl = ITfKeyEventSinkVtbl {
    query_interface: shell_key_qi,
    add_ref: shell_key_add_ref,
    release: shell_key_release,
    on_set_focus: key_on_set_focus,
    on_test_key_down: key_on_test_key_down,
    on_test_key_up: key_on_test_key_up,
    on_key_down: key_on_key_down,
    on_key_up: key_on_key_up,
    on_preserved_key: key_on_preserved_key,
};

// ---------------------------------------------------------------- ITfThreadMgrEventSink

unsafe extern "system" fn thread_on_init_document_mgr(
    this: RawCom,
    document_mgr: RawCom,
) -> HRESULT {
    let object = object_from_offset(this, THREAD_OFFSET);
    (*object).state().on_init_document_mgr(document_mgr)
}

unsafe extern "system" fn thread_on_uninit_document_mgr(
    this: RawCom,
    document_mgr: RawCom,
) -> HRESULT {
    let object = object_from_offset(this, THREAD_OFFSET);
    (*object).state().on_uninit_document_mgr(document_mgr)
}

unsafe extern "system" fn thread_on_set_focus(
    this: RawCom,
    focus: RawCom,
    previous: RawCom,
) -> HRESULT {
    let object = object_from_offset(this, THREAD_OFFSET);
    (*object).state().on_thread_set_focus(focus, previous)
}

unsafe extern "system" fn thread_on_push_context(this: RawCom, context: RawCom) -> HRESULT {
    let object = object_from_offset(this, THREAD_OFFSET);
    (*object).state().on_push_context(context)
}

unsafe extern "system" fn thread_on_pop_context(this: RawCom, context: RawCom) -> HRESULT {
    let object = object_from_offset(this, THREAD_OFFSET);
    (*object).state().on_pop_context(context)
}

static THREAD_VTBL: ITfThreadMgrEventSinkVtbl = ITfThreadMgrEventSinkVtbl {
    query_interface: shell_thread_qi,
    add_ref: shell_thread_add_ref,
    release: shell_thread_release,
    on_init_document_mgr: thread_on_init_document_mgr,
    on_uninit_document_mgr: thread_on_uninit_document_mgr,
    on_set_focus: thread_on_set_focus,
    on_push_context: thread_on_push_context,
    on_pop_context: thread_on_pop_context,
};

// ---------------------------------------------------------------- ITfCompositionSink

unsafe extern "system" fn shell_sink_on_composition_terminated(
    this: RawCom,
    ec: TfEditCookie,
    composition: RawCom,
) -> HRESULT {
    let object = object_from_offset(this, SINK_OFFSET);
    (*object)
        .state()
        .on_composition_terminated(ec, composition)
}

static SHELL_SINK_VTBL: ITfCompositionSinkVtbl = ITfCompositionSinkVtbl {
    query_interface: shell_sink_qi,
    add_ref: shell_sink_add_ref,
    release: shell_sink_release,
    on_composition_terminated: shell_sink_on_composition_terminated,
};

// ---------------------------------------------------------------- ITfTextInputProcessorEx

static PROCESSOR_VTBL: ITfTextInputProcessorExVtbl = ITfTextInputProcessorExVtbl {
    query_interface: shell_qi,
    add_ref: shell_add_ref,
    release: shell_release,
    activate: shell_activate,
    deactivate: shell_deactivate,
    activate_ex: shell_activate_ex,
};

// ---------------------------------------------------------------- ClassFactory

#[repr(C)]
struct ClassFactory {
    vtbl: *const IClassFactoryVtbl,
    refs: Cell<u32>,
}

unsafe extern "system" fn factory_qi(
    this: RawCom,
    riid: *const GUID,
    ppv: *mut RawCom,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = ptr::null_mut();
    if riid.is_null() {
        return E_POINTER;
    }
    let iid = &*riid;
    if guid_eq(iid, &IID_IUNKNOWN) || guid_eq(iid, &IID_ICLASSFACTORY) {
        let factory = this as *mut ClassFactory;
        (*factory).refs.set((*factory).refs.get() + 1);
        *ppv = this;
        S_OK
    } else {
        E_NOINTERFACE
    }
}

unsafe extern "system" fn factory_add_ref(this: RawCom) -> u32 {
    let factory = this as *mut ClassFactory;
    let count = (*factory).refs.get() + 1;
    (*factory).refs.set(count);
    count
}

unsafe extern "system" fn factory_release(this: RawCom) -> u32 {
    let factory = this as *mut ClassFactory;
    let current = (*factory).refs.get();
    if current == 0 {
        return 0;
    }
    let count = current - 1;
    (*factory).refs.set(count);
    if count == 0 {
        LIVE_OBJECTS.fetch_sub(1, Ordering::SeqCst);
        drop(Box::from_raw(factory));
    }
    count
}

unsafe extern "system" fn factory_create_instance(
    _this: RawCom,
    outer: RawCom,
    riid: *const GUID,
    ppv: *mut RawCom,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = ptr::null_mut();
    if !outer.is_null() {
        return CLASS_E_NOAGGREGATION;
    }
    let object = Box::into_raw(Box::new(ShellObject {
        proc_vtbl: &PROCESSOR_VTBL,
        key_vtbl: &KEY_VTBL,
        thread_vtbl: &THREAD_VTBL,
        sink_vtbl: &SHELL_SINK_VTBL,
        refs: Cell::new(1),
        state: std::cell::UnsafeCell::new(ShellState::new()),
    }));
    LIVE_OBJECTS.fetch_add(1, Ordering::SeqCst);
    let hr = shell_query_interface_raw(object as RawCom, riid, ppv);
    release_shell(object);
    hr
}

unsafe extern "system" fn factory_lock_server(_this: RawCom, lock: BOOL) -> HRESULT {
    if lock != 0 {
        LIVE_OBJECTS.fetch_add(1, Ordering::SeqCst);
    } else {
        LIVE_OBJECTS.fetch_sub(1, Ordering::SeqCst);
    }
    S_OK
}

static FACTORY_VTBL: IClassFactoryVtbl = IClassFactoryVtbl {
    query_interface: factory_qi,
    add_ref: factory_add_ref,
    release: factory_release,
    create_instance: factory_create_instance,
    lock_server: factory_lock_server,
};

// ---------------------------------------------------------------- registration helpers

unsafe fn create_com(clsid: &GUID, iid: &GUID) -> Result<RawCom, HRESULT> {
    let mut out: RawCom = ptr::null_mut();
    let hr = CoCreateInstance(
        clsid as *const GUID,
        ptr::null_mut(),
        CLSCTX_INPROC_SERVER,
        iid as *const GUID,
        &mut out,
    );
    if succeeded(hr) && !out.is_null() {
        Ok(out)
    } else if !succeeded(hr) {
        Err(hr)
    } else {
        Err(E_FAIL)
    }
}

unsafe fn set_reg_string(root: HKEY, subkey: &str, name: Option<&str>, value: &str) -> bool {
    let subkey_w = to_wide_nul(subkey);
    let name_w = name.map(to_wide_nul);
    let value_w = to_wide_nul(value);
    let mut key: HKEY = ptr::null_mut();
    if RegCreateKeyExW(
        root,
        subkey_w.as_ptr(),
        0,
        ptr::null(),
        REG_OPTION_NON_VOLATILE,
        KEY_WRITE,
        ptr::null(),
        &mut key,
        ptr::null_mut(),
    ) != ERROR_SUCCESS
    {
        return false;
    }
    let name_ptr = match &name_w {
        Some(v) => v.as_ptr(),
        None => ptr::null(),
    };
    let result = RegSetValueExW(
        key,
        name_ptr,
        0,
        REG_SZ,
        value_w.as_ptr() as *const u8,
        (value_w.len() * std::mem::size_of::<u16>()) as u32,
    );
    RegCloseKey(key);
    result == ERROR_SUCCESS
}

unsafe fn set_reg_dword(root: HKEY, subkey: &str, name: &str, value: u32) -> bool {
    let subkey_w = to_wide_nul(subkey);
    let name_w = to_wide_nul(name);
    let mut key: HKEY = ptr::null_mut();
    if RegCreateKeyExW(
        root,
        subkey_w.as_ptr(),
        0,
        ptr::null(),
        REG_OPTION_NON_VOLATILE,
        KEY_WRITE,
        ptr::null(),
        &mut key,
        ptr::null_mut(),
    ) != ERROR_SUCCESS
    {
        return false;
    }
    let result = RegSetValueExW(
        key,
        name_w.as_ptr(),
        0,
        REG_DWORD,
        &value as *const u32 as *const u8,
        std::mem::size_of::<u32>() as u32,
    );
    RegCloseKey(key);
    result == ERROR_SUCCESS
}

unsafe fn delete_key_tree(root: HKEY, subkey: &str) {
    let subkey_w = to_wide_nul(subkey);
    RegDeleteTreeW(root, subkey_w.as_ptr());
}

fn clsid_key() -> String {
    format!("SOFTWARE\\Classes\\CLSID\\{}", guid_to_string(&CLSID_CONIME_TEXT_SERVICE))
}

fn tip_key() -> String {
    format!(
        "SOFTWARE\\Microsoft\\CTF\\TIP\\{}",
        guid_to_string(&CLSID_CONIME_TEXT_SERVICE)
    )
}

unsafe fn register_com_keys(dll_path: &[u16]) -> HRESULT {
    if dll_path.is_empty() {
        return E_FAIL;
    }
    let path_str = String::from_utf16_lossy(dll_path);
    let clsid = clsid_key();
    let inproc = format!("{}\\InprocServer32", clsid);
    if !set_reg_string(
        HKEY_LOCAL_MACHINE,
        &clsid,
        None,
        "Conime Zhuyin Text Service",
    ) || !set_reg_string(HKEY_LOCAL_MACHINE, &inproc, None, &path_str)
        || !set_reg_string(
            HKEY_LOCAL_MACHINE,
            &inproc,
            Some("ThreadingModel"),
            "Apartment",
        )
    {
        delete_key_tree(HKEY_LOCAL_MACHINE, &clsid);
        return E_FAIL;
    }
    S_OK
}

fn profile_install_string(profile: &ProfileDefinition) -> String {
    format!(
        "0x{:04X}:{}{}",
        profile.langid as u32,
        guid_to_string(&CLSID_CONIME_TEXT_SERVICE),
        guid_to_string(profile.guid)
    )
}

fn profile_user_value_name(profile: &ProfileDefinition) -> String {
    format!(
        "{:04X}:{}{}",
        profile.langid as u32,
        guid_to_string(&CLSID_CONIME_TEXT_SERVICE),
        guid_to_string(profile.guid)
    )
}

unsafe fn call_install_layout_or_tip(profile_list: &str, flags: u32) -> bool {
    let list_w = to_wide_nul(profile_list);
    let input_name = to_wide_nul("input.dll");
    let input = LoadLibraryW(input_name.as_ptr());
    if input.is_null() {
        return false;
    }
    let mut ok = false;
    if let Some(p) = proc_address(input, b"InstallLayoutOrTip\0") {
        let install: InstallLayoutOrTipFn = std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            InstallLayoutOrTipFn,
        >(p);
        ok = install(list_w.as_ptr(), flags) != 0;
    }
    FreeLibrary(input);
    ok
}

unsafe fn delete_user_profile_value(value_name: &str) {
    let base = to_wide_nul("Control Panel\\International\\User Profile");
    let mut languages: HKEY = ptr::null_mut();
    if RegOpenKeyExW(
        HKEY_CURRENT_USER,
        base.as_ptr(),
        0,
        KEY_READ,
        &mut languages,
    ) != ERROR_SUCCESS
    {
        return;
    }
    let value_w = to_wide_nul(value_name);
    let mut index: u32 = 0;
    loop {
        let mut subkey = [0u16; 128];
        let mut length = subkey.len() as u32;
        let status = RegEnumKeyExW(
            languages,
            index,
            subkey.as_mut_ptr(),
            &mut length,
            ptr::null(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        );
        if status != ERROR_SUCCESS {
            break;
        }
        let name = String::from_utf16_lossy(&subkey[..length as usize]);
        let language_key = to_wide_nul(&format!(
            "Control Panel\\International\\User Profile\\{}",
            name
        ));
        let mut language: HKEY = ptr::null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            language_key.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut language,
        ) == ERROR_SUCCESS
        {
            RegDeleteValueW(language, value_w.as_ptr());
            RegCloseKey(language);
        }
        index += 1;
    }
    RegCloseKey(languages);
}

unsafe fn remove_legacy_user_profiles() {
    let tip = tip_key();
    for profile in legacy_profiles().iter() {
        call_install_layout_or_tip(&profile_install_string(profile), 1);
        delete_user_profile_value(&profile_user_value_name(profile));
        delete_key_tree(
            HKEY_CURRENT_USER,
            &format!(
                "{}\\LanguageProfile\\{}",
                tip,
                lang_id_to_key(profile.langid)
            ),
        );
    }
}

unsafe fn remove_legacy_machine_profiles(
    profiles_ptr: RawCom,
    profile_mgr: Option<RawCom>,
) {
    let tip = tip_key();
    for profile in legacy_profiles().iter() {
        if let Some(pm) = profile_mgr {
            let vt = &*vtbl_of::<ITfInputProcessorProfileMgrVtbl>(pm);
            let _ = (vt.unregister_profile)(
                pm,
                &CLSID_CONIME_TEXT_SERVICE,
                profile.langid,
                profile.guid as *const GUID,
                0,
            );
        }
        if !profiles_ptr.is_null() {
            let vt = &*vtbl_of::<ITfInputProcessorProfilesVtbl>(profiles_ptr);
            let _ = (vt.remove_language_profile)(
                profiles_ptr,
                &CLSID_CONIME_TEXT_SERVICE,
                profile.langid,
                profile.guid as *const GUID,
            );
        }
        delete_key_tree(
            HKEY_LOCAL_MACHINE,
            &format!(
                "{}\\LanguageProfile\\{}",
                tip,
                lang_id_to_key(profile.langid)
            ),
        );
    }
}

unsafe fn register_user_profiles() -> HRESULT {
    remove_legacy_user_profiles();
    for profile in profiles().iter() {
        call_install_layout_or_tip(&profile_install_string(profile), 0);
    }
    let profiles_ptr = match create_com(
        &CLSID_TF_INPUT_PROCESSOR_PROFILES,
        &IID_ITF_INPUT_PROCESSOR_PROFILES,
    ) {
        Ok(p) => p,
        Err(hr) => return hr,
    };
    let tip = tip_key();
    for profile in profiles().iter() {
        let vt = &*vtbl_of::<ITfInputProcessorProfilesVtbl>(profiles_ptr);
        let _ = (vt.enable_language_profile)(
            profiles_ptr,
            &CLSID_CONIME_TEXT_SERVICE,
            profile.langid,
            profile.guid as *const GUID,
            1,
        );
        let profile_key = format!(
            "{}\\LanguageProfile\\{}\\{}",
            tip,
            lang_id_to_key(profile.langid),
            guid_to_string(profile.guid)
        );
        set_reg_dword(HKEY_CURRENT_USER, &profile_key, "Enable", 1);
    }
    com_release(profiles_ptr);
    S_OK
}

unsafe fn unregister_user_profiles() -> HRESULT {
    for profile in profiles().iter() {
        call_install_layout_or_tip(&profile_install_string(profile), 1);
    }
    for profile in legacy_profiles().iter() {
        call_install_layout_or_tip(&profile_install_string(profile), 1);
    }
    delete_key_tree(HKEY_CURRENT_USER, &tip_key());
    S_OK
}

unsafe fn register_tsf_profiles(icon_path: &[u16]) -> HRESULT {
    let profiles_ptr = match create_com(
        &CLSID_TF_INPUT_PROCESSOR_PROFILES,
        &IID_ITF_INPUT_PROCESSOR_PROFILES,
    ) {
        Ok(p) => p,
        Err(hr) => return hr,
    };
    let hr = {
        let vt = &*vtbl_of::<ITfInputProcessorProfilesVtbl>(profiles_ptr);
        (vt.register)(profiles_ptr, &CLSID_CONIME_TEXT_SERVICE)
    };
    if !succeeded(hr) {
        com_release(profiles_ptr);
        return hr;
    }

    if let Ok(category_mgr) = create_com(&CLSID_TF_CATEGORY_MGR, &IID_ITF_CATEGORY_MGR) {
        let vt = &*vtbl_of::<ITfCategoryMgrVtbl>(category_mgr);
        for category in [
            &GUID_TFCAT_TIP_KEYBOARD,
            &GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
            &GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT,
            &GUID_TFCAT_TIPCAP_INPUTMODECOMPARTMENT,
        ] {
            let _ = (vt.register_category)(
                category_mgr,
                &CLSID_CONIME_TEXT_SERVICE,
                category,
                &CLSID_CONIME_TEXT_SERVICE,
            );
        }
        com_release(category_mgr);
    }

    let profile_mgr = create_com(
        &CLSID_TF_INPUT_PROCESSOR_PROFILES,
        &IID_ITF_INPUT_PROCESSOR_PROFILE_MGR,
    )
    .ok();

    for profile in profiles().iter() {
        let desc_w = to_wide(profile.description);
        let mut registered = false;
        if let Some(pm) = profile_mgr {
            let vt = &*vtbl_of::<ITfInputProcessorProfileMgrVtbl>(pm);
            let profile_hr = (vt.register_profile)(
                pm,
                &CLSID_CONIME_TEXT_SERVICE,
                profile.langid,
                profile.guid as *const GUID,
                desc_w.as_ptr(),
                desc_w.len() as u32,
                icon_path.as_ptr(),
                icon_path.len() as u32,
                0,
                ptr::null_mut(),
                0,
                0,
                0,
            );
            registered = succeeded(profile_hr);
        }
        if !registered {
            let vt = &*vtbl_of::<ITfInputProcessorProfilesVtbl>(profiles_ptr);
            let legacy_hr = (vt.add_language_profile)(
                profiles_ptr,
                &CLSID_CONIME_TEXT_SERVICE,
                profile.langid,
                profile.guid as *const GUID,
                desc_w.as_ptr(),
                desc_w.len() as u32,
                icon_path.as_ptr(),
                icon_path.len() as u32,
                0,
            );
            registered = succeeded(legacy_hr);
        }
        if !registered {
            com_release(profiles_ptr);
            if let Some(pm) = profile_mgr {
                com_release(pm);
            }
            return E_FAIL;
        }
    }

    let tip = tip_key();
    set_reg_dword(HKEY_LOCAL_MACHINE, &tip, "Enable", 1);
    for profile in profiles().iter() {
        let profile_key = format!(
            "{}\\LanguageProfile\\{}\\{}",
            tip,
            lang_id_to_key(profile.langid),
            guid_to_string(profile.guid)
        );
        set_reg_string(
            HKEY_LOCAL_MACHINE,
            &profile_key,
            Some("Description"),
            profile.description,
        );
        set_reg_dword(HKEY_LOCAL_MACHINE, &profile_key, "Enable", 1);
    }
    remove_legacy_machine_profiles(profiles_ptr, profile_mgr);
    if let Some(pm) = profile_mgr {
        com_release(pm);
    }
    com_release(profiles_ptr);
    S_OK
}

unsafe fn unregister_tsf_profiles() -> HRESULT {
    let profiles_ptr = create_com(
        &CLSID_TF_INPUT_PROCESSOR_PROFILES,
        &IID_ITF_INPUT_PROCESSOR_PROFILES,
    )
    .ok();
    let profile_mgr = create_com(
        &CLSID_TF_INPUT_PROCESSOR_PROFILES,
        &IID_ITF_INPUT_PROCESSOR_PROFILE_MGR,
    )
    .ok();

    for profile in profiles().iter() {
        if let Some(pm) = profile_mgr {
            let vt = &*vtbl_of::<ITfInputProcessorProfileMgrVtbl>(pm);
            let _ = (vt.unregister_profile)(
                pm,
                &CLSID_CONIME_TEXT_SERVICE,
                profile.langid,
                profile.guid as *const GUID,
                0,
            );
        } else if let Some(p) = profiles_ptr {
            let vt = &*vtbl_of::<ITfInputProcessorProfilesVtbl>(p);
            let _ = (vt.remove_language_profile)(
                p,
                &CLSID_CONIME_TEXT_SERVICE,
                profile.langid,
                profile.guid as *const GUID,
            );
        }
    }
    remove_legacy_machine_profiles(
        profiles_ptr.unwrap_or(ptr::null_mut()),
        profile_mgr,
    );

    if let Ok(category_mgr) = create_com(&CLSID_TF_CATEGORY_MGR, &IID_ITF_CATEGORY_MGR) {
        let vt = &*vtbl_of::<ITfCategoryMgrVtbl>(category_mgr);
        for category in [
            &GUID_TFCAT_TIP_KEYBOARD,
            &GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
            &GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT,
            &GUID_TFCAT_TIPCAP_INPUTMODECOMPARTMENT,
        ] {
            let _ = (vt.unregister_category)(
                category_mgr,
                &CLSID_CONIME_TEXT_SERVICE,
                category,
                &CLSID_CONIME_TEXT_SERVICE,
            );
        }
        com_release(category_mgr);
    }

    if let Some(p) = profiles_ptr {
        let vt = &*vtbl_of::<ITfInputProcessorProfilesVtbl>(p);
        let _ = (vt.unregister)(p, &CLSID_CONIME_TEXT_SERVICE);
        com_release(p);
    }
    if let Some(pm) = profile_mgr {
        com_release(pm);
    }
    S_OK
}

unsafe fn dll_register_server_impl() -> HRESULT {
    let path = module_path();
    if path.is_empty() {
        return E_FAIL;
    }
    let init_hr = CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32);
    let should_uninitialize = succeeded(init_hr);

    let mut hr = register_com_keys(&path);
    if succeeded(hr) {
        hr = register_tsf_profiles(&path);
        if !succeeded(hr) {
            unregister_tsf_profiles();
            delete_key_tree(HKEY_LOCAL_MACHINE, &tip_key());
            delete_key_tree(HKEY_LOCAL_MACHINE, &clsid_key());
        }
    }
    if should_uninitialize {
        CoUninitialize();
    }
    hr
}

unsafe fn dll_unregister_server_impl() -> HRESULT {
    let init_hr = CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32);
    let should_uninitialize = succeeded(init_hr);

    unregister_tsf_profiles();
    delete_key_tree(HKEY_LOCAL_MACHINE, &tip_key());
    delete_key_tree(HKEY_LOCAL_MACHINE, &clsid_key());

    if should_uninitialize {
        CoUninitialize();
    }
    S_OK
}

// ---------------------------------------------------------------- DLL exports

#[no_mangle]
pub extern "system" fn DllMain(module: HMODULE, reason: u32, _reserved: *mut c_void) -> BOOL {
    const DLL_PROCESS_ATTACH: u32 = 1;
    if reason == DLL_PROCESS_ATTACH {
        SHELL_MODULE.store(module, Ordering::Relaxed);
        unsafe {
            DisableThreadLibraryCalls(module);
        }
    }
    1
}

#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(
    clsid: *const GUID,
    riid: *const GUID,
    ppv: *mut RawCom,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = ptr::null_mut();
    if clsid.is_null() {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    if !guid_eq(&*clsid, &CLSID_CONIME_TEXT_SERVICE) {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory = Box::into_raw(Box::new(ClassFactory {
        vtbl: &FACTORY_VTBL,
        refs: Cell::new(1),
    }));
    LIVE_OBJECTS.fetch_add(1, Ordering::SeqCst);
    let hr = factory_qi(factory as RawCom, riid, ppv);
    factory_release(factory as RawCom);
    hr
}

#[no_mangle]
pub unsafe extern "system" fn DllCanUnloadNow() -> HRESULT {
    cleanup_retired_modules();
    if LIVE_OBJECTS.load(Ordering::SeqCst) == 0 && !has_retired_modules() {
        S_OK
    } else {
        S_FALSE
    }
}

#[no_mangle]
pub unsafe extern "system" fn DllRegisterServer() -> HRESULT {
    dll_register_server_impl()
}

#[no_mangle]
pub unsafe extern "system" fn DllUnregisterServer() -> HRESULT {
    dll_unregister_server_impl()
}

#[no_mangle]
pub unsafe extern "system" fn DllInstall(install: BOOL, cmdline: *const u16) -> HRESULT {
    if !cmdline.is_null() {
        let mut len = 0usize;
        while *cmdline.add(len) != 0 {
            len += 1;
        }
        let arg = String::from_utf16_lossy(std::slice::from_raw_parts(cmdline, len));
        if arg.eq_ignore_ascii_case("user") {
            let init_hr = CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32);
            let should_uninitialize = succeeded(init_hr);
            let hr = if install != 0 {
                register_user_profiles()
            } else {
                unregister_user_profiles()
            };
            if should_uninitialize {
                CoUninitialize();
            }
            return hr;
        }
    }
    if install != 0 {
        dll_register_server_impl()
    } else {
        dll_unregister_server_impl()
    }
}
