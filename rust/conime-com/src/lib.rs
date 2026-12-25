#![allow(non_snake_case)]
#![allow(clippy::missing_safety_doc)]

use std::ffi::c_void;
use windows_sys::core::{BSTR, GUID, HRESULT};
use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT, WPARAM};

pub type RawCom = *mut c_void;
pub type TfClientId = u32;
pub type TfEditCookie = u32;

pub const S_OK: HRESULT = 0;
pub const S_FALSE: HRESULT = 1;
pub const E_FAIL: HRESULT = 0x8000_4005u32 as i32;
pub const E_NOINTERFACE: HRESULT = 0x8000_4002u32 as i32;
pub const E_POINTER: HRESULT = 0x8000_4003u32 as i32;
pub const E_INVALIDARG: HRESULT = 0x8007_0057u32 as i32;
pub const E_OUTOFMEMORY: HRESULT = 0x8007_000Eu32 as i32;
pub const CLASS_E_NOAGGREGATION: HRESULT = 0x8004_0110u32 as i32;
pub const CLASS_E_CLASSNOTAVAILABLE: HRESULT = 0x8004_0111u32 as i32;

pub const TF_CLIENTID_NULL: TfClientId = 0;
pub const TF_INVALID_COOKIE: u32 = 0xFFFF_FFFF;
pub const TF_DEFAULT_SELECTION: u32 = 0xFFFF_FFFF;
pub const TF_ES_ASYNCDONTCARE: u32 = 0;
pub const TF_ES_READWRITE: u32 = 6;
pub const TF_ES_SYNC: u32 = 1;
pub const TF_IAS_QUERYONLY: u32 = 2;
pub const TF_ANCHOR_END: i32 = 1;
pub const TF_AE_NONE: i32 = 0;
pub const TF_LC_CREATE: u32 = 0;
pub const TF_LC_CHANGE: u32 = 1;
pub const TF_LC_DESTROY: u32 = 2;

