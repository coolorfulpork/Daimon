use daimon_ipc::guids::{
    CLSID_DAIMON_TEXT_SERVICE, DAIMON_DISPLAY_NAME, GUID_DAIMON_PROFILE_ZH_CN, LANGID_ZH_CN,
};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, HMODULE, RPC_E_CHANGED_MODE, S_FALSE, S_OK, TRUE};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE,
    KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::UI::Input::KeyboardAndMouse::HKL;
use windows::Win32::UI::TextServices::{
    CLSID_TF_CategoryMgr, CLSID_TF_InputProcessorProfiles, ITfCategoryMgr,
    ITfInputProcessorProfileMgr, GUID_TFCAT_TIPCAP_COMLESS, GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
    GUID_TFCAT_TIPCAP_INPUTMODECOMPARTMENT, GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT,
    GUID_TFCAT_TIPCAP_UIELEMENTENABLED, GUID_TFCAT_TIP_KEYBOARD,
};
use windows_core::{GUID, PCWSTR, Result};

use crate::dll_instance;

const CATEGORIES: &[GUID] = &[
    GUID_TFCAT_TIP_KEYBOARD,
    GUID_TFCAT_TIPCAP_UIELEMENTENABLED,
    GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
    GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT,
    GUID_TFCAT_TIPCAP_COMLESS,
    GUID_TFCAT_TIPCAP_INPUTMODECOMPARTMENT,
];

struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    fn init() -> Result<Self> {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr == S_OK || hr == S_FALSE {
            Ok(Self { should_uninit: true })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self { should_uninit: false })
        } else {
            Err(windows_core::Error::from(hr))
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

struct OwnedKey(HKEY);

impl Drop for OwnedKey {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }
}

pub fn register_server() -> Result<()> {
    let dll_path = get_module_path(dll_instance())?;
    let clsid_str = format_guid(&CLSID_DAIMON_TEXT_SERVICE);
    let clsid_key_path = format!("Software\\Classes\\CLSID\\{clsid_str}");
    let inproc_key_path = format!("{clsid_key_path}\\InprocServer32");

    set_reg_sz(HKEY_LOCAL_MACHINE, &clsid_key_path, None, DAIMON_DISPLAY_NAME)?;
    set_reg_sz(HKEY_LOCAL_MACHINE, &inproc_key_path, None, &dll_path)?;
    set_reg_sz(
        HKEY_LOCAL_MACHINE,
        &inproc_key_path,
        Some("ThreadingModel"),
        "Apartment",
    )?;

    let _com = ComGuard::init()?;

    let profile_mgr: ITfInputProcessorProfileMgr =
        unsafe { CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)? };

    let desc_utf16: Vec<u16> = DAIMON_DISPLAY_NAME.encode_utf16().collect();
    let icon_utf16: Vec<u16> = dll_path.encode_utf16().collect();

    unsafe {
        profile_mgr.RegisterProfile(
            &CLSID_DAIMON_TEXT_SERVICE,
            LANGID_ZH_CN,
            &GUID_DAIMON_PROFILE_ZH_CN,
            &desc_utf16,
            &icon_utf16,
            0,
            HKL::default(),
            0,
            TRUE,
            0,
        )?;
    }

    let category_mgr: ITfCategoryMgr =
        unsafe { CoCreateInstance(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)? };

    for cat in CATEGORIES {
        unsafe {
            category_mgr.RegisterCategory(
                &CLSID_DAIMON_TEXT_SERVICE,
                cat,
                &CLSID_DAIMON_TEXT_SERVICE,
            )?;
        }
    }

    Ok(())
}

pub fn unregister_server() -> Result<()> {
    let _com = ComGuard::init()?;

    if let Ok(category_mgr) =
        unsafe { CoCreateInstance::<_, ITfCategoryMgr>(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER) }
    {
        for cat in CATEGORIES {
            let _ = unsafe {
                category_mgr.UnregisterCategory(
                    &CLSID_DAIMON_TEXT_SERVICE,
                    cat,
                    &CLSID_DAIMON_TEXT_SERVICE,
                )
            };
        }
    }

    if let Ok(profile_mgr) = unsafe {
        CoCreateInstance::<_, ITfInputProcessorProfileMgr>(
            &CLSID_TF_InputProcessorProfiles,
            None,
            CLSCTX_INPROC_SERVER,
        )
    } {
        let _ = unsafe {
            profile_mgr.UnregisterProfile(
                &CLSID_DAIMON_TEXT_SERVICE,
                LANGID_ZH_CN,
                &GUID_DAIMON_PROFILE_ZH_CN,
                0,
            )
        };
    }

    let clsid_key_path = format!("Software\\Classes\\CLSID\\{}", format_guid(&CLSID_DAIMON_TEXT_SERVICE));
    let wide_path = to_wide_null(&clsid_key_path);
    let status = unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, PCWSTR(wide_path.as_ptr())) };
    if status.is_err() && status != ERROR_FILE_NOT_FOUND {
        return Err(windows_core::Error::from(status.to_hresult()));
    }

    Ok(())
}

fn get_module_path(hmodule: HMODULE) -> Result<String> {
    let mut capacity = 1024usize;
    loop {
        let mut buf = vec![0u16; capacity];
        let len = unsafe { GetModuleFileNameW(hmodule, &mut buf) } as usize;
        if len == 0 {
            return Err(windows_core::Error::from_win32());
        }
        if len < capacity {
            return Ok(String::from_utf16_lossy(&buf[..len]));
        }
        if capacity >= 32_768 {
            return Err(windows_core::Error::from(windows::Win32::Foundation::E_FAIL));
        }
        capacity = capacity.saturating_mul(2);
    }
}

fn set_reg_sz(root: HKEY, subkey: &str, value_name: Option<&str>, data: &str) -> Result<()> {
    let wide_subkey = to_wide_null(subkey);
    let mut raw_key = HKEY::default();
    let status = unsafe {
        RegCreateKeyExW(
            root,
            PCWSTR(wide_subkey.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut raw_key,
            None,
        )
    };
    if status.is_err() {
        return Err(windows_core::Error::from(status.to_hresult()));
    }
    let _key = OwnedKey(raw_key);

    let wide_name = value_name.map(to_wide_null);
    let name_ptr = match &wide_name {
        Some(v) => PCWSTR(v.as_ptr()),
        None => PCWSTR::null(),
    };

    let wide_data = to_wide_null(data);
    let byte_len = wide_data.len().saturating_mul(std::mem::size_of::<u16>());
    let bytes = unsafe { std::slice::from_raw_parts(wide_data.as_ptr() as *const u8, byte_len) };

    let status = unsafe { RegSetValueExW(raw_key, name_ptr, 0, REG_SZ, Some(bytes)) };
    if status.is_err() {
        return Err(windows_core::Error::from(status.to_hresult()));
    }
    Ok(())
}

fn format_guid(guid: &GUID) -> String {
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
        guid.data4[7],
    )
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
