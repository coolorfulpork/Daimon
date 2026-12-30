use windows_core::GUID;

/// COM CLSID for the Daimon TSF text service.
pub const CLSID_DAIMON_TEXT_SERVICE: GUID =
    GUID::from_u128(0x9b4f_7c12_3d8a_4e51_a2c6_8f10_d4e7_5b21);

/// TSF language profile GUID for Simplified Chinese (zh-CN).
pub const GUID_DAIMON_PROFILE_ZH_CN: GUID =
    GUID::from_u128(0x4e82_1a95_6b0c_4d73_9f18_2c5a_7e39_0d64);

/// Windows LANGID for Simplified Chinese (PRC).
pub const LANGID_ZH_CN: u16 = 0x0804;

/// Human-readable name registered with TSF.
pub const DAIMON_DISPLAY_NAME: &str = "Daimon IME";

/// Named Pipe endpoint shared by the TSF shell and the daemon process.
pub const IPC_PIPE_NAME: &str = r"\\.\pipe\DaimonImeIpcV1";

/// SDDL allowing Low/AppContainer/Medium/High integrity processes to connect safely.
pub const IPC_PIPE_SDDL: &str = "D:(A;;GRGW;;;WD)(A;;GRGW;;;AC)S:(ML;;NW;;;LW)";

/// Binary IPC wire format version.
pub const IPC_PROTOCOL_VERSION: u16 = 1;