pub const fn guid(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> GUID {
    GUID {
        data1,
        data2,
        data3,
        data4,
    }
}

pub const IID_IUNKNOWN: GUID = guid(0, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
pub const IID_ICLASSFACTORY: GUID = guid(1, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);

pub const IID_ITF_TEXT_INPUT_PROCESSOR: GUID =
    guid(0xaa80e7f7, 0x2021, 0x11d2, [0x93, 0xe0, 0x00, 0x60, 0xb0, 0x67, 0xb8, 0x6e]);
pub const IID_ITF_TEXT_INPUT_PROCESSOR_EX: GUID =
    guid(0x6e4e2102, 0xf9cd, 0x433d, [0xb4, 0x96, 0x30, 0x3c, 0xe0, 0x3a, 0x65, 0x07]);
pub const IID_ITF_KEY_EVENT_SINK: GUID =
    guid(0xaa80e7f5, 0x2021, 0x11d2, [0x93, 0xe0, 0x00, 0x60, 0xb0, 0x67, 0xb8, 0x6e]);
pub const IID_ITF_THREADMGR_EVENT_SINK: GUID =
    guid(0xaa80e80e, 0x2021, 0x11d2, [0x93, 0xe0, 0x00, 0x60, 0xb0, 0x67, 0xb8, 0x6e]);
pub const IID_ITF_COMPOSITION_SINK: GUID =
    guid(0xa781718c, 0x579a, 0x4b15, [0xa2, 0x80, 0x32, 0xb8, 0x57, 0x7a, 0xcc, 0x5e]);
pub const IID_ITF_TEXT_LAYOUT_SINK: GUID =
    guid(0x2af2d06a, 0xdd5b, 0x4927, [0xa0, 0xb4, 0x54, 0xf1, 0x9c, 0x91, 0xfa, 0xde]);
pub const IID_ITF_EDIT_SESSION: GUID =
    guid(0xaa80e803, 0x2021, 0x11d2, [0x93, 0xe0, 0x00, 0x60, 0xb0, 0x67, 0xb8, 0x6e]);
pub const IID_ITF_THREAD_MGR: GUID =
    guid(0xaa80e801, 0x2021, 0x11d2, [0x93, 0xe0, 0x00, 0x60, 0xb0, 0x67, 0xb8, 0x6e]);
pub const IID_ITF_DOCUMENT_MGR: GUID =
    guid(0xaa80e7f4, 0x2021, 0x11d2, [0x93, 0xe0, 0x00, 0x60, 0xb0, 0x67, 0xb8, 0x6e]);
pub const IID_ITF_CONTEXT: GUID =
    guid(0xaa80e7fd, 0x2021, 0x11d2, [0x93, 0xe0, 0x00, 0x60, 0xb0, 0x67, 0xb8, 0x6e]);
pub const IID_ITF_CONTEXT_VIEW: GUID =
    guid(0x2433bf8e, 0x0f9b, 0x435c, [0xba, 0x2c, 0x18, 0x06, 0x11, 0x97, 0x8c, 0x30]);
pub const IID_ITF_RANGE: GUID =
    guid(0xaa80e7ff, 0x2021, 0x11d2, [0x93, 0xe0, 0x00, 0x60, 0xb0, 0x67, 0xb8, 0x6e]);
pub const IID_ITF_COMPOSITION: GUID =
    guid(0x20168d64, 0x5a8f, 0x4a5a, [0xb7, 0xbd, 0xcf, 0xa2, 0x9f, 0x4d, 0x0f, 0xd9]);
pub const IID_ITF_CONTEXT_COMPOSITION: GUID =
    guid(0xd40c8aae, 0xac92, 0x4fc7, [0x9a, 0x11, 0x0e, 0xe0, 0xe2, 0x3a, 0xa3, 0x9b]);
pub const IID_ITF_INSERT_AT_SELECTION: GUID =
    guid(0x55ce16ba, 0x3014, 0x41c1, [0x9c, 0xeb, 0xfa, 0xde, 0x14, 0x46, 0xac, 0x6c]);
pub const IID_ITF_SOURCE: GUID =
    guid(0x4ea48a35, 0x60ae, 0x446f, [0x8f, 0xd6, 0xe6, 0xa8, 0xd8, 0x24, 0x59, 0xf7]);
pub const IID_ITF_KEYSTROKE_MGR: GUID =
    guid(0xaa80e7f0, 0x2021, 0x11d2, [0x93, 0xe0, 0x00, 0x60, 0xb0, 0x67, 0xb8, 0x6e]);
pub const IID_ITF_INPUT_PROCESSOR_PROFILES: GUID =
    guid(0x1f02b6c5, 0x7842, 0x4ee6, [0x8a, 0x0b, 0x9a, 0x24, 0x18, 0x3a, 0x95, 0xca]);
pub const IID_ITF_INPUT_PROCESSOR_PROFILE_MGR: GUID =
    guid(0x71c6e74c, 0x0f28, 0x11d8, [0xa8, 0x2a, 0x00, 0x06, 0x5b, 0x84, 0x43, 0x5c]);
pub const IID_ITF_CATEGORY_MGR: GUID =
    guid(0xc3acefb5, 0xf69d, 0x4905, [0x93, 0x8f, 0xfc, 0xad, 0xcf, 0x4b, 0xe8, 0x30]);

pub const CLSID_CONIME_TEXT_SERVICE: GUID =
    guid(0x529d6494, 0x4925, 0x46aa, [0xa9, 0x66, 0xea, 0x9b, 0xd2, 0x25, 0xa7, 0x63]);
pub const PROFILE_GUID_TAIWAN: GUID =
    guid(0x371e2706, 0x9033, 0x47ea, [0xbf, 0x6d, 0x7a, 0x52, 0x0c, 0x29, 0x51, 0xf3]);
pub const PROFILE_GUID_PRC: GUID =
    guid(0x64c62ec6, 0x9a2b, 0x4fc9, [0x8e, 0xee, 0xd3, 0xce, 0x78, 0xae, 0xff, 0xc8]);
pub const IID_CONIME_IMPL: GUID =
    guid(0x9f6d0a1e, 0x2b34, 0x4f36, [0x9f, 0x62, 0x70, 0x46, 0xa7, 0x2d, 0x65, 0x24]);

pub const CLSID_TF_INPUT_PROCESSOR_PROFILES: GUID =
    guid(0x33c53a50, 0xf456, 0x4884, [0xb0, 0x49, 0x85, 0xfd, 0x64, 0x3e, 0xcf, 0xed]);
pub const CLSID_TF_CATEGORY_MGR: GUID =
    guid(0xa4b544a1, 0x438d, 0x4b41, [0x93, 0x25, 0x86, 0x95, 0x23, 0xe2, 0xd6, 0xc7]);
pub const GUID_TFCAT_TIP_KEYBOARD: GUID =
    guid(0x34745c63, 0xb2f0, 0x4784, [0x8b, 0x67, 0x5e, 0x12, 0xc8, 0x70, 0x1a, 0x31]);
pub const GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT: GUID =
    guid(0x25504fb4, 0x7bab, 0x4bc1, [0x9c, 0x69, 0xcf, 0x81, 0x89, 0x0f, 0x0e, 0xf5]);
pub const GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT: GUID =
    guid(0x13a016df, 0x560b, 0x46cd, [0x94, 0x7a, 0x4c, 0x3a, 0xf1, 0xe0, 0xe3, 0x5d]);
pub const GUID_TFCAT_TIPCAP_INPUTMODECOMPARTMENT: GUID =
    guid(0xccf05dd7, 0x4a87, 0x11d7, [0xa6, 0xe2, 0x00, 0x06, 0x5b, 0x84, 0x43, 0x5c]);

pub const GUID_LBI_INPUTMODE: GUID =
    guid(0x2c77a81e, 0x41cc, 0x4178, [0xa3, 0xa7, 0x5f, 0x8a, 0x98, 0x75, 0x68, 0xe6]);
pub const GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION: GUID =
    guid(0xccf05dd8, 0x4a87, 0x11d7, [0xa6, 0xe2, 0x00, 0x06, 0x5b, 0x84, 0x43, 0x5c]);
pub const GUID_COMPARTMENT_KEYBOARD_OPENCLOSE: GUID =
    guid(0x58273aad, 0x01bb, 0x4164, [0x95, 0xc6, 0x75, 0x5b, 0xa0, 0xb5, 0x16, 0x2d]);

pub const IID_ITF_LANGBAR_ITEM: GUID =
    guid(0x73540d69, 0xedeb, 0x4ee9, [0x96, 0xc9, 0x23, 0xaa, 0x30, 0xb2, 0x59, 0x16]);
pub const IID_ITF_LANGBAR_ITEM_BUTTON: GUID =
    guid(0x28c7f1d0, 0xde25, 0x11d2, [0xaf, 0xdd, 0x00, 0x10, 0x5a, 0x27, 0x99, 0xb5]);
pub const IID_ITF_LANGBAR_ITEM_SINK: GUID =
    guid(0x57dbe1a0, 0xde25, 0x11d2, [0xaf, 0xdd, 0x00, 0x10, 0x5a, 0x27, 0x99, 0xb5]);
pub const IID_ITF_LANGBAR_ITEM_MGR: GUID =
    guid(0xba468c55, 0x9956, 0x4fb1, [0xa5, 0x9d, 0x52, 0xa7, 0xdd, 0x7c, 0xc6, 0xaa]);
pub const IID_ITF_COMPARTMENT: GUID =
    guid(0xbb08f7a9, 0x607a, 0x4384, [0x86, 0x23, 0x05, 0x68, 0x92, 0xb6, 0x43, 0x71]);
pub const IID_ITF_COMPARTMENT_MGR: GUID =
    guid(0x7dcf57ac, 0x18ad, 0x438b, [0x82, 0x4d, 0x97, 0x9b, 0xff, 0xb7, 0x4b, 0x7c]);

pub const TF_CONVERSIONMODE_ALPHANUMERIC: u32 = 0;
pub const TF_CONVERSIONMODE_NATIVE: u32 = 1;

pub const TF_LBI_ICON: u32 = 0x0000_0001;
pub const TF_LBI_TEXT: u32 = 0x0000_0002;
pub const TF_LBI_TOOLTIP: u32 = 0x0000_0004;
pub const TF_LBI_STATUS: u32 = 0x0001_0000;

pub const TF_LBI_STYLE_SHOWNINTRAY: u32 = 0x0000_0002;
pub const TF_LBI_STYLE_BTN_BUTTON: u32 = 0x0001_0000;

pub const TF_LBI_CLK_LEFT: u32 = 2;

pub const TF_LBI_DESC_MAXLEN: usize = 32;

pub const CONIME_IMPL_ABI_VERSION: u32 = 1;

pub fn guid_eq(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

pub fn succeeded(hr: HRESULT) -> bool {
    hr >= 0
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct TfSelectionStyle {
    pub ase: i32,
    pub f_interim_char: BOOL,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct TfSelection {
    pub range: RawCom,
    pub style: TfSelectionStyle,
}

impl Default for TfSelection {
    fn default() -> Self {
        Self {
            range: std::ptr::null_mut(),
            style: TfSelectionStyle::default(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct TfLangBarItemInfo {
    pub clsid_service: GUID,
    pub guid_item: GUID,
    pub dw_style: u32,
    pub ul_sort: u32,
    pub sz_description: [u16; TF_LBI_DESC_MAXLEN],
}

// ---------------------------------------------------------------- IUnknown

#[repr(C)]
pub struct IUnknownVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
}

// ---------------------------------------------------------------- IClassFactory

#[repr(C)]
pub struct IClassFactoryVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub create_instance: unsafe extern "system" fn(
        this: RawCom,
        outer: RawCom,
        riid: *const GUID,
        ppv: *mut RawCom,
    ) -> HRESULT,
    pub lock_server: unsafe extern "system" fn(this: RawCom, lock: BOOL) -> HRESULT,
}

// ---------------------------------------------------------------- IConimeImpl

#[repr(C)]
pub struct IConimeImplVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub activate: unsafe extern "system" fn(
        this: RawCom,
        thread_mgr: RawCom,
        client_id: TfClientId,
    ) -> HRESULT,
    pub deactivate: unsafe extern "system" fn(this: RawCom) -> HRESULT,
    pub is_composing: unsafe extern "system" fn(this: RawCom) -> BOOL,
    pub on_set_focus: unsafe extern "system" fn(this: RawCom, foreground: BOOL) -> HRESULT,
    pub on_test_key_down: unsafe extern "system" fn(
        this: RawCom,
        context: RawCom,
        wparam: WPARAM,
        lparam: LPARAM,
        eaten: *mut BOOL,
    ) -> HRESULT,
    pub on_test_key_up: unsafe extern "system" fn(
        this: RawCom,
        context: RawCom,
        wparam: WPARAM,
        lparam: LPARAM,
        eaten: *mut BOOL,
    ) -> HRESULT,
    pub on_key_down: unsafe extern "system" fn(
        this: RawCom,
        context: RawCom,
        wparam: WPARAM,
        lparam: LPARAM,
        eaten: *mut BOOL,
    ) -> HRESULT,
    pub on_key_up: unsafe extern "system" fn(
        this: RawCom,
        context: RawCom,
        wparam: WPARAM,
        lparam: LPARAM,
        eaten: *mut BOOL,
    ) -> HRESULT,
    pub on_preserved_key: unsafe extern "system" fn(
        this: RawCom,
        context: RawCom,
        guid: *const GUID,
        eaten: *mut BOOL,
    ) -> HRESULT,
    pub on_init_document_mgr:
        unsafe extern "system" fn(this: RawCom, document_mgr: RawCom) -> HRESULT,
    pub on_uninit_document_mgr:
        unsafe extern "system" fn(this: RawCom, document_mgr: RawCom) -> HRESULT,
    pub on_thread_set_focus: unsafe extern "system" fn(
        this: RawCom,
        focus: RawCom,
        previous: RawCom,
    ) -> HRESULT,
    pub on_push_context: unsafe extern "system" fn(this: RawCom, context: RawCom) -> HRESULT,
    pub on_pop_context: unsafe extern "system" fn(this: RawCom, context: RawCom) -> HRESULT,
    pub on_composition_terminated: unsafe extern "system" fn(
        this: RawCom,
        ec: TfEditCookie,
        composition: RawCom,
    ) -> HRESULT,
}

pub type ConimeImplAbiVersionFn = unsafe extern "system" fn() -> u32;
pub type ConimeImplCreateFn = unsafe extern "system" fn(ppv: *mut RawCom) -> HRESULT;
pub type ConimeImplCanUnloadNowFn = unsafe extern "system" fn() -> HRESULT;

// ---------------------------------------------------------------- interfaces we implement

#[repr(C)]
pub struct ITfTextInputProcessorExVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub activate:
        unsafe extern "system" fn(this: RawCom, thread_mgr: RawCom, client_id: TfClientId) -> HRESULT,
    pub deactivate: unsafe extern "system" fn(this: RawCom) -> HRESULT,
    pub activate_ex: unsafe extern "system" fn(
        this: RawCom,
        thread_mgr: RawCom,
        client_id: TfClientId,
        flags: u32,
    ) -> HRESULT,
}

#[repr(C)]
pub struct ITfKeyEventSinkVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub on_set_focus: unsafe extern "system" fn(this: RawCom, foreground: BOOL) -> HRESULT,
    pub on_test_key_down: unsafe extern "system" fn(
        this: RawCom,
        context: RawCom,
        wparam: WPARAM,
        lparam: LPARAM,
        eaten: *mut BOOL,
    ) -> HRESULT,
    pub on_test_key_up: unsafe extern "system" fn(
        this: RawCom,
        context: RawCom,
        wparam: WPARAM,
        lparam: LPARAM,
        eaten: *mut BOOL,
    ) -> HRESULT,
    pub on_key_down: unsafe extern "system" fn(
        this: RawCom,
        context: RawCom,
        wparam: WPARAM,
        lparam: LPARAM,
        eaten: *mut BOOL,
    ) -> HRESULT,
    pub on_key_up: unsafe extern "system" fn(
        this: RawCom,
        context: RawCom,
        wparam: WPARAM,
        lparam: LPARAM,
        eaten: *mut BOOL,
    ) -> HRESULT,
    pub on_preserved_key: unsafe extern "system" fn(
        this: RawCom,
        context: RawCom,
        guid: *const GUID,
        eaten: *mut BOOL,
    ) -> HRESULT,
}

#[repr(C)]
pub struct ITfThreadMgrEventSinkVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub on_init_document_mgr:
        unsafe extern "system" fn(this: RawCom, document_mgr: RawCom) -> HRESULT,
    pub on_uninit_document_mgr:
        unsafe extern "system" fn(this: RawCom, document_mgr: RawCom) -> HRESULT,
    pub on_set_focus:
        unsafe extern "system" fn(this: RawCom, focus: RawCom, previous: RawCom) -> HRESULT,
    pub on_push_context: unsafe extern "system" fn(this: RawCom, context: RawCom) -> HRESULT,
    pub on_pop_context: unsafe extern "system" fn(this: RawCom, context: RawCom) -> HRESULT,
}

#[repr(C)]
pub struct ITfCompositionSinkVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub on_composition_terminated: unsafe extern "system" fn(
        this: RawCom,
        ec: TfEditCookie,
        composition: RawCom,
    ) -> HRESULT,
}

#[repr(C)]
pub struct ITfTextLayoutSinkVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub on_layout_change: unsafe extern "system" fn(
        this: RawCom,
        context: RawCom,
        layout_code: u32,
        view: RawCom,
    ) -> HRESULT,
}

#[repr(C)]
pub struct ITfEditSessionVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub do_edit_session: unsafe extern "system" fn(this: RawCom, ec: TfEditCookie) -> HRESULT,
}

