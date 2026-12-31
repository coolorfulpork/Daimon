#![allow(non_snake_case)]

mod edit_session;
mod pipe;
mod register;
mod service;
mod uiless;

use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use daimon_ipc::guids::CLSID_DAIMON_TEXT_SERVICE;
use windows::Win32::Foundation::{
    BOOL, CLASS_E_CLASSNOTAVAILABLE, E_FAIL, E_INVALIDARG, HMODULE, S_FALSE, S_OK, TRUE,
};
use windows::Win32::System::Com::IClassFactory;
use windows::Win32::System::LibraryLoader::DisableThreadLibraryCalls;
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows_core::{GUID, HRESULT, Interface};

use crate::service::DaimonClassFactory;

static DLL_INSTANCE: AtomicIsize = AtomicIsize::new(0);
static DLL_REF_COUNT: AtomicU32 = AtomicU32::new(0);

pub(crate) fn dll_instance() -> HMODULE {
    HMODULE(DLL_INSTANCE.load(Ordering::Acquire) as *mut c_void)
}

pub(crate) fn inc_ref() {
    DLL_REF_COUNT.fetch_add(1, Ordering::AcqRel);
}

pub(crate) fn dec_ref() {
    let mut cur = DLL_REF_COUNT.load(Ordering::Acquire);
    while cur > 0 {
        match DLL_REF_COUNT.compare_exchange_weak(
            cur,
            cur - 1,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => break,
            Err(next) => cur = next,
        }
    }
}

// Expose DllMain to libcmt's _DllMainCRTStartup without #[no_mangle], so rustc does not
// emit /EXPORT:DllMain into the cdylib export table.
#[cfg(target_arch = "x86_64")]
core::arch::global_asm!(
    ".globl DllMain",
    "DllMain:",
    "jmp {inner}",
    inner = sym daimon_dll_main,
);

#[cfg(target_arch = "x86")]
core::arch::global_asm!(
    ".globl _DllMain@12",
    "_DllMain@12:",
    "jmp {inner}",
    inner = sym daimon_dll_main,
);

unsafe extern "system" fn daimon_dll_main(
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
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    let res = catch_unwind(AssertUnwindSafe(|| {
        if ppv.is_null() {
            return E_INVALIDARG;
        }
        *ppv = std::ptr::null_mut();

        if rclsid.is_null() || riid.is_null() {
            return E_INVALIDARG;
        }

        if *rclsid != CLSID_DAIMON_TEXT_SERVICE {
            return CLASS_E_CLASSNOTAVAILABLE;
        }

        let factory: IClassFactory = DaimonClassFactory::new().into();
        factory.query(riid, ppv)
    }));
    res.unwrap_or(E_FAIL)
}

#[no_mangle]
pub extern "system" fn DllRegisterServer() -> HRESULT {
    let res = catch_unwind(AssertUnwindSafe(register::register_server));
    match res {
        Ok(Ok(())) => S_OK,
        Ok(Err(err)) => err.code(),
        Err(_) => E_FAIL,
    }
}

#[no_mangle]
pub extern "system" fn DllUnregisterServer() -> HRESULT {
    let res = catch_unwind(AssertUnwindSafe(register::unregister_server));
    match res {
        Ok(Ok(())) => S_OK,
        Ok(Err(err)) => err.code(),
        Err(_) => E_FAIL,
    }
}
