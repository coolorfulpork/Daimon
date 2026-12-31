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

/// Base Named Pipe prefix shared by the TSF shell and the daemon process.
pub const IPC_PIPE_NAME: &str = r"\\.\pipe\DaimonImeIpcV1";

/// Fallback SDDL allowing owner, AppContainer, and Low/Medium/High integrity processes.
pub const IPC_PIPE_SDDL: &str = "D:(A;;GRGW;;;OW)(A;;GRGW;;;AC)S:(ML;;NW;;;LW)";

/// Binary IPC wire format version.
pub const IPC_PROTOCOL_VERSION: u16 = 4;

/// Returns the session-scoped Named Pipe path for `session_id`.
pub fn session_pipe_name(session_id: u32) -> String {
    format!(r"\\.\pipe\DaimonImeIpcV1_S{session_id}")
}

/// Builds a tightened Named Pipe SDDL granting read/write only to `user_sid`
/// and AppContainer (`AC`), with Low mandatory integrity label for sandboxed clients.
pub fn build_user_pipe_sddl(user_sid: &str) -> String {
    format!("D:(A;;GRGW;;;{user_sid})(A;;GRGW;;;AC)S:(ML;;NW;;;LW)")
}