// ---------------------------------------------------------------- interfaces we call

#[repr(C)]
pub struct ITfThreadMgrVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub activate: usize,
    pub deactivate: usize,
    pub create_document_mgr: usize,
    pub enum_document_mgrs: usize,
    pub get_focus: unsafe extern "system" fn(this: RawCom, out: *mut RawCom) -> HRESULT,
}

#[repr(C)]
pub struct ITfDocumentMgrVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub create_context: usize,
    pub push: usize,
    pub pop: usize,
    pub get_top: unsafe extern "system" fn(this: RawCom, out: *mut RawCom) -> HRESULT,
}

#[repr(C)]
pub struct ITfContextVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub request_edit_session: unsafe extern "system" fn(
        this: RawCom,
        tid: TfClientId,
        session: RawCom,
        flags: u32,
        result: *mut HRESULT,
    ) -> HRESULT,
    pub in_write_session: usize,
    pub get_selection: unsafe extern "system" fn(
        this: RawCom,
        ec: TfEditCookie,
        index: u32,
        count: u32,
        selection: *mut TfSelection,
        fetched: *mut u32,
    ) -> HRESULT,
    pub set_selection: unsafe extern "system" fn(
        this: RawCom,
        ec: TfEditCookie,
        count: u32,
        selection: *const TfSelection,
    ) -> HRESULT,
    pub get_start: usize,
    pub get_end: usize,
    pub get_active_view: unsafe extern "system" fn(this: RawCom, out: *mut RawCom) -> HRESULT,
}

