#![allow(non_snake_case)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use daimon_ipc::guids::CLSID_DAIMON_TEXT_SERVICE;
use windows::Win32::Foundation::{
    BOOL, CLASS_E_CLASSNOTAVAILABLE, E_INVALIDARG, E_NOTIMPL, HMODULE, S_FALSE, S_OK, TRUE,
};
use windows::Win32::System::LibraryLoader::DisableThreadLibraryCalls;
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows_core::{GUID, HRESULT};

static DLL_INSTANCE: AtomicIsize = AtomicIsize::new(0);
static DLL_REF_COUNT: AtomicU32 = AtomicU32::new(0);

#[no_mangle]
pub unsafe extern "system" fn DllMain(
    hinst_dll: HMODULE,
    fdw_reason: u32,
    _lpv_reserved: *mut c_void,
) -> BOOL {
    if fdw_reason == DLL_PROCESS_ATTACH {
        DLL_INSTANCE.store(hinst_dll.0 as isize, Ordering::Release);
        let _ = DisableThreadLibraryCalls(hinst_dll);
    }
    TRUE
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if DLL_REF_COUNT.load(Ordering::Acquire) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    _riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_INVALIDARG;
    }
    *ppv = std::ptr::null_mut();

    if rclsid.is_null() {
        return E_INVALIDARG;
    }

    if *rclsid != CLSID_DAIMON_TEXT_SERVICE {
        return CLASS_E_CLASSNOTAVAILABLE;
    }

    // M0 skeleton: IClassFactory and ITfTextInputProcessorEx arrive in M1.
    E_NOTIMPL
}

#[no_mangle]
pub extern "system" fn DllRegisterServer() -> HRESULT {
    // M0 skeleton: full COM + ITfInputProcessorProfileMgr registration arrives in M1.
    E_NOTIMPL
}

#[no_mangle]
pub extern "system" fn DllUnregisterServer() -> HRESULT {
    // M0 skeleton: full COM + ITfInputProcessorProfileMgr unregistration arrives in M1.
    E_NOTIMPL
}
