#![cfg(windows)]
#![allow(non_snake_case)]

use std::ptr;
use std::sync::atomic::{AtomicI32, Ordering};

use conime_com::*;
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::LoadIconW;

const LOAD_WITH_ALTERED_SEARCH_PATH: u32 = 0x0000_0008;

static FAILURES: AtomicI32 = AtomicI32::new(0);

fn check(condition: bool, expression: &str, line: u32) {
    if !condition {
        FAILURES.fetch_add(1, Ordering::SeqCst);
        println!("FAIL {}:{}  {}", file!(), line, expression);
    }
}

type GetClassObjectFn =
    unsafe extern "system" fn(clsid: *const GUID, iid: *const GUID, ppv: *mut RawCom) -> HRESULT;
type CanUnloadNowFn = unsafe extern "system" fn() -> HRESULT;

fn to_wide_nul(text: &str) -> Vec<u16> {
    let mut out: Vec<u16> = text.encode_utf16().collect();
    out.push(0);
    out
}

unsafe fn loaded_proc(module: HMODULE, name: &[u8]) -> Option<unsafe extern "system" fn() -> isize> {
    GetProcAddress(module, name.as_ptr())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        println!("usage: com_smoke <path-to-conime_tsf.dll>");
        std::process::exit(2);
    }

    let shell_path = &args[1];
    let shell_wide = to_wide_nul(shell_path);
    let module = unsafe {
        LoadLibraryExW(
            shell_wide.as_ptr(),
            ptr::null_mut(),
            LOAD_WITH_ALTERED_SEARCH_PATH,
        )
    };
    if module.is_null() {
        println!("LoadLibraryExW failed: {}", std::io::Error::last_os_error());
        std::process::exit(1);
    }

    unsafe {
        let get_class_object = loaded_proc(module, b"DllGetClassObject\0")
            .map(|p| std::mem::transmute::<unsafe extern "system" fn() -> isize, GetClassObjectFn>(p));
        let can_unload_now = loaded_proc(module, b"DllCanUnloadNow\0")
            .map(|p| std::mem::transmute::<unsafe extern "system" fn() -> isize, CanUnloadNowFn>(p));
        check(get_class_object.is_some(), "DllGetClassObject export", line!());
        check(can_unload_now.is_some(), "DllCanUnloadNow export", line!());
        if get_class_object.is_none() || can_unload_now.is_none() {
            FreeLibrary(module);
            return;
        }
        let get_class_object = get_class_object.unwrap();
        let can_unload_now = can_unload_now.unwrap();

        let icon = LoadIconW(module, 1 as *const u16);
        check(!icon.is_null(), "embedded input indicator icon", line!());
        check(can_unload_now() == S_OK, "can unload initially", line!());

        let mut wrong_factory: RawCom = ptr::null_mut();
        let hr = get_class_object(
            &IID_IUNKNOWN,
            &IID_ICLASSFACTORY,
            &mut wrong_factory,
        );
        check(hr == CLASS_E_CLASSNOTAVAILABLE, "wrong clsid rejected", line!());
        check(wrong_factory.is_null(), "wrong factory null", line!());

        let mut factory: RawCom = ptr::null_mut();
        let hr = get_class_object(
            &CLSID_CONIME_TEXT_SERVICE,
            &IID_ICLASSFACTORY,
            &mut factory,
        );
        check(hr == S_OK, "factory create", line!());
        check(!factory.is_null(), "factory non-null", line!());
        if failed(hr) || factory.is_null() {
            FreeLibrary(module);
            return;
        }
        check(can_unload_now() == S_FALSE, "can unload factory alive", line!());

        let mut unknown: RawCom = ptr::null_mut();
        let factory_vt = &*vtbl_of::<IClassFactoryVtbl>(factory);
        let hr = (factory_vt.create_instance)(
            factory,
            ptr::null_mut(),
            &IID_IUNKNOWN,
            &mut unknown,
        );
        check(hr == S_OK, "create instance", line!());
        check(!unknown.is_null(), "instance non-null", line!());
        (factory_vt.release)(factory);
        check(!unknown.is_null(), "unknown alive after factory release", line!());
        if unknown.is_null() {
            FreeLibrary(module);
            return;
        }
        check(can_unload_now() == S_FALSE, "can unload instance alive", line!());

        let interfaces = [
            IID_ITF_TEXT_INPUT_PROCESSOR_EX,
            IID_ITF_TEXT_INPUT_PROCESSOR,
            IID_ITF_KEY_EVENT_SINK,
            IID_ITF_THREADMGR_EVENT_SINK,
            IID_ITF_COMPOSITION_SINK,
        ];
        for iid in interfaces.iter() {
            let mut queried: RawCom = ptr::null_mut();
            let hr = ((*vtbl_of::<IUnknownVtbl>(unknown)).query_interface)(
                unknown,
                iid as *const GUID,
                &mut queried,
            );
            check(hr == S_OK, "query interface", line!());
            check(!queried.is_null(), "queried non-null", line!());
            if !queried.is_null() {
                com_release(queried);
            }
        }
        let mut edit_session: RawCom = ptr::null_mut();
        let hr = ((*vtbl_of::<IUnknownVtbl>(unknown)).query_interface)(
            unknown,
            &IID_ITF_EDIT_SESSION,
            &mut edit_session,
        );
        check(hr == E_NOINTERFACE, "edit session no interface", line!());
        check(edit_session.is_null(), "edit session null", line!());

        com_release(unknown);
        check(can_unload_now() == S_OK, "can unload after release", line!());

        check(FreeLibrary(module) != 0, "free shell module", line!());
    }

    // Verify the replaceable implementation DLL exports the private ABI used by
    // the stable shell and can be created/released without activating TSF.
    let shell = std::path::Path::new(shell_path);
    let impl_path = shell
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("conime_tsf_impl.dll");
    let impl_wide = to_wide_nul(&impl_path.to_string_lossy());
    let impl_module = unsafe {
        LoadLibraryExW(
            impl_wide.as_ptr(),
            ptr::null_mut(),
            LOAD_WITH_ALTERED_SEARCH_PATH,
        )
    };
    check(!impl_module.is_null(), "load impl module", line!());
    if !impl_module.is_null() {
        unsafe {
            let abi_version = loaded_proc(impl_module, b"ConimeImplAbiVersion\0")
                .map(|p| std::mem::transmute::<unsafe extern "system" fn() -> isize, ConimeImplAbiVersionFn>(p));
            let create_impl = loaded_proc(impl_module, b"ConimeImplCreate\0")
                .map(|p| std::mem::transmute::<unsafe extern "system" fn() -> isize, ConimeImplCreateFn>(p));
            let can_unload_impl = loaded_proc(impl_module, b"ConimeImplCanUnloadNow\0")
                .map(|p| std::mem::transmute::<unsafe extern "system" fn() -> isize, ConimeImplCanUnloadNowFn>(p));
            let zh_icon = LoadIconW(impl_module, 1 as *const u16);
            let en_icon = LoadIconW(impl_module, 2 as *const u16);
            check(!zh_icon.is_null(), "impl Chinese mode icon", line!());
            check(!en_icon.is_null(), "impl English mode icon", line!());
            check(zh_icon != en_icon, "impl mode icons distinct", line!());
            check(abi_version.is_some(), "abi version export", line!());
            check(create_impl.is_some(), "create export", line!());
            check(can_unload_impl.is_some(), "can unload export", line!());
            if let (Some(abi_version), Some(create_impl), Some(can_unload_impl)) =
                (abi_version, create_impl, can_unload_impl)
            {
                check(abi_version() == CONIME_IMPL_ABI_VERSION, "abi version 1", line!());
                check(can_unload_impl() == S_OK, "impl can unload initially", line!());
                let mut service: RawCom = ptr::null_mut();
                let hr = create_impl(&mut service);
                check(hr == S_OK, "impl create", line!());
                check(!service.is_null(), "service non-null", line!());
                if !service.is_null() {
                    check(can_unload_impl() == S_FALSE, "impl alive", line!());
                    let vt = &*vtbl_of::<IConimeImplVtbl>(service);
                    check((vt.is_composing)(service) == 0, "impl not composing", line!());
                    let mut service_unknown: RawCom = ptr::null_mut();
                    let hr = (vt.query_interface)(
                        service,
                        &IID_IUNKNOWN,
                        &mut service_unknown,
                    );
                    check(hr == S_OK, "impl qi unknown", line!());
                    check(!service_unknown.is_null(), "impl unknown non-null", line!());
                    if !service_unknown.is_null() {
                        com_release(service_unknown);
                    }
                    (vt.release)(service);
                }
                check(can_unload_impl() == S_OK, "impl unloaded after release", line!());
            }
            check(FreeLibrary(impl_module) != 0, "free impl module", line!());
        }
    }

    let failures = FAILURES.load(Ordering::SeqCst);
    if failures == 0 {
        println!("com_smoke: all checks passed");
    } else {
        println!("com_smoke: {} failure(s)", failures);
        std::process::exit(1);
    }
}

fn failed(hr: HRESULT) -> bool {
    hr < 0
}