#[repr(C)]
pub struct ITfRangeVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub get_text: usize,
    pub set_text: unsafe extern "system" fn(
        this: RawCom,
        ec: TfEditCookie,
        flags: u32,
        text: *const u16,
        cch: i32,
    ) -> HRESULT,
    pub get_formatted_text: usize,
    pub get_embedded: usize,
    pub insert_embedded: usize,
    pub shift_start: usize,
    pub shift_end: usize,
    pub shift_start_to_range: usize,
    pub shift_end_to_range: usize,
    pub shift_start_region: usize,
    pub shift_end_region: usize,
    pub is_empty: usize,
    pub collapse: unsafe extern "system" fn(this: RawCom, ec: TfEditCookie, anchor: i32) -> HRESULT,
    pub is_equal_start: usize,
    pub is_equal_end: usize,
    pub compare_start: usize,
    pub compare_end: usize,
    pub adjust_for_insert: usize,
    pub get_gravity: usize,
    pub set_gravity: usize,
    pub clone: unsafe extern "system" fn(this: RawCom, out: *mut RawCom) -> HRESULT,
    pub get_context: usize,
}

#[repr(C)]
pub struct ITfContextViewVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub get_range_from_point: usize,
    pub get_text_ext: unsafe extern "system" fn(
        this: RawCom,
        ec: TfEditCookie,
        range: RawCom,
        rect: *mut RECT,
        clipped: *mut BOOL,
    ) -> HRESULT,
    pub get_screen_ext: unsafe extern "system" fn(this: RawCom, rect: *mut RECT) -> HRESULT,
    pub get_wnd: unsafe extern "system" fn(this: RawCom, hwnd: *mut HWND) -> HRESULT,
}

#[repr(C)]
pub struct ITfCompositionVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub get_range: unsafe extern "system" fn(this: RawCom, out: *mut RawCom) -> HRESULT,
    pub shift_start: usize,
    pub shift_end: usize,
    pub end_composition: unsafe extern "system" fn(this: RawCom, ec: TfEditCookie) -> HRESULT,
}

#[repr(C)]
pub struct ITfInsertAtSelectionVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub insert_text_at_selection: unsafe extern "system" fn(
        this: RawCom,
        ec: TfEditCookie,
        flags: u32,
        text: *const u16,
        cch: i32,
        out: *mut RawCom,
    ) -> HRESULT,
    pub insert_embedded_at_selection: usize,
}

#[repr(C)]
pub struct ITfContextCompositionVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub start_composition: unsafe extern "system" fn(
        this: RawCom,
        ec: TfEditCookie,
        range: RawCom,
        sink: RawCom,
        out: *mut RawCom,
    ) -> HRESULT,
}

#[repr(C)]
pub struct ITfSourceVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub advise_sink: unsafe extern "system" fn(
        this: RawCom,
        riid: *const GUID,
        unknown: RawCom,
        cookie: *mut u32,
    ) -> HRESULT,
    pub unadvise_sink: unsafe extern "system" fn(this: RawCom, cookie: u32) -> HRESULT,
}

#[repr(C)]
pub struct ITfLangBarItemSinkVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub on_update: unsafe extern "system" fn(this: RawCom, flags: u32) -> HRESULT,
}

#[repr(C)]
pub struct ITfLangBarItemVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub get_info: unsafe extern "system" fn(
        this: RawCom,
        info: *mut TfLangBarItemInfo,
    ) -> HRESULT,
    pub get_status: unsafe extern "system" fn(this: RawCom, status: *mut u32) -> HRESULT,
    pub show: unsafe extern "system" fn(this: RawCom, show: BOOL) -> HRESULT,
    pub get_tooltip_string: unsafe extern "system" fn(this: RawCom, text: *mut BSTR) -> HRESULT,
}

#[repr(C)]
pub struct ITfLangBarItemButtonVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub get_info: unsafe extern "system" fn(
        this: RawCom,
        info: *mut TfLangBarItemInfo,
    ) -> HRESULT,
    pub get_status: unsafe extern "system" fn(this: RawCom, status: *mut u32) -> HRESULT,
    pub show: unsafe extern "system" fn(this: RawCom, show: BOOL) -> HRESULT,
    pub get_tooltip_string: unsafe extern "system" fn(this: RawCom, text: *mut BSTR) -> HRESULT,
    pub on_click: unsafe extern "system" fn(
        this: RawCom,
        click: u32,
        pt: POINT,
        area: *const RECT,
    ) -> HRESULT,
    pub init_menu: unsafe extern "system" fn(this: RawCom, menu: RawCom) -> HRESULT,
    pub on_menu_select: unsafe extern "system" fn(this: RawCom, id: u32) -> HRESULT,
    pub get_icon: unsafe extern "system" fn(this: RawCom, icon: *mut RawCom) -> HRESULT,
    pub get_text: unsafe extern "system" fn(this: RawCom, text: *mut BSTR) -> HRESULT,
}

#[repr(C)]
pub struct ITfLangBarItemMgrVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub enum_items: usize,
    pub get_item: usize,
    pub add_item: unsafe extern "system" fn(this: RawCom, item: RawCom) -> HRESULT,
    pub remove_item: unsafe extern "system" fn(this: RawCom, item: RawCom) -> HRESULT,
    pub advise_item_sink: usize,
    pub unadvise_item_sink: usize,
    pub get_item_floating_rect: usize,
    pub get_items_status: usize,
    pub get_item_num: usize,
    pub get_items: usize,
    pub advise_items_sink: usize,
    pub unadvise_items_sink: usize,
}

#[repr(C)]
pub struct ITfCompartmentVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub set_value: unsafe extern "system" fn(
        this: RawCom,
        tid: TfClientId,
        value: *const c_void,
    ) -> HRESULT,
    pub get_value: unsafe extern "system" fn(this: RawCom, value: *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct ITfCompartmentMgrVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub get_compartment: unsafe extern "system" fn(
        this: RawCom,
        guid: *const GUID,
        compartment: *mut RawCom,
    ) -> HRESULT,
    pub clear_compartment: usize,
    pub enum_compartments: usize,
}

#[repr(C)]
pub struct ITfKeystrokeMgrVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub advise_key_event_sink: unsafe extern "system" fn(
        this: RawCom,
        tid: TfClientId,
        sink: RawCom,
        foreground: BOOL,
    ) -> HRESULT,
    pub unadvise_key_event_sink:
        unsafe extern "system" fn(this: RawCom, tid: TfClientId) -> HRESULT,
}

#[repr(C)]
pub struct ITfInputProcessorProfilesVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub register: unsafe extern "system" fn(this: RawCom, clsid: *const GUID) -> HRESULT,
    pub unregister: unsafe extern "system" fn(this: RawCom, clsid: *const GUID) -> HRESULT,
    pub add_language_profile: unsafe extern "system" fn(
        this: RawCom,
        clsid: *const GUID,
        langid: u16,
        profile_guid: *const GUID,
        desc: *const u16,
        cch_desc: u32,
        icon: *const u16,
        cch_icon: u32,
        icon_index: u32,
    ) -> HRESULT,
    pub remove_language_profile: unsafe extern "system" fn(
        this: RawCom,
        clsid: *const GUID,
        langid: u16,
        profile_guid: *const GUID,
    ) -> HRESULT,
    pub enum_input_processor_info: usize,
    pub get_default_language_profile: usize,
    pub set_default_language_profile: usize,
    pub activate_language_profile: usize,
    pub get_active_language_profile: usize,
    pub get_language_profile_description: usize,
    pub get_current_language: usize,
    pub change_current_language: usize,
    pub get_language_list: usize,
    pub enum_language_profiles: usize,
    pub enable_language_profile: unsafe extern "system" fn(
        this: RawCom,
        clsid: *const GUID,
        langid: u16,
        profile_guid: *const GUID,
        enable: BOOL,
    ) -> HRESULT,
    pub is_enabled_language_profile: usize,
    pub enable_language_profile_by_default: usize,
    pub substitute_keyboard_layout: usize,
}

#[repr(C)]
pub struct ITfInputProcessorProfileMgrVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub activate_profile: usize,
    pub deactivate_profile: usize,
    pub get_profile: usize,
    pub enum_profiles: usize,
    pub release_input_processor: usize,
    pub register_profile: unsafe extern "system" fn(
        this: RawCom,
        clsid: *const GUID,
        langid: u16,
        profile_guid: *const GUID,
        desc: *const u16,
        cch_desc: u32,
        icon: *const u16,
        cch_icon: u32,
        icon_index: u32,
        hkl_substitute: RawCom,
        preferred_layout: u32,
        enabled_by_default: BOOL,
        flags: u32,
    ) -> HRESULT,
    pub unregister_profile: unsafe extern "system" fn(
        this: RawCom,
        clsid: *const GUID,
        langid: u16,
        profile_guid: *const GUID,
        flags: u32,
    ) -> HRESULT,
    pub get_active_profile: usize,
}

#[repr(C)]
pub struct ITfCategoryMgrVtbl {
    pub query_interface:
        unsafe extern "system" fn(this: RawCom, riid: *const GUID, ppv: *mut RawCom) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(this: RawCom) -> u32,
    pub release: unsafe extern "system" fn(this: RawCom) -> u32,
    pub register_category: unsafe extern "system" fn(
        this: RawCom,
        clsid: *const GUID,
        catid: *const GUID,
        guid: *const GUID,
    ) -> HRESULT,
    pub unregister_category: unsafe extern "system" fn(
        this: RawCom,
        clsid: *const GUID,
        catid: *const GUID,
        guid: *const GUID,
    ) -> HRESULT,
}

// ---------------------------------------------------------------- helpers

pub unsafe fn vtbl_of<T>(ptr: RawCom) -> *const T {
    *(ptr as *const *const T)
}

pub unsafe fn com_add_ref(ptr: RawCom) -> u32 {
    if ptr.is_null() {
        return 0;
    }
    ((*vtbl_of::<IUnknownVtbl>(ptr)).add_ref)(ptr)
}

pub unsafe fn com_release(ptr: RawCom) -> u32 {
    if ptr.is_null() {
        return 0;
    }
    ((*vtbl_of::<IUnknownVtbl>(ptr)).release)(ptr)
}

pub unsafe fn com_query_interface(ptr: RawCom, iid: &GUID) -> Result<RawCom, HRESULT> {
    if ptr.is_null() {
        return Err(E_NOINTERFACE);
    }
    let mut out: RawCom = std::ptr::null_mut();
    let hr = ((*vtbl_of::<IUnknownVtbl>(ptr)).query_interface)(ptr, iid as *const GUID, &mut out);
    if succeeded(hr) && !out.is_null() {
        Ok(out)
    } else {
        Err(if succeeded(hr) { E_NOINTERFACE } else { hr })
    }
}

pub unsafe fn release_slot(slot: &mut RawCom) {
    if !slot.is_null() {
        com_release(*slot);
        *slot = std::ptr::null_mut();
    }
}
